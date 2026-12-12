//! The points of the controller that the optional sources read and write: measurements,
//! setpoints, filtration, light and the auxiliary relays. A value is JSON: a number, a boolean,
//! the number of a choice, or the seconds since midnight of a time.

use serde::Serialize;
use serde_json::Value;

/// The sources besides the status page; each is optional.
pub const SOURCES: [&str; 2] = ["modbus", "cloud"];

/// The filtration modes of the controller, as Modbus register 0x0411 and the cloud field
/// `filtration.mode` number them; backwash (13) exists on the Modbus interface only.
pub const FILTRATION_MODES: [(i64, &str); 6] = [(0, "manual"), (1, "auto"), (2, "heating"), (3, "smart"), (4, "intelligent"), (13, "backwash")];

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PointKind {
    /// A number within `min` and `max`, in steps of `step`.
    Number { unit: Option<&'static str>, decimals: usize, min: f64, max: f64, step: f64 },
    /// On or off.
    Switch,
    /// One of the filtration modes.
    Mode,
    /// A time of day in seconds since midnight.
    Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Point {
    pub key: &'static str,
    pub kind: PointKind,
    pub writable: bool,
}

const fn number(key: &'static str, unit: Option<&'static str>, decimals: usize, min: f64, max: f64, step: f64, writable: bool) -> Point {
    Point { key, kind: PointKind::Number { unit, decimals, min, max, step }, writable }
}

const fn switch(key: &'static str) -> Point {
    Point { key, kind: PointKind::Switch, writable: true }
}

const fn time(key: &'static str) -> Point {
    Point { key, kind: PointKind::Time, writable: true }
}

/// Every point, in the order of the control page.
pub const POINTS: [Point; 24] = [
    number("temperature", Some("°C"), 1, -20.0, 60.0, 0.1, false),
    number("ph", None, 2, 0.0, 14.0, 0.01, false),
    number("orp", Some("mV"), 0, 0.0, 2000.0, 1.0, false),
    number("chlorine", Some("ppm"), 2, 0.0, 10.0, 0.01, false),
    number("conductivity", Some("%"), 0, 0.0, 1000.0, 1.0, false),
    number("hydrolysis", Some("g/h"), 1, 0.0, 1000.0, 0.1, false),
    number("ph_high", None, 2, 0.0, 14.0, 0.01, true),
    number("ph_low", None, 2, 0.0, 14.0, 0.01, true),
    number("orp_setpoint", Some("mV"), 0, 0.0, 1000.0, 1.0, true),
    number("chlorine_setpoint", Some("ppm"), 2, 0.0, 10.0, 0.01, true),
    number("hydrolysis_setpoint", Some("g/h"), 1, 0.0, 100.0, 0.1, true),
    Point { key: "filtration_mode", kind: PointKind::Mode, writable: true },
    switch("filtration_pump"),
    time("filtration_timer1_start"),
    time("filtration_timer1_stop"),
    time("filtration_timer2_start"),
    time("filtration_timer2_stop"),
    time("filtration_timer3_start"),
    time("filtration_timer3_stop"),
    switch("light"),
    switch("aux1"),
    switch("aux2"),
    switch("aux3"),
    switch("aux4"),
];

pub fn point(key: &str) -> Option<&'static Point> {
    POINTS.iter().find(|p| p.key == key)
}

/// Why a value is not sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Refusal {
    ReadOnly,
    WrongType,
    BelowMinimum { min: String },
    AboveMaximum { max: String },
    NotAMode,
    NotATime,
}

/// Checks a value for a point and returns it in its canonical form: a number rounded to the step,
/// a boolean, a mode number, or whole seconds since midnight.
pub fn validate(point: &Point, value: &Value) -> Result<Value, Refusal> {
    if !point.writable {
        return Err(Refusal::ReadOnly);
    }
    match point.kind {
        PointKind::Number { min, max, step, decimals, .. } => {
            let n = value.as_f64().filter(|n| n.is_finite()).ok_or(Refusal::WrongType)?;
            let rounded = (n / step).round() * step;
            let rounded = (rounded * 10f64.powi(decimals as i32)).round() / 10f64.powi(decimals as i32);
            if rounded < min {
                return Err(Refusal::BelowMinimum { min: format!("{min:.decimals$}") });
            }
            if rounded > max {
                return Err(Refusal::AboveMaximum { max: format!("{max:.decimals$}") });
            }
            Ok(Value::from(rounded))
        }
        PointKind::Switch => value.as_bool().map(Value::Bool).ok_or(Refusal::WrongType),
        PointKind::Mode => {
            let n = value.as_i64().ok_or(Refusal::WrongType)?;
            FILTRATION_MODES.iter().any(|(m, _)| *m == n).then(|| Value::from(n)).ok_or(Refusal::NotAMode)
        }
        PointKind::Time => {
            let n = value.as_i64().ok_or(Refusal::WrongType)?;
            (0..86400).contains(&n).then(|| Value::from(n)).ok_or(Refusal::NotATime)
        }
    }
}

/// Whether a value read back equals the value sent: numbers within half a step, the rest equal.
pub fn same_value(point: &Point, a: &Value, b: &Value) -> bool {
    match (point.kind, a.as_f64(), b.as_f64()) {
        (PointKind::Number { step, .. }, Some(x), Some(y)) => (x - y).abs() < step / 2.0,
        (_, Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_key_is_unique_and_found() {
        for (i, p) in POINTS.iter().enumerate() {
            assert_eq!(point(p.key), Some(p));
            assert!(POINTS[i + 1..].iter().all(|q| q.key != p.key), "{}", p.key);
        }
    }

    #[test]
    fn values_are_checked_and_canonical() {
        let ph = point("ph_high").unwrap();
        assert_eq!(validate(ph, &json!(7.456)), Ok(json!(7.46)));
        assert_eq!(validate(ph, &json!(15)), Err(Refusal::AboveMaximum { max: "14.00".into() }));
        assert_eq!(validate(ph, &json!("7")), Err(Refusal::WrongType));
        assert_eq!(validate(point("ph").unwrap(), &json!(7)), Err(Refusal::ReadOnly));
        assert_eq!(validate(point("orp_setpoint").unwrap(), &json!(-1)), Err(Refusal::BelowMinimum { min: "0".into() }));
        assert_eq!(validate(point("light").unwrap(), &json!(true)), Ok(json!(true)));
        assert_eq!(validate(point("light").unwrap(), &json!(1)), Err(Refusal::WrongType));
        assert_eq!(validate(point("filtration_mode").unwrap(), &json!(13)), Ok(json!(13)));
        assert_eq!(validate(point("filtration_mode").unwrap(), &json!(5)), Err(Refusal::NotAMode));
        assert_eq!(validate(point("filtration_timer1_start").unwrap(), &json!(86400)), Err(Refusal::NotATime));
        assert!(same_value(ph, &json!(7.4), &json!(7.404)));
        assert!(!same_value(ph, &json!(7.4), &json!(7.41)));
        assert!(same_value(point("light").unwrap(), &json!(true), &json!(true)));
    }
}
