//! The HTTP interface of the browser: sign-in, the current values, the history, the change log,
//! the settings dialog and the embedded frontend. The browser never talks to the controller, and
//! no browser request reads it: the recorder reads it once per interval.

use crate::error::ApiError;
use crate::oidc::Oidc;
use crate::operating::Operating;
use crate::recorder::{RecorderStatus, Store, unix_now};
use crate::session::{Active, Lookup, Sessions};
use crate::settings::Settings;
use crate::source::{REASONS, Source, SourceError};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use readings::{Kind, Reading, StatusPage};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Digest;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub const SESSION_COOKIE: &str = "sid";
pub const FLOW_COOKIE: &str = "oidc_flow";
pub const CSRF_HEADER: &str = "x-csrf-token";
/// The version of this program, for the system page and `vistapool_ui_build_info`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the last reads of the controller gave.
#[derive(Clone, Debug, Default)]
pub struct Current {
    pub source: Option<&'static str>,
    /// The last page read; it stays after a failed read, which `error` names.
    pub page: Option<StatusPage>,
    /// The time of the last successful read.
    pub read_at: Option<i64>,
    /// The time of the last read, successful or not.
    pub attempt_at: Option<i64>,
    /// Why the last read failed; `None` after a successful one.
    pub error: Option<SourceError>,
    /// The first of the failed reads since the last successful one.
    pub error_since: Option<i64>,
    /// Whether the controller answered the last read at all; `None` before the first read.
    pub reachable: Option<bool>,
    /// The failed reads since the start, by reason.
    pub poll_errors: BTreeMap<&'static str, u64>,
    /// Since when each value has been without a number, by its key.
    pub problem_since: BTreeMap<String, i64>,
}

pub struct AppState {
    pub settings: Settings,
    pub source: Option<Box<dyn Source>>,
    /// The configured Modbus and cloud sources.
    pub controls: Vec<crate::control::Control>,
    pub sessions: Sessions,
    pub store: Option<Store>,
    pub recorder_status: Mutex<RecorderStatus>,
    /// Sign-in through OpenID Connect; without it the interface needs no sign-in.
    pub oidc: Option<Oidc>,
    /// The bearer token `/metrics` demands, from `METRICS_TOKEN_FILE`.
    pub metrics_token: Option<String>,
    /// The operating settings in effect: the dialog, then the variables, then the defaults.
    operating: Mutex<Operating>,
    /// The values of the settings dialog, as stored in the database.
    dialog: Mutex<BTreeMap<String, String>>,
    /// Wakes the recorder when the dialog changes a setting.
    pub operating_changed: tokio::sync::Notify,
    pub current: Mutex<Current>,
    pub(crate) live: tokio::sync::watch::Sender<crate::live::Revisions>,
}

type Shared = Arc<AppState>;

impl AppState {
    pub fn new(settings: Settings, source: Option<Box<dyn Source>>, store: Option<Store>) -> AppState {
        let operating = settings.operating;
        if let Some(source) = &source { source.set_timeout(operating.device_timeout); }
        let current = Current { poll_errors: REASONS.iter().map(|r| (*r, 0)).collect(), ..Current::default() };
        AppState {
            sessions: Sessions::new(operating.session_idle, operating.session_max_age),
            settings,
            source,
            controls: Vec::new(),
            store,
            recorder_status: Mutex::new(RecorderStatus::default()),
            oidc: None,
            metrics_token: None,
            operating: Mutex::new(operating),
            dialog: Mutex::new(BTreeMap::new()),
            operating_changed: tokio::sync::Notify::new(),
            current: Mutex::new(current),
            live: tokio::sync::watch::Sender::new(crate::live::Revisions::default()),
        }
    }

    /// Takes the result of a read at `t` into the state the pages and the metrics show.
    pub fn note_poll(&self, t: i64, source: &'static str, result: Result<StatusPage, SourceError>) {
        let mut current = self.current.lock().expect("current lock");
        current.source = Some(source);
        current.attempt_at = Some(t);
        match result {
            Ok(page) => {
                for kind in Kind::ALL {
                    if matches!(page.readings.get(kind.key()), Some(Reading::Unreadable { .. })) {
                        current.problem_since.entry(kind.key().to_owned()).or_insert(t);
                    } else {
                        current.problem_since.remove(kind.key());
                    }
                }
                if current.error.is_some() {
                    tracing::info!("the pool controller answers again");
                }
                current.page = Some(page);
                current.read_at = Some(t);
                current.error = None;
                current.error_since = None;
                current.reachable = Some(true);
            }
            Err(error) => {
                tracing::warn!(?error, "the pool controller cannot be read");
                *current.poll_errors.entry(error.reason()).or_default() += 1;
                current.reachable = Some(error.answered());
                current.error_since = current.error_since.or(Some(t));
                current.error = Some(error);
            }
        }
    }

