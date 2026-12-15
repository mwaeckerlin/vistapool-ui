//! The state of the pool controller for the header of every page and for the overview. One loop
//! per session reads the current values at the interval of the service; the header shows whether
//! the controller answers, and the overview draws the values. Without a database the overview
//! charts the values read since this page opened.

use crate::format::{age_text, date_time, failure_text, now_seconds};
use crate::pages::RecorderInfo;
use crate::state::{CurrentAnswer, Failure, base, generation, get, is_current, session, t, tf, url};
use leptos::prelude::*;
use leptos::task::spawn_local;
use readings::Kind;
use std::collections::BTreeMap;
use ui_kit::header::{NavLink, Status, StatusGroup, StatusRow};
use ui_kit::icons::Icon;

/// The values of each reading over time, by the key of the reading.
pub type Points = BTreeMap<String, Vec<(f64, f64)>>;

/// The shortest wait between two reads of the current values, so a short interval does not flood the service.
const LEAST_WAIT_MS: f64 = 2000.0;
/// The wait after a failed read of the current values.
const FAILED_WAIT_MS: f64 = 10_000.0;

thread_local! {
    static CURRENT: ArcRwSignal<Option<Result<CurrentAnswer, Failure>>> = ArcRwSignal::new(None);
    static RECORDER: ArcRwSignal<Option<Result<RecorderInfo, Failure>>> = ArcRwSignal::new(None);
    static LIVE: ArcRwSignal<Points> = ArcRwSignal::new(Points::new());
    static ROUND: ArcRwSignal<u64> = ArcRwSignal::new(0);
}

/// The last answer of `/api/current`; none before the first.
pub fn current() -> Option<Result<CurrentAnswer, Failure>> {
    CURRENT.with(|c| c.get())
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

/// Counts the answers of `/api/current`; the overview reads the recorded history anew with each.
pub fn round() -> u64 {
    ROUND.with(|r| r.get())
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

/// Starts the reads of the current values for the session of the page; they end with that session,
/// so a sign-out and a new sign-in leave one loop running, and an answer of the earlier session
/// changes nothing.
pub fn start() {
    let started = generation();
    CURRENT.with(|c| c.set(None));
    LIVE.with(|l| l.set(Points::new()));
    let opened = now_seconds();
    spawn_local(async move {
        let alive = move || is_current(started) && session().is_some();
        let mut last_read: Option<f64> = None;
        loop {
            if !alive() {
                return;
            }
            let answer = get::<CurrentAnswer>(current_path(on_overview())).await;
            if !alive() {
                return;
            }
            let wait = match &answer {
                Ok(a) => (a.interval_seconds * 1000.0).max(LEAST_WAIT_MS),
                Err(_) => FAILED_WAIT_MS,
            };
            if let Ok(CurrentAnswer { read_at: Some(at), readings: Some(values), interval_seconds, .. }) = &answer
                && last_read != Some(*at)
                && *at >= opened - interval_seconds
            {
                last_read = Some(*at);
                LIVE.with(|l| {
                    l.update(|points| {
                        for kind in Kind::ALL {
                            if let Some(v) = values.get(kind.key()).and_then(readings::Reading::number) {
                                points.entry(kind.key().to_owned()).or_default().push((*at, v));
                            }
                        }
                    })
                });
            }
            CURRENT.with(|c| c.set(Some(answer)));
            ROUND.with(|r| r.update(|n| *n += 1));
            gloo_timers::future::TimeoutFuture::new(wait as u32).await;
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
        NavLink { label: t("nav.errors"), href: url("errors"), icon: Some(Icon::Errors) },
        NavLink { label: t("nav.system"), href: url("system"), icon: Some(Icon::System) },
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
