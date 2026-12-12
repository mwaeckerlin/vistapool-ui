//! A VistaPool Wi-Fi module for tests: it serves the status page stored from the real controller
//! and variants of it, logs every request it receives, and fails where a test asks it to. Beside
//! it run a Modbus TCP gateway (`modbus`) and a Vistapool cloud (`cloud`) of the same pool.

pub mod cloud;
pub mod modbus;

use axum::extract::State;
use axum::http::{Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;

/// How the device answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Mode {
    /// The status page with the current rows.
    Normal,
    /// The given status without a page.
    Status { status: u16 },
    /// No answer before the slow time has passed.
    Timeout,
    /// A page that is no status page.
    Garbage,
}

/// One request the device received.
#[derive(Clone, Debug, Serialize)]
pub struct Received {
    pub method: String,
    pub path: String,
    pub status: u16,
}

/// The stored page cut at its table: the text before the rows, the rows as label and cell text,
/// and the text after them.
#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub head: String,
    pub rows: Vec<(String, String)>,
    pub tail: String,
}

const ROW_START: &str = "<tr><td>";
const CELL: &str = "</td><td>";
const ROW_END: &str = "</td></tr>";

impl Template {
    /// Cuts the stored page; every row of its table stands on a line of its own.
    pub fn parse(page: &str) -> Result<Template, String> {
        let open = page.find("<table>").ok_or("the stored page has no <table>")? + "<table>".len();
        let close = page.find("</table>").ok_or("the stored page has no </table>")?;
        let body = &page[open..close];
        let rows = body
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let inner = line.trim().strip_prefix(ROW_START).and_then(|l| l.strip_suffix(ROW_END)).ok_or_else(|| format!("the row {line} has another form"))?;
                let (label, value) = inner.split_once(CELL).ok_or_else(|| format!("the row {line} has no second cell"))?;
                Ok((label.to_owned(), value.to_owned()))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let head = format!("{}\n", &page[..open]);
        if !body.starts_with('\n') || !body.ends_with('\n') {
            return Err("the rows of the stored page do not stand on lines of their own".into());
        }
        Ok(Template { head, rows, tail: page[close..].to_owned() })
    }

    pub fn render(&self, rows: &[(String, String)]) -> String {
        let mut page = self.head.clone();
        for (label, value) in rows {
            page.push_str(&format!("{ROW_START}{label}{CELL}{value}{ROW_END}\n"));
        }
        page.push_str(&self.tail);
        page
    }
}

struct Inner {
    rows: Vec<(String, String)>,
    mode: Mode,
    requests: Vec<Received>,
}

pub struct FakeState {
    template: Template,
    slow: Duration,
    inner: Mutex<Inner>,
    pub modbus: Arc<modbus::ModbusFake>,
    pub cloud: Arc<cloud::CloudFake>,
}

type Shared = Arc<FakeState>;

impl FakeState {
    pub fn new(template: Template, slow: Duration, modbus: modbus::ModbusFake, cloud: cloud::CloudFake) -> FakeState {
        let inner = Inner { rows: template.rows.clone(), mode: Mode::Normal, requests: Vec::new() };
        FakeState { template, slow, inner: Mutex::new(inner), modbus: Arc::new(modbus), cloud: Arc::new(cloud) }
    }

    fn log(&self, method: &Method, uri: &Uri, status: StatusCode) {
        self.inner.lock().expect("fake lock").requests.push(Received { method: method.to_string(), path: uri.path().to_owned(), status: status.as_u16() });
    }
}

async fn device(State(state): State<Shared>, method: Method, uri: Uri) -> Response {
    let (mode, rows) = {
        let inner = state.inner.lock().expect("fake lock");
        (inner.mode.clone(), inner.rows.clone())
    };
    // the module answers GET of its root; every other request is refused and logged, so a test sees it
    if method != Method::GET || uri.path() != "/" {
        let status = if method == Method::GET { StatusCode::NOT_FOUND } else { StatusCode::METHOD_NOT_ALLOWED };
        state.log(&method, &uri, status);
        return (status, "").into_response();
    }
    match mode {
        Mode::Normal => {
            state.log(&method, &uri, StatusCode::OK);
            ([(header::CONTENT_TYPE, "text/html")], state.template.render(&rows)).into_response()
        }
        Mode::Status { status } => {
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            state.log(&method, &uri, status);
            (status, "").into_response()
        }
        Mode::Timeout => {
            state.log(&method, &uri, StatusCode::OK);
            tokio::time::sleep(state.slow).await;
            ([(header::CONTENT_TYPE, "text/html")], state.template.render(&rows)).into_response()
        }
        Mode::Garbage => {
            state.log(&method, &uri, StatusCode::OK);
            ([(header::CONTENT_TYPE, "text/html")], "<html><body><h1>Configuration</h1></body></html>").into_response()
        }
    }
}

/// A change of one row: its cell text, or `remove` to take the row out of the page.
#[derive(Deserialize)]
struct RowChange {
    label: String,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    remove: bool,
}

async fn set_value(State(state): State<Shared>, Json(change): Json<RowChange>) -> Response {
    let mut inner = state.inner.lock().expect("fake lock");
    let position = inner.rows.iter().position(|(label, _)| *label == change.label);
    match (position, change.remove, change.value) {
        (Some(i), true, _) => {
            inner.rows.remove(i);
        }
        (Some(i), false, Some(value)) => inner.rows[i].1 = value,
        (None, false, Some(value)) => inner.rows.push((change.label, value)),
        _ => return (StatusCode::BAD_REQUEST, "name a row with a value, or remove an existing one").into_response(),
    }
    Json(json!({ "rows": inner.rows })).into_response()
}