    /// Whether the settings dialog applies: switched on and a database to keep its values.
    pub fn dialog_enabled(&self) -> bool {
        self.settings.settings_dialog && self.store.is_some()
    }

    pub fn operating(&self) -> Operating {
        *self.operating.lock().expect("operating lock")
    }

    pub fn dialog_values(&self) -> BTreeMap<String, String> {
        self.dialog.lock().expect("dialog lock").clone()
    }

    /// Puts the values of the dialog into effect: the read timeout, the session timeouts and,
    /// through `operating_changed`, the recorder. With the dialog off, only the variables apply.
    pub fn apply_dialog(&self, dialog: BTreeMap<String, String>) -> Result<Operating, crate::settings::SettingsError> {
        let dialog = if self.dialog_enabled() { dialog } else { BTreeMap::new() };
        let operating = crate::operating::resolve(&self.settings.variables, &dialog)?;
        if let Some(source) = &self.source { source.set_timeout(operating.device_timeout); }
        for control in &self.controls {
            control.source.set_timeout(operating.device_timeout);
        }
        self.sessions.set_timeouts(operating.session_idle, operating.session_max_age);
        *self.operating.lock().expect("operating lock") = operating;
        *self.dialog.lock().expect("dialog lock") = dialog;
        self.operating_changed.notify_waiters();
        crate::live::publish(self, true, false);
        Ok(operating)
    }

    fn cookie(&self, name: &str, value: &str, same_site: &str, max_age: Option<u64>) -> HeaderValue {
        let secure = if self.settings.cookie_secure { "; Secure" } else { "" };
        let age = max_age.map(|a| format!("; Max-Age={a}")).unwrap_or_default();
        HeaderValue::from_str(&format!("{name}={value}; Path={}; HttpOnly{secure}; SameSite={same_site}{age}", self.settings.base_path)).expect("cookie is ASCII")
    }
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|pair| {
        let (key, value) = pair.trim().split_once('=')?;
        (key == name).then(|| value.to_owned())
    })
}

pub(crate) fn session(state: &AppState, headers: &HeaderMap) -> Result<Active, ApiError> {
    let id = cookie_value(headers, SESSION_COOKIE).ok_or_else(ApiError::no_session)?;
    state.sessions.touch(&id).map_err(lookup_error)
}

/// The session of a read the page makes on its own; the read does not count as activity.
pub(crate) fn session_peek(state: &AppState, headers: &HeaderMap) -> Result<Active, ApiError> {
    let id = cookie_value(headers, SESSION_COOKIE).ok_or_else(ApiError::no_session)?;
    state.sessions.peek(&id).map_err(lookup_error)
}

fn lookup_error(lookup: Lookup) -> ApiError {
    match lookup {
        Lookup::Unknown => ApiError::no_session(),
        Lookup::Expired => ApiError::session_expired(),
    }
}

pub(crate) fn session_with_csrf(state: &AppState, headers: &HeaderMap) -> Result<Active, ApiError> {
    let active = session(state, headers)?;
    let sent = headers.get(CSRF_HEADER).and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !constant_time_equal(sent.as_bytes(), active.csrf.as_bytes()) {
        return Err(ApiError::csrf());
    }
    Ok(active)
}

pub use live_server::constant_time_equal;

async fn auth_mode(State(state): State<Shared>) -> Json<Value> {
    Json(json!({ "mode": if state.oidc.is_some() { "oidc" } else { "open" } }))
}

fn session_body(active: &Active) -> Json<Value> {
    Json(json!({ "csrf": active.csrf, "username": active.user, "may_configure": active.may_configure }))
}

/// The session of the browser. Without OpenID Connect the interface needs no sign-in: a browser
/// without a session gets one here, so its changes carry the token of a session.
async fn session_info(State(state): State<Shared>, headers: HeaderMap) -> Result<Response, ApiError> {
    match session(&state, &headers) {
        Ok(active) => Ok(session_body(&active).into_response()),
        Err(_) if state.oidc.is_none() => {
            let active = state.sessions.create(None, None, true);
            Ok(([(header::SET_COOKIE, state.cookie(SESSION_COOKIE, &active.id, "Strict", None))], session_body(&active)).into_response())
        }
        Err(error) => Err(error),
    }
}

