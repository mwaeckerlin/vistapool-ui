//! The reads of the controller and the history of its values in PostgreSQL, MariaDB or MySQL:
//! raw samples for the raw retention, 15-minute aggregates (minimum, average, maximum) for the
//! aggregate retention. The recorder stores a raw sample of a series when its value changes and at
//! least every keepalive; every reader holds a stored value as `Timing::held_until` says.
//! The SQL is the same for every server except the placeholder style.

use crate::app::AppState;
use readings::Kind;
use readings::graphs::{Timing, Timings, buckets, held_points};
use serde::Serialize;
use serde_json::Value;
use sqlx::any::AnyPoolOptions;
use sqlx::{AnyConnection, AnyPool, AssertSqlSafe, Row};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Length of one aggregate bucket in seconds.
pub const BUCKET: i64 = 900;

/// Longest range served from raw samples; longer ranges come from the aggregates.
pub const RAW_RANGE: i64 = 2 * 86400;

/// Version of the schema that `migrate` creates.
pub const SCHEMA_VERSION: i64 = 1;

/// Entries of the change log per page.
pub const CHANGES_PAGE: i64 = 50;

/// How often the aggregation and the retentions run.
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(3600);

/// The aggregation reads and writes one day of samples at a time.
const AGGREGATE_CHUNK: i64 = 86400;

pub fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or_default()
}

fn seconds(duration: Duration) -> i64 {
    i64::try_from(duration.as_secs()).unwrap_or(i64::MAX)
}

/// A failure of the history database, with the driver's message.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StoreError {
    pub message: String,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "history database: {}", self.message)
    }
}

