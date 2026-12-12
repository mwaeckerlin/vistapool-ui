//! The optional cloud source: the Vistapool cloud of Hayward, as the library `aioaquarite` of the
//! Home Assistant integration «vistapool» uses it. The account signs in at Firebase
//! (`signInWithPassword`), the pool document comes from Firestore (`users/<uid>`, `pools/<id>`),
//! and a write goes to the cloud function `sendPoolCommand` with the changed branch of the document.

use crate::control::ControlSource;
use crate::settings::CloudSettings;
use crate::source::{BoxFuture, SourceError};
use readings::points::Point;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// A token is renewed this long before it expires.
const RENEW_BEFORE: Duration = Duration::from_secs(300);
/// How long a write waits for the pool document to show the written value: the controller writes
/// its document about every 11 s.
pub const CONFIRMATION: Duration = Duration::from_secs(30);

/// Where each point stands in the pool document, and the factor of its stored value.
pub const PATHS: [(&str, &str, f64); 23] = [
    ("temperature", "main.temperature", 1.0),
    ("ph", "modules.ph.current", 100.0),
    ("orp", "modules.rx.current", 1.0),
    ("chlorine", "modules.cl.current", 100.0),
    ("conductivity", "modules.cd.current", 100.0),
    ("hydrolysis", "hidro.current", 10.0),
    ("ph_high", "modules.ph.status.high_value", 100.0),
    ("ph_low", "modules.ph.status.low_value", 100.0),
    ("orp_setpoint", "modules.rx.status.value", 1.0),
    ("hydrolysis_setpoint", "hidro.level", 10.0),
    ("filtration_mode", "filtration.mode", 1.0),
    ("filtration_pump", "filtration.status", 1.0),
    ("filtration_timer1_start", "filtration.interval1.from", 1.0),
    ("filtration_timer1_stop", "filtration.interval1.to", 1.0),
    ("filtration_timer2_start", "filtration.interval2.from", 1.0),
    ("filtration_timer2_stop", "filtration.interval2.to", 1.0),
    ("filtration_timer3_start", "filtration.interval3.from", 1.0),
    ("filtration_timer3_stop", "filtration.interval3.to", 1.0),
    ("light", "light.status", 1.0),
    ("aux1", "relays.relay1.info.onoff", 1.0),
    ("aux2", "relays.relay2.info.onoff", 1.0),
    ("aux3", "relays.relay3.info.onoff", 1.0),
    ("aux4", "relays.relay4.info.onoff", 1.0),
];

/// The presence flag of a measuring module, by the point it measures.
const MODULES: [(&str, &str); 4] = [("ph", "main.hasPH"), ("orp", "main.hasRX"), ("chlorine", "main.hasCL"), ("conductivity", "main.hasCD")];

fn paths() -> impl Iterator<Item = (&'static str, &'static str, f64)> {
    PATHS.into_iter()
}

/// A value of the Firestore REST format as plain JSON: `{"integerValue": "5"}` becomes `5`.
pub fn decode(value: &Value) -> Value {
    let Some(object) = value.as_object() else { return Value::Null };
    if let Some(v) = object.get("stringValue") {
        return v.clone();
    }
    if let Some(v) = object.get("integerValue") {
        return v.as_str().and_then(|s| s.parse::<i64>().ok()).map(Value::from).unwrap_or_else(|| v.clone());
    }
    if let Some(v) = object.get("doubleValue").or_else(|| object.get("booleanValue")).or_else(|| object.get("timestampValue")) {
        return v.clone();
    }
    if let Some(map) = object.get("mapValue") {
        return decode_fields(map.get("fields").unwrap_or(&Value::Null));
    }
    if let Some(array) = object.get("arrayValue") {
        return Value::Array(array.get("values").and_then(Value::as_array).map(|v| v.iter().map(decode).collect()).unwrap_or_default());
    }
    Value::Null
}

/// The fields of a Firestore document as a JSON object.
pub fn decode_fields(fields: &Value) -> Value {
    Value::Object(fields.as_object().map(|f| f.iter().map(|(k, v)| (k.clone(), decode(v))).collect()).unwrap_or_default())
}