async fn logout(State(state): State<Shared>, headers: HeaderMap) -> Result<Response, ApiError> {
    let active = session_with_csrf(&state, &headers)?;
    state.sessions.remove(&active.id);
    let logout_url = match &state.oidc {
        Some(oidc) => oidc.logout_url(active.id_token.as_deref()).await,
        None => None,
    };
    let cookie = state.cookie(SESSION_COOKIE, "", "Strict", Some(0));
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({ "logout_url": logout_url }))).into_response())
}

/// A page that sends the browser on to `target`; a new navigation from the own site carries the
/// `SameSite=Strict` session cookie, which the redirect chain from the provider would not.
fn continue_to(target: &str, cookies: Vec<HeaderValue>) -> Response {
    let body = format!("<!doctype html><meta charset=\"utf-8\"><meta http-equiv=\"refresh\" content=\"0;url={target}\"><title>VistaPool</title><a href=\"{target}\">VistaPool</a>");
    let mut response = ([(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"))], body).into_response();
    for cookie in cookies {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    response
}

fn login_error(state: &AppState, code: &str) -> Response {
    let target = format!("{}?login_error={code}", state.settings.base_path);
    continue_to(&target, vec![state.cookie(FLOW_COOKIE, "", "Lax", Some(0))])
}

async fn oidc_start(State(state): State<Shared>) -> Response {
    let Some(oidc) = &state.oidc else { return api_not_found().await.into_response() };
    match oidc.start().await {
        Ok((url, flow)) => {
            let cookie = state.cookie(FLOW_COOKIE, &flow, "Lax", Some(600));
            (StatusCode::SEE_OTHER, [(header::LOCATION, HeaderValue::from_str(&url).expect("URL is ASCII")), (header::SET_COOKIE, cookie)]).into_response()
        }
        Err(error) => {
            tracing::warn!(?error, "OpenID Connect sign-in cannot start");
            login_error(&state, error.code())
        }
    }
}

async fn oidc_callback(State(state): State<Shared>, Query(query): Query<std::collections::HashMap<String, String>>, headers: HeaderMap) -> Response {
    let Some(oidc) = &state.oidc else { return api_not_found().await.into_response() };
    let flow = cookie_value(&headers, FLOW_COOKIE);
    let identity = match oidc.finish(&query, flow.as_deref()).await {
        Ok(identity) => identity,
        Err(error) => {
            tracing::warn!(?error, "OpenID Connect sign-in refused");
            return login_error(&state, error.code());
        }
    };
    let active = state.sessions.create(Some(identity.name.clone()), Some(identity.id_token), identity.may_configure);
    tracing::info!(user = %identity.name, "OpenID Connect sign-in");
    let target = format!("{}?oidc_complete=1", state.settings.base_path);
    continue_to(&target, vec![state.cookie(SESSION_COOKIE, &active.id, "Strict", None), state.cookie(FLOW_COOKIE, "", "Lax", Some(0))])
}

fn error_body(source: Option<&str>, error: &SourceError) -> Value {
    let api = match source {
        Some(source) if source != "local_page" => ApiError::source_of(source, error),
        _ => ApiError::source(error),
    };
    json!({ "code": api.code, "message": api.message, "params": api.params })
}

#[derive(Deserialize)]
pub struct ReadQuery {
    /// `false` for a background read that leaves the session's idle timeout running.
    renew: Option<bool>,
}

impl ReadQuery {
    pub(crate) fn authorize(&self, state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
        if self.renew == Some(false) {
            session_peek(state, headers)?;
        } else {
            session(state, headers)?;
        }
        Ok(())
    }
}

/// The values of the last read, the time of that read and why the last read failed.
async fn current(State(state): State<Shared>, headers: HeaderMap, Query(query): Query<ReadQuery>) -> Result<Json<Value>, ApiError> {
    query.authorize(&state, &headers)?;
    Ok(Json(current_body(&state)))
}

pub(crate) fn current_body(state: &AppState) -> Value {
    let current = state.current.lock().expect("current lock").clone();
    json!({
        "readings": current.page.as_ref().map(|p| &p.readings),
        "node_uuid": current.page.as_ref().and_then(|p| p.node_uuid.clone()),
        "read_at": current.read_at,
        "attempt_at": current.attempt_at,
        "error": current.error.as_ref().map(|error| error_body(current.source, error)),
        "error_since": current.error_since,
        "interval_seconds": state.operating().recorder_interval.as_secs_f64(),
        "control_available": !state.controls.is_empty(),
    })
}

/// The failed read of the controller and unreadable measurements, each with its start.
async fn problems(State(state): State<Shared>, headers: HeaderMap, Query(query): Query<ReadQuery>) -> Result<Json<Value>, ApiError> {
    query.authorize(&state, &headers)?;
    let current = state.current.lock().expect("current lock").clone();
    let mut list = Vec::new();
    if let Some(error) = &current.error {
        let body = error_body(current.source, error);
        list.push(json!({ "subject": "device", "code": body["code"], "params": body["params"], "since": current.error_since }));
    }
    if let Some(page) = &current.page {
        for kind in Kind::ALL {
            let (code, params) = match page.readings.get(kind.key()) {
                Some(Reading::Unreadable { text }) => ("unreadable", json!({ "text": text })),
                _ => continue,
            };
            list.push(json!({ "subject": kind.key(), "code": code, "params": params, "since": current.problem_since.get(kind.key()) }));
        }
    }
    Ok(Json(json!({ "problems": list, "read_at": current.read_at })))
}

/// Where the values come from: the address, the kind of source, the controller's id and the version.
async fn system(State(state): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    session(&state, &headers)?;
    let (source, node_uuid) = {
        let current = state.current.lock().expect("current lock");
        (current.source, current.page.as_ref().and_then(|page| page.node_uuid.clone()))
    };
    let source = source.or_else(|| state.source.as_ref().map(|source| source.kind()))
        .or_else(|| state.controls.first().map(|control| control.source.id()));
    let device_url = match source {
        Some("local_page") => state.settings.device_url.as_deref().map(crate::settings::loggable_url),
        Some(id) => state.controls.iter().find(|control| control.source.id() == id).map(|control| control.source.address()),
        None => None,
    };
    Ok(Json(json!({
        "device_url": device_url,
        "source": source,
        "node_uuid": node_uuid,
        "version": VERSION,
    })))
}

async fn recorder(State(state): State<Shared>, headers: HeaderMap, Query(query): Query<ReadQuery>) -> Result<Json<Value>, ApiError> {
    query.authorize(&state, &headers)?;
    let status = state.recorder_status.lock().expect("status lock").clone();
    let s = state.operating();
    Ok(Json(json!({
        "active": state.store.is_some(),
        "interval_seconds": s.recorder_interval.as_secs_f64(),
        "keepalive_seconds": s.recorder_keepalive.as_secs(),
        "raw_retention_seconds": s.raw_retention.map(|r| r.as_secs()),
        "aggregate_retention_seconds": s.aggregate_retention.map(|r| r.as_secs()),
        "changes_retention_seconds": s.changes_retention.map(|r| r.as_secs()),
        "status": status,
    })))
}

#[derive(Deserialize)]
struct HistoryQuery {
    series: String,
    from: i64,
    to: i64,
}

async fn history(State(state): State<Shared>, headers: HeaderMap, Query(query): Query<HistoryQuery>) -> Result<Json<Value>, ApiError> {
    session(&state, &headers)?;
    let now = unix_now();
    if query.from > query.to || query.from < 0 || query.to > now.saturating_add(86400) {
        return Err(ApiError::bad_request("from and to must be seconds since 1970, from not after to, to not after tomorrow"));
    }
    let keys: Vec<String> = query.series.split(',').filter(|k| !k.is_empty()).map(str::to_owned).collect();
    if keys.is_empty() || keys.len() > Kind::ALL.len() {
        return Err(ApiError::bad_request(format!("name between 1 and {} series", Kind::ALL.len())));
    }
    if let Some(key) = keys.iter().find(|k| Kind::parse(k).is_none()) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "unknown_series", format!("{key} is no series"), json!({ "series": key })));
    }
    let Some(store) = &state.store else {
        return Ok(Json(json!({ "active": false, "resolution": "raw", "series": {} })));
    };
    let operating = state.operating();
    let history = store
        .history(&keys, query.from, query.to, now, operating.raw_retention, operating.history_max_points, &operating.timing())
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(json!({ "active": true, "resolution": history.resolution, "series": history.series })))
}

