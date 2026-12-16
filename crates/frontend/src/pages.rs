//! The login, the page that is not found and the system page.

use crate::state::{Failure, get, login_reason, set_login_reason, t, tf, url};
use crate::widgets::ErrorBox;
use leptos::prelude::*;
use leptos::task::spawn_local;
use readings::{Kind, Reading};
use serde::Deserialize;
use serde_json::Value;
use ui_kit::board::{CardTitle, CardTitleLevel};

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
        <section class="document" data-document="device">
            <CardTitle level=CardTitleLevel::Section>{move || t("system.device")}</CardTitle>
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
        </section>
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
    let info = RwSignal::new(None::<Result<RecorderInfo, Failure>>);
    spawn_local(async move {
        let result = get::<RecorderInfo>("/api/recorder").await;
        let _ = info.try_set(Some(result));
    });
    let when = |at: Option<f64>| at.map(crate::format::date_time).unwrap_or_else(|| t("system.recorder_never"));
    view! {
        <section class="document recorder">
            <CardTitle level=CardTitleLevel::Section>{move || t("system.recorder")}</CardTitle>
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
                        <dl data-recorder="active">
                            <dt>{t("system.recorder_state")}</dt>
                            <dd data-state=state>{shown}</dd>
                            <dt>{t("system.recorder_interval")}</dt>
                            <dd>{tf("system.recorder_seconds", &[("seconds", crate::format::number(info.interval_seconds, 0))])}</dd>
                            <dt>{t("system.recorder_last_write")}</dt>
                            <dd data-field="last_write">{when(info.status.last_write)}</dd>
                            <dt>{t("system.recorder_last_maintenance")}</dt>
                            <dd>{when(info.status.last_maintenance)}</dd>
                        </dl>
                    }
                    .into_any()
                }
            }}
        </section>
    }
}

/// The way to the settings dialog, or why it is off.
#[component]
fn SettingsLink() -> impl IntoView {
    let info = RwSignal::new(None::<Result<crate::operating::OperatingAnswer, Failure>>);
    spawn_local(async move {
        let result = get::<crate::operating::OperatingAnswer>("/api/operating").await;
        let _ = info.try_set(Some(result));
    });
    view! {
        <section class="settings-link">
            <CardTitle level=CardTitleLevel::Section>{move || t("operating.title")}</CardTitle>
            {move || match info.get() {
                None => view! { <p class="message info" role="status">{t("value.loading")}</p> }.into_any(),
                Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
                Some(Ok(a)) if a.enabled => view! { <p><a class="button" href=url("settings")>{t("operating.open")}</a></p> }.into_any(),
                Some(Ok(a)) => {
                    let reason = a.reason.unwrap_or_default();
                    view! { <p class="message info" data-operating="off" data-reason=reason.clone()>{t(&format!("operating.off_{reason}"))}</p> }.into_any()
                }
            }}
        </section>
    }
}

/// Every register the last read of the gateway gave, by table and address; a source without
/// registers (the cloud) shows none.
fn register_table(source: &crate::control::SourceView) -> Option<impl IntoView + use<>> {
    let registers = source.values.as_ref()?.get("registers")?.clone();
    let refused: Vec<String> = registers.get("refused").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
    let note = (!refused.is_empty()).then(|| view! { <p class="message info" data-registers="refused">{tf("system.registers_refused", &[("pages", refused.join(", "))])}</p> });
    let body = move |table: &'static str| {
        let rows: Vec<(String, String)> = registers.get(table).and_then(Value::as_object).map(|o| o.iter().map(|(a, v)| (a.clone(), v.to_string())).collect()).unwrap_or_default();
        view! {
            <tbody data-table=table>
                <tr><th scope="rowgroup" colspan="2">{t(&format!("system.register_{table}"))}</th></tr>
                {rows.into_iter().map(|(address, value)| { let key = address.clone(); view! { <tr data-register=key><td>{address}</td><td class="value">{value}</td></tr> } }).collect_view()}
            </tbody>
        }
    };
    Some(view! {
        <details class="registers">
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
    })
}

