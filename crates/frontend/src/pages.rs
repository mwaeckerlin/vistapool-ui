//! The login, the page that is not found and the system page.

use crate::state::{Failure, get, login_reason, set_login_reason, t, tf, url};
use crate::widgets::ErrorBox;
use leptos::prelude::*;
use leptos::task::spawn_local;
use readings::{Kind, Reading};
use serde::Deserialize;
use serde_json::Value;
use ui_kit::board::{CardTitle, CardTitleLevel, EditableLabel};
use ui_kit::pages::{RecorderDetails, SystemDocument, SystemFacts, SystemFrame, SystemRecorder};

/// The reason a login page names: its own text, or the message of the failure behind it.
fn reason_text(code: &str) -> String {
    let key = format!("reason.{code}");
    if i18n::table(crate::state::lang()).contains_key(&key) {
        t(&key)
    } else {
        crate::format::failure_text(&Failure::from(crate::state::ErrorBody { code: code.to_owned(), message: String::new(), params: Value::Null }))
    }
}

fn reason() -> Signal<Option<(String, String)>> {
    Signal::derive(|| login_reason().map(|code| {
        let text = reason_text(&code);
        (code, text)
    }))
}

#[component]
pub fn OidcStatus() -> impl IntoView {
    let retry = Callback::new(|()| {
        set_login_reason(None);
        if crate::state::auth_mode().is_none() {
            crate::open_session(None);
        } else if !crate::auth::browser().start() {
            set_login_reason(Some("oidc_session".into()));
        }
    });
    view! { <ui_kit::pages::OidcStatus pending=Signal::derive(|| t("app.starting")) reason=reason() on_retry=retry /> }
}

