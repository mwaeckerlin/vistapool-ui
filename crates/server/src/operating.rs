//! The operating settings an operator may change while the service runs. Each has its variable
//! and its default; the settings dialog stores values in the database that take precedence over
//! the variables. Every value passes the same validation, wherever it comes from, and stays within
//! bounds that keep the service usable: no value locks the users out or stops the device reads.

use crate::settings::{SettingsError, parse_duration};
use readings::graphs::Timing;
use serde::Serialize;
use std::collections::BTreeMap;
use std::time::Duration;

const SECOND: u64 = 1000;
const MINUTE: u64 = 60 * SECOND;
const DAY: u64 = 24 * 60 * MINUTE;
/// The longest duration any setting takes: 1000 years, as `parse_duration` allows.
const FOREVER: u64 = 1000 * 365 * DAY;

/// The range of a duration, in milliseconds, with the texts the messages name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Bounds {
    pub min_ms: u64,
    pub max_ms: u64,
    pub min: &'static str,
    pub max: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A duration within its bounds.
    Duration(Bounds),
    /// How long data is kept: empty keeps it without limit, a value stays within its bounds.
    Retention(Bounds),
    /// A time limit: empty sets none, a value stays within its bounds.
    Limit(Bounds),
    /// A whole number within the range.
    Count { min: u64, max: u64 },
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Field {
    pub name: &'static str,
    pub kind: Kind,
    /// The default; empty for a retention or a limit means without limit.
    pub default: &'static str,
}

/// An interval of the reads: at least a second, at most a day.
const INTERVAL: Bounds = Bounds { min_ms: SECOND, max_ms: DAY, min: "1s", max: "1d" };
/// The longest time between two stored samples of an unchanged value: at least a minute, at most a day.
const KEEPALIVE: Bounds = Bounds { min_ms: MINUTE, max_ms: DAY, min: "1m", max: "1d" };
/// A retention that is set keeps at least a day, so no setting erases the history or the log.
const RETENTION: Bounds = Bounds { min_ms: DAY, max_ms: FOREVER, min: "1d", max: "1000y" };
/// The timeout of a device read: at least a second, at most five minutes.
const TIMEOUT: Bounds = Bounds { min_ms: SECOND, max_ms: 5 * MINUTE, min: "1s", max: "5m" };
/// A session with a time limit from the dialog lasts at least a minute, so it survives the next
/// request and no click locks the users out.
const SESSION: Bounds = Bounds { min_ms: MINUTE, max_ms: FOREVER, min: "1m", max: "1000y" };
/// A session limit from the environment lasts at least a second: the operator who sets it there
/// changes it there, while a dialog value that locked the users out could only be removed in the
/// database.
const SESSION_VARIABLE: Bounds = Bounds { min_ms: SECOND, max_ms: FOREVER, min: "1s", max: "1000y" };

pub const FIELDS: [Field; 9] = [
    Field { name: "RECORDER_INTERVAL", kind: Kind::Duration(INTERVAL), default: "60s" },
    Field { name: "RECORDER_KEEPALIVE", kind: Kind::Duration(KEEPALIVE), default: "15m" },
    Field { name: "RECORDER_RAW_RETENTION", kind: Kind::Retention(RETENTION), default: "" },
    Field { name: "RECORDER_AGGREGATE_RETENTION", kind: Kind::Retention(RETENTION), default: "" },
    Field { name: "CHANGES_RETENTION", kind: Kind::Retention(RETENTION), default: "" },
    Field { name: "HISTORY_MAX_POINTS", kind: Kind::Count { min: 10, max: 100_000 }, default: "1000" },
    Field { name: "VISTAPOOL_TIMEOUT", kind: Kind::Duration(TIMEOUT), default: "10s" },
    Field { name: "SESSION_IDLE_TIMEOUT", kind: Kind::Limit(SESSION), default: "" },
    Field { name: "SESSION_MAX_AGE", kind: Kind::Limit(SESSION), default: "" },
];

pub fn field(name: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.name == name)
}

