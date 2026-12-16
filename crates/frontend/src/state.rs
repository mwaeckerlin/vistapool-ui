//! The state every page shares: language, session, and the calls to the backend.

use gloo_net::http::{Request, RequestBuilder};
use i18n::Lang;
use leptos::prelude::*;
use readings::Reading;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeMap;

/// Longest wait for one backend call.
const CALL_TIMEOUT_MS: u32 = 60_000;
/// Where ui-kit remembers the language chosen in this browser.
pub const LANGUAGE_KEY: &str = "vistapool-ui.language";

thread_local! {
    static BASE: String = base_from_document();
    static MODE: ArcRwSignal<Option<String>> = ArcRwSignal::new(None);
    static SESSION: ArcRwSignal<Option<SessionInfo>> = ArcRwSignal::new(None);
    static LOGIN_REASON: ArcRwSignal<Option<String>> = ArcRwSignal::new(None);
    /// Counts the sessions of this page: every sign-in, sign-out and change of the server session
    /// (its CSRF token) starts a new one.
    static GENERATION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The path the service answers below, from the `<base>` the server writes into the page.
fn base_from_document() -> String {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.base_uri().ok().flatten())
        .and_then(|uri| web_sys::Url::new(&uri).ok())
        .map(|u| u.pathname())
        .filter(|p| p.starts_with('/') && p.ends_with('/'))
        .unwrap_or_else(|| "/".into())
}

/// `/vistapool/` below a base path, `/` without one.
pub fn base() -> String {
    BASE.with(String::clone)
}

/// An address of this service: `url("api/current")` is `/vistapool/api/current` below a base path.
pub fn url(path: &str) -> String {
    format!("{}{}", base(), path.trim_start_matches('/'))
}

/// `oidc` or `open`, once the service answered.
pub fn auth_mode() -> Option<String> {
    MODE.with(|m| m.get())
}

pub fn set_auth_mode(mode: String) {
    MODE.with(|m| m.set(Some(mode)));
}

pub fn oidc() -> bool {
    auth_mode().as_deref() == Some("oidc")
}

/// The languages of the interface, each named in its own language, for ui-kit. ui-kit starts with
/// the remembered choice, else the first language of the browser it offers, else German, and
/// writes the choice into `<html lang>`.
pub fn languages() -> Vec<ui_kit::text::Language> {
    Lang::ALL
        .into_iter()
        .map(|l| ui_kit::text::Language {
            code: l.code(),
            locale: l.locale(),
            name: match l {
                Lang::De => "Deutsch",
                Lang::Fr => "Français",
                Lang::It => "Italiano",
                Lang::En => "English",
            },
        })
        .collect()
}

/// The dictionary lookup ui-kit uses for its own texts and every page of this interface.
pub fn translate(code: &str, key: &str, args: &[(&str, String)]) -> String {
    i18n::format(Lang::parse(code).unwrap_or(Lang::De), key, args)
}

/// The language of the interface; ui-kit keeps the choice (`LANGUAGE_KEY`).
pub fn lang() -> Lang {
    Lang::parse(&ui_kit::text::language()).unwrap_or(Lang::De)
}

pub fn t(key: &str) -> String {
    i18n::text(lang(), key)
}