/// The optional sources: on or off, whether they answer, their address, their last read and their failed reads.
#[component]
fn Sources() -> impl IntoView {
    let answer = RwSignal::new(None::<Result<crate::control::SourcesAnswer, Failure>>);
    spawn_local(async move {
        let result = get::<crate::control::SourcesAnswer>("/api/sources").await;
        let _ = answer.try_set(Some(result));
    });
    view! {
        <section class="sources">
            <CardTitle level=CardTitleLevel::Section>{move || t("system.sources")}</CardTitle>
            {move || match answer.get() {
                None => view! { <p class="message info" role="status">{t("value.loading")}</p> }.into_any(),
                Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
                Some(Ok(a)) => view! {
                    <div class="grid">
                        {a.sources
                            .into_iter()
                            .map(|source| {
                                let name = crate::format::source_name(&source.id);
                                let body = if source.enabled {
                                    let (state, text) = crate::control::source_state(&source);
                                    let failed: u64 = source.poll_errors.values().sum();
                                    let reachable = t(match source.reachable {
                                        Some(true) => "value.true",
                                        Some(false) => "value.false",
                                        None => "value.unknown",
                                    });
                                    view! {
                                        <dl>
                                            <dt>{t("system.source_state")}</dt>
                                            <dd data-state=state data-field="state">{text}</dd>
                                            <dt>{t("system.source_reachable")}</dt>
                                            <dd data-field="reachable">{reachable}</dd>
                                            <dt>{t("field.device_url")}</dt>
                                            <dd data-field="address">{source.address.clone().unwrap_or_default()}</dd>
                                            <dt>{t("system.source_errors")}</dt>
                                            <dd data-field="errors">{failed.to_string()}</dd>
                                        </dl>
                                        <details class="source-measurements">
                                            <summary>{t("overview.values")}</summary>
                                            <dl>
                                                {readings::points::POINTS.iter().filter(|point| !point.writable).map(|point| {
                                                    let label = match source.values.as_ref().map(|values| values.get(point.key).is_some_and(Value::is_number)) {
                                                        Some(true) => "value.available",
                                                        Some(false) => "value.not_available_short",
                                                        None => "value.unknown",
                                                    };
                                                    view! {
                                                        <dt>{crate::format::point_name(point.key)}</dt>
                                                        <dd data-source-measurement=point.key>{t(label)}</dd>
                                                    }
                                                }).collect_view()}
                                            </dl>
                                        </details>
                                        {register_table(&source)}
                                    }
                                    .into_any()
                                } else {
                                    view! { <p class="message info" data-field="state">{t(&format!("control.off_{}", source.id))}</p> }.into_any()
                                };
                                view! {
                                    <section class="document" data-source=source.id.clone()>
                                        <CardTitle level=CardTitleLevel::Subsection>{name}</CardTitle>
                                        {body}
                                    </section>
                                }
                            })
                            .collect_view()}
                    </div>
                }
                .into_any(),
            }}
        </section>
    }
}

#[component]
fn Measurements() -> impl IntoView {
    view! {
        <section class="document" data-document="measurements">
            <CardTitle level=CardTitleLevel::Section>{move || t("overview.values")}</CardTitle>
            <dl>
                {move || {
                    let measurements = crate::status::measurements();
                    Kind::ALL.into_iter().map(|kind| {
                        let (state, label) = match measurements.as_ref().map(|values| values.get(kind.key())) {
                            Some(Some(Reading::Value { .. })) => ("available", "value.available"),
                            Some(Some(Reading::Unreadable { .. })) => ("unreadable", "value.unreadable_short"),
                            Some(_) => ("unavailable", "value.not_available_short"),
                            None => ("unknown", "value.unknown"),
                        };
                        view! {
                            <dt>{crate::format::reading_name(kind)}</dt>
                            <dd data-measurement=kind.key() data-availability=state>{t(label)}</dd>
                        }
                    }).collect_view()
                }}
            </dl>
        </section>
    }
}

#[component]
pub fn SystemPage() -> impl IntoView {
    view! {
        <section class="system">
            <h1>{move || t("system.title")}</h1>
            <div class="grid">
                <Device />
                <RecorderPanel />
                <Measurements />
            </div>
            <Sources />
            <SettingsLink />
        </section>
    }
}
