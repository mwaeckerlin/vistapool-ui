//! A Vistapool cloud for the tests: the Firebase login of one account, the Firestore documents of
//! its user and its pool, and the cloud function `sendPoolCommand`, which applies the changes to
//! the pool document at once and logs every command.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

pub const UID: &str = "fake-uid";
pub const POOL: &str = "fake-pool";
pub const GATEWAY: &str = "fake-gateway";
/// The web key the login and the token service accept, as `VISTAPOOL_CLOUD_API_KEY` of the tests names it.
pub const WEB_KEY: &str = "fake-web-key";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudMode {
    Normal,
    /// The login and every token are refused.
    Unauthorized,
    /// Every answer has status 500.
    Down,
}

#[derive(Clone, Debug, Serialize)]
pub struct CloudState {
    pub pool: Value,
    pub commands: Vec<Value>,
    pub mode: CloudMode,
    #[serde(skip)]
    pub tokens: HashSet<String>,
    #[serde(skip)]
    pub issued: u64,
}

/// The pool of the account: the same pool as the Modbus fake, as the cloud stores it.
pub fn initial_pool() -> Value {
    json!({
        "wifi": GATEWAY,
        "present": true,
        "main": { "temperature": 28.2, "hasPH": 1, "hasRX": 1, "hasCL": 0, "hasCD": 1, "RSSI": -60 },
        "modules": { "ph": { "current": 720, "status": { "high_value": 750, "low_value": 700 } }, "rx": { "current": 752, "status": { "value": 750 } }, "cl": { "current": 0 }, "cd": { "current": 4500 } },
        "hidro": { "current": 125, "level": 80 },
        "filtration": { "mode": 1, "status": 0, "interval1": { "from": 30600, "to": 59400 }, "interval2": { "from": 0, "to": 0 }, "interval3": { "from": 0, "to": 0 } },
        "light": { "status": 0, "mode": 0 },
        "relays": {
            "relay1": { "info": { "onoff": 1, "status": 1 } },
            "relay2": { "info": { "onoff": 0, "status": 0 } },
            "relay3": { "info": { "onoff": 0, "status": 0 } },
            "relay4": { "info": { "onoff": 0, "status": 0 } }
        }
    })
}

pub fn initial() -> CloudState {
    CloudState { pool: initial_pool(), commands: Vec::new(), mode: CloudMode::Normal, tokens: HashSet::new(), issued: 0 }
}

pub struct CloudFake {
    pub state: Mutex<CloudState>,
    pub email: String,
    pub password: String,
}

/// A JSON value in the Firestore REST format.
pub fn encode(value: &Value) -> Value {
    match value {
        Value::Null => json!({ "nullValue": null }),
        Value::Bool(b) => json!({ "booleanValue": b }),
        Value::Number(n) if n.is_i64() || n.is_u64() => json!({ "integerValue": n.to_string() }),
        Value::Number(n) => json!({ "doubleValue": n.as_f64() }),
        Value::String(s) => json!({ "stringValue": s }),
        Value::Array(items) => json!({ "arrayValue": { "values": items.iter().map(encode).collect::<Vec<_>>() } }),
        Value::Object(map) => json!({ "mapValue": { "fields": map.iter().map(|(k, v)| (k.clone(), encode(v))).collect::<Map<_, _>>() } }),
    }
}