/// The values in effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Operating {
    /// How often the controller is read.
    pub recorder_interval: Duration,
    /// A series whose value does not change is stored again after this time.
    pub recorder_keepalive: Duration,
    pub raw_retention: Option<Duration>,
    pub aggregate_retention: Option<Duration>,
    pub changes_retention: Option<Duration>,
    pub history_max_points: usize,
    pub device_timeout: Duration,
    /// `None`: a session never ends for lack of requests.
    pub session_idle: Option<Duration>,
    /// `None`: a session never ends for its age.
    pub session_max_age: Option<Duration>,
}

impl Operating {
    /// How the recorder stores the samples, in whole seconds.
    pub fn timing(&self) -> Timing {
        let seconds = |d: Duration| i64::try_from(d.as_secs()).unwrap_or(i64::MAX).max(1);
        Timing { interval: seconds(self.recorder_interval), keepalive: seconds(self.recorder_keepalive) }
    }
}

/// A parsed value of one field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Parsed {
    Duration(Duration),
    Retention(Option<Duration>),
    Limit(Option<Duration>),
    Count(usize),
}

/// Why a value of an operating setting is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Not written like 250ms, 10s, 30m, 12h, 30d or 10y.
    NotDuration,
    /// No whole number.
    NotNumber,
    BelowMinimum,
    AboveMaximum,
    /// The absolute session timeout is shorter than the idle timeout.
    MaxAgeBelowIdle,
    /// The idle timeout is longer than the absolute session timeout.
    IdleAboveMaxAge,
}

/// A refused value: the setting, the reason, and the bounds the message names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperatingError {
    pub setting: &'static str,
    pub refusal: Refusal,
    pub value: String,
    pub min: String,
    pub max: String,
}

impl std::fmt::Display for OperatingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let OperatingError { setting, value, min, max, .. } = self;
        match self.refusal {
            Refusal::NotDuration => write!(f, "{setting}={value} is no duration; write it like 250ms, 10s, 30m, 12h, 30d or 10y"),
            Refusal::NotNumber => write!(f, "{setting}={value} is no number between {min} and {max}"),
            Refusal::BelowMinimum => write!(f, "{setting}={value} is below its minimum {min}"),
            Refusal::AboveMaximum => write!(f, "{setting}={value} is above its maximum {max}"),
            Refusal::MaxAgeBelowIdle => write!(f, "{setting}={value} is shorter than SESSION_IDLE_TIMEOUT={min}"),
            Refusal::IdleAboveMaxAge => write!(f, "{setting}={value} is longer than SESSION_MAX_AGE={max}"),
        }
    }
}

impl OperatingError {
    /// The settings the refusal concerns: one, or both session timeouts for their order.
    pub fn concerned(&self) -> Vec<&'static str> {
        match self.refusal {
            Refusal::MaxAgeBelowIdle | Refusal::IdleAboveMaxAge => vec!["SESSION_MAX_AGE", "SESSION_IDLE_TIMEOUT"],
            _ => vec![self.setting],
        }
    }

    /// The refusal told from the side of the setting the user just changed: a raised idle
    /// timeout names the idle timeout, not the absolute timeout it now exceeds.
    pub fn for_changed(self, changed: &str) -> OperatingError {
        match self.refusal {
            Refusal::MaxAgeBelowIdle if changed == "SESSION_IDLE_TIMEOUT" => OperatingError {
                setting: "SESSION_IDLE_TIMEOUT",
                refusal: Refusal::IdleAboveMaxAge,
                value: self.min,
                min: SESSION.min.to_owned(),
                max: self.value,
            },
            _ => self,
        }
    }
}