fn at<'a>(document: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(document, |node, key| node.get(key))
}

/// A stored number, also written as text, as the library accepts it.
fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str().and_then(|s| s.trim().parse().ok())).or_else(|| value.as_bool().map(|b| f64::from(u8::from(b))))
}

/// The value of every point in a pool document.
pub fn values(document: &Value) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for (key, path, factor) in paths() {
        let point = readings::points::point(key).expect("every path names a point");
        let raw = at(document, path).and_then(number);
        // a relay counts as on where either its switch or its state says so
        let raw = match key.strip_prefix("aux") {
            Some(n) => raw.or(Some(0.0)).map(|on| on.max(at(document, &format!("relays.relay{n}.info.status")).and_then(number).unwrap_or(0.0))).filter(|_| at(document, &format!("relays.relay{n}")).is_some()),
            None => raw,
        };
        let value = match (point.kind, raw) {
            (_, None) => Value::Null,
            (readings::points::PointKind::Switch, Some(v)) => Value::Bool(v != 0.0),
            (readings::points::PointKind::Number { .. }, Some(v)) => Value::from(v / factor),
            (_, Some(v)) => Value::from(v as i64),
        };
        out.insert(key.to_owned(), value);
    }
    for (key, flag) in MODULES {
        if at(document, flag).and_then(number) == Some(0.0) {
            out.insert(key.to_owned(), Value::Null);
        }
    }
    out
}

/// The `changes` of a write in the branch mode of `aioaquarite`: the whole top-level object of the
/// document with the new value at its path; a path of four or more parts sends its second level only.
pub fn changes(document: &Value, path: &str, value: Value) -> Value {
    let mut changed = document.clone();
    let parts: Vec<&str> = path.split('.').collect();
    let mut node = &mut changed;
    for part in &parts[..parts.len() - 1] {
        if !node.get(*part).is_some_and(Value::is_object) {
            node[*part] = Value::Object(Map::new());
        }
        node = node.get_mut(*part).expect("set above");
    }
    node[parts[parts.len() - 1]] = value;
    let top = parts[0];
    let branch = if parts.len() >= 4 {
        let mut second = Map::new();
        second.insert(parts[1].to_owned(), changed[top][parts[1]].clone());
        Value::Object(second)
    } else {
        changed[top].clone()
    };
    let mut out = Map::new();
    out.insert(top.to_owned(), branch);
    Value::Object(out)
}

struct Token {
    id: String,
    refresh: String,
    uid: String,
    expires: Instant,
}

/// The pool the source reads and writes: its id, the id of its Wi-Fi gateway and its document.
#[derive(Clone)]
struct Pool {
    id: String,
    gateway: String,
    document: Value,
}

pub struct CloudSource {
    settings: CloudSettings,
    email: String,
    password: String,
    http: reqwest::Client,
    timeout: std::sync::Mutex<Duration>,
    token: tokio::sync::Mutex<Option<Token>>,
    pool: tokio::sync::Mutex<Option<Pool>>,
}

fn classify(error: reqwest::Error, timeout: Duration) -> SourceError {
    let error = error.without_url();
    if error.is_timeout() { SourceError::Timeout { seconds: timeout.as_secs_f64() } } else { SourceError::Unreachable { detail: error.to_string() } }
}

/// The text of a Google error answer: `{"error": {"message": "INVALID_PASSWORD"}}`.
fn error_text(body: &Value) -> String {
    body.get("error").and_then(|e| e.get("message").or_else(|| e.get("status"))).and_then(Value::as_str).unwrap_or("no reason").to_owned()
}

impl CloudSource {
    pub fn new(settings: CloudSettings, email: String, password: String, timeout: Duration) -> Result<CloudSource, String> {
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().map_err(|e| format!("the HTTP client of the cloud cannot be built: {e}"))?;
        Ok(CloudSource {
            settings,
            email,
            password,
            http,
            timeout: std::sync::Mutex::new(timeout),
            token: tokio::sync::Mutex::new(None),
            pool: tokio::sync::Mutex::new(None),
        })
    }

