//! Live status of the pool controller and its sources for the current browser session. An HTTP
//! snapshot starts the session and keeps it usable when live updates cannot arrive.

use crate::format::{age_text, date_time, failure_text, now_seconds};
use crate::pages::RecorderInfo;
use crate::state::{CurrentAnswer, Failure, base, generation, get, is_current, session, t, tf, url};
use leptos::prelude::*;
use leptos::task::spawn_local;
use readings::Kind;
use serde::Deserialize;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use ui_kit::header::{NavLink, Status, StatusGroup, StatusRow, device_error_link};
use ui_kit::icons::Icon;
use ui_kit::live::Connection;

/// The values of each reading over time, by the key of the reading.
pub type Points = BTreeMap<String, Vec<(f64, f64)>>;

/// The shortest wait between two reads of the current values, so a short interval does not flood the service.
const LEAST_WAIT_MS: f64 = 2000.0;
/// The wait after a failed read of the current values.
const FAILED_WAIT_MS: f64 = 10_000.0;
const LIVE_PROTOCOL: &str = "vistapool-live";
const MINIMUM_LIVE_AGE_SECONDS: f64 = 30.0;

#[derive(Deserialize)]
struct LiveUpdate {
    current: Option<CurrentAnswer>,
    sources: bool,
}

#[derive(Default)]
struct LiveReadings {
    last_read: Cell<Option<f64>>,
    pushed: Cell<Option<(u64, f64)>>,
}

thread_local! {
    static SOCKET: Connection = Connection::new();
    static CURRENT: ArcRwSignal<Option<Result<CurrentAnswer, Failure>>> = ArcRwSignal::new(None);
    static RECORDER: ArcRwSignal<Option<Result<RecorderInfo, Failure>>> = ArcRwSignal::new(None);
    static LIVE: ArcRwSignal<Points> = ArcRwSignal::new(Points::new());
    static ROUND: ArcRwSignal<u64> = ArcRwSignal::new(0);
    static SOURCES_ROUND: ArcRwSignal<u64> = ArcRwSignal::new(0);
    static CONTROL_AVAILABLE: ArcRwSignal<bool> = ArcRwSignal::new(false);
}

/// The last answer of `/api/current`; none before the first.
pub fn current() -> Option<Result<CurrentAnswer, Failure>> {
    CURRENT.with(|c| c.get())
}

pub fn ready() -> bool {
    CURRENT.with(|current| current.with(Option::is_some))
}

/// Measurements returned by the last successful round, including during a connection failure.
pub fn measurements() -> Option<BTreeMap<String, readings::Reading>> {
    current().and_then(Result::ok).and_then(|answer| answer.readings)
}

/// Whether and how the service records the history; none before its answer.
pub fn recorder() -> Option<Result<RecorderInfo, Failure>> {
    RECORDER.with(|r| r.get())
}

/// The values read since this page opened, one point per read of the controller.
pub fn live() -> Points {
    LIVE.with(|l| l.get())
}

/// Changes when a new controller snapshot arrives, over WebSocket or HTTP.
pub fn round() -> u64 {
    ROUND.with(|r| r.get())
}

/// Changes when an independent control source has fresh information.
pub fn sources_round() -> u64 {
    SOURCES_ROUND.with(|round| round.get())
}

/// Whether the service last reported a source that can expose controls.
pub fn control_available() -> bool {
    CONTROL_AVAILABLE.with(|available| available.get())
}

/// Reads anew whether the service records the history, as the overview does when it opens: the
/// settings page can switch the recording.
pub fn read_recorder() {
    let started = generation();
    spawn_local(async move {
        let info = get::<RecorderInfo>("/api/recorder").await;
        if is_current(started) && session().is_some() {
            RECORDER.with(|r| r.set(Some(info)));
        }
    });
}

/// Whether the page shows the overview, the address of the service without a page behind it.
fn on_overview() -> bool {
    let path = web_sys::window().and_then(|w| w.location().pathname().ok()).unwrap_or_default();
    path.trim_end_matches('/') == base().trim_end_matches('/')
}

/// The read of the current values. The overview shows the values, so its reads count as activity
/// of the session; on every other page the header reads only the state of the controller, and
/// `SESSION_IDLE_TIMEOUT` counts the requests of that page alone.
fn current_path(overview: bool) -> &'static str {
    if overview { "/api/current" } else { "/api/current?renew=false" }
}

fn publish(answer: Result<CurrentAnswer, Failure>, readings: &LiveReadings, opened: f64) {
    let already_shown = CURRENT.with(|current| current.with_untracked(|published| {
        published.as_ref() == Some(&answer)
            || matches!((published, &answer), (Some(Ok(previous)), Ok(next)) if previous.attempt_at > next.attempt_at)
    }));
    if already_shown { return; }
    if let Ok(current) = &answer {
        CONTROL_AVAILABLE.with(|available| {
            if available.get_untracked() != current.control_available { available.set(current.control_available); }
        });
    }
    if let Ok(CurrentAnswer { read_at: Some(at), readings: Some(values), interval_seconds, .. }) = &answer
        && readings.last_read.get().is_none_or(|last| *at > last)
        && *at >= opened - interval_seconds
    {
        readings.last_read.set(Some(*at));
        LIVE.with(|live| live.update(|points| {
            for kind in Kind::ALL {
                if let Some(value) = values.get(kind.key()).and_then(readings::Reading::number) {
                    points.entry(kind.key().to_owned()).or_default().push((*at, value));
                }
            }
        }));
    }
    CURRENT.with(|current| current.set(Some(answer)));
    ROUND.with(|round| round.update(|n| *n = n.wrapping_add(1)));
}