impl From<sqlx::Error> for StoreError {
    fn from(e: sqlx::Error) -> StoreError {
        StoreError { message: e.to_string() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Postgres,
    MySql,
}

impl Dialect {
    pub fn of(url: &str) -> Result<Dialect, String> {
        let scheme = url.split_once("://").map(|(s, _)| s).unwrap_or_default();
        match scheme {
            "postgres" | "postgresql" => Ok(Dialect::Postgres),
            "mysql" | "mariadb" => Ok(Dialect::MySql),
            _ => Err("the database address must start with postgres://, postgresql://, mysql:// or mariadb://".into()),
        }
    }

    /// Turns the `?` placeholders of a statement into `$1`, `$2`, … for PostgreSQL.
    pub fn sql(&self, statement: &str) -> String {
        match self {
            Dialect::MySql => statement.to_owned(),
            Dialect::Postgres => {
                let mut out = String::with_capacity(statement.len() + 8);
                let mut n = 0;
                for c in statement.chars() {
                    if c == '?' {
                        n += 1;
                        out.push('$');
                        out.push_str(&n.to_string());
                    } else {
                        out.push(c);
                    }
                }
                out
            }
        }
    }
}

const SCHEMA: [&str; 6] = [
    "CREATE TABLE IF NOT EXISTS history_raw (series VARCHAR(64) NOT NULL, t BIGINT NOT NULL, v DOUBLE PRECISION, PRIMARY KEY (series, t))",
    "CREATE TABLE IF NOT EXISTS history_aggregate (series VARCHAR(64) NOT NULL, bucket BIGINT NOT NULL, vmin DOUBLE PRECISION, vavg DOUBLE PRECISION, vmax DOUBLE PRECISION, n BIGINT NOT NULL, PRIMARY KEY (series, bucket))",
    "CREATE TABLE IF NOT EXISTS history_meta (name VARCHAR(64) NOT NULL PRIMARY KEY, amount BIGINT NOT NULL)",
    // a change of an operating setting, or a write to a point of a source (`modbus.ph_high`) with
    // the outcome of its read-back, with the user who made it
    "CREATE TABLE IF NOT EXISTS change_log (change_id VARCHAR(64) NOT NULL PRIMARY KEY, setting VARCHAR(64) NOT NULL, changed_at BIGINT NOT NULL, old_value VARCHAR(255), new_value VARCHAR(255) NOT NULL, username VARCHAR(1600), username_encoding VARCHAR(8), outcome VARCHAR(16), requested_value VARCHAR(255))",
    // the values of the settings dialog; they take precedence over the variables
    "CREATE TABLE IF NOT EXISTS operating_settings (name VARCHAR(64) NOT NULL PRIMARY KEY, setting_value VARCHAR(255) NOT NULL, changed_at BIGINT NOT NULL, username VARCHAR(1600))",
    // the recorder interval and keepalive the raw samples from `since` on were stored with
    "CREATE TABLE IF NOT EXISTS recorder_timing (since BIGINT NOT NULL PRIMARY KEY, interval_seconds BIGINT NOT NULL, keepalive_seconds BIGINT NOT NULL)",
];

/// The place of `history_meta` in `SCHEMA`; the version check reads it before anything else is created.
const HISTORY_META: usize = 2;

/// One entry of the change log.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    pub setting: String,
    pub at: i64,
    pub old: Option<Value>,
    pub new: Value,
    /// The user of an OpenID Connect sign-in; `None` for a change without sign-in.
    pub username: Option<String>,
    /// For a write to a source: `confirmed`, `differs` or `readback_failed`.
    pub outcome: Option<String>,
    /// For a write the read-back did not confirm: the value sent.
    pub requested: Option<Value>,
}

const CHANGE_COLUMNS: &str = "setting, changed_at, old_value, new_value, username, username_encoding, outcome, requested_value";

/// A value as the change log keeps it: the JSON text of a write, or the text of a setting.
fn logged_value(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

/// The value of `change_log.username_encoding` of a row whose user is stored as JSON text, so a NUL
/// character, which a PostgreSQL text column refuses, and every other character is stored reversibly.
const ACTOR_JSON: &str = "json";

fn change_of_row(r: &sqlx::any::AnyRow) -> Result<Change, sqlx::Error> {
    let encoding: Option<String> = r.try_get(5)?;
    let setting: String = r.try_get(0)?;
    // a write to a source keeps its values as JSON; a setting of the dialog keeps its text
    let value = |text: String| if setting.contains('.') { logged_value(text) } else { Value::String(text) };
    Ok(Change {
        at: r.try_get(1)?,
        old: r.try_get::<Option<String>, _>(2)?.map(value),
        new: value(r.try_get(3)?),
        username: r.try_get::<Option<String>, _>(4)?.map(|stored| match encoding.as_deref() {
            Some(ACTOR_JSON) => serde_json::from_str::<String>(&stored).unwrap_or(stored),
            _ => stored,
        }),
        outcome: r.try_get(6)?,
        requested: r.try_get::<Option<String>, _>(7)?.map(logged_value),
        setting,
    })
}

/// The key of a change log entry: the microseconds of its insertion, zero-padded so the text
/// sorts like the number, then random digits; two entries of one second keep their order.
fn change_key() -> String {
    let micros = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_micros()).unwrap_or_default();
    format!("{micros:020}-{}", &crate::session::random_token()[..16])
}

/// The newest stored sample of a series: time and value.
type Stored = (i64, Option<f64>);

pub struct Store {
    pool: AnyPool,
    dialect: Dialect,
    /// Held while a value of the settings dialog is stored, so two changes never interleave.
    pub settings_lock: tokio::sync::Mutex<()>,
    /// The newest stored sample of every series, read from the database at the start, so the
    /// recorder compares each reading without a query.
    last: std::sync::Mutex<HashMap<String, Stored>>,
    /// The time of the last round of `insert_changed`, for the spacing of the rounds.
    last_round: std::sync::Mutex<Option<i64>>,
    /// The rows of `recorder_timing`, read at the start.
    timings: std::sync::Mutex<Vec<(i64, Timing)>>,
    /// A new timing is recorded and the next round stores every series, so each has a sample of it.
    store_all: std::sync::atomic::AtomicBool,
}

/// A statement of this module with the placeholders of the store's dialect.
macro_rules! statement {
    ($store:expr, $sql:expr) => {
        sqlx::query(AssertSqlSafe($store.dialect.sql(&$sql)))
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    Raw,
    Aggregate,
}

/// One point: time in seconds; `v` the value or average; `min` and `max` for aggregates.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Point {
    pub t: i64,
    pub v: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct History {
    pub resolution: Resolution,
    pub series: BTreeMap<String, Vec<Point>>,
}

/// Averages a series into at most `max` points, keeping minimum and maximum of each group.
pub fn thin(points: Vec<Point>, max: usize) -> Vec<Point> {
    if points.len() <= max || max == 0 {
        return points;
    }
    let per = points.len().div_ceil(max);
    points
        .chunks(per)
        .map(|group| {
            let values: Vec<f64> = group.iter().filter_map(|p| p.v).collect();
            let low = group.iter().filter_map(|p| p.min.or(p.v)).reduce(f64::min);
            let high = group.iter().filter_map(|p| p.max.or(p.v)).reduce(f64::max);
            Point {
                t: group.iter().map(|p| p.t).sum::<i64>() / group.len() as i64,
                v: (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64),
                min: low,
                max: high,
            }
        })
        .collect()
}

impl Store {
    /// Connects and creates or upgrades the schema.
    pub async fn connect(url: &str) -> Result<Store, StoreError> {
        let dialect = Dialect::of(url).map_err(|message| StoreError { message })?;
        sqlx::any::install_default_drivers();
        let pool = AnyPoolOptions::new()
            .max_connections(4)
            .acquire_timeout(Duration::from_secs(30))
            .connect(url)
            .await
            .map_err(|e| StoreError { message: format!("cannot be reached: {e}") })?;
        let store = Store {
            pool,
            dialect,
            settings_lock: tokio::sync::Mutex::new(()),
            last: Default::default(),
            last_round: Default::default(),
            timings: Default::default(),
            store_all: Default::default(),
        };
        store.migrate().await?;
        store.load_last().await?;
        Ok(store)
    }

    /// The timings the raw samples were stored with; `fallback` where none is recorded.
    pub fn timings(&self, fallback: Timing) -> Timings {
        Timings::new(self.timings.lock().expect("timings lock").clone(), fallback)
    }

    /// Records the timing in effect from `t` on, where it differs from the last one; the next round
    /// of `insert_changed` then stores every series.
    pub async fn record_timing(&self, t: i64, timing: &Timing) -> Result<(), StoreError> {
        let latest = self.timings.lock().expect("timings lock").last().map(|p| p.1);
        if latest == Some(*timing) {
            return Ok(());
        }
        statement!(self, "INSERT INTO recorder_timing (since, interval_seconds, keepalive_seconds) VALUES (?, ?, ?)")
            .bind(t)
            .bind(timing.interval)
            .bind(timing.keepalive)
            .execute(&self.pool)
            .await?;
        self.timings.lock().expect("timings lock").push((t, *timing));
        self.store_all.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    /// Reads the newest stored sample of every series and the recorded timings into memory.
    async fn load_last(&self) -> Result<(), StoreError> {
        let rows = sqlx::query("SELECT since, interval_seconds, keepalive_seconds FROM recorder_timing ORDER BY since").fetch_all(&self.pool).await?;
        let timings = rows
            .iter()
            .map(|r| Ok((r.try_get(0)?, Timing { interval: r.try_get(1)?, keepalive: r.try_get(2)? })))
            .collect::<Result<Vec<_>, sqlx::Error>>()?;
        *self.timings.lock().expect("timings lock") = timings;
        let rows = sqlx::query(
            "SELECT r.series, r.t, r.v FROM history_raw r JOIN (SELECT series, MAX(t) AS t FROM history_raw GROUP BY series) m ON r.series = m.series AND r.t = m.t",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut last = HashMap::with_capacity(rows.len());
        for r in &rows {
            last.insert(r.try_get::<String, _>(0)?, (r.try_get(1)?, r.try_get(2)?));
        }
        *self.last.lock().expect("last values lock") = last;
        Ok(())
    }

    async fn migrate(&self) -> Result<(), StoreError> {
        // the version table comes first: a database of a newer program is refused before any
        // other table is touched
        sqlx::query(SCHEMA[HISTORY_META]).execute(&self.pool).await?;
        let version = {
            let mut connection = self.pool.acquire().await?;
            self.meta(&mut *connection, "schema_version").await?
        };
        if let Some(v) = version.filter(|v| *v > SCHEMA_VERSION) {
            return Err(StoreError { message: format!("schema version {v} is newer than this program ({SCHEMA_VERSION})") });
        }
        for statement in SCHEMA {
            sqlx::query(statement).execute(&self.pool).await?;
        }
        if version.is_none() {
            let mut tx = self.pool.begin().await?;
            self.set_meta(&mut *tx, "schema_version", SCHEMA_VERSION, false).await?;
            self.set_meta(&mut *tx, "aggregated_until", 0, false).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    async fn meta(&self, connection: &mut AnyConnection, name: &str) -> Result<Option<i64>, StoreError> {
        let row = statement!(self, "SELECT amount FROM history_meta WHERE name = ?").bind(name.to_owned()).fetch_optional(connection).await?;
        Ok(row.map(|r| r.try_get::<i64, _>(0)).transpose()?)
    }

    async fn set_meta(&self, connection: &mut AnyConnection, name: &str, amount: i64, exists: bool) -> Result<(), StoreError> {
        let statement = if exists { "UPDATE history_meta SET amount = ? WHERE name = ?" } else { "INSERT INTO history_meta (amount, name) VALUES (?, ?)" };
        statement!(self, statement).bind(amount).bind(name.to_owned()).execute(connection).await?;
        Ok(())
    }

    /// Stores the samples of one round at `t`, all of them.
    pub async fn insert(&self, t: i64, samples: &[(String, Option<f64>)]) -> Result<(), StoreError> {
        if samples.is_empty() {
            return Ok(());
        }
        let mut tx = self.pool.begin().await?;
        for (series, value) in samples {
            statement!(self, "INSERT INTO history_raw (series, t, v) VALUES (?, ?, ?)").bind(series.clone()).bind(t).bind(*value).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        let mut last = self.last.lock().expect("last values lock");
        for (series, value) in samples {
            if last.get(series).is_none_or(|(at, _)| *at <= t) {
                last.insert(series.clone(), (t, *value));
            }
        }
        Ok(())
    }

    /// Stores the readings of one round at `t` that `Timing::stores` keeps: a changed value, a new
    /// series, or an unchanged value whose next reading would come later than the keepalive after
    /// its last stored sample. Where the timing changed, it is recorded and every reading is
    /// stored. Returns how many are stored.
    pub async fn insert_changed(&self, t: i64, readings: &[(String, Option<f64>)], timing: &Timing) -> Result<usize, StoreError> {
        self.record_timing(t, timing).await?;
        let spacing = self.last_round.lock().expect("last round lock").replace(t).map_or(timing.interval, |before| t - before);
        let all = self.store_all.load(std::sync::atomic::Ordering::SeqCst);
        let kept: Vec<(String, Option<f64>)> = if all {
            readings.to_vec()
        } else {
            let last = self.last.lock().expect("last values lock");
            readings.iter().filter(|(series, value)| timing.stores(last.get(series).copied(), t, *value, spacing)).cloned().collect()
        };
        self.insert(t, &kept).await?;
        if all {
            self.store_all.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(kept.len())
    }

    /// The hourly maintenance: aggregates every complete bucket not yet aggregated, then applies
    /// the raw and the aggregate retention, in one transaction; `None` keeps the data without limit.
    pub async fn maintain(&self, now: i64, raw_retention: Option<Duration>, aggregate_retention: Option<Duration>, timing: Timing) -> Result<(), StoreError> {
        let timings = self.timings(timing);
        let open = timings.open_from(now);
        let current = open - open.rem_euclid(BUCKET);
        let mut connection = self.pool.acquire().await?;
        if self.dialect == Dialect::MySql {
            // the readings are stored meanwhile: without gap locks the deletion does not hold them up
            sqlx::raw_sql("SET TRANSACTION ISOLATION LEVEL READ COMMITTED").execute(&mut *connection).await?;
        }
        let mut tx = sqlx::Connection::begin(&mut *connection).await?;
        let done = self.meta(&mut *tx, "aggregated_until").await?.unwrap_or(0);
        if current > done {
            self.aggregate(&mut *tx, done, current, now, &timings).await?;
            self.set_meta(&mut *tx, "aggregated_until", current, true).await?;
        }
        // a raw sample is deleted only once its bucket is aggregated
        if let Some(retention) = raw_retention {
            let before = now.saturating_sub(seconds(retention)).min(current.max(done));
            statement!(self, "DELETE FROM history_raw WHERE t < ?").bind(before).execute(&mut *tx).await?;
        }
        if let Some(retention) = aggregate_retention {
            statement!(self, "DELETE FROM history_aggregate WHERE bucket < ?").bind(now.saturating_sub(seconds(retention))).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Writes the 15-minute buckets of `[from, to)` of every series, one day at a time, with the
    /// values held into them; a stretch without samples is skipped up to the next sample.
    async fn aggregate(&self, connection: &mut AnyConnection, from: i64, to: i64, now: i64, timings: &Timings) -> Result<(), StoreError> {
        let hold = timings.longest_hold();
        let mut start = from;
        while start < to {
            let end = (start + AGGREGATE_CHUNK).min(to);
            let rows = statement!(self, "SELECT series, t, v FROM history_raw WHERE t >= ? AND t < ? ORDER BY series, t")
                .bind(start - hold)
                .bind(end + hold)
                .fetch_all(&mut *connection)
                .await?;
            if rows.is_empty() {
                let next = statement!(self, "SELECT MIN(t) FROM history_raw WHERE t >= ?").bind(end + hold).fetch_one(&mut *connection).await?;
                match next.try_get::<Option<i64>, _>(0)? {
                    Some(next) => start = end.max(next - next.rem_euclid(BUCKET)),
                    None => break,
                }
                continue;
            }
            let mut samples: BTreeMap<String, Vec<(i64, Option<f64>)>> = BTreeMap::new();
            for r in &rows {
                samples.entry(r.try_get(0)?).or_default().push((r.try_get(1)?, r.try_get(2)?));
            }
            for (series, list) in &samples {
                for b in buckets(list, timings, BUCKET, start, end, now) {
                    statement!(self, "INSERT INTO history_aggregate (series, bucket, vmin, vavg, vmax, n) VALUES (?, ?, ?, ?, ?, ?)")
                        .bind(series.clone())
                        .bind(b.bucket)
                        .bind(b.min)
                        .bind(b.avg)
                        .bind(b.max)
                        .bind(b.n)
                        .execute(&mut *connection)
                        .await?;
                }
            }
            start = end;
        }
        Ok(())
    }

    /// The stored samples of one series within `[from, to)`.
    async fn series_samples(&self, connection: &mut AnyConnection, key: &str, from: i64, to: i64) -> Result<Vec<(i64, Option<f64>)>, StoreError> {
        let rows = statement!(self, "SELECT t, v FROM history_raw WHERE series = ? AND t >= ? AND t < ? ORDER BY t")
            .bind(key.to_owned())
            .bind(from)
            .bind(to)
            .fetch_all(connection)
            .await?;
        Ok(rows.iter().map(|r| Ok((r.try_get(0)?, r.try_get(1)?))).collect::<Result<Vec<_>, sqlx::Error>>()?)
    }

    /// The history of the series between `from` and `to`, at most `max_points` per series. Raw
    /// points and the buckets since the last aggregation show the stored values as they hold.
    #[allow(clippy::too_many_arguments)]
    pub async fn history(&self, series: &[String], from: i64, to: i64, now: i64, raw_retention: Option<Duration>, max_points: usize, timing: &Timing) -> Result<History, StoreError> {
        let span = to.saturating_sub(from);
        let raw = span <= RAW_RANGE && raw_retention.is_none_or(|r| from >= now.saturating_sub(seconds(r)));
        let timings = self.timings(*timing);
        let hold = timings.longest_hold();
        let mut connection = self.pool.acquire().await?;
        let aggregated_until = self.meta(&mut *connection, "aggregated_until").await?.unwrap_or(0);
        let mut result = BTreeMap::new();
        for key in series {
            let points = if raw {
                let samples = self.series_samples(&mut *connection, key, from.saturating_sub(hold), to.saturating_add(hold + 1)).await?;
                held_points(&samples, &timings, from, to, now).into_iter().map(|(t, v)| Point { t, v, min: None, max: None }).collect()
            } else {
                let stored = statement!(self, "SELECT bucket, vavg, vmin, vmax FROM history_aggregate WHERE series = ? AND bucket >= ? AND bucket <= ? AND bucket < ? ORDER BY bucket")
                    .bind(key.clone())
                    .bind(from.saturating_sub(BUCKET))
                    .bind(to)
                    .bind(aggregated_until)
                    .fetch_all(&mut *connection)
                    .await?;
                let mut points = stored
                    .iter()
                    .map(|r| Ok(Point { t: r.try_get::<i64, _>(0)? + BUCKET / 2, v: r.try_get(1)?, min: r.try_get(2)?, max: r.try_get(3)? }))
                    .collect::<Result<Vec<_>, sqlx::Error>>()?;
                // the buckets since the last aggregation come straight from the raw samples
                let recent_from = aggregated_until.max(from.saturating_sub(BUCKET));
                let samples = self.series_samples(&mut *connection, key, recent_from.saturating_sub(hold), to.saturating_add(hold + 1)).await?;
                points.extend(
                    buckets(&samples, &timings, BUCKET, recent_from, to.saturating_add(1), now)
                        .into_iter()
                        .map(|b| Point { t: b.bucket + BUCKET / 2, v: b.avg, min: b.min, max: b.max }),
                );
                points
            };
            result.insert(key.clone(), thin(points, max_points));
        }
        Ok(History { resolution: if raw { Resolution::Raw } else { Resolution::Aggregate }, series: result })
    }

    /// One page of the change log, newest first, optionally of one setting, with the number of
    /// matching entries.
    pub async fn changes(&self, setting: Option<&str>, page: i64) -> Result<(Vec<Change>, i64), StoreError> {
        let filter = if setting.is_some() { " WHERE setting = ?" } else { "" };
        let mut connection = self.pool.acquire().await?;
        let mut count = statement!(self, format!("SELECT COUNT(*) FROM change_log{filter}"));
        let mut list = statement!(self, format!("SELECT {CHANGE_COLUMNS} FROM change_log{filter} ORDER BY changed_at DESC, change_id DESC LIMIT ? OFFSET ?"));
        if let Some(s) = setting {
            count = count.bind(s.to_owned());
            list = list.bind(s.to_owned());
        }
        let total: i64 = count.fetch_one(&mut *connection).await?.try_get(0)?;
        let rows = list.bind(CHANGES_PAGE).bind(page.max(0).saturating_mul(CHANGES_PAGE)).fetch_all(&mut *connection).await?;
        let entries = rows.iter().map(change_of_row).collect::<Result<Vec<_>, sqlx::Error>>()?;
        Ok((entries, total))
    }

    /// Every setting the change log holds entries for, for the filter.
    pub async fn changed_settings(&self) -> Result<Vec<String>, StoreError> {
        let rows = sqlx::query("SELECT DISTINCT setting FROM change_log").fetch_all(&self.pool).await?;
        let mut names = rows.iter().map(|r| r.try_get(0)).collect::<Result<Vec<String>, sqlx::Error>>()?;
        names.sort();
        Ok(names)
    }

    /// The values of the settings dialog, by the name of their variable.
    pub async fn dialog_values(&self) -> Result<BTreeMap<String, String>, StoreError> {
        let rows = sqlx::query("SELECT name, setting_value FROM operating_settings").fetch_all(&self.pool).await?;
        Ok(rows.iter().map(|r| Ok((r.try_get(0)?, r.try_get(1)?))).collect::<Result<BTreeMap<_, _>, sqlx::Error>>()?)
    }

    /// Stores a value of the settings dialog, or removes it with `None` so the variable applies
    /// again, and logs the change of the value in effect with its user.
    pub async fn set_dialog_value(&self, t: i64, name: &str, value: Option<&str>, old: &str, new: &str, user: Option<&str>) -> Result<Change, StoreError> {
        let stored_user = user.map(|u| Value::String(u.to_owned()).to_string());
        let mut tx = self.pool.begin().await?;
        statement!(self, "DELETE FROM operating_settings WHERE name = ?").bind(name.to_owned()).execute(&mut *tx).await?;
        if let Some(value) = value {
            statement!(self, "INSERT INTO operating_settings (name, setting_value, changed_at, username) VALUES (?, ?, ?, ?)")
                .bind(name.to_owned())
                .bind(value.to_owned())
                .bind(t)
                .bind(stored_user.clone())
                .execute(&mut *tx)
                .await?;
        }
        self.add_change(&mut *tx, t, name, Some(old), new, user, None, None).await?;
        tx.commit().await?;
        Ok(Change {
            setting: name.to_owned(),
            at: t,
            old: Some(Value::String(old.to_owned())),
            new: Value::String(new.to_owned()),
            username: user.map(str::to_owned),
            outcome: None,
            requested: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn add_change(
        &self,
        connection: &mut AnyConnection,
        t: i64,
        setting: &str,
        old: Option<&str>,
        new: &str,
        user: Option<&str>,
        outcome: Option<&str>,
        requested: Option<&str>,
    ) -> Result<(), StoreError> {
        // the user as JSON text keeps a NUL character, which a PostgreSQL text column refuses
        let stored_user = user.map(|u| Value::String(u.to_owned()).to_string());
        statement!(self, format!("INSERT INTO change_log (change_id, {CHANGE_COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)"))
            .bind(change_key())
            .bind(setting.to_owned())
            .bind(t)
            .bind(old.map(str::to_owned))
            .bind(new.to_owned())
            .bind(stored_user.clone())
            .bind(stored_user.as_ref().map(|_| ACTOR_JSON.to_owned()))
            .bind(outcome.map(str::to_owned))
            .bind(requested.map(str::to_owned))
            .execute(connection)
            .await?;
        Ok(())
    }

    /// Logs a write to a point of a source (`modbus.ph_high`): the values as JSON text, the
    /// outcome of the read-back and, where it did not confirm, the value sent.
    #[allow(clippy::too_many_arguments)]
    pub async fn log_change(&self, t: i64, setting: &str, old: Option<&str>, new: &str, user: Option<&str>, outcome: Option<&str>, requested: Option<&str>) -> Result<(), StoreError> {
        let mut connection = self.pool.acquire().await?;
        self.add_change(&mut *connection, t, setting, old, new, user, outcome, requested).await
    }

    /// Deletes change log entries older than the retention.
    pub async fn prune_changes(&self, now: i64, retention: Duration) -> Result<(), StoreError> {
        statement!(self, "DELETE FROM change_log WHERE changed_at < ?").bind(now.saturating_sub(seconds(retention))).execute(&self.pool).await?;
        Ok(())
    }

    /// Number of raw samples and aggregates, for the tests.
    pub async fn counts(&self) -> Result<(i64, i64), StoreError> {
        let raw = sqlx::query("SELECT COUNT(*) FROM history_raw").fetch_one(&self.pool).await?;
        let aggregate = sqlx::query("SELECT COUNT(*) FROM history_aggregate").fetch_one(&self.pool).await?;
        Ok((raw.try_get(0)?, aggregate.try_get(0)?))
    }

    /// Removes every row; only the tests call it, on a database of their own.
    pub async fn clear(&self) -> Result<(), StoreError> {
        for statement in [
            "DELETE FROM history_raw",
            "DELETE FROM history_aggregate",
            "DELETE FROM change_log",
            "DELETE FROM operating_settings",
            "DELETE FROM recorder_timing",
            "UPDATE history_meta SET amount = 0 WHERE name = 'aggregated_until'",
        ] {
            sqlx::query(statement).execute(&self.pool).await?;
        }
        self.last.lock().expect("last values lock").clear();
        *self.last_round.lock().expect("last round lock") = None;
        self.timings.lock().expect("timings lock").clear();
        self.store_all.store(false, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}

/// What the recorder last did, for the system page.
#[derive(Clone, Debug, Default, Serialize)]
pub struct RecorderStatus {
    /// The last time the database accepted the readings of a round.
    pub last_write: Option<i64>,
    pub last_maintenance: Option<i64>,
    /// The last failure of the database; a failed read of the controller is the current state.
    pub last_error: Option<String>,
}

pub fn read_secret(path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("the secret {} cannot be read: {e}", path.display()))?;
    let value = text.trim_end_matches(['\r', '\n']).to_owned();
    if value.is_empty() {
        return Err(format!("the secret {} is empty", path.display()));
    }
    Ok(value)
}

/// The value of every series in a status page, by its key; `None` where the page has no value.
pub fn samples(page: &readings::StatusPage) -> Vec<(String, Option<f64>)> {
    Kind::ALL.iter().map(|kind| (kind.key().to_owned(), page.readings.get(kind.key()).and_then(readings::Reading::number))).collect()
}

fn merge_readings(page: &mut readings::StatusPage, values: &BTreeMap<String, serde_json::Value>) {
    for kind in Kind::ALL {
        if page.readings.get(kind.key()).and_then(readings::Reading::number).is_some() {
            continue;
        }
        if let Some(value) = values.get(kind.key()).and_then(serde_json::Value::as_f64).filter(|value| value.is_finite()) {
            page.readings.insert(kind.key().to_owned(), readings::Reading::Value { value, unit: kind.unit().map(str::to_owned) });
        }
    }
}

/// One round reads every configured source and records the available measurements.
pub async fn poll(state: &AppState) {
    let t = unix_now();
    let local = async {
        match &state.source {
            Some(source) => Some((source.kind(), source.read().await)),
            None => None,
        }
    };
    let controls = async {
        let mut results = Vec::new();
        for control in &state.controls {
            if let Some(result) = control.poll().await {
                results.push((control.source.id(), result));
            }
        }
        results
    };
    let (local, controls) = tokio::join!(local, controls);
    let sources_changed = !controls.is_empty();
    let (mut measured, mut failed) = match local {
        Some((source, Ok(page))) => (Some((source, page)), None),
        Some((source, Err(error))) => (None, Some((source, Err(error)))),
        None => (None, None),
    };
    for (source, result) in controls {
        match result {
            Ok(values) => {
                let (_, page) = measured.get_or_insert_with(|| (source, readings::StatusPage {
                    node_uuid: None,
                    readings: BTreeMap::new(),
                    other_rows: Vec::new(),
                }));
                merge_readings(page, &values);
            }
            Err(error) => { failed.get_or_insert((source, Err(error))); }
        }
    }
    let Some((source, result)) = measured.map(|(source, page)| (source, Ok(page))).or(failed) else { return };
    let stored = match &result {
        Ok(page) => Some(samples(page)),
        Err(_) => None,
    };
    state.note_poll(t, source, result);
    if let (Some(store), Some(samples)) = (&state.store, stored) {
        let written = store.insert_changed(t, &samples, &state.operating().timing()).await;
        let mut status = state.recorder_status.lock().expect("status lock");
        match written {
            Ok(_) => {
                status.last_write = Some(t);
                status.last_error = None;
            }
            Err(error) => {
                tracing::error!(%error, "the values of a round cannot be stored");
                status.last_error = Some(error.message);
            }
        }
    }
    crate::live::publish(state, true, sources_changed);
}

/// The hourly maintenance: aggregation and the retentions.
pub async fn maintain(state: &AppState) {
    let Some(store) = &state.store else { return };
    let operating = state.operating();
    let mut result = store.maintain(unix_now(), operating.raw_retention, operating.aggregate_retention, operating.timing()).await;
    if let (Ok(()), Some(retention)) = (&result, operating.changes_retention) {
        result = store.prune_changes(unix_now(), retention).await;
    }
    let mut status = state.recorder_status.lock().expect("status lock");
    match result {
        Ok(()) => status.last_maintenance = Some(unix_now()),
        Err(error) => {
            tracing::error!(%error, "history maintenance failed");
            status.last_error = Some(error.message);
        }
    }
}

/// Runs forever: reads the sources every interval and maintains the database every hour. The
/// maintenance runs beside the reads, so it never delays a round. The interval in effect is read
/// again on every round and whenever the settings dialog changes it.
pub async fn run(state: Arc<AppState>) {
    let mut maintained: Option<tokio::time::Instant> = None;
    let mut maintenance: Option<tokio::task::JoinHandle<()>> = None;
    loop {
        let started = tokio::time::Instant::now();
        if state.store.is_some() && maintained.is_none_or(|at| at.elapsed() > MAINTENANCE_INTERVAL) && maintenance.as_ref().is_none_or(|m| m.is_finished()) {
            let worker = state.clone();
            maintenance = Some(tokio::spawn(async move { maintain(&worker).await }));
            maintained = Some(tokio::time::Instant::now());
        }
        poll(&state).await;
        loop {
            let due = started + state.operating().recorder_interval;
            if tokio::time::Instant::now() >= due {
                break;
            }
            tokio::select! {
                _ = tokio::time::sleep_until(due) => break,
                _ = state.operating_changed.notified() => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_per_dialect() {
        assert_eq!(Dialect::Postgres.sql("a = ? AND b = ?"), "a = $1 AND b = $2");
        assert_eq!(Dialect::MySql.sql("a = ? AND b = ?"), "a = ? AND b = ?");
        assert_eq!(Dialect::of("postgresql://x/y"), Ok(Dialect::Postgres));
        assert_eq!(Dialect::of("mariadb://x/y"), Ok(Dialect::MySql));
        assert!(Dialect::of("sqlite://x").is_err());
    }

    #[test]
    fn long_series_are_thinned() {
        let points: Vec<Point> = (0..2500).map(|i| Point { t: i, v: Some(i as f64), min: None, max: None }).collect();
        let thinned = thin(points, 1000);
        assert!(thinned.len() <= 1000, "{}", thinned.len());
        assert_eq!((thinned[0].min, thinned[0].max, thinned[0].v), (Some(0.0), Some(2.0), Some(1.0)));
    }

    #[test]
    fn a_page_gives_a_sample_of_every_series() {
        let page = readings::parse_status_page("<tr><td>pH</td><td>7.00</td></tr><tr><td>ORP</td><td>not available</td></tr>").unwrap();
        assert_eq!(
            samples(&page),
            vec![("temperature".into(), None), ("ph".into(), Some(7.0)), ("orp".into(), None), ("chlorine".into(), None), ("conductivity".into(), None)]
        );
    }

    #[test]
    fn secrets_lose_their_line_end() {
        let directory = std::env::temp_dir().join(format!("vistapool-ui-secret-{}", crate::session::random_token()));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("password");
        std::fs::write(&file, "pass word\n").unwrap();
        assert_eq!(read_secret(&file).unwrap(), "pass word");
        std::fs::write(&file, "\n").unwrap();
        assert!(read_secret(&file).is_err());
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
