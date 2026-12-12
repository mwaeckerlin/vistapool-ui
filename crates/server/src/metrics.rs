//! The Prometheus text exposition at `/metrics` of the metrics listener (`METRICS_PORT`), outside
//! `BASE_PATH`. It renders the state of the last read of the controller and sends no request to it.

use crate::app::{AppState, Current, VERSION, constant_time_equal};
use crate::control::ControlCurrent;
use crate::recorder::RecorderStatus;
use readings::points::SOURCES;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use readings::{Kind, Reading};
use std::fmt::Write;
use std::sync::Arc;

/// The content type Prometheus 3 demands of the text format.
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// The metric of a value and its unit suffix, after the Prometheus naming practice.
pub fn metric_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Temperature => "vistapool_water_temperature_celsius",
        Kind::Ph => "vistapool_ph",
        Kind::Orp => "vistapool_orp_millivolts",
        Kind::Chlorine => "vistapool_chlorine_ppm",
        Kind::Conductivity => "vistapool_conductivity_percent",
    }
}

fn help_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Temperature => "Water temperature as the status page of the controller shows it.",
        Kind::Ph => "pH value as the status page of the controller shows it.",
        Kind::Orp => "Redox potential (ORP) as the status page of the controller shows it, in the unit it names (mV).",
        Kind::Chlorine => "Free chlorine as the status page of the controller shows it.",
        Kind::Conductivity => "Conductivity as the status page of the controller shows it.",
    }
}

/// A label value with backslash, double quote and line feed escaped.
fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

/// A number as the text format writes it.
fn number(value: f64) -> String {
    if value.is_nan() {
        "NaN".into()
    } else if value.is_infinite() {
        if value > 0.0 { "+Inf".into() } else { "-Inf".into() }
    } else {
        format!("{value}")
    }
}

struct Exposition(String);

impl Exposition {
    /// The `# HELP` and `# TYPE` lines of a family, then its samples; a family without samples
    /// writes nothing.
    fn family(&mut self, name: &str, kind: &str, help: &str, samples: &[(Vec<(&str, String)>, f64)]) {
        if samples.is_empty() {
            return;
        }
        let _ = writeln!(self.0, "# HELP {name} {help}");
        let _ = writeln!(self.0, "# TYPE {name} {kind}");
        for (labels, value) in samples {
            let labels = if labels.is_empty() {
                String::new()
            } else {
                format!("{{{}}}", labels.iter().map(|(k, v)| format!("{k}=\"{}\"", escape(v))).collect::<Vec<_>>().join(","))
            };
            let _ = writeln!(self.0, "{name}{labels} {}", number(*value));
        }
    }
}