async fn set_mode(State(state): State<Shared>, Json(mode): Json<Mode>) -> Json<Value> {
    state.inner.lock().expect("fake lock").mode = mode.clone();
    Json(json!({ "mode": mode }))
}

async fn reset(State(state): State<Shared>) -> Json<Value> {
    let mut inner = state.inner.lock().expect("fake lock");
    inner.rows = state.template.rows.clone();
    inner.mode = Mode::Normal;
    inner.requests.clear();
    *state.modbus.state.lock().expect("modbus lock") = modbus::initial();
    // the tokens the cloud issued stay valid, as a login of the service outlives a reset of the pool
    let mut cloud = state.cloud.state.lock().expect("cloud lock");
    let (tokens, issued) = (std::mem::take(&mut cloud.tokens), cloud.issued);
    *cloud = cloud::initial();
    cloud.tokens = tokens;
    cloud.issued = issued;
    Json(json!({ "reset": true }))
}

async fn requests(State(state): State<Shared>) -> Json<Vec<Received>> {
    Json(state.inner.lock().expect("fake lock").requests.clone())
}

/// The registers, the writes and the mode of the Modbus gateway.
async fn modbus_state(State(state): State<Shared>) -> Json<modbus::ModbusState> {
    Json(state.modbus.state.lock().expect("modbus lock").clone())
}

#[derive(Deserialize)]
struct RegisterChange {
    /// `input` or `holding`.
    table: String,
    address: u16,
    value: u16,
}

async fn set_register(State(state): State<Shared>, Json(change): Json<RegisterChange>) -> Response {
    let mut registers = state.modbus.state.lock().expect("modbus lock");
    let table = match change.table.as_str() {
        "input" => &mut registers.input,
        "holding" => &mut registers.holding,
        _ => return (StatusCode::BAD_REQUEST, "the table is input or holding").into_response(),
    };
    table.insert(change.address, change.value);
    Json(json!({ "set": true })).into_response()
}

#[derive(Deserialize)]
struct ModbusModeChange {
    mode: modbus::ModbusMode,
}

async fn set_modbus_mode(State(state): State<Shared>, Json(change): Json<ModbusModeChange>) -> Json<Value> {
    state.modbus.state.lock().expect("modbus lock").mode = change.mode;
    Json(json!({ "mode": change.mode }))
}

/// The pool document, the commands and the mode of the cloud.
async fn cloud_state(State(state): State<Shared>) -> Json<cloud::CloudState> {
    Json(state.cloud.state.lock().expect("cloud lock").clone())
}

#[derive(Deserialize)]
struct CloudModeChange {
    mode: cloud::CloudMode,
}

async fn set_cloud_mode(State(state): State<Shared>, Json(change): Json<CloudModeChange>) -> Json<Value> {
    state.cloud.state.lock().expect("cloud lock").mode = change.mode;
    Json(json!({ "mode": change.mode }))
}

pub fn device_router(state: Shared) -> Router {
    Router::new().fallback(device).with_state(state)
}

pub fn control_router(state: Shared) -> Router {
    Router::new()
        .route("/_fake/reset", post(reset))
        .route("/_fake/values", post(set_value))
        .route("/_fake/mode", post(set_mode))
        .route("/_fake/requests", get(requests))
        .route("/_fake/modbus", get(modbus_state))
        .route("/_fake/modbus/registers", post(set_register))
        .route("/_fake/modbus/mode", post(set_modbus_mode))
        .route("/_fake/cloud", get(cloud_state))
        .route("/_fake/cloud/mode", post(set_cloud_mode))
        .with_state(state)
}

/// The listeners of the fake: the status page, the control interface of the tests, the Modbus
/// gateway and the cloud.
pub struct Listeners {
    pub device: TcpListener,
    pub control: TcpListener,
    pub modbus: TcpListener,
    pub cloud: TcpListener,
}

/// Serves every part of the fake on its listener.
pub async fn start(state: Shared, listeners: Listeners) {
    let device_app = device_router(state.clone());
    let control_app = control_router(state.clone());
    let cloud_app = cloud::router(state.cloud.clone());
    let Listeners { device, control, modbus: modbus_listener, cloud: cloud_listener } = listeners;
    tokio::spawn(async move { axum::serve(device, device_app).await.expect("device listener") });
    tokio::spawn(async move { axum::serve(control, control_app).await.expect("control listener") });
    tokio::spawn(async move { axum::serve(cloud_listener, cloud_app).await.expect("cloud listener") });
    tokio::spawn(modbus::serve(state.modbus.clone(), modbus_listener));
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "<!DOCTYPE html>\n<html>\n<body>\n<p>Node UUID: 1</p><table>\n<tr><td>Temperature</td><td>28.2 &#176;C</td></tr>\n<tr><td>pH</td><td>7.00</td></tr>\n</table>\n\n</body>\n</html>";

    #[test]
    fn the_stored_page_renders_to_itself() {
        let template = Template::parse(PAGE).unwrap();
        assert_eq!(template.rows, vec![("Temperature".to_owned(), "28.2 &#176;C".to_owned()), ("pH".to_owned(), "7.00".to_owned())]);
        assert_eq!(template.render(&template.rows), PAGE);
        assert!(Template::parse("<p>no table</p>").is_err());
    }
}
