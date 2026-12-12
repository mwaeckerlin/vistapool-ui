//! The history store against a real database: `TEST_DATABASE_URL` names it, and the tests run one
//! at a time, each on the emptied tables.

use readings::graphs::Timing;
use std::time::Duration;
use vistapool_ui::recorder::{Resolution, Store};

async fn store() -> Store {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL names the test database");
    let store = Store::connect(&url).await.expect("the test database");
    store.clear().await.expect("empty tables");
    store
}

const TIMING: Timing = Timing { interval: 60, keepalive: 900 };

fn round(ph: Option<f64>) -> Vec<(String, Option<f64>)> {
    vec![("ph".into(), ph), ("temperature".into(), Some(28.2))]
}

#[tokio::test]
async fn only_changes_and_the_keepalive_are_stored() {
    let store = store().await;
    let t0 = 1_800_000_000;
    assert_eq!(store.insert_changed(t0, &round(Some(7.0)), &TIMING).await.unwrap(), 2, "the first round stores every series");
    assert_eq!(store.insert_changed(t0 + 60, &round(Some(7.0)), &TIMING).await.unwrap(), 0, "unchanged values are not stored");
    assert_eq!(store.insert_changed(t0 + 120, &round(Some(7.1)), &TIMING).await.unwrap(), 1, "a changed value is stored");
    assert_eq!(store.insert_changed(t0 + 180, &round(None), &TIMING).await.unwrap(), 1, "a value that is no longer available is a change");
    let mut stored = 0;
    for i in 4..=16 {
        stored += store.insert_changed(t0 + 60 * i, &round(None), &TIMING).await.unwrap();
    }
    assert_eq!(stored, 1, "the keepalive stores the unchanged temperature once within 15 minutes");
    assert_eq!(store.counts().await.unwrap().0, 5);
    let history = store.history(&["ph".into()], t0, t0 + 300, t0 + 300, None, 1000, &TIMING).await.unwrap();
    assert_eq!(history.resolution, Resolution::Raw);
    let points: Vec<(i64, Option<f64>)> = history.series["ph"].iter().map(|p| (p.t, p.v)).collect();
    assert_eq!(points, vec![(t0, Some(7.0)), (t0 + 60, Some(7.0)), (t0 + 120, Some(7.1)), (t0 + 180, None)], "the stored values hold once per interval");
}

#[tokio::test]
async fn the_maintenance_aggregates_and_applies_the_retentions() {
    let store = store().await;
    let day = 86400;
    let t0 = 1_800_000_000 - 1_800_000_000 % 900;
    for i in 0..10 {
        store.insert_changed(t0 + 900 * i, &[("ph".into(), Some(7.0 + i as f64 / 10.0))], &TIMING).await.unwrap();
    }
    let now = t0 + 3 * day;
    store.maintain(now, None, None, TIMING).await.unwrap();
    let (raw, aggregates) = store.counts().await.unwrap();
    assert_eq!(raw, 10, "without a retention every raw sample stays");
    assert!(aggregates >= 10, "{aggregates}");
    let history = store.history(&["ph".into()], t0, t0 + 3 * day, now, None, 1000, &TIMING).await.unwrap();
    assert_eq!(history.resolution, Resolution::Aggregate);
    assert_eq!(history.series["ph"].first().and_then(|p| p.v), Some(7.0));
    store.maintain(now, Some(Duration::from_secs(day as u64)), Some(Duration::from_secs(day as u64)), TIMING).await.unwrap();
    assert_eq!(store.counts().await.unwrap(), (0, 0), "samples and buckets older than a day are deleted");
}

#[tokio::test]
async fn the_settings_dialog_keeps_its_values_and_logs_each_change_with_its_user() {
    let store = store().await;
    store.set_dialog_value(100, "RECORDER_INTERVAL", Some("10s"), "60s", "10s", Some("home-user")).await.unwrap();
    store.set_dialog_value(200, "RECORDER_INTERVAL", None, "10s", "60s", None).await.unwrap();
    // a NUL character, which a PostgreSQL text column refuses, is kept reversibly
    store.set_dialog_value(300, "CHANGES_RETENTION", Some("5y"), "", "5y", Some("odd\u{0}name")).await.unwrap();
    assert_eq!(store.dialog_values().await.unwrap().into_iter().collect::<Vec<_>>(), vec![("CHANGES_RETENTION".to_owned(), "5y".to_owned())]);
    let (entries, total) = store.changes(None, 0).await.unwrap();
    assert_eq!(total, 3);
    let users: Vec<Option<String>> = entries.iter().map(|c| c.username.clone()).collect();
    assert_eq!(users, vec![Some("odd\u{0}name".to_owned()), None, Some("home-user".to_owned())], "newest first");
    assert_eq!(store.changes(Some("RECORDER_INTERVAL"), 0).await.unwrap().1, 2);
    assert_eq!(store.changed_settings().await.unwrap(), vec!["CHANGES_RETENTION", "RECORDER_INTERVAL"]);
    store.prune_changes(1000 + 86400, Duration::from_secs(86400)).await.unwrap();
    assert_eq!(store.changes(None, 0).await.unwrap().1, 0);
}

#[tokio::test]
async fn a_write_to_a_source_enters_the_log_with_its_values_and_its_outcome() {
    let store = store().await;
    store.log_change(100, "modbus.ph_high", Some("7.5"), "7.4", Some("home-user"), Some("confirmed"), None).await.unwrap();
    store.log_change(200, "cloud.light", Some("false"), "false", None, Some("differs"), Some("true")).await.unwrap();
    let (entries, total) = store.changes(None, 0).await.unwrap();
    assert_eq!(total, 2);
    let light = &entries[0];
    assert_eq!((light.setting.as_str(), light.old.clone(), light.new.clone()), ("cloud.light", Some(serde_json::json!(false)), serde_json::json!(false)));
    assert_eq!((light.outcome.as_deref(), light.requested.clone(), light.username.clone()), (Some("differs"), Some(serde_json::json!(true)), None));
    let ph = &entries[1];
    assert_eq!((ph.new.clone(), ph.outcome.as_deref(), ph.username.as_deref()), (serde_json::json!(7.4), Some("confirmed"), Some("home-user")));
    assert_eq!(store.changes(Some("modbus.ph_high"), 0).await.unwrap().1, 1);
}

#[tokio::test]
async fn the_data_survive_a_new_connection() {
    let store = store().await;
    store.insert_changed(1_800_000_000, &round(Some(7.2)), &TIMING).await.unwrap();
    drop(store);
    let url = std::env::var("TEST_DATABASE_URL").unwrap();
    let again = Store::connect(&url).await.unwrap();
    assert_eq!(again.counts().await.unwrap().0, 2);
    assert_eq!(again.insert_changed(1_800_000_060, &round(Some(7.2)), &TIMING).await.unwrap(), 0, "the last stored values are read at the start");
}