fn sources_changed() {
    SOURCES_ROUND.with(|round| round.update(|n| *n = n.wrapping_add(1)));
}

fn wait_ms() -> f64 {
    CURRENT.with(|current| current.with_untracked(|snapshot| match snapshot {
        Some(Ok(answer)) => (answer.interval_seconds * 1000.0).max(LEAST_WAIT_MS),
        _ => FAILED_WAIT_MS,
    }))
}

fn live_age() -> f64 {
    (2.0 * wait_ms() / 1000.0).max(MINIMUM_LIVE_AGE_SECONDS)
}

pub fn stop() {
    SOCKET.with(Connection::stop);
    CURRENT.with(|current| current.set(None));
    RECORDER.with(|recorder| recorder.set(None));
    LIVE.with(|live| live.set(Points::new()));
    CONTROL_AVAILABLE.with(|available| available.set(false));
}

/// The live connection and the fallback requests for one signed-in session.
pub fn start() {
    let Some(session_info) = session() else { return };
    stop();
    let started = generation();
    let opened = now_seconds();
    let stream = Rc::new(LiveReadings::default());
    SOCKET.with(|socket| {
        let stream = Rc::clone(&stream);
        socket.connect(&url("api/live"), LIVE_PROTOCOL, session_info.csrf, move |update: LiveUpdate| {
            if !is_current(started) || session().is_none() { return; }
            if let Some(answer) = update.current {
                let next = stream.pushed.get().map_or(0, |(version, _)| version.wrapping_add(1));
                stream.pushed.set(Some((next, now_seconds())));
                publish(Ok(answer), &stream, opened);
            }
            if update.sources { sources_changed(); }
        });
    });
    spawn_local(async move {
        let alive = move || is_current(started) && session().is_some();
        let mut initial = true;
        while alive() {
            let overview = on_overview();
            let max_age = live_age();
            let live = stream.pushed.get().is_some_and(|(_, at)| now_seconds() - at <= max_age)
                && SOCKET.with(|socket| socket.is_fresh(max_age));
            // Only the overview's background reads extend the idle session, as before.
            if initial || overview || !live {
                initial = false;
                let pushed = stream.pushed.get();
                let answer = get::<CurrentAnswer>(current_path(overview)).await;
                if !alive() { return; }
                if pushed == stream.pushed.get() && (!live || answer.is_ok()) {
                    let from_fallback = answer.is_ok() && !SOCKET.with(|socket| socket.is_fresh(max_age));
                    publish(answer, &stream, opened);
                    if from_fallback { sources_changed(); }
                }
            }
            gloo_timers::future::TimeoutFuture::new(wait_ms() as u32).await;
        }
    });
}

/// Whether the controller answers, from an answer of the service: the class of the message
/// (`success`, `error`, `info`) and the sentence with the time of the read or of the failure.
pub fn device_line(answer: &CurrentAnswer) -> (&'static str, String) {
    match (&answer.error, answer.read_at) {
        (Some(error), _) => {
            let since = answer.error_since.map(date_time).unwrap_or_default();
            ("error", tf("overview.device_failed", &[("reason", failure_text(&Failure::from(error.clone()))), ("since", since)]))
        }
        (None, Some(at)) => ("success", tf("overview.device_read", &[("time", date_time(at)), ("age", age_text(now_seconds() - at))])),
        (None, None) => ("info", t("overview.device_unread")),
    }
}

/// The status of the header: whether the pool controller answers, with the sentence of the last
/// read, and the ways to the errors and the system page.
pub fn status() -> Status {
    let links = vec![
        device_error_link(url),
        NavLink { label: t("nav.system"), href: url("system"), icon: Icon::System },
    ];
    let (state, text, row) = match current() {
        None => ("loading", t("overview.loading"), None),
        Some(Err(failure)) => ("error", t("status.unknown"), Some(StatusRow { state: "error", text: failure_text(&failure) })),
        Some(Ok(answer)) => {
            let (class, sentence) = device_line(&answer);
            match class {
                "success" => ("ok", t("status.ok"), Some(StatusRow { state: "ok", text: sentence })),
                "error" => ("error", t("status.failed"), Some(StatusRow { state: "error", text: sentence })),
                _ => ("loading", t("overview.loading"), Some(StatusRow { state: "loading", text: sentence })),
            }
        }
    };
    let groups = row.map(|row| vec![StatusGroup { title: t("overview.device"), rows: vec![row] }]).unwrap_or_default();
    Status { state, text, groups, links, ..Status::default() }
}
