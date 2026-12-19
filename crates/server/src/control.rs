//! The optional sources besides the status page: the Modbus gateway and the Vistapool cloud. Each
//! is off unless its settings are set. The recorder reads every source that is on once per round;
//! a write goes to one source, is read back, and enters the change log with its user.

use crate::app::{AppState, ReadQuery, session_with_csrf};
use crate::error::ApiError;
use crate::recorder::unix_now;
use crate::source::{BoxFuture, REASONS, SourceError};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use readings::points::{POINTS, Point, SOURCES, point, same_value, validate};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub trait ControlSource: Send + Sync {
    /// `modbus` or `cloud`.
    fn id(&self) -> &'static str;
    /// Where the source reads, as the system page shows it; no secret.
    fn address(&self) -> String;
    /// Whether this source can write the point.
    fn writes(&self, point: &Point) -> bool;
    /// Reads every point the source gives; a point it does not give is absent or `null`.
    fn read(&self) -> BoxFuture<'_, Result<BTreeMap<String, Value>, SourceError>>;
    /// Writes one checked value.
    fn write<'a>(&'a self, key: &'a str, value: &'a Value) -> BoxFuture<'a, Result<(), SourceError>>;
    /// How long the read-back of a write waits for the written value: the cloud applies a write
    /// seconds after it accepted it, a Modbus write holds at once.
    fn confirmation(&self) -> Duration {
        Duration::ZERO
    }
    fn set_timeout(&self, timeout: Duration);
}

/// The pause between two read-backs while a write waits for its confirmation.
const CONFIRMATION_STEP: Duration = Duration::from_secs(2);

/// What the last reads of one source gave.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ControlCurrent {
    pub values: Option<BTreeMap<String, Value>>,
    pub read_at: Option<i64>,
    pub attempt_at: Option<i64>,
    #[serde(skip)]
    pub error: Option<SourceError>,
    pub error_since: Option<i64>,
    pub reachable: Option<bool>,
    pub poll_errors: BTreeMap<&'static str, u64>,
}

pub struct Control {
    pub source: Box<dyn ControlSource>,
    pub current: Mutex<ControlCurrent>,
    /// Held by a read round and by a write with its read-back, so the recorder never reads the
    /// source between a write and its entry in the change log.
    pub lock: tokio::sync::Mutex<()>,
}

impl Control {
    pub fn new(source: Box<dyn ControlSource>) -> Control {
        let current = ControlCurrent { poll_errors: REASONS.iter().map(|r| (*r, 0)).collect(), ..ControlCurrent::default() };
        Control { source, current: Mutex::new(current), lock: tokio::sync::Mutex::new(()) }
    }

    pub fn note(&self, t: i64, result: Result<BTreeMap<String, Value>, SourceError>) {
        let mut current = self.current.lock().expect("control lock");
        current.attempt_at = Some(t);
        match result {
            Ok(values) => {
                current.values = Some(values);
                current.read_at = Some(t);
                current.error = None;
                current.error_since = None;
                current.reachable = Some(true);
            }
            Err(error) => {
                tracing::warn!(source = self.source.id(), ?error, "an optional source cannot be read");
                *current.poll_errors.entry(error.reason()).or_default() += 1;
                current.reachable = Some(error.answered());
                current.error_since = current.error_since.or(Some(t));
                current.error = Some(error);
            }
        }
    }

    /// Reads the source once and keeps the result. While a write holds the source, the round
    /// leaves it out: the write reads the source itself, and the round does not wait for the
    /// read-back of the cloud, which takes up to 30 seconds.
    pub async fn poll(&self) -> Option<Result<BTreeMap<String, Value>, SourceError>> {
        let Ok(_one) = self.lock.try_lock() else {
            tracing::debug!(source = self.source.id(), "a write holds the source; this round leaves it out");
            return None;
        };
        let result = self.source.read().await;
        self.note(unix_now(), result.clone());
        Some(result)
    }
}

/// The view of one source, on or off, for the system and the control page.
fn source_view(state: &AppState, id: &str) -> Value {
    let Some(control) = state.controls.iter().find(|c| c.source.id() == id) else {
        return json!({ "id": id, "enabled": false });
    };
    let current = control.current.lock().expect("control lock").clone();
    let writable: Vec<&str> = POINTS.iter().filter(|p| control.source.writes(p)).map(|p| p.key).collect();
    let error = current.error.as_ref().map(|e| crate::error::source_of(id, e)).map(|api| json!({ "code": api.code, "message": api.message, "params": api.params }));
    json!({
        "id": id,
        "enabled": true,
        "address": control.source.address(),
        "values": current.values,
        "read_at": current.read_at,
        "attempt_at": current.attempt_at,
        "error": error,
        "error_since": current.error_since,
        "reachable": current.reachable,
        "poll_errors": current.poll_errors,
        "writable": writable,
    })
}

/// Every optional source with its state and, where it is on, its values.
pub async fn sources(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(query): Query<ReadQuery>) -> Result<Json<Value>, ApiError> {
    query.authorize(&state, &headers)?;
    let list: Vec<Value> = SOURCES.iter().map(|id| source_view(&state, id)).collect();
    Ok(Json(json!({ "sources": list, "points": POINTS })))
}

#[derive(Deserialize)]
pub struct Write {
    value: Value,
}