/// The values of the settings dialog that apply with these variables. A stored value that fails
/// its own check, or the check across fields together with the variables (an operator may have
/// changed a variable since), is left out and returned with its reason; the rest applies.
pub fn usable_dialog(variables: &BTreeMap<String, String>, mut dialog: BTreeMap<String, String>) -> (BTreeMap<String, String>, Vec<(String, String, String)>) {
    let mut dropped = Vec::new();
    dialog.retain(|name, value| match field(name).map(|f| parse(f, value)) {
        Some(Ok(_)) => true,
        Some(Err(error)) => {
            dropped.push((name.clone(), value.clone(), error.to_string()));
            false
        }
        None => {
            dropped.push((name.clone(), value.clone(), format!("{name} is no setting of the dialog")));
            false
        }
    });
    while let Err(error) = resolve(variables, &dialog) {
        let names: Vec<&str> = error.concerned().into_iter().filter(|n| dialog.contains_key(*n)).collect();
        // the variables alone passed this check at the start, so a dialog value is always concerned
        if names.is_empty() {
            break;
        }
        for name in names {
            let value = dialog.remove(name).unwrap_or_default();
            dropped.push((name.to_owned(), value, error.to_string()));
        }
    }
    (dialog, dropped)
}

impl From<OperatingError> for SettingsError {
    fn from(e: OperatingError) -> SettingsError {
        SettingsError(e.to_string())
    }
}

fn refuse(field: &Field, refusal: Refusal, value: &str, min: &str, max: &str) -> OperatingError {
    OperatingError { setting: field.name, refusal, value: value.to_owned(), min: min.to_owned(), max: max.to_owned() }
}

fn bounded(field: &Field, bounds: &Bounds, text: &str) -> Result<Duration, OperatingError> {
    let value = parse_duration(text).ok_or_else(|| refuse(field, Refusal::NotDuration, text, bounds.min, bounds.max))?;
    if value < Duration::from_millis(bounds.min_ms) {
        return Err(refuse(field, Refusal::BelowMinimum, text, bounds.min, bounds.max));
    }
    if value > Duration::from_millis(bounds.max_ms) {
        return Err(refuse(field, Refusal::AboveMaximum, text, bounds.min, bounds.max));
    }
    Ok(value)
}

/// Checks one value of a field; the start checks the variables with it, the dialog its values.
pub fn parse(field: &Field, text: &str) -> Result<Parsed, OperatingError> {
    let text = text.trim();
    match &field.kind {
        Kind::Duration(bounds) => Ok(Parsed::Duration(bounded(field, bounds, text)?)),
        Kind::Retention(_) if text.is_empty() => Ok(Parsed::Retention(None)),
        Kind::Retention(bounds) => Ok(Parsed::Retention(Some(bounded(field, bounds, text)?))),
        Kind::Limit(_) if text.is_empty() => Ok(Parsed::Limit(None)),
        Kind::Limit(bounds) => Ok(Parsed::Limit(Some(bounded(field, bounds, text)?))),
        Kind::Count { min, max } => {
            let (min_text, max_text) = (min.to_string(), max.to_string());
            let n: u64 = text.parse().map_err(|_| refuse(field, Refusal::NotNumber, text, &min_text, &max_text))?;
            if n < *min {
                return Err(refuse(field, Refusal::BelowMinimum, text, &min_text, &max_text));
            }
            if n > *max {
                return Err(refuse(field, Refusal::AboveMaximum, text, &min_text, &max_text));
            }
            Ok(Parsed::Count(n as usize))
        }
    }
}

/// Checks a value from the environment or a default: like a dialog value, except that a session
/// limit may be as short as a second.
pub fn parse_variable(field: &Field, text: &str) -> Result<Parsed, OperatingError> {
    match field.kind {
        Kind::Limit(_) => parse(&Field { kind: Kind::Limit(SESSION_VARIABLE), ..*field }, text),
        _ => parse(field, text),
    }
}

/// Where the value in effect comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Dialog,
    Variable,
    Default,
}

/// The text in effect for a field and its source: the dialog, then the variable, then the default.
pub fn effective<'a>(field: &'a Field, variables: &'a BTreeMap<String, String>, dialog: &'a BTreeMap<String, String>) -> (&'a str, Source) {
    if let Some(value) = dialog.get(field.name) {
        (value.as_str(), Source::Dialog)
    } else if let Some(value) = variables.get(field.name) {
        (value.as_str(), Source::Variable)
    } else {
        (field.default, Source::Default)
    }
}