#[derive(Deserialize)]
struct ChangesQuery {
    setting: Option<String>,
    #[serde(default)]
    page: i64,
}

/// The change log, newest first, one page at a time, with the settings it holds.
async fn changes(State(state): State<Shared>, headers: HeaderMap, Query(query): Query<ChangesQuery>) -> Result<Json<Value>, ApiError> {
    session(&state, &headers)?;
    let setting = query.setting.filter(|s| !s.is_empty());
    if let Some(name) = setting.as_deref().filter(|name| crate::operating::field(name).is_none() && !crate::control::is_point_setting(name)) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "unknown_setting", format!("{name} is no setting of the dialog"), json!({ "name": name })));
    }
    let Some(store) = &state.store else {
        return Ok(Json(json!({ "active": false, "reason": "no_database", "entries": [], "total": 0, "page": 0, "page_size": crate::recorder::CHANGES_PAGE, "settings": [] })));
    };
    let internal = |e: crate::recorder::StoreError| ApiError::internal(e.to_string());
    let (entries, total) = store.changes(setting.as_deref(), query.page).await.map_err(internal)?;
    let settings = store.changed_settings().await.map_err(internal)?;
    Ok(Json(json!({
        "active": true,
        "entries": entries,
        "total": total,
        "page": query.page.max(0),
        "page_size": crate::recorder::CHANGES_PAGE,
        "settings": settings,
    })))
}

