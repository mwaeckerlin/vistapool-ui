//! The names, units and texts of the values in the current language. Numbers, times and ages come
//! from ui-kit, which writes them as the browser's `Intl` does for the chosen language.

use crate::state::{Failure, lang, t, tf};
use readings::points::{FILTRATION_MODES, Point, PointKind};
use readings::{Kind, Reading};
use serde_json::Value;
pub use ui_kit::format::{age_text, date_time, now_seconds, number};

/// The name of a value in the language of the user.
pub fn reading_name(kind: Kind) -> String {
    ui_kit::labels::label(kind.key(), reading_default(kind))
}

fn reading_default(kind: Kind) -> String {
    t(&format!("reading.{}", kind.key()))
}

/// The unit of a value as the interface writes it; pH has none.
pub fn reading_unit(kind: Kind) -> String {
    t(&format!("unit.{}", kind.key()))
}

/// A value with its unit: «28.2 °C», «7.00».
pub fn value_text(kind: Kind, value: f64) -> String {
    let text = number(value, kind.decimals());
    match kind.unit() {
        Some(_) => format!("{text}\u{a0}{}", reading_unit(kind)),
        None => text,
    }
}

/// The figure of a tile, the note below it and the state that colours its marker.
pub fn tile_text(kind: Kind, reading: Option<&Reading>) -> (String, Option<String>, &'static str) {
    match reading {
        Some(Reading::Value { value, .. }) => (value_text(kind, *value), None, "ok"),
        Some(Reading::NotAvailable) => (t("value.not_available_short"), Some(t("value.not_available")), "warning"),
        Some(Reading::Missing) | None => (t("value.missing_short"), Some(t("value.missing")), "warning"),
        Some(Reading::Unreadable { text }) => (t("value.unreadable_short"), Some(tf("value.unreadable", &[("text", text.clone())])), "error"),
    }
}

/// The sentence for the user about a failed call or a failed read of the controller.
pub fn failure_text(failure: &Failure) -> String {
    let params = failure.params();
    let param = |name: &str| {
        params
            .get(name)
            .map(|v| match (v.as_str(), v.as_f64()) {
                (Some(text), _) => text.to_owned(),
                (None, Some(n)) => number(n, if n.fract() == 0.0 { 0 } else { 1 }),
                (None, None) => v.to_string(),
            })
            .unwrap_or_default()
    };
    let code = failure.code();
    let key = format!("error.{code}");
    if !i18n::table(lang()).contains_key(&key) {
        return tf("error.unknown", &[("code", code)]);
    }
    let setting = param("setting");
    let mut args = vec![
        ("status", param("status")),
        ("seconds", param("seconds")),
        ("detail", param("detail")),
        ("min", param("min")),
        ("max", param("max")),
        ("value", param("value")),
        // an operating setting is named by its label in the settings dialog
        ("setting", if setting.is_empty() { setting } else { t(&format!("operating.{setting}")) }),
        ("source", { let source = param("source"); if source.is_empty() { source } else { source_name(&source) } }),
        ("point", { let point = param("point"); if point.is_empty() { point } else { source_point_name(&param("source"), &point) } }),
    ];
    // a refused value names its reason, with the bound it misses
    if code == "validation" {
        let reason = tf(&format!("refusal.{}", param("reason")), &[("min", param("min")), ("max", param("max"))]);
        args.push(("reason", reason));
    }
    tf(&key, &args)
}

/// The name of a point of the optional sources.
fn point_default(key: &str) -> String {
    t(&format!("point.{key}"))
}

/// Measurements share their chart key. A control setting belongs to the source it changes.
pub fn point_label_key(source: &str, key: &str) -> String {
    if let Some(kind) = Kind::parse(key) { return kind.key().into(); }
    format!("point/{source}/{key}")
}

pub fn source_point_name(source: &str, key: &str) -> String {
    if let Some(kind) = Kind::parse(key) { return reading_name(kind); }
    ui_kit::labels::label(&point_label_key(source, key), point_default(key))
}

pub fn label_default(key: &str) -> Option<String> {
    if let Some(kind) = Kind::parse(key) { return Some(reading_default(kind)); }
    let (source, point) = key.strip_prefix("point/")?.split_once('/')?;
    if !matches!(source, "modbus" | "cloud") { return None; }
    readings::points::point(point).map(|point| point_default(point.key))
}

/// The name of a source: `local_page`, `modbus`, `cloud`.
pub fn source_name(id: &str) -> String {
    t(&format!("source.{id}"))
}

/// A value of a point: a number with its unit, on or off, the name of a mode, a time of day.
pub fn point_text(point: &Point, value: &Value) -> String {
    if value.is_null() {
        return t("value.not_available_short");
    }
    match point.kind {
        PointKind::Number { unit, decimals, .. } => value
            .as_f64()
            .map(|n| {
                let text = number(n, decimals);
                unit.map_or(text.clone(), |u| format!("{text}\u{a0}{u}"))
            })
            .unwrap_or_else(|| value.to_string()),
        PointKind::Switch => t(if value.as_bool() == Some(true) { "value.on" } else { "value.off" }),
        PointKind::Mode => value
            .as_i64()
            .and_then(|m| FILTRATION_MODES.iter().find(|(k, _)| *k == m))
            .map(|(_, name)| t(&format!("mode.{name}")))
            .unwrap_or_else(|| value.to_string()),
        PointKind::Time => value.as_i64().map(|s| format!("{:02}:{:02}", s / 3600, s % 3600 / 60)).unwrap_or_else(|| value.to_string()),
    }
}