    fn timeout(&self) -> Duration {
        *self.timeout.lock().expect("timeout lock")
    }

    /// Sends a request of the login; an answer of status 400 to 499 is a refused login.
    async fn login_request(&self, request: reqwest::RequestBuilder) -> Result<Value, SourceError> {
        let timeout = self.timeout();
        let origin = self.settings.referrer.trim_end_matches('/').to_owned();
        let response = request.header("Referer", &self.settings.referrer).header("Origin", origin).timeout(timeout).send().await.map_err(|e| classify(e, timeout))?;
        let status = response.status().as_u16();
        // an error answer may carry no JSON; its status still says what failed
        let body: Value = response.json().await.unwrap_or(Value::Null);
        match status {
            200 if body.is_object() => Ok(body),
            200 => Err(SourceError::Unreadable { detail: "the login answer is no JSON object".into() }),
            400..=499 => Err(SourceError::Unauthorized { detail: error_text(&body) }),
            _ => Err(SourceError::Status { status }),
        }
    }

    fn token_of(body: &Value, previous_refresh: Option<&str>) -> Result<Token, SourceError> {
        let text = |names: [&str; 2]| names.iter().find_map(|n| body.get(*n).and_then(Value::as_str)).map(str::to_owned);
        let id = text(["idToken", "id_token"]).ok_or_else(|| SourceError::Unreadable { detail: "the login answer has no idToken".into() })?;
        let refresh = text(["refreshToken", "refresh_token"]).or_else(|| previous_refresh.map(str::to_owned)).unwrap_or_default();
        let uid = text(["localId", "user_id"]).unwrap_or_default();
        let seconds = text(["expiresIn", "expires_in"]).and_then(|s| s.parse::<u64>().ok()).unwrap_or(3600);
        Ok(Token { id, refresh, uid, expires: Instant::now() + Duration::from_secs(seconds) })
    }

    async fn sign_in(&self) -> Result<Token, SourceError> {
        let url = format!("{}:signInWithPassword?key={}", self.settings.auth_url, self.settings.api_key);
        let body = self.login_request(self.http.post(url).json(&json!({ "email": self.email, "password": self.password, "returnSecureToken": true }))).await?;
        CloudSource::token_of(&body, None)
    }

    async fn renew(&self, token: &Token) -> Result<Token, SourceError> {
        let url = format!("{}?key={}", self.settings.token_url, self.settings.api_key);
        let body = self.login_request(self.http.post(url).form(&[("grant_type", "refresh_token"), ("refresh_token", token.refresh.as_str())])).await?;
        let mut renewed = CloudSource::token_of(&body, Some(&token.refresh))?;
        if renewed.uid.is_empty() {
            renewed.uid = token.uid.clone();
        }
        Ok(renewed)
    }

    /// A token valid for at least five more minutes: renewed where it expires, signed in anew where
    /// the renewal fails.
    async fn token(&self) -> Result<(String, String), SourceError> {
        let mut held = self.token.lock().await;
        let fresh = held.as_ref().is_some_and(|t| t.expires > Instant::now() + RENEW_BEFORE);
        if !fresh {
            let next = match held.as_ref() {
                Some(old) => match self.renew(old).await {
                    Ok(token) => token,
                    Err(_) => self.sign_in().await?,
                },
                None => self.sign_in().await?,
            };
            *held = Some(next);
        }
        let token = held.as_ref().expect("set above");
        Ok((token.id.clone(), token.uid.clone()))
    }

