//! The state every page shares: language, session, and the calls to the backend.

use gloo_net::http::{Request, RequestBuilder};
use i18n::Lang;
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
    static SESSION: Session<SessionInfo> = Session::default();
}

pub use ui_kit::session::{auth_mode, base, oidc, set_auth_mode, set_login_reason, url};
use ui_kit::session::Session;

/// The dictionary lookup ui-kit uses for its own texts and every page of this interface.
pub fn translate(code: &str, key: &str, args: &[(&str, String)]) -> String {
    i18n::format(Lang::parse(code).unwrap_or(Lang::De), key, args)
}

/// The language of the interface; ui-kit keeps the choice (`LANGUAGE_KEY`).
pub fn lang() -> Lang {
    Lang::parse(&ui_kit::text::language()).unwrap_or(Lang::De)
}

pub use ui_kit::text::{t, tf};

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct SessionInfo {
    pub csrf: String,
    /// The user of an OpenID Connect sign-in; none without sign-in.
    pub username: Option<String>,
    #[serde(default)]
    pub may_configure: bool,
}

pub fn session() -> Option<SessionInfo> {
    SESSION.with(Session::get)
}

/// The session the page works for now; a task takes it before it waits for an answer.
pub fn generation() -> u64 {
    SESSION.with(Session::generation)
}

/// Whether the session a task started in is still the session of the page. An answer of an earlier
/// session changes nothing.
pub fn is_current(generation: u64) -> bool {
    self::generation() == generation
}

/// Sets the session; a changed one starts a new generation and forgets the view of the previous
/// one, so the next session reads its own.
pub fn set_session(info: Option<SessionInfo>) {
    let changed = SESSION.with(|session| session.changed(&info));
    if changed {
        SESSION.with(Session::advance);
        ui_kit::view::forget();
    }
    SESSION.with(|session| session.publish(info));
}

pub use ui_kit::request::{ErrorBody, Failure};
use ui_kit::request::RETRY_AFTER_MS;

/// Codes after which the session is gone and the login page shows again with the reason.
const SESSION_ENDED: [&str; 2] = ["no_session", "session_expired"];

fn with_timeout(request: RequestBuilder) -> RequestBuilder {
    ui_kit::request::with_timeout(request, CALL_TIMEOUT_MS)
}

async fn finish<T: DeserializeOwned>(request: Result<gloo_net::http::Request, gloo_net::Error>) -> Result<T, Failure> {
    let started = generation();
    let online = web_sys::window().map(|w| w.navigator().on_line()).unwrap_or(true);
    if !online {
        return Err(Failure::Offline);
    }
    let (response, text) = ui_kit::request::response_text(request, |error| Failure::Unreachable(error.to_string())).await?;
    let status = response.status();
    if (200..300).contains(&status) {
        let text = if text.is_empty() { "null".to_owned() } else { text };
        return serde_json::from_str(&text).map_err(|e| Failure::Unreachable(format!("{e}: {text}")));
    }
    let body = ErrorBody::from_response(status, &text);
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

/// Reads `path` of this service, for example `/api/current`, below the base path. A read lost in
/// the network is sent once more after a second.
pub async fn get<T: DeserializeOwned>(path: &str) -> Result<T, Failure> {
    let first = finish(with_timeout(Request::get(&url(path))).build()).await;
    match first {
        Err(failure) if failure.lost_in_network() => {
            gloo_timers::future::TimeoutFuture::new(RETRY_AFTER_MS).await;
            finish(with_timeout(Request::get(&url(path))).build()).await
        }
        other => other,
    }
}

pub async fn post<T: DeserializeOwned>(path: &str, body: &Value) -> Result<T, Failure> {
    let csrf = session().map(|s| s.csrf).unwrap_or_default();
    finish(ui_kit::request::json_post(path, &csrf, body, CALL_TIMEOUT_MS)).await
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
        let offered = ui_kit::text::LANGUAGES_CH;
        assert_eq!(offered.iter().map(|l| l.code).collect::<Vec<_>>(), vec!["de", "fr", "it", "en"]);
        assert_eq!(super::translate("fr", "nav.overview", &[]), "Aperçu");
    }
}