/// The operating settings as the dialog shows them: the value in effect and its source per field.
fn operating_view(state: &AppState, active: &Active) -> Value {
    let reason = if !state.settings.settings_dialog {
        Some("dialog_off")
    } else if state.store.is_none() {
        Some("no_database")
    } else {
        None
    };
    let dialog = state.dialog_values();
    let fields: Vec<Value> = crate::operating::FIELDS
        .iter()
        .map(|field| {
            let (value, source) = crate::operating::effective(field, &state.settings.variables, &dialog);
            json!({
                "name": field.name,
                "kind": field.kind,
                "default": field.default,
                "variable": state.settings.variables.get(field.name),
                "dialog": dialog.get(field.name),
                "value": value,
                "source": source,
            })
        })
        .collect();
    json!({ "enabled": reason.is_none(), "reason": reason, "may_configure": active.may_configure, "fields": fields })
}

async fn operating(State(state): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let active = session(&state, &headers)?;
    Ok(Json(operating_view(&state, &active)))
}

#[derive(Deserialize)]
struct OperatingChange {
    name: String,
    /// The new value; `null` lets the variable apply again.
    value: Option<String>,
}

/// A refused value of the dialog as a code with the setting, the value and its bounds, which the
/// frontend turns into the sentence of the user's language.
fn setting_refusal(error: &crate::operating::OperatingError) -> ApiError {
    use crate::operating::Refusal;
    let params = json!({ "setting": error.setting, "value": error.value, "min": error.min, "max": error.max });
    let message = error.to_string();
    let code = match error.refusal {
        Refusal::NotDuration => "setting_not_duration",
        Refusal::NotNumber => "setting_not_number",
        Refusal::BelowMinimum => "setting_below_minimum",
        Refusal::AboveMaximum => "setting_above_maximum",
        Refusal::MaxAgeBelowIdle => "setting_max_age_below_idle",
        Refusal::IdleAboveMaxAge => "setting_idle_above_max_age",
    };
    ApiError::new(StatusCode::BAD_REQUEST, code, message, params)
}

/// Stores one value of the settings dialog, or removes it, and puts it into effect at once.
async fn change_operating(State(state): State<Shared>, headers: HeaderMap, Json(change): Json<OperatingChange>) -> Result<Json<Value>, ApiError> {
    let active = session_with_csrf(&state, &headers)?;
    let forbidden = |code: &'static str, message: &str| ApiError::new(StatusCode::FORBIDDEN, code, message, json!({}));
    if !state.settings.settings_dialog {
        return Err(forbidden("settings_dialog_off", "SETTINGS_DIALOG is off, so only the variables apply"));
    }
    let Some(store) = &state.store else {
        return Err(forbidden("settings_no_database", "the settings dialog keeps its values in the database, and none is set up"));
    };
    if !active.may_configure {
        return Err(forbidden("settings_forbidden", "only members of OIDC_ADMIN_GROUP may change the settings"));
    }
    let field = crate::operating::field(&change.name).ok_or_else(|| {
        ApiError::new(StatusCode::BAD_REQUEST, "unknown_setting", format!("{} is no setting of the dialog", change.name), json!({ "name": change.name }))
    })?;
    let value = change.value.as_deref().map(str::trim).map(str::to_owned);
    if let Some(text) = &value {
        crate::operating::parse(field, text).map_err(|e| setting_refusal(&e))?;
    }
    let _guard = store.settings_lock.lock().await;
    let mut dialog = state.dialog_values();
    let old = crate::operating::effective(field, &state.settings.variables, &dialog).0.to_owned();
    match &value {
        Some(text) => dialog.insert(field.name.to_owned(), text.clone()),
        None => dialog.remove(field.name),
    };
    let new = crate::operating::effective(field, &state.settings.variables, &dialog).0.to_owned();
    crate::operating::resolve(&state.settings.variables, &dialog).map_err(|e| setting_refusal(&e.for_changed(field.name)))?;
    store
        .set_dialog_value(unix_now(), field.name, value.as_deref(), &old, &new, active.user.as_deref())
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    state.apply_dialog(dialog).map_err(|e| ApiError::internal(e.0))?;
    tracing::info!(setting = field.name, %new, user = active.user.as_deref().unwrap_or("-"), "operating setting changed");
    Ok(Json(operating_view(&state, &active)))
}