    async fn document(&self, path: &str, token: &str) -> Result<Value, SourceError> {
        let timeout = self.timeout();
        let response = self.http.get(format!("{}/{path}", self.settings.firestore_url)).bearer_auth(token).timeout(timeout).send().await.map_err(|e| classify(e, timeout))?;
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap_or(Value::Null);
        match status {
            200 if body.is_object() => Ok(decode_fields(body.get("fields").unwrap_or(&Value::Null))),
            200 => Err(SourceError::Unreadable { detail: format!("{path} is no JSON document") }),
            401 | 403 => {
                // the token is refused: the next call signs in anew
                *self.token.lock().await = None;
                Err(SourceError::Unauthorized { detail: error_text(&body) })
            }
            400..=499 => Err(SourceError::Rejected { detail: format!("{path}: {}", error_text(&body)) }),
            _ => Err(SourceError::Status { status }),
        }
    }

    /// Reads the pool document: the pool `VISTAPOOL_CLOUD_POOL_ID` names, else the first of the account.
    async fn read_pool(&self) -> Result<Pool, SourceError> {
        let (token, uid) = self.token().await?;
        let user = self.document(&format!("users/{uid}"), &token).await?;
        let ids: Vec<String> = user.get("pools").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        let id = match &self.settings.pool_id {
            Some(wanted) => ids.iter().find(|id| *id == wanted).cloned().ok_or_else(|| SourceError::Rejected { detail: format!("the account has no pool {wanted}") })?,
            None => ids.first().cloned().ok_or_else(|| SourceError::Rejected { detail: "the account has no pool".into() })?,
        };
        let document = self.document(&format!("pools/{id}"), &token).await?;
        let gateway = document.get("wifi").and_then(Value::as_str).unwrap_or_default().to_owned();
        let pool = Pool { id, gateway, document };
        *self.pool.lock().await = Some(pool.clone());
        Ok(pool)
    }

    async fn write_point(&self, key: &str, value: &Value) -> Result<(), SourceError> {
        let (_, path, factor) = paths().find(|(k, _, _)| *k == key).ok_or_else(|| SourceError::Rejected { detail: format!("{key} cannot be written through the cloud") })?;
        if key == "filtration_mode" && value.as_i64() == Some(13) {
            return Err(SourceError::Rejected { detail: "the cloud sets no backwash".into() });
        }
        let pool = self.read_pool().await?;
        if pool.document.get("present").and_then(Value::as_bool) == Some(false) {
            return Err(SourceError::Rejected { detail: "the pool is offline in the cloud".into() });
        }
        let stored = match value {
            Value::Bool(on) => Value::from(u8::from(*on)),
            other if factor != 1.0 => Value::from((other.as_f64().unwrap_or_default() * factor).round() as i64),
            other => Value::from(other.as_f64().unwrap_or_default().round() as i64),
        };
        let changed = changes(&pool.document, path, stored);
        let body = json!({
            "gateway": pool.gateway,
            "poolId": pool.id,
            "operation": "WRP",
            "operationId": null,
            "changes": changed.to_string(),
            "pool": null,
            "source": "web",
        });
        let (token, _) = self.token().await?;
        let timeout = self.timeout();
        // the library calls this address with two slashes and keeps them on purpose
        let url = format!("{}//sendPoolCommand", self.settings.functions_url.trim_end_matches('/'));
        let response = self.http.post(url).bearer_auth(token).json(&body).timeout(timeout).send().await.map_err(|e| classify(e, timeout))?;
        match response.status().as_u16() {
            200..=299 => Ok(()),
            401 | 403 => {
                *self.token.lock().await = None;
                Err(SourceError::Unauthorized { detail: format!("sendPoolCommand answered {}", response.status()) })
            }
            status @ 400..=499 => Err(SourceError::Rejected { detail: format!("sendPoolCommand answered {status}") }),
            status => Err(SourceError::Status { status }),
        }
    }
}