/// The exposition of the given state; `sources` names each optional source with its state where it is on.
pub fn render(current: &Current, status: &RecorderStatus, interval_seconds: f64, sources: &[(&str, Option<ControlCurrent>)]) -> String {
    let mut out = Exposition(String::new());
    out.family("vistapool_ui_build_info", "gauge", "The version of vistapool-ui; the value is always 1.", &[(vec![("version", VERSION.to_owned())], 1.0)]);
    let reachable: Vec<_> = current.reachable.map(|r| (vec![], if r { 1.0 } else { 0.0 })).into_iter().collect();
    out.family("vistapool_device_reachable", "gauge", "1 when the controller answered the last read, 0 when it did not; absent before the first read.", &reachable);
    let success: Vec<_> = current.read_at.map(|t| (vec![], t as f64)).into_iter().collect();
    out.family("vistapool_last_successful_poll_timestamp_seconds", "gauge", "Unix time of the last read that gave a status page.", &success);
    let errors: Vec<_> = current.poll_errors.iter().map(|(reason, count)| (vec![("reason", (*reason).to_owned())], *count as f64)).collect();
    out.family("vistapool_poll_errors_total", "counter", "Failed reads of the controller since the start, by reason.", &errors);
    let written: Vec<_> = status.last_write.map(|t| (vec![], t as f64)).into_iter().collect();
    out.family("vistapool_recorder_last_write_timestamp_seconds", "gauge", "Unix time of the last round whose values the database accepted.", &written);
    out.family("vistapool_recorder_interval_seconds", "gauge", "The interval between two reads of the controller.", &[(vec![], interval_seconds)]);
    // a failed last read leaves no value: Prometheus marks the series stale instead of showing an old one
    let page = current.page.as_ref().filter(|_| current.error.is_none());
    if let Some(page) = page {
        for kind in Kind::ALL {
            let value: Vec<_> = page.readings.get(kind.key()).and_then(Reading::number).map(|v| (vec![], v)).into_iter().collect();
            out.family(metric_of(kind), "gauge", help_of(kind), &value);
        }
        let missing: Vec<_> = Kind::ALL
            .iter()
            .map(|kind| (vec![("reading", kind.key().to_owned())], if page.readings.get(kind.key()).and_then(Reading::number).is_some() { 0.0 } else { 1.0 }))
            .collect();
        out.family("vistapool_reading_missing", "gauge", "1 when the status page has no number for the value: not available, no row or no number.", &missing);
    }
    let label = |id: &str| vec![("source", id.to_owned())];
    let enabled: Vec<_> = sources.iter().map(|(id, state)| (label(id), if state.is_some() { 1.0 } else { 0.0 })).collect();
    out.family("vistapool_source_enabled", "gauge", "1 when the optional source (modbus, cloud) is on, 0 when its settings are not set.", &enabled);
    let on: Vec<(&str, &ControlCurrent)> = sources.iter().filter_map(|(id, state)| state.as_ref().map(|s| (*id, s))).collect();
    let reachable: Vec<_> = on.iter().filter_map(|(id, s)| s.reachable.map(|r| (label(id), if r { 1.0 } else { 0.0 }))).collect();
    out.family("vistapool_source_reachable", "gauge", "1 when the optional source answered its last read, 0 when it did not; absent before its first read.", &reachable);
    let success: Vec<_> = on.iter().filter_map(|(id, s)| s.read_at.map(|t| (label(id), t as f64))).collect();
    out.family("vistapool_source_last_successful_poll_timestamp_seconds", "gauge", "Unix time of the last successful read of the optional source.", &success);
    let errors: Vec<_> = on
        .iter()
        .flat_map(|(id, s)| s.poll_errors.iter().map(move |(reason, count)| (vec![("source", (*id).to_owned()), ("reason", (*reason).to_owned())], *count as f64)))
        .collect();
    out.family("vistapool_source_poll_errors_total", "counter", "Failed reads of the optional source since the start, by reason.", &errors);
    out.0
}

