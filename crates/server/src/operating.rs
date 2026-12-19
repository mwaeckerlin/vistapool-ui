//! The operating settings an operator may change while the service runs. Each has its variable
//! and its default; the settings dialog stores values in the database that take precedence over
//! the variables. Every value passes the same validation, wherever it comes from, and stays within
//! bounds that keep the service usable: no value locks the users out or stops the device reads.

use crate::settings::SettingsError;
use readings::graphs::Timing;
use live_server::operating::{DEVICE_TIMEOUT, Source, check_session_limits, count_of, duration_of, limit_of, parse_fields, parse_from, retention_of};
pub use live_server::operating::{Field, Kind, OperatingError, Parsed, Refusal, effective, parse};
use live_server::operating::{RECORDER_INTERVAL, RECORDER_KEEPALIVE, RECORDER_RAW_RETENTION, RECORDER_AGGREGATE_RETENTION, CHANGES_RETENTION, HISTORY_MAX_POINTS, SESSION_IDLE_TIMEOUT, SESSION_MAX_AGE};
use std::collections::BTreeMap;
use std::time::Duration;

pub const FIELDS: [Field; 9] = [
    RECORDER_INTERVAL,
    RECORDER_KEEPALIVE,
    RECORDER_RAW_RETENTION,
    RECORDER_AGGREGATE_RETENTION,
    CHANGES_RETENTION,
    HISTORY_MAX_POINTS,
    Field { name: "VISTAPOOL_TIMEOUT", kind: Kind::Duration(DEVICE_TIMEOUT), default: "10s" },
    SESSION_IDLE_TIMEOUT,
    SESSION_MAX_AGE,
];

pub fn field(name: &str) -> Option<&'static Field> {
    live_server::operating::find_field(&FIELDS, name)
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
        live_server::operating::recording_timing(self.recorder_interval, self.recorder_keepalive)
    }
}

/// The values of the settings dialog that apply with these variables. A stored value that fails
/// its own check, or the check across fields together with the variables (an operator may have
/// changed a variable since), is left out and returned with its reason; the rest applies.
pub fn usable_dialog(variables: &BTreeMap<String, String>, dialog: BTreeMap<String, String>) -> (BTreeMap<String, String>, Vec<(String, String, String)>) {
    live_server::operating::usable_dialog(&FIELDS, dialog, |dialog| resolve(variables, dialog).map(|_| ()))
}



pub fn parse_variable(field: &Field, text: &str) -> Result<Parsed, OperatingError> {
    parse_from(field, text, Source::Variable)
}

/// The values in effect; the variables are checked at the start, the dialog values when stored.
pub fn resolve(variables: &BTreeMap<String, String>, dialog: &BTreeMap<String, String>) -> Result<Operating, OperatingError> {
    let parsed = parse_fields(&FIELDS, variables, dialog, |field, text, source| {
        if source == Source::Dialog { parse(field, text) } else { parse_variable(field, text) }
    })?;
    let operating = Operating {
        recorder_interval: duration_of(&parsed, RECORDER_INTERVAL.name),
        recorder_keepalive: duration_of(&parsed, RECORDER_KEEPALIVE.name),
        raw_retention: retention_of(&parsed, RECORDER_RAW_RETENTION.name),
        aggregate_retention: retention_of(&parsed, RECORDER_AGGREGATE_RETENTION.name),
        changes_retention: retention_of(&parsed, CHANGES_RETENTION.name),
        history_max_points: count_of(&parsed, HISTORY_MAX_POINTS.name),
        device_timeout: duration_of(&parsed, "VISTAPOOL_TIMEOUT"),
        session_idle: limit_of(&parsed, SESSION_IDLE_TIMEOUT.name),
        session_max_age: limit_of(&parsed, SESSION_MAX_AGE.name),
    };
    check_session_limits(operating.session_idle, operating.session_max_age, &FIELDS, variables, dialog)?;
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