/// Reopens the session when the controller runs without OpenID Connect.
#[component]
pub fn Login() -> impl IntoView {
    view! {
        <ui_kit::pages::LoginFrame title=Signal::derive(|| t("app.title")) reason=reason()>
            <p>{move || t("login.open_intro")}</p>
            <p><button type="button" class="primary" on:click=move |_| crate::open_session(None)>{move || t("login.open")}</button></p>
        </ui_kit::pages::LoginFrame>
    }
}
#[component]
pub fn NotFound() -> impl IntoView {
    view! {
        <ui_kit::pages::NotFound title=Signal::derive(|| t("notfound.title")) label=Signal::derive(|| t("nav.overview")) home=url("") />
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct SystemAnswer {
    device_url: String,
    source: String,
    node_uuid: Option<String>,
    version: String,
}

/// Where the values come from: the address of the controller, the kind of source, its id.
#[component]
fn Device() -> impl IntoView {
    let answer = RwSignal::new(None::<Result<SystemAnswer, Failure>>);
    spawn_local(async move {
        let result = get::<SystemAnswer>("/api/system").await;
        let _ = answer.try_set(Some(result));
    });
    view! {
        <SystemDocument title=Signal::derive(|| t("system.device")) document="device">
            {move || match answer.get() {
                None => view! { <p class="message info" role="status">{t("value.loading")}</p> }.into_any(),
                Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
                Some(Ok(a)) => view! {
                    <dl>
                        <dt>{t("field.device_url")}</dt>
                        <dd data-field="device_url">{a.device_url}</dd>
                        <dt>{t("field.source")}</dt>
                        <dd data-field="source">{t(&format!("source.{}", a.source))}</dd>
                        <dt>{t("field.node_uuid")}</dt>
                        <dd data-field="node_uuid">{a.node_uuid.unwrap_or_else(|| t("value.unknown"))}</dd>
                        <dt>{t("field.version")}</dt>
                        <dd data-field="version">{a.version}</dd>
                    </dl>
                }
                .into_any(),
            }}
        </SystemDocument>
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct RecorderStatus {
    last_write: Option<f64>,
    last_maintenance: Option<f64>,
    last_error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct RecorderInfo {
    pub active: bool,
    pub interval_seconds: f64,
    status: RecorderStatus,
}

/// Whether the history is recorded, when the last values were stored, and the last failure.
#[component]
fn RecorderPanel() -> impl IntoView {
    let info = ui_kit::live::watch(|| { let _ = crate::status::round(); }, |initial| {
        get::<RecorderInfo>(if initial { "/api/recorder" } else { "/api/recorder?renew=false" })
    });
    view! {
        <SystemRecorder>
            {move || match info.get() {
                None => view! { <p class="message info" role="status">{t("value.loading")}</p> }.into_any(),
                Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
                Some(Ok(info)) if !info.active => view! { <p class="message info" data-recorder="inactive">{t("system.recorder_inactive")}</p> }.into_any(),
                Some(Ok(info)) => {
                    let (state, shown) = match &info.status.last_error {
                        Some(error) => ("warning", tf("system.recorder_error", &[("detail", error.clone())])),
                        None => ("success", t("system.recorder_ok")),
                    };
                    view! {
                        <RecorderDetails state=state summary=shown interval_seconds=info.interval_seconds
                            times=vec![
                                ("system.recorder_last_write", "last_write", info.status.last_write),
                                ("system.recorder_last_maintenance", "last_maintenance", info.status.last_maintenance),
                            ] />
                    }
                    .into_any()
                }
            }}
        </SystemRecorder>
    }
}

/// Every register the last read of the gateway gave, by table and address; a source without
/// registers (the cloud) shows none.
fn register_table(source: Memo<Option<crate::control::SourceView>>) -> impl IntoView {
    let registers = Memo::new(move |_| source.with(|source| source.as_ref()?.values.as_ref()?.get("registers").cloned()));
    let note = move || {
        let refused: Vec<String> = registers.with(|r| r.as_ref().and_then(|r| r.get("refused")).and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default());
        (!refused.is_empty()).then(|| view! { <p class="message info" data-registers="refused">{tf("system.registers_refused", &[("pages", refused.join(", "))])}</p> })
    };
    let body = move |table: &'static str| {
        let rows = move || {
            let values: Vec<(String, String)> = registers.with(|r| r.as_ref().and_then(|r| r.get(table)).and_then(Value::as_object).map(|o| o.iter().map(|(a, v)| (a.clone(), v.to_string())).collect()).unwrap_or_default());
            values.into_iter().map(|(address, value)| { let key = address.clone(); view! { <tr data-register=key><td>{address}</td><td class="value">{value}</td></tr> } }).collect_view()
        };
        view! {
            <tbody data-table=table>
                <tr><th scope="rowgroup" colspan="2">{t(&format!("system.register_{table}"))}</th></tr>
                {rows}
            </tbody>
        }
    };
    view! {
        <details class="registers" hidden=move || registers.with(Option::is_none)>
            <summary>{t("system.registers")}</summary>
            {note}
            <div class="scroll">
                <table>
                    <thead>
                        <tr>
                            <th scope="col">{t("system.register_address")}</th>
                            <th scope="col">{t("system.register_value")}</th>
                        </tr>
                    </thead>
                    {body("input")}
                    {body("holding")}
                </table>
            </div>
        </details>
    }
}

/// The optional sources: on or off, whether they answer, their address, their last read and their failed reads.
#[component]
fn Sources() -> impl IntoView {
    let answer = crate::control::source_updates();
    let sources = crate::control::last_sources(answer);
    let ids = move || sources.with(|sources| sources.iter().map(|source| (source.id.clone(), source.enabled)).collect::<Vec<_>>());
    let panel = move |(id, enabled): (String, bool)| {
        let name = id.clone();
        let label_source = StoredValue::new(id.clone());
        let source = crate::control::source_snapshot(id.clone(), sources);
        let state = Memo::new(move |_| source.with(|source| source.as_ref().map(crate::control::source_state)));
        let body = if enabled {
            view! {
                <dl>
                    <dt>{t("system.source_state")}</dt>
                    <dd class="dot" data-state=move || state.with(|state| state.as_ref().map(|(kind, _)| *kind)) data-field="state">
                        {move || state.with(|state| state.as_ref().map(|(_, text)| text.clone()))}
                    </dd>
                    <dt>{t("system.source_reachable")}</dt>
                    <dd data-field="reachable">{move || t(match source.with(|source| source.as_ref().and_then(|s| s.reachable)) {
                        Some(true) => "value.true", Some(false) => "value.false", None => "value.unknown",
                    })}</dd>
                    <dt>{t("field.device_url")}</dt>
                    <dd data-field="address">{move || source.with(|source| source.as_ref().and_then(|s| s.address.clone()))}</dd>
                    <dt>{t("system.source_errors")}</dt>
                    <dd data-field="errors">{move || source.with(|source| source.as_ref().map(|s| s.poll_errors.values().sum::<u64>()).unwrap_or_default())}</dd>
                </dl>
                <details class="source-measurements">
                    <summary>{t("overview.values")}</summary>
                    <dl>
                        {readings::points::POINTS.iter().filter(|point| !point.writable).map(|point| {
                            let label_key = crate::format::point_label_key(&label_source.get_value(), point.key);
                            let name = Signal::derive(move || crate::format::source_point_name(&label_source.get_value(), point.key));
                            view! {
                                <dt><EditableLabel value=name label_key=label_key /></dt>
                                <dd data-source-measurement=point.key>{move || t(match source.with(|source| source.as_ref().and_then(|s| s.values.as_ref()).map(|values| values.get(point.key).is_some_and(Value::is_number))) {
                                    Some(true) => "value.available", Some(false) => "value.not_available_short", None => "value.unknown",
                                })}</dd>
                            }
                        }).collect_view()}
                    </dl>
                </details>
                {register_table(source)}
            }.into_any()
        } else {
            view! { <p class="muted" data-field="state">{t("system.source_off")}</p> }.into_any()
        };
        view! {
            <SystemDocument title=Signal::derive(move || crate::format::source_name(&name)) source=id>{body}</SystemDocument>
        }
    };
    view! {
        <section class="sources">
            <CardTitle level=CardTitleLevel::Section>{move || t("system.sources")}</CardTitle>
            {move || match answer.get() {
                None => view! { <p class="message info" role="status">{t("value.loading")}</p> }.into_any(),
                Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
                Some(Ok(_)) => ().into_any(),
            }}
            <SystemFacts><For each=ids key=|source| source.clone() children=panel /></SystemFacts>
        </section>
    }
}

#[component]
fn Measurements() -> impl IntoView {
    let measurements = Memo::new(move |_| crate::status::measurements());
    view! {
        <SystemDocument title=Signal::derive(|| t("overview.values")) document="measurements">
            <dl>
                {Kind::ALL.into_iter().map(|kind| {
                    let state = Memo::new(move |_| measurements.with(|measurements| {
                        match measurements.as_ref().map(|values| values.get(kind.key())) {
                            Some(Some(Reading::Value { .. })) => ("available", "value.available"),
                            Some(Some(Reading::Unreadable { .. })) => ("unreadable", "value.unreadable_short"),
                            Some(_) => ("unavailable", "value.not_available_short"),
                            None => ("unknown", "value.unknown"),
                        }
                    }));
                    let name = Signal::derive(move || crate::format::reading_name(kind));
                    view! {
                        <dt><EditableLabel value=name label_key=kind.key().to_owned() /></dt>
                        <dd data-measurement=kind.key() data-availability=move || state.get().0>{move || t(state.get().1)}</dd>
                    }
                }).collect_view()}
            </dl>
        </SystemDocument>
    }
}

#[component]
pub fn SystemPage() -> impl IntoView {
    view! {
        <SystemFrame>
            <SystemFacts>
                <Device />
                <RecorderPanel />
                <Measurements />
            </SystemFacts>
            <Sources />
        </SystemFrame>
    }
}