impl ControlSource for CloudSource {
    fn id(&self) -> &'static str {
        "cloud"
    }

    fn address(&self) -> String {
        crate::settings::loggable_url(&self.settings.functions_url)
    }

    fn writes(&self, point: &Point) -> bool {
        point.writable && paths().any(|(k, _, _)| k == point.key)
    }

    fn read(&self) -> BoxFuture<'_, Result<BTreeMap<String, Value>, SourceError>> {
        Box::pin(async move { self.read_pool().await.map(|pool| values(&pool.document)) })
    }

    fn write<'a>(&'a self, key: &'a str, value: &'a Value) -> BoxFuture<'a, Result<(), SourceError>> {
        Box::pin(self.write_point(key, value))
    }

    fn confirmation(&self) -> Duration {
        CONFIRMATION
    }

    fn set_timeout(&self, timeout: Duration) {
        *self.timeout.lock().expect("timeout lock") = timeout;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_firestore_document_reads_as_plain_json() {
        let fields = json!({
            "wifi": { "stringValue": "GW1" },
            "present": { "booleanValue": true },
            "main": { "mapValue": { "fields": { "temperature": { "doubleValue": 28.2 }, "hasCL": { "integerValue": "0" } } } },
            "pools": { "arrayValue": { "values": [{ "stringValue": "P1" }] } },
        });
        assert_eq!(decode_fields(&fields), json!({ "wifi": "GW1", "present": true, "main": { "temperature": 28.2, "hasCL": 0 }, "pools": ["P1"] }));
    }

    #[test]
    fn a_pool_document_gives_the_values_with_their_scaling() {
        let document = json!({
            "main": { "temperature": 28.2, "hasPH": 1, "hasRX": true, "hasCL": 0, "hasCD": 1 },
            "modules": { "ph": { "current": "720", "status": { "high_value": 750, "low_value": 700 } }, "rx": { "current": 752, "status": { "value": 750 } }, "cl": { "current": 120 }, "cd": { "current": 4500 } },
            "hidro": { "current": 125, "level": 80 },
            "filtration": { "mode": 1, "status": 0, "interval1": { "from": 30600, "to": 59400 } },
            "light": { "status": 1 },
            "relays": { "relay1": { "info": { "onoff": 0, "status": 1 } }, "relay2": { "info": { "onoff": 0, "status": 0 } } },
        });
        let v = values(&document);
        assert_eq!((v["temperature"].clone(), v["ph"].clone(), v["orp"].clone()), (json!(28.2), json!(7.2), json!(752.0)));
        assert_eq!(v["chlorine"], Value::Null, "the chlorine module is not there");
        assert_eq!((v["conductivity"].clone(), v["hydrolysis"].clone()), (json!(45.0), json!(12.5)));
        assert_eq!((v["ph_high"].clone(), v["ph_low"].clone(), v["orp_setpoint"].clone(), v["hydrolysis_setpoint"].clone()), (json!(7.5), json!(7.0), json!(750.0), json!(8.0)));
        assert_eq!((v["filtration_mode"].clone(), v["filtration_pump"].clone()), (json!(1), json!(false)));
        assert_eq!((v["filtration_timer1_start"].clone(), v["filtration_timer1_stop"].clone(), v["filtration_timer2_start"].clone()), (json!(30600), json!(59400), Value::Null));
        assert_eq!((v["light"].clone(), v["aux1"].clone(), v["aux2"].clone(), v["aux3"].clone()), (json!(true), json!(true), json!(false), Value::Null));
        assert!(!v.contains_key("chlorine_setpoint"), "the cloud has no chlorine setpoint");
    }

    #[test]
    fn a_write_sends_the_branch_of_its_path() {
        let document = json!({ "light": { "status": 0, "mode": 0 }, "modules": { "rx": { "current": 752, "status": { "value": 700 } }, "ph": { "current": 720 } }, "filtration": { "interval1": { "from": 1, "to": 2 } } });
        assert_eq!(changes(&document, "light.status", json!(1)), json!({ "light": { "status": 1, "mode": 0 } }));
        assert_eq!(changes(&document, "modules.rx.status.value", json!(750)), json!({ "modules": { "rx": { "current": 752, "status": { "value": 750 } } } }));
        assert_eq!(changes(&document, "filtration.interval1.from", json!(3600)), json!({ "filtration": { "interval1": { "from": 3600, "to": 2 } } }));
        assert_eq!(changes(&json!({}), "relays.relay4.info.onoff", json!(1)), json!({ "relays": { "relay4": { "info": { "onoff": 1 } } } }));
    }
}