pub fn tf(key: &str, args: &[(&str, String)]) -> String {
    i18n::format(lang(), key, args)
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct SessionInfo {
    pub csrf: String,
    /// The user of an OpenID Connect sign-in; none without sign-in.
    pub username: Option<String>,
    #[serde(default)]
    pub may_configure: bool,
}

pub fn session() -> Option<SessionInfo> {
    SESSION.with(|s| s.get())
}

/// The session the page works for now; a task takes it before it waits for an answer.
pub fn generation() -> u64 {
    GENERATION.with(|g| g.get())
}

/// Whether the session a task started in is still the session of the page. An answer of an earlier
/// session changes nothing.
pub fn is_current(generation: u64) -> bool {
    self::generation() == generation
}

/// Sets the session; a changed one starts a new generation and forgets the view of the previous
/// one, so the next session reads its own.
pub fn set_session(info: Option<SessionInfo>) {
    let changed = SESSION.with(|s| s.with_untracked(|now| now != &info));
    if changed {
        GENERATION.with(|g| g.set(g.get() + 1));
        ui_kit::view::forget();
    }
    SESSION.with(|s| s.set(info));
}

pub fn login_reason() -> Option<String> {
    LOGIN_REASON.with(|s| s.get())
}

pub fn set_login_reason(code: Option<String>) {
    LOGIN_REASON.with(|s| s.set(code));
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct ErrorBody {
    pub code: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub params: Value,
}

/// Why a backend call failed, from the user's side.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    Offline,
    Unreachable(String),
    Api { status: u16, body: ErrorBody },
}

impl Failure {
    pub fn code(&self) -> String {
        match self {
            Failure::Offline => "offline".into(),
            Failure::Unreachable(_) => "service_unreachable".into(),
            Failure::Api { body, .. } => body.code.clone(),
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Failure::Offline => String::new(),
            Failure::Unreachable(detail) => detail.clone(),
            Failure::Api { status, body } => format!("HTTP {status} {}: {}", body.code, body.message),
        }
    }

    pub fn params(&self) -> Value {
        match self {
            Failure::Api { body, .. } => body.params.clone(),
            _ => Value::Null,
        }
    }
}

impl From<ErrorBody> for Failure {
    fn from(body: ErrorBody) -> Failure {
        Failure::Api { status: 0, body }
    }
}

/// Codes after which the session is gone and the login page shows again with the reason.
const SESSION_ENDED: [&str; 2] = ["no_session", "session_expired"];

fn with_timeout(request: RequestBuilder) -> RequestBuilder {
    let signal = web_sys::AbortSignal::timeout_with_u32(CALL_TIMEOUT_MS);
    request.abort_signal(Some(&signal))
}

async fn finish<T: DeserializeOwned>(request: Result<gloo_net::http::Request, gloo_net::Error>) -> Result<T, Failure> {
    let started = generation();
    let online = web_sys::window().map(|w| w.navigator().on_line()).unwrap_or(true);
    if !online {
        return Err(Failure::Offline);
    }
    let request = request.map_err(|e| Failure::Unreachable(e.to_string()))?;
    let response = request.send().await.map_err(|e| Failure::Unreachable(e.to_string()))?;
    let status = response.status();
    let text = response.text().await.map_err(|e| Failure::Unreachable(e.to_string()))?;
    if (200..300).contains(&status) {
        let text = if text.is_empty() { "null".to_owned() } else { text };
        return serde_json::from_str(&text).map_err(|e| Failure::Unreachable(format!("{e}: {text}")));
    }
    let body: ErrorBody = serde_json::from_str(&text).unwrap_or(ErrorBody {
        code: "service_unreachable".into(),
        message: format!("HTTP {status}: {}", text.chars().take(200).collect::<String>()),
        params: Value::Null,
    });
    if SESSION_ENDED.contains(&body.code.as_str()) && is_current(started) && session().is_some()
        && !ui_kit::oidc::logout_pending() {
        let resume_oidc = status == 401 && oidc();
        set_login_reason((!resume_oidc).then(|| body.code.clone()));
        set_session(None);
        if resume_oidc && !crate::auth::browser().start() {
            set_login_reason(Some("oidc_session".into()));
        }
    }
    Err(Failure::Api { status, body })
}

/// How long a read lost in the network waits before it is sent once more.
const RETRY_AFTER_MS: u32 = 1_000;

/// Whether a failure happened in the network before an answer: the browser drops the requests
/// in flight when its network changes. A timeout is no such failure; it already waited.
fn lost_in_network(failure: &Failure) -> bool {
    match failure {
        Failure::Unreachable(detail) => {
            let detail = detail.to_ascii_lowercase();
            !detail.contains("timeout") && !detail.contains("abort")
        }
        _ => false,
    }
}

/// Reads `path` of this service, for example `/api/current`, below the base path. A read lost in
/// the network is sent once more after a second.
pub async fn get<T: DeserializeOwned>(path: &str) -> Result<T, Failure> {
    let first = finish(with_timeout(Request::get(&url(path))).build()).await;
    match first {
        Err(failure) if lost_in_network(&failure) => {
            gloo_timers::future::TimeoutFuture::new(RETRY_AFTER_MS).await;
            finish(with_timeout(Request::get(&url(path))).build()).await
        }
        other => other,
    }
}

pub async fn post<T: DeserializeOwned>(path: &str, body: &Value) -> Result<T, Failure> {
    let csrf = session().map(|s| s.csrf).unwrap_or_default();
    finish(with_timeout(Request::post(&url(path))).header("x-csrf-token", &csrf).json(body)).await
}

/// The values of the last read of the controller.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct CurrentAnswer {
    pub readings: Option<BTreeMap<String, Reading>>,
    pub node_uuid: Option<String>,
    pub read_at: Option<f64>,
    pub attempt_at: Option<f64>,
    pub error: Option<ErrorBody>,
    pub error_since: Option<f64>,
    pub interval_seconds: f64,
    #[serde(default)]
    pub control_available: bool,
}

/// One entry of the change log: a change of an operating setting, or a write to a point of a
/// source (`modbus.ph_high`) with the outcome of its read-back.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Change {
    pub setting: String,
    pub at: f64,
    pub old: Option<Value>,
    pub new: Value,
    pub username: Option<String>,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub requested: Option<Value>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct ChangesAnswer {
    pub active: bool,
    #[serde(default)]
    pub reason: Option<String>,
    pub entries: Vec<Change>,
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub page: i64,
    #[serde(default)]
    pub page_size: i64,
    #[serde(default)]
    pub settings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use i18n::Lang;

    #[test]
    fn every_text_of_ui_kit_stands_in_every_language() {
        for lang in Lang::ALL {
            let table = i18n::table(lang);
            for key in ui_kit::KEYS.iter().chain(ui_kit::DEVICE_KEYS) {
                assert!(table.get(*key).is_some_and(|text| !text.trim().is_empty()), "{} lacks {key}", lang.code());
            }
        }
    }

    #[test]
    fn every_language_of_the_dictionaries_is_offered_with_its_own_name() {
        let offered = super::languages();
        assert_eq!(offered.iter().map(|l| l.code).collect::<Vec<_>>(), vec!["de", "fr", "it", "en"]);
        assert_eq!(super::translate("fr", "nav.overview", &[]), "Aperçu");
    }
}