async fn metrics(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Some(token) = &state.metrics_token {
        let sent = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or_default();
        if !constant_time_equal(sent.as_bytes(), token.as_bytes()) {
            return (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"))], "a bearer token is required\n").into_response();
        }
    }
    let current = state.current.lock().expect("current lock").clone();
    let status = state.recorder_status.lock().expect("status lock").clone();
    let sources: Vec<(&str, Option<ControlCurrent>)> = SOURCES
        .iter()
        .map(|id| (*id, state.controls.iter().find(|c| c.source.id() == *id).map(|c| c.current.lock().expect("control lock").clone())))
        .collect();
    let body = render(&current, &status, state.operating().recorder_interval.as_secs_f64(), &sources);
    ([(header::CONTENT_TYPE, HeaderValue::from_static(CONTENT_TYPE))], body).into_response()
}

/// The router of the metrics listener: `/metrics` at its root, 404 for every other path.
pub fn router(state: Arc<AppState>) -> Router {
    Router::new().route("/metrics", get(metrics)).fallback(|| async { (StatusCode::NOT_FOUND, "not found\n") }).with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{REASONS, SourceError};

    fn current() -> Current {
        let page = readings::parse_status_page(
            "<tr><td>Temperature</td><td>28.2 &#176;C</td></tr><tr><td>pH</td><td>7.00</td></tr><tr><td>ORP</td><td>7.47 mV</td></tr><tr><td>Chlorine concentration</td><td>not available</td></tr>",
        )
        .unwrap();
        Current {
            page: Some(page),
            read_at: Some(1_700_000_000),
            reachable: Some(true),
            poll_errors: REASONS.iter().map(|r| (*r, 0)).collect(),
            ..Current::default()
        }
    }

    #[test]
    fn every_family_has_help_and_type_once_before_its_samples() {
        let text = render(&current(), &RecorderStatus { last_write: Some(1_700_000_001), ..Default::default() }, 60.0, &[("modbus", None), ("cloud", None)]);
        for family in [
            "vistapool_ui_build_info",
            "vistapool_device_reachable",
            "vistapool_last_successful_poll_timestamp_seconds",
            "vistapool_poll_errors_total",
            "vistapool_recorder_last_write_timestamp_seconds",
            "vistapool_recorder_interval_seconds",
            "vistapool_water_temperature_celsius",
            "vistapool_ph",
            "vistapool_orp_millivolts",
            "vistapool_reading_missing",
        ] {
            let help = text.find(&format!("# HELP {family} ")).unwrap_or_else(|| panic!("{family}: {text}"));
            let kind = text.find(&format!("# TYPE {family} ")).unwrap();
            let sample = text.lines().position(|l| l.starts_with(family) && !l.starts_with('#')).unwrap();
            assert!(help < kind, "{family}");
            assert_eq!(text.matches(&format!("# TYPE {family} ")).count(), 1, "{family}");
            assert!(text.lines().position(|l| l.starts_with(&format!("# TYPE {family} "))).unwrap() < sample);
        }
        assert!(text.contains("vistapool_water_temperature_celsius 28.2\n"), "{text}");
        assert!(text.contains("vistapool_orp_millivolts 7.47\n"), "{text}");
        assert!(text.contains("vistapool_poll_errors_total{reason=\"parse\"} 0\n"));
        assert!(text.contains("vistapool_reading_missing{reading=\"chlorine\"} 1\n"));
        assert!(text.contains("vistapool_reading_missing{reading=\"conductivity\"} 1\n"), "a missing row counts as missing");
        assert!(text.contains("vistapool_reading_missing{reading=\"ph\"} 0\n"));
        assert!(!text.contains("vistapool_chlorine_ppm"), "a value that is not available has no sample");
        assert!(text.contains(&format!("vistapool_ui_build_info{{version=\"{VERSION}\"}} 1\n")));
    }

    #[test]
    fn a_failed_read_clears_the_values_and_counts_its_reason() {
        let mut state = current();
        state.error = Some(SourceError::Timeout { seconds: 10.0 });
        state.reachable = Some(false);
        state.poll_errors.insert("timeout", 3);
        let text = render(&state, &RecorderStatus::default(), 60.0, &[]);
        assert!(text.contains("vistapool_device_reachable 0\n"));
        assert!(text.contains("vistapool_poll_errors_total{reason=\"timeout\"} 3\n"));
        assert!(!text.contains("vistapool_ph") && !text.contains("vistapool_reading_missing"), "{text}");
        assert!(!text.contains("vistapool_recorder_last_write_timestamp_seconds"), "no write yet");
        let before = render(&Current { poll_errors: REASONS.iter().map(|r| (*r, 0)).collect(), ..Current::default() }, &RecorderStatus::default(), 60.0, &[]);
        assert!(!before.contains("vistapool_device_reachable"), "absent before the first read");
        assert!(before.contains("vistapool_recorder_interval_seconds 60\n"));
    }

    #[test]
    fn an_optional_source_names_whether_it_is_on_reachable_and_failing() {
        let modbus = ControlCurrent { read_at: Some(1_700_000_002), reachable: Some(true), poll_errors: REASONS.iter().map(|r| (*r, u64::from(*r == "timeout"))).collect(), ..ControlCurrent::default() };
        let text = render(&current(), &RecorderStatus::default(), 60.0, &[("modbus", Some(modbus)), ("cloud", None)]);
        assert!(text.contains("vistapool_source_enabled{source=\"modbus\"} 1\n"), "{text}");
        assert!(text.contains("vistapool_source_enabled{source=\"cloud\"} 0\n"));
        assert!(text.contains("vistapool_source_reachable{source=\"modbus\"} 1\n"));
        assert!(text.contains("vistapool_source_last_successful_poll_timestamp_seconds{source=\"modbus\"} 1700000002\n"));
        assert!(text.contains("vistapool_source_poll_errors_total{source=\"modbus\",reason=\"timeout\"} 1\n"));
        assert!(!text.contains("vistapool_source_reachable{source=\"cloud\"}"), "a source that is off has no state");
    }

    #[test]
    fn label_values_are_escaped() {
        assert_eq!(escape("a\\b\"c\nd"), "a\\\\b\\\"c\\nd");
        assert_eq!(number(f64::INFINITY), "+Inf");
        assert_eq!(number(0.5), "0.5");
    }
}