/// Writes one point through one source: checked, written, read back, and logged with its user.
pub async fn write(
    State(state): State<Arc<AppState>>,
    Path((source, key)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Write>,
) -> Result<Json<Value>, ApiError> {
    let active = session_with_csrf(&state, &headers)?;
    if !SOURCES.contains(&source.as_str()) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "unknown_source", format!("{source} is no source"), json!({ "source": source })));
    }
    let point = point(&key).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_point", format!("{key} is no point"), json!({ "point": key })))?;
    let control = state.controls.iter().find(|c| c.source.id() == source).ok_or_else(|| {
        ApiError::new(StatusCode::CONFLICT, "source_off", format!("the source {source} is off; its settings are not set"), json!({ "source": source }))
    })?;
    if !control.source.writes(point) {
        return Err(ApiError::new(StatusCode::CONFLICT, "point_not_writable", format!("{source} cannot write {key}"), json!({ "source": source, "point": key })));
    }
    let value = validate(point, &body.value).map_err(|refusal| {
        let params = serde_json::to_value(&refusal).unwrap_or_default();
        ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation", format!("the value is not sent: {refusal:?}"), params)
    })?;
    // the recorder reads no source between this write and its entry in the change log
    let _one = control.lock.lock().await;
    // the value before the write comes from the source itself, so the log names what it replaces
    let before = match control.source.read().await {
        Ok(values) => {
            let old = values.get(point.key).cloned();
            control.note(unix_now(), Ok(values));
            old
        }
        Err(_) => control.current.lock().expect("control lock").values.as_ref().and_then(|v| v.get(point.key).cloned()),
    };
    if let Err(error) = control.source.write(point.key, &value).await {
        crate::live::publish(&state, false, true);
        return Err(crate::error::source_of(&source, &error));
    }
    tracing::info!(source = %source, point = point.key, %value, user = active.user.as_deref().unwrap_or("-"), "point written");
    // the read-back repeats until it shows the written value or the confirmation time of the source has passed
    let deadline = tokio::time::Instant::now() + control.source.confirmation();
    let (reading, readback_error) = loop {
        let answer = match control.source.read().await {
            Ok(values) => {
                let reading = values.get(point.key).cloned();
                control.note(unix_now(), Ok(values));
                (reading, None)
            }
            Err(error) => {
                let api = crate::error::source_of(&source, &error);
                control.note(unix_now(), Err(error));
                (None, Some(json!({ "code": api.code, "message": api.message, "params": api.params })))
            }
        };
        let shown = answer.0.as_ref().is_some_and(|r| same_value(point, &value, r));
        if shown || tokio::time::Instant::now() + CONFIRMATION_STEP > deadline {
            break answer;
        }
        tokio::time::sleep(CONFIRMATION_STEP).await;
    };
    let confirmed = reading.as_ref().is_some_and(|r| same_value(point, &value, r));
    let outcome = match (&reading, confirmed) {
        (_, true) => "confirmed",
        (Some(_), false) => "differs",
        (None, _) => "readback_failed",
    };
    let mut change_log_failed = false;
    if let Some(store) = &state.store {
        let logged = reading.clone().filter(|_| outcome != "readback_failed").unwrap_or_else(|| value.clone());
        let requested = (outcome != "confirmed").then(|| value.to_string());
        let old = before.map(|v| v.to_string());
        let setting = format!("{source}.{}", point.key);
        if let Err(error) = store.log_change(unix_now(), &setting, old.as_deref(), &logged.to_string(), active.user.as_deref(), Some(outcome), requested.as_deref()).await {
            tracing::error!(%error, %setting, "the change log misses a write");
            change_log_failed = true;
        }
    }
    crate::live::publish(&state, false, true);
    Ok(Json(json!({
        "source": source,
        "point": point.key,
        "written": value,
        "reading": reading,
        "readback_error": readback_error,
        "confirmed": confirmed,
        "outcome": outcome,
        "change_log_failed": change_log_failed,
    })))
}

/// Whether a setting of the change log names a point of a source: `modbus.ph_high`.
pub fn is_point_setting(name: &str) -> bool {
    name.split_once('.').is_some_and(|(source, key)| SOURCES.contains(&source) && point(key).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_of_a_source_is_a_setting_of_the_change_log() {
        assert!(is_point_setting("modbus.ph_high"));
        assert!(is_point_setting("cloud.light"));
        assert!(!is_point_setting("local.ph_high"));
        assert!(!is_point_setting("modbus.nothing"));
        assert!(!is_point_setting("RECORDER_INTERVAL"));
    }

    #[test]
    fn a_failed_read_counts_its_reason_and_keeps_the_values() {
        struct Nothing;
        impl ControlSource for Nothing {
            fn id(&self) -> &'static str {
                "modbus"
            }
            fn address(&self) -> String {
                String::new()
            }
            fn writes(&self, _: &Point) -> bool {
                false
            }
            fn read(&self) -> BoxFuture<'_, Result<BTreeMap<String, Value>, SourceError>> {
                Box::pin(async { Ok(BTreeMap::new()) })
            }
            fn write<'a>(&'a self, _: &'a str, _: &'a Value) -> BoxFuture<'a, Result<(), SourceError>> {
                Box::pin(async { Ok(()) })
            }
            fn set_timeout(&self, _: Duration) {}
        }
        let control = Control::new(Box::new(Nothing));
        control.note(1, Ok(BTreeMap::from([("ph".to_owned(), json!(7.2))])));
        control.note(2, Err(SourceError::Timeout { seconds: 3.0 }));
        control.note(3, Err(SourceError::Rejected { detail: "x".into() }));
        let current = control.current.lock().unwrap().clone();
        assert_eq!(current.values.unwrap()["ph"], json!(7.2));
        assert_eq!((current.read_at, current.error_since, current.reachable), (Some(1), Some(2), Some(true)));
        assert_eq!((current.poll_errors["timeout"], current.poll_errors["rejected"], current.poll_errors["http"]), (1, 1, 0));
    }
}