async fn health() -> &'static str {
    "ok"
}

async fn api_not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "not_found", "no such address", json!({}))
}

#[derive(rust_embed::RustEmbed)]
#[folder = "web/"]
struct Web;

/// The placeholder in index.html that becomes the base path.
const BASE_PLACEHOLDER: &str = "<base href=\"/\">";

async fn asset(State(state): State<Shared>, uri: axum::http::Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let (name, file) = match Web::get(path).filter(|_| !path.is_empty() && path != "index.html") {
        Some(file) => (path.to_owned(), file),
        None if !path.contains('.') || path == "index.html" => ("index.html".to_owned(), Web::get("index.html").expect("index.html is embedded")),
        None => return (StatusCode::NOT_FOUND, "not found").into_response(),
    };
    let mime = mime_guess::from_path(&name).first_or_octet_stream();
    let data: Vec<u8> = if name == "index.html" {
        String::from_utf8_lossy(&file.data).replace(BASE_PLACEHOLDER, &format!("<base href=\"{}\">", state.settings.base_path)).into_bytes()
    } else {
        file.data.into_owned()
    };
    let etag = format!("\"{}\"", crate::session::hex(&sha2::Sha256::digest(&data)));
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_str(mime.as_ref()).expect("mime is ASCII")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
            (header::ETAG, HeaderValue::from_str(&etag).expect("etag is ASCII")),
        ],
        data,
    )
        .into_response()
}

async fn security_headers(State(state): State<Shared>, request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let api = request.uri().path().contains("/api/");
    let sources = live_server::socket_sources(request.uri(), request.headers(), state.settings.public_url.as_deref(), &state.settings.base_path);
    let policy = format!("default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; \
        connect-src 'self'{sources}; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_str(&policy).expect("the content security policy is ASCII"),
    );
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    if api {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

pub fn router(state: Shared) -> Router {
    let api = Router::new()
        .route("/logout", axum::routing::post(logout))
        .route("/session", get(session_info))
        .route("/auth", get(auth_mode))
        .route("/current", get(current))
        .route("/live", axum::routing::any(crate::live::connect))
        .route("/problems", get(problems))
        .route("/system", get(system))
        .route("/recorder", get(recorder))
        .route("/history", get(history))
        .route("/changes", get(changes))
        .route("/operating", get(operating).post(change_operating))
        .route("/sources", get(crate::control::sources))
        .route("/sources/{source}/points/{key}", axum::routing::post(crate::control::write))
        .fallback(api_not_found);
    let app = Router::new()
        .route("/healthz", get(health))
        .route("/auth/login", get(oidc_start))
        .route("/auth/callback", get(oidc_callback))
        .nest("/api", api)
        .fallback(asset);
    let base = state.settings.base_path.trim_end_matches('/').to_owned();
    let routed = if base.is_empty() {
        app
    } else {
        // nest() leaves out the prefix with its trailing slash, where the browser lands after a sign-in
        Router::new().route("/healthz", get(health)).route(&format!("{base}/"), get(asset)).nest(&base, app).fallback(api_not_found)
    };
    routed.layer(axum::middleware::from_fn_with_state(state.clone(), security_headers)).with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_compare_in_constant_time_and_exactly() {
        assert!(constant_time_equal(b"abc", b"abc"));
        assert!(!constant_time_equal(b"abc", b"abd"));
        assert!(!constant_time_equal(b"abc", b"abcd"));
    }
}