/// Merges `changes` into `target`, object by object.
fn merge(target: &mut Value, changes: &Value) {
    match (target, changes) {
        (Value::Object(target), Value::Object(changes)) => {
            for (key, value) in changes {
                merge(target.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
        (target, value) => *target = value.clone(),
    }
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": { "code": status.as_u16(), "message": message } }))).into_response()
}

impl CloudFake {
    pub fn new(email: String, password: String) -> CloudFake {
        CloudFake { state: Mutex::new(initial()), email, password }
    }

    fn issue(state: &mut CloudState) -> Value {
        state.issued += 1;
        let id = format!("id-{}", state.issued);
        state.tokens.insert(id.clone());
        json!({ "idToken": id, "refreshToken": format!("refresh-{}", state.issued), "expiresIn": "3600", "localId": UID })
    }

    fn answer(&self, method: &Method, uri: &Uri, headers: &HeaderMap, body: &[u8]) -> Response {
        let mut state = self.state.lock().expect("cloud lock");
        if state.mode == CloudMode::Down {
            return error(StatusCode::INTERNAL_SERVER_ERROR, "UNAVAILABLE");
        }
        let path = uri.path();
        let login_or_token = *method == Method::POST && (path.ends_with(":signInWithPassword") || path.ends_with("/token"));
        if login_or_token && !uri.query().unwrap_or_default().split('&').any(|pair| pair == format!("key={WEB_KEY}")) {
            return error(StatusCode::BAD_REQUEST, "API key not valid. Please pass a valid API key.");
        }
        if *method == Method::POST && path.ends_with(":signInWithPassword") {
            let login: Value = serde_json::from_slice(body).unwrap_or_default();
            let right = login["email"] == self.email.as_str() && login["password"] == self.password.as_str() && login["returnSecureToken"] == true;
            if state.mode == CloudMode::Unauthorized || !right {
                return error(StatusCode::BAD_REQUEST, "INVALID_LOGIN_CREDENTIALS");
            }
            return Json(CloudFake::issue(&mut state)).into_response();
        }
        if *method == Method::POST && path.ends_with("/token") {
            let form = String::from_utf8_lossy(body);
            if state.mode == CloudMode::Unauthorized || !form.contains("grant_type=refresh_token") {
                return error(StatusCode::BAD_REQUEST, "INVALID_REFRESH_TOKEN");
            }
            let mut renewed = CloudFake::issue(&mut state);
            // the token service answers in snake case
            renewed = json!({ "id_token": renewed["idToken"], "refresh_token": renewed["refreshToken"], "expires_in": "3600", "user_id": UID });
            return Json(renewed).into_response();
        }
        let bearer = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or_default();
        if state.mode == CloudMode::Unauthorized || !state.tokens.contains(bearer) {
            return error(StatusCode::UNAUTHORIZED, "UNAUTHENTICATED");
        }
        if *method == Method::GET && path.ends_with(&format!("/documents/users/{UID}")) {
            return Json(json!({ "name": format!("users/{UID}"), "fields": { "pools": encode(&json!([POOL])) } })).into_response();
        }
        if *method == Method::GET && path.ends_with(&format!("/documents/pools/{POOL}")) {
            let fields = match encode(&state.pool) {
                Value::Object(mut o) => o.remove("mapValue").and_then(|m| m.get("fields").cloned()).unwrap_or_default(),
                _ => Value::Null,
            };
            return Json(json!({ "name": format!("pools/{POOL}"), "fields": fields })).into_response();
        }
        if *method == Method::POST && path.ends_with("sendPoolCommand") {
            let command: Value = serde_json::from_slice(body).unwrap_or_default();
            let changes = command["changes"].as_str().and_then(|c| serde_json::from_str::<Value>(c).ok());
            let valid = command["operation"] == "WRP" && command["gateway"] == GATEWAY && command["poolId"] == POOL && changes.as_ref().is_some_and(Value::is_object);
            state.commands.push(command.clone());
            if !valid {
                return error(StatusCode::BAD_REQUEST, "INVALID_ARGUMENT");
            }
            merge(&mut state.pool, &changes.expect("checked above"));
            // the controller switches a relay and reports its state
            if let Some(relays) = state.pool.get_mut("relays").and_then(Value::as_object_mut) {
                for relay in relays.values_mut() {
                    if let Some(onoff) = relay.pointer("/info/onoff").cloned() {
                        relay["info"]["status"] = onoff;
                    }
                }
            }
            return Json(json!({ "status": "ok" })).into_response();
        }
        error(StatusCode::NOT_FOUND, "NOT_FOUND")
    }
}

async fn handle(State(fake): State<Arc<CloudFake>>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    fake.answer(&method, &uri, &headers, &body)
}

/// The router of the cloud: every path goes to one handler, which tells the services by their paths.
pub fn router(fake: Arc<CloudFake>) -> Router {
    Router::new().fallback(handle).with_state(fake)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_encodes_as_firestore_fields_and_a_change_merges_into_it() {
        assert_eq!(encode(&json!({ "a": 1, "b": 2.5, "c": [true] })), json!({ "mapValue": { "fields": { "a": { "integerValue": "1" }, "b": { "doubleValue": 2.5 }, "c": { "arrayValue": { "values": [{ "booleanValue": true }] } } } } }));
        let mut pool = initial_pool();
        merge(&mut pool, &json!({ "light": { "status": 1, "mode": 0 } }));
        assert_eq!(pool["light"]["status"], 1);
        assert_eq!(pool["main"]["temperature"], 28.2, "the rest stays");
    }
}