/// The values in effect; the variables are checked at the start, the dialog values when stored.
pub fn resolve(variables: &BTreeMap<String, String>, dialog: &BTreeMap<String, String>) -> Result<Operating, OperatingError> {
    let mut parsed = BTreeMap::new();
    for field in &FIELDS {
        let (text, source) = effective(field, variables, dialog);
        let value = if source == Source::Dialog { parse(field, text) } else { parse_variable(field, text) };
        parsed.insert(field.name, value?);
    }
    let duration = |name: &str| match parsed[name] {
        Parsed::Duration(d) => d,
        _ => unreachable!("{name} is a duration"),
    };
    let retention = |name: &str| match parsed[name] {
        Parsed::Retention(r) => r,
        _ => unreachable!("{name} is a retention"),
    };
    let limit = |name: &str| match parsed[name] {
        Parsed::Limit(l) => l,
        _ => unreachable!("{name} is a limit"),
    };
    let history_max_points = match parsed["HISTORY_MAX_POINTS"] {
        Parsed::Count(n) => n,
        _ => unreachable!("HISTORY_MAX_POINTS is a count"),
    };
    let operating = Operating {
        recorder_interval: duration("RECORDER_INTERVAL"),
        recorder_keepalive: duration("RECORDER_KEEPALIVE"),
        raw_retention: retention("RECORDER_RAW_RETENTION"),
        aggregate_retention: retention("RECORDER_AGGREGATE_RETENTION"),
        changes_retention: retention("CHANGES_RETENTION"),
        history_max_points,
        device_timeout: duration("VISTAPOOL_TIMEOUT"),
        session_idle: limit("SESSION_IDLE_TIMEOUT"),
        session_max_age: limit("SESSION_MAX_AGE"),
    };
    // a session that ends absolutely before it could idle out ends at its next request; without
    // one of the two limits there is no such order
    let shorter = match (operating.session_idle, operating.session_max_age) {
        (Some(idle), Some(max_age)) => max_age < idle,
        _ => false,
    };
    if shorter {
        let max_age = field("SESSION_MAX_AGE").expect("SESSION_MAX_AGE is a field");
        let idle = effective(field("SESSION_IDLE_TIMEOUT").expect("SESSION_IDLE_TIMEOUT is a field"), variables, dialog).0;
        let value = effective(max_age, variables, dialog).0;
        return Err(refuse(max_age, Refusal::MaxAgeBelowIdle, value, idle, "1000y"));
    }
    Ok(operating)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn refusal(name: &str, text: &str) -> Refusal {
        parse(field(name).unwrap(), text).unwrap_err().refusal
    }

    #[test]
    fn dialog_before_variable_before_default() {
        let variables = map(&[("RECORDER_INTERVAL", "30s"), ("VISTAPOOL_TIMEOUT", "5s")]);
        let dialog = map(&[("RECORDER_INTERVAL", "10s")]);
        let o = resolve(&variables, &dialog).unwrap();
        assert_eq!(o.recorder_interval, Duration::from_secs(10));
        assert_eq!(o.device_timeout, Duration::from_secs(5));
        let f = field("RECORDER_INTERVAL").unwrap();
        assert_eq!(effective(f, &variables, &dialog), ("10s", Source::Dialog));
        assert_eq!(effective(f, &variables, &BTreeMap::new()), ("30s", Source::Variable));
        assert_eq!(effective(f, &BTreeMap::new(), &BTreeMap::new()), ("60s", Source::Default));
    }

    #[test]
    fn every_retention_and_session_limit_is_unlimited_by_default() {
        let o = resolve(&BTreeMap::new(), &BTreeMap::new()).unwrap();
        assert_eq!((o.raw_retention, o.aggregate_retention, o.changes_retention), (None, None, None));
        assert_eq!((o.session_idle, o.session_max_age), (None, None));
        let o = resolve(&map(&[("RECORDER_RAW_RETENTION", "30d")]), &map(&[("CHANGES_RETENTION", "5y")])).unwrap();
        assert_eq!(o.raw_retention, Some(Duration::from_secs(30 * 86400)));
        assert_eq!(o.changes_retention, Some(Duration::from_secs(5 * 365 * 86400)));
    }

    #[test]
    fn the_bounds_of_every_kind() {
        assert_eq!(refusal("RECORDER_INTERVAL", "999ms"), Refusal::BelowMinimum);
        assert_eq!(refusal("RECORDER_INTERVAL", "25h"), Refusal::AboveMaximum);
        assert_eq!(refusal("RECORDER_KEEPALIVE", "59s"), Refusal::BelowMinimum);
        assert_eq!(refusal("RECORDER_RAW_RETENTION", "23h"), Refusal::BelowMinimum);
        assert_eq!(refusal("VISTAPOOL_TIMEOUT", "301s"), Refusal::AboveMaximum);
        assert_eq!(refusal("HISTORY_MAX_POINTS", "5"), Refusal::BelowMinimum);
        assert_eq!(refusal("HISTORY_MAX_POINTS", "many"), Refusal::NotNumber);
        assert_eq!(refusal("CHANGES_RETENTION", "ever"), Refusal::NotDuration);
        assert_eq!(refusal("SESSION_IDLE_TIMEOUT", "59s"), Refusal::BelowMinimum);
        assert_eq!(parse(field("SESSION_MAX_AGE").unwrap(), " ").unwrap(), Parsed::Limit(None));
        for (name, text) in [("RECORDER_INTERVAL", "0s"), ("SESSION_MAX_AGE", "1001y")] {
            assert!(resolve(&map(&[(name, text)]), &BTreeMap::new()).is_err(), "a variable is checked like a dialog value");
            assert!(SettingsError::from(parse(field(name).unwrap(), text).unwrap_err()).0.contains(name));
        }
    }

    #[test]
    fn a_session_limit_from_the_environment_may_be_seconds_and_from_the_dialog_a_minute() {
        let o = resolve(&map(&[("SESSION_IDLE_TIMEOUT", "3s")]), &BTreeMap::new()).unwrap();
        assert_eq!(o.session_idle, Some(Duration::from_secs(3)));
        assert_eq!(resolve(&map(&[("SESSION_IDLE_TIMEOUT", "999ms")]), &BTreeMap::new()).unwrap_err().refusal, Refusal::BelowMinimum);
        assert_eq!(refusal("SESSION_IDLE_TIMEOUT", "3s"), Refusal::BelowMinimum, "the dialog keeps its minute");
        let (usable, dropped) = usable_dialog(&BTreeMap::new(), map(&[("SESSION_MAX_AGE", "3s")]));
        assert!(usable.is_empty() && dropped.len() == 1);
        assert_eq!(parse_variable(field("RECORDER_INTERVAL").unwrap(), "999ms").unwrap_err().refusal, Refusal::BelowMinimum);
    }

    #[test]
    fn the_session_limits_keep_their_order() {
        let error = resolve(&map(&[("SESSION_IDLE_TIMEOUT", "2h")]), &map(&[("SESSION_MAX_AGE", "1h")])).unwrap_err();
        assert_eq!((error.setting, error.refusal, error.min.as_str()), ("SESSION_MAX_AGE", Refusal::MaxAgeBelowIdle, "2h"));
        let told = error.for_changed("SESSION_IDLE_TIMEOUT");
        assert_eq!((told.setting, told.refusal), ("SESSION_IDLE_TIMEOUT", Refusal::IdleAboveMaxAge));
        assert!(resolve(&map(&[("SESSION_MAX_AGE", "1m")]), &BTreeMap::new()).is_ok());
    }

    #[test]
    fn a_stored_value_that_no_longer_fits_the_variables_does_not_stop_the_start() {
        let variables = map(&[("SESSION_IDLE_TIMEOUT", "2h")]);
        let stored = map(&[("SESSION_MAX_AGE", "1h"), ("RECORDER_INTERVAL", "10s"), ("VISTAPOOL_TIMEOUT", "0s"), ("GONE", "1")]);
        let (usable, dropped) = usable_dialog(&variables, stored);
        assert_eq!(usable, map(&[("RECORDER_INTERVAL", "10s")]));
        let names: Vec<&str> = dropped.iter().map(|(name, _, _)| name.as_str()).collect();
        assert_eq!(names, vec!["GONE", "VISTAPOOL_TIMEOUT", "SESSION_MAX_AGE"]);
    }
}
