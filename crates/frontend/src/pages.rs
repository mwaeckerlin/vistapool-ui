//! The login, the page that is not found and the system page.

use crate::state::{Failure, get, t, tf};
use crate::widgets::ErrorBox;
use leptos::prelude::*;
use leptos::task::spawn_local;
use readings::{Kind, Reading};
use serde::Deserialize;
use serde_json::Value;
use ui_kit::pages::{LoadingMessage, RecorderPanel, RecorderReading, SystemDocument, SystemFacts, SystemFrame};
use ui_kit::system::{AvailabilityList, MeasurementAvailability, MeasurementScope, RegisterGroup, RegisterTable, SourceMeasurements, SourceOff, SourcesSection, SystemFields, system_field, system_status_field};

fn reason() -> Signal<Option<(String, String)>> {
    ui_kit::pages::session_reason(|key| i18n::table(crate::state::lang()).contains_key(key), crate::format::failure_text)
}

#[component]
pub fn OidcStatus() -> impl IntoView {
    view! { <ui_kit::pages::OidcStatus reason=reason() on_retry=Callback::new(|()| crate::auth::browser().retry(Some(|| crate::open_session(None)))) /> }
}

/// Reopens the session when the controller runs without OpenID Connect.
#[component]
pub fn Login() -> impl IntoView {
    view! {
        <ui_kit::pages::LoginFrame title=Signal::derive(|| t("app.title")) reason=reason()>
            <ui_kit::pages::LoginPrompt text=Signal::derive(|| t("login.open_intro"))
                action=Signal::derive(|| t("login.open")) on_open=Callback::new(move |()| crate::open_session(None)) />
        </ui_kit::pages::LoginFrame>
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
                None => view! { <LoadingMessage text=Signal::derive(|| t("value.loading")) /> }.into_any(),
                Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
                Some(Ok(a)) => view! {
                    <SystemFields>
                        {system_field("device_url", t("field.device_url"), a.device_url)}
                        {system_field("source", t("field.source"), t(&format!("source.{}", a.source)))}
                        {system_field("node_uuid", t("field.node_uuid"), a.node_uuid.unwrap_or_else(|| t("value.unknown")))}
                        {system_field("version", t("field.version"), a.version)}
                    </SystemFields>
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

fn recorder_reading(info: RecorderInfo) -> RecorderReading {
    if !info.active {
        return RecorderReading::Inactive;
    }
    let (state, summary) = match info.status.last_error {
        Some(detail) => ("warning", tf("system.recorder_error", &[("detail", detail)])),
        None => ("success", t("system.recorder_ok")),
    };
    RecorderReading::Active {
        state,
        summary,
        login: None,
        interval_seconds: info.interval_seconds,
        times: vec![
            ("system.recorder_last_write", "last_write", info.status.last_write),
            ("system.recorder_last_maintenance", "last_maintenance", info.status.last_maintenance),
        ],
    }
}

/// Every register the last read of the gateway gave, by table and address; a source without
/// registers (the cloud) shows none.
fn register_table(source: Memo<Option<crate::control::SourceView>>) -> impl IntoView {
    let registers = Memo::new(move |_| source.with(|source| source.as_ref()?.values.as_ref()?.get("registers").cloned()));
    let refused = Signal::derive(move || {
        let refused: Vec<String> = registers.with(|r| r.as_ref().and_then(|r| r.get("refused")).and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default());
        (!refused.is_empty()).then(|| tf("system.registers_refused", &[("pages", refused.join(", "))]))
    });
    let groups = ["input", "holding"].into_iter().map(|table| RegisterGroup {
        key: table,
        heading: t(&format!("system.register_{table}")),
        values: Signal::derive(move || registers.with(|r| r.as_ref().and_then(|r| r.get(table)).and_then(Value::as_object)
            .map(|o| o.iter().map(|(a, v)| (a.clone(), v.to_string())).collect()).unwrap_or_default())),
    }).collect();
    view! {
        <RegisterTable title=t("system.registers") columns=[t("system.register_address"), t("system.register_value")]
            groups=groups refused=refused hidden=Signal::derive(move || registers.with(Option::is_none)) />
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
        let body = if enabled {
            let state = Memo::new(move |_| source.with(|source| source.as_ref().map(crate::control::source_state)));
            let measurements = readings::points::POINTS.iter().filter(|point| !point.writable).map(|point| MeasurementAvailability {
                key: point.key,
                label_key: crate::format::point_label_key(&label_source.get_value(), point.key),
                name: Signal::derive(move || crate::format::source_point_name(&label_source.get_value(), point.key)),
                text: Signal::derive(move || t(match source.with(|source| source.as_ref().and_then(|s| s.values.as_ref()).map(|values| values.get(point.key).is_some_and(Value::is_number))) {
                    Some(true) => "value.available", Some(false) => "value.not_available_short", None => "value.unknown",
                })),
                availability: None,
            }).collect();
            view! {
                <SystemFields>
                    {system_status_field("state", t("system.source_state"), state.into())}
                    {system_field("reachable", t("system.source_reachable"), move || t(match source.with(|source| source.as_ref().and_then(|s| s.reachable)) {
                        Some(true) => "value.true", Some(false) => "value.false", None => "value.unknown",
                    }))}
                    {system_field("address", t("field.device_url"), move || source.with(|source| source.as_ref().and_then(|s| s.address.clone())))}
                    {system_field("errors", t("system.source_errors"), move || source.with(|source| source.as_ref().map(|s| s.poll_errors.values().sum::<u64>()).unwrap_or_default()))}
                </SystemFields>
                <SourceMeasurements title=t("overview.values") measurements=measurements />
                {register_table(source)}
            }.into_any()
        } else {
            view! { <SourceOff text=t("system.source_off") /> }.into_any()
        };
        view! {
            <SystemDocument title=Signal::derive(move || crate::format::source_name(&name)) source=id>{body}</SystemDocument>
        }
    };
    let status = ViewFn::from(move || move || match answer.get() {
        None => view! { <LoadingMessage text=Signal::derive(|| t("value.loading")) /> }.into_any(),
        Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
        Some(Ok(_)) => ().into_any(),
    });
    view! {
        <SourcesSection title=Signal::derive(|| t("system.sources")) status=status>
            <For each=ids key=|source| source.clone() children=panel />
        </SourcesSection>
    }
}

#[component]
fn Measurements() -> impl IntoView {
    let measurements = Memo::new(move |_| crate::status::measurements());
    let rows = Kind::ALL.into_iter().map(|kind| {
        let state = Memo::new(move |_| measurements.with(|measurements| {
            match measurements.as_ref().map(|values| values.get(kind.key())) {
                Some(Some(Reading::Value { .. })) => ("available", "value.available"),
                Some(Some(Reading::Unreadable { .. })) => ("unreadable", "value.unreadable_short"),
                Some(_) => ("unavailable", "value.not_available_short"),
                None => ("unknown", "value.unknown"),
            }
        }));
        MeasurementAvailability {
            key: kind.key(), label_key: kind.key().to_owned(),
            name: Signal::derive(move || crate::format::reading_name(kind)),
            text: Signal::derive(move || t(state.get().1)),
            availability: Some(Signal::derive(move || state.get().0)),
        }
    }).collect();
    view! {
        <SystemDocument title=Signal::derive(|| t("overview.values")) document="measurements">
            <AvailabilityList scope=MeasurementScope::System measurements=rows />
        </SystemDocument>
    }
}

#[component]
pub fn SystemPage() -> impl IntoView {
    let recorder = ui_kit::live::watch(|| { let _ = crate::status::round(); }, |initial| {
        get::<RecorderInfo>(if initial { "/api/recorder" } else { "/api/recorder?renew=false" })
    });
    view! {
        <SystemFrame>
            <SystemFacts>
                <Device />
                <RecorderPanel reading=Signal::derive(move || recorder.get().map(|result| result.map(recorder_reading)))
                    show_error=Callback::new(|failure| view! { <ErrorBox failure=failure /> }.into_any()) />
                <Measurements />
            </SystemFacts>
            <Sources />
        </SystemFrame>
    }
}
