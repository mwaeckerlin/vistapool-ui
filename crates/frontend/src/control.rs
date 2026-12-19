//! The page «Steuerung»: the values of the optional sources, the Modbus gateway and the cloud,
//! and the editor of every point a source can write. A write asks for confirmation, is read back,
//! and names what the controller reports.

use crate::format::{date_time, failure_text, point_label_key, point_text, source_name, source_point_name};
use crate::state::{ErrorBody, Failure, get, post, t, tf};
use crate::widgets::ErrorBox;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::NavigateOptions;
use leptos_router::components::Redirect;
use readings::points::{FILTRATION_MODES, POINTS, Point, PointKind, Refusal, same_value, validate};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use ui_kit::control::{ControlFrame, ControlValueRow, SourceSection};
use ui_kit::editors::{ChoiceField, NumberField, SwitchField, TimeField, WriteEditor, WriteFlow, write_feedback_needs_dismissal};
use ui_kit::pages::{LoadingMessage, ValueTable};
use ui_kit::feedback::{ReadBack, WriteReadBack};

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct SourceView {
    pub id: String,
    pub enabled: bool,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub values: Option<BTreeMap<String, Value>>,
    #[serde(default)]
    pub read_at: Option<f64>,
    #[serde(default)]
    pub error: Option<ErrorBody>,
    #[serde(default)]
    pub error_since: Option<f64>,
    #[serde(default)]
    pub reachable: Option<bool>,
    #[serde(default)]
    pub poll_errors: BTreeMap<String, u64>,
    #[serde(default)]
    pub writable: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct SourcesAnswer {
    pub sources: Vec<SourceView>,
}

pub fn source_updates() -> RwSignal<Option<Result<SourcesAnswer, Failure>>> {
    ui_kit::live::watch(|| { let _ = crate::status::sources_round(); }, |initial| {
        get(if initial { "/api/sources" } else { "/api/sources?renew=false" })
    })
}

pub fn last_sources(answer: RwSignal<Option<Result<SourcesAnswer, Failure>>>) -> Memo<Vec<SourceView>> {
    Memo::new(move |previous: Option<&Vec<SourceView>>| match answer.get() {
        Some(Ok(answer)) => answer.sources,
        _ => previous.cloned().unwrap_or_default(),
    })
}

pub fn source_snapshot(id: String, sources: Memo<Vec<SourceView>>) -> Memo<Option<SourceView>> {
    Memo::new(move |_| sources.with(|sources| sources.iter().find(|source| source.id == id).cloned()))
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct WriteAnswer {
    reading: Option<Value>,
    readback_error: Option<ErrorBody>,
    outcome: String,
    #[serde(default)]
    change_log_failed: bool,
}

/// The sentence of the state of a source: read last at, failing since, or not read yet.
pub fn source_state(source: &SourceView) -> (&'static str, String) {
    match (&source.error, source.read_at) {
        (Some(error), _) => {
            let since = source.error_since.map(date_time).unwrap_or_default();
            ("error", tf("control.state_failed", &[("reason", failure_text(&Failure::from(error.clone()))), ("since", since)]))
        }
        (None, Some(at)) => ("success", tf("control.state_read", &[("time", date_time(at))])),
        (None, None) => ("info", t("control.state_unread")),
    }
}

fn refusal_text(refusal: &Refusal) -> String {
    match refusal {
        Refusal::ReadOnly => t("refusal.read_only"),
        Refusal::WrongType => t("refusal.wrong_type"),
        Refusal::BelowMinimum { min } => tf("refusal.below_minimum", &[("min", min.clone())]),
        Refusal::AboveMaximum { max } => tf("refusal.above_maximum", &[("max", max.clone())]),
        Refusal::NotAMode => t("refusal.not_a_mode"),
        Refusal::NotATime => t("refusal.not_a_time"),
    }
}

/// The text of a value in its field: a number as typed, a time as HH:MM.
fn draft_of(point: &Point, value: &Value) -> String {
    match point.kind {
        PointKind::Number { decimals, .. } => value.as_f64().map(|v| format!("{v:.decimals$}")).unwrap_or_default(),
        PointKind::Time => value.as_i64().map(|s| format!("{:02}:{:02}", s / 3600, s % 3600 / 60)).unwrap_or_default(),
        PointKind::Mode => value.as_i64().map(|m| m.to_string()).unwrap_or_default(),
        PointKind::Switch => value.as_bool().unwrap_or(false).to_string(),
    }
}

/// The JSON value of a field: a number with either decimal mark, a time of HH:MM, a mode, a switch.
fn value_of(point: &Point, draft: &str) -> Value {
    match point.kind {
        PointKind::Number { .. } => i18n_number(draft).map(Value::from).unwrap_or_else(|| Value::String(draft.to_owned())),
        PointKind::Time => draft
            .split_once(':')
            .and_then(|(h, m)| Some(h.trim().parse::<i64>().ok()? * 3600 + m.trim().parse::<i64>().ok()? * 60))
            .map(Value::from)
            .unwrap_or_else(|| Value::String(draft.to_owned())),
        PointKind::Mode => draft.parse::<i64>().map(Value::from).unwrap_or(Value::Null),
        PointKind::Switch => Value::Bool(draft == "true"),
    }
}

/// A number with a decimal point or comma.
fn i18n_number(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").replace('−', "-").parse::<f64>().ok().filter(|n| n.is_finite())
}

/// The field, the button «Speichern» and the popover that confirms, writes and names the outcome.
fn point_editor(source: String, point: &'static Point, current: RwSignal<Value>, engaged: RwSignal<bool>) -> AnyView {
    let draft = RwSignal::new(draft_of(point, &current.get_untracked()));
    Effect::new(move |previous: Option<String>| {
        let value = draft_of(point, &current.get());
        if previous.is_some_and(|old| draft.get_untracked() == old) {
            draft.set(value.clone());
        }
        value
    });
    let flow = WriteFlow::<Refusal, Result<WriteAnswer, Failure>>::default();
    let refusal = flow.refusal;
    let outcome = flow.outcome;
    let unchanged = Signal::derive(move || same_value(point, &value_of(point, &draft.get()), &current.get()));
    let save = Callback::new(move |_: ()| {
        flow.prepare(|| validate(point, &value_of(point, &draft.get_untracked())));
    });
    // a stored value keeps the closure `Copy`, as the popover draws its buttons anew
    let target = StoredValue::new(source.clone());
    let confirm = Callback::new(move |_: ()| {
        let Some(value) = flow.begin() else { return };
        let submitted = draft.get_untracked();
        let path = format!("/api/sources/{}/points/{}", target.get_value(), point.key);
        spawn_local(async move {
            let result = post::<WriteAnswer>(&path, &json!({ "value": value })).await;
            if let Ok(answer) = &result {
                if let Some(reading) = &answer.reading {
                    let _ = current.try_set(reading.clone());
                    if draft.try_get_untracked() == Some(submitted) {
                        let _ = draft.try_set(draft_of(point, reading));
                    }
                }
            }
            flow.finish(result);
        });
    });
    let field_id = format!("edit-{source}-{}", point.key);
    let label = Signal::derive(move || source_point_name(&target.get_value(), point.key));
    // a change of the field ends the refusal of the earlier value
    let edited = Callback::new(move |_: ()| refusal.set(None));
    let control = match point.kind {
        PointKind::Switch => {
            // the switch of ui-kit holds a flag; the draft keeps it as text like every other field
            let checked = RwSignal::new(draft.get_untracked() == "true");
            Effect::new(move |_| draft.set(checked.get().to_string()));
            Effect::new(move |_| {
                let on = draft.get() == "true";
                if checked.get_untracked() != on {
                    checked.set(on);
                }
            });
            let text = Signal::derive(move || t(if checked.get() { "value.on" } else { "value.off" }));
            view! { <SwitchField id=field_id.clone() label=label checked=checked text=text on_edit=edited /> }.into_any()
        }
        PointKind::Mode => {
            let modes: Vec<(String, Signal<String>)> = FILTRATION_MODES
                .iter()
                .copied()
                .filter(|(m, _)| source == "modbus" || *m != 13)
                .map(|(m, name)| (m.to_string(), Signal::derive(move || t(&format!("mode.{name}")))))
                .collect();
            view! { <ChoiceField id=field_id.clone() label=label draft=draft options=modes on_edit=edited /> }.into_any()
        }
        PointKind::Time => view! { <TimeField id=field_id.clone() label=label draft=draft on_edit=edited /> }.into_any(),
        PointKind::Number { unit, .. } => view! { <NumberField id=field_id.clone() label=label draft=draft unit=unit.unwrap_or_default().to_owned() on_edit=edited /> }.into_any(),
    };
    let outcome_view = move |result: Result<WriteAnswer, Failure>| match result {
        Ok(answer) => {
            let shown = answer.reading.as_ref().map(|v| point_text(point, v)).unwrap_or_default();
            let readback = match (answer.outcome.as_str(), &answer.readback_error) {
                ("confirmed", _) => ReadBack::Confirmed(shown),
                ("differs", _) => ReadBack::Differs(shown),
                (_, error) => ReadBack::Failed(error.as_ref().map(|error| failure_text(&Failure::from(error.clone())))),
            };
            let audit = answer.change_log_failed.then(|| t("edit.change_log_failed"));
            view! { <WriteReadBack result=readback audit=audit /> }.into_any()
        }
        Err(failure) => view! { <ErrorBox failure=failure /> }.into_any(),
    };
    let question = flow.question(label, move || point_text(point, &current.get()), move |value| point_text(point, value));
    let explicit_dismiss = write_feedback_needs_dismissal(refusal, outcome, |result| match result {
        Err(_) => true,
        Ok(answer) => answer.outcome != "confirmed" || answer.reading.is_none() || answer.change_log_failed,
    });
    view! {
        <WriteEditor
            field_id=field_id label=label question=question busy=flow.busy.into() unchanged=unchanged
            feedback_visible=flow.feedback_visible() explicit_dismiss=explicit_dismiss engaged=Some(engaged)
            on_save=save on_confirm=confirm on_cancel=Callback::new(move |_: ()| flow.cancel())
            on_dismiss_feedback=Callback::new(move |_: ()| flow.dismiss())
            feedback=flow.feedback(refusal_text, outcome_view)
        >
            {control}
        </WriteEditor>
    }.into_any()
}

/// The values of one source that is on, a row per point it gives.
fn source_table(id: String, source: Memo<Option<SourceView>>) -> impl IntoView {
    let rows = move || source.with(|source| {
        let Some(source) = source.as_ref() else { return Vec::new() };
        let Some(values) = source.values.as_ref() else { return Vec::new() };
        POINTS.iter().filter_map(|point| {
            let editable = source.writable.iter().any(|key| key == point.key);
            values.get(point.key).filter(|value| !value.is_null() || editable).map(|_| (point, editable))
        }).collect::<Vec<_>>()
    });
    let row = move |(point, editable): (&'static Point, bool)| {
        let label_key = point_label_key(&id, point.key);
        let source_name = StoredValue::new(id.clone());
        let label = Signal::derive(move || source_point_name(&source_name.get_value(), point.key));
        let value = Memo::new(move |_| source.with(|snapshot| snapshot.as_ref()?.values.as_ref()?.get(point.key).cloned()).unwrap_or(Value::Null));
        let current = RwSignal::new(value.get_untracked());
        Effect::new(move |_| {
            let next = value.get();
            if current.get_untracked() != next {
                current.set(next);
            }
        });
        let text = Signal::derive(move || point_text(point, &current.get()));
        let edit_value = editable.then(|| Callback::new(move |engaged| point_editor(source_name.get_value(), point, current, engaged)));
        view! { <ControlValueRow point=point.key label_key=label_key label=label text=text edit_value=edit_value /> }
    };
    view! {
        <ValueTable columns=vec!["control.point", "control.value"] hidden=Signal::derive(move || rows().is_empty())>
            <For each=rows key=|(point, editable)| (point.key, *editable) children=row />
        </ValueTable>
    }
}

#[component]
pub fn ControlPage() -> impl IntoView {
    let answer = source_updates();
    let sources = last_sources(answer);
    let ids = Memo::new(move |_| sources.with(|sources| sources.iter().filter(|source| source.enabled).map(|source| source.id.clone()).collect::<Vec<_>>()));
    let source_panel = move |id: String| {
        let name = StoredValue::new(id.clone());
        let source = source_snapshot(id.clone(), sources);
        let title = Signal::derive(move || source_name(&name.get_value()));
        let status = Signal::derive(move || source.with(|snapshot| snapshot.as_ref().map(source_state)));
        view! {
            <SourceSection id=id title=title status=status>{source_table(name.get_value(), source)}</SourceSection>
        }
    };
    view! {
        <ControlFrame heading=Signal::derive(|| t("control.title"))>
            {move || match answer.get() {
                None => view! { <LoadingMessage text=Signal::derive(|| t("value.loading")) /> }.into_any(),
                Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
                Some(Ok(current)) if !current.sources.iter().any(|source| source.enabled) => view! {
                    <Redirect path="/system" options=NavigateOptions { replace: true, ..Default::default() } />
                }.into_any(),
                Some(Ok(_)) => ().into_any(),
            }}
            <For each=move || ids.get() key=|id| id.clone() children=source_panel />
        </ControlFrame>
    }
}
