//! The page «Steuerung»: the values of the optional sources, the Modbus gateway and the cloud,
//! and the editor of every point a source can write. A write asks for confirmation, is read back,
//! and names what the controller reports.

use crate::format::{date_time, failure_text, point_name, point_text, source_name};
use crate::state::{ErrorBody, Failure, get, post, t, tf};
use crate::widgets::ErrorBox;
use leptos::prelude::*;
use leptos::task::spawn_local;
use readings::points::{FILTRATION_MODES, POINTS, Point, PointKind, Refusal, same_value, validate};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use ui_kit::editors::{ChoiceField, NumberField, SwitchField};
use ui_kit::popover::Popover;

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
#[component]
fn PointEditor(source: String, point: &'static Point, current: RwSignal<Value>) -> impl IntoView {
    let draft = RwSignal::new(draft_of(point, &current.get_untracked()));
    let pending = RwSignal::new(None::<Value>);
    let refusal = RwSignal::new(None::<Refusal>);
    let busy = RwSignal::new(false);
    let outcome = RwSignal::new(None::<Result<WriteAnswer, Failure>>);
    let save_button = NodeRef::<leptos::html::Button>::new();
    let open = Signal::derive(move || refusal.get().is_some() || pending.get().is_some() || busy.get() || outcome.get().is_some());
    let closable = Signal::derive(move || pending.get().is_none() && !busy.get());
    let dismiss = Callback::new(move |_: ()| {
        if pending.get_untracked().is_some() {
            pending.set(None);
        } else if !busy.get_untracked() {
            refusal.set(None);
            outcome.set(None);
        }
    });
    let unchanged = move || same_value(point, &value_of(point, &draft.get()), &current.get());
    let save = move |_| {
        outcome.set(None);
        match validate(point, &value_of(point, &draft.get_untracked())) {
            Ok(valid) => {
                refusal.set(None);
                pending.set(Some(valid));
            }
            Err(r) => {
                pending.set(None);
                refusal.set(Some(r));
            }
        }
    };
    // a stored value keeps the closure `Copy`, as the popover draws its buttons anew
    let target = StoredValue::new(source.clone());
    let confirm = move |_| {
        let Some(value) = pending.get_untracked() else { return };
        pending.set(None);
        busy.set(true);
        let path = format!("/api/sources/{}/points/{}", target.get_value(), point.key);
        spawn_local(async move {
            let result = post::<WriteAnswer>(&path, &json!({ "value": value })).await;
            if let Ok(answer) = &result {
                if let Some(reading) = &answer.reading {
                    let _ = current.try_set(reading.clone());
                    let _ = draft.try_set(draft_of(point, reading));
                }
            }
            let _ = outcome.try_set(Some(result));
            let _ = busy.try_set(false);
        });
    };
    let field_id = format!("edit-{source}-{}", point.key);
    let label = Signal::derive(move || point_name(point.key));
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
        // ui-kit has no field for a time of day: the browser's own field, in the style of the kit
        PointKind::Time => view! {
            <input id=field_id.clone() class="time" type="time" aria-label=move || label.get() prop:value=move || draft.get() on:input=move |ev| { refusal.set(None); draft.set(event_target_value(&ev)) } />
        }
        .into_any(),
        PointKind::Number { unit, .. } => view! { <NumberField id=field_id.clone() label=label draft=draft unit=unit.unwrap_or_default().to_owned() on_edit=edited /> }.into_any(),
    };
    let outcome_view = move |result: Result<WriteAnswer, Failure>| match result {
        Ok(answer) => {
            let shown = answer.reading.as_ref().map(|v| point_text(point, v)).unwrap_or_default();
            let (class, text) = match (answer.outcome.as_str(), &answer.readback_error) {
                ("confirmed", _) => ("message success", tf("edit.confirmed", &[("value", shown)])),
                ("differs", _) => ("message warning", tf("edit.differs", &[("value", shown)])),
                (_, Some(error)) => ("message warning", tf("edit.readback_failed", &[("reason", failure_text(&Failure::from(error.clone())))])),
                _ => ("message warning", t("edit.readback_failed_plain")),
            };
            let missing = answer.change_log_failed.then(|| view! { <p class="message warning" role="status">{t("edit.change_log_failed")}</p> });
            view! { <p class=class role="status">{text}</p> {missing} }.into_any()
        }
        Err(failure) => view! { <ErrorBox failure=failure /> }.into_any(),
    };
    view! {
        <div class="editor">
            {control}
            <button type="button" class="save" node_ref=save_button on:click=save disabled=move || busy.get() || unchanged()>{move || t("edit.save")}</button>
            <Popover anchor=save_button open=open on_dismiss=dismiss label=label closable=closable>
                {move || refusal.get().map(|r| view! { <p class="message error" role="alert">{refusal_text(&r)}</p> })}
                {move || {
                    pending.get().map(|value| {
                        let question = tf("edit.confirm_question", &[("name", point_name(point.key)), ("from", point_text(point, &current.get())), ("to", point_text(point, &value))]);
                        view! {
                            <div class="confirm" role="alertdialog" aria-label=question.clone()>
                                <p>{question.clone()}</p>
                                <button type="button" class="primary" data-popover-focus="true" on:click=confirm>{t("edit.confirm")}</button>
                                <button type="button" on:click=move |_| pending.set(None)>{t("edit.cancel")}</button>
                            </div>
                        }
                    })
                }}
                {move || busy.get().then(|| view! { <p class="message info" role="status">{t("edit.writing")}</p> })}
                {move || outcome.get().map(outcome_view)}
            </Popover>
        </div>
    }
}

/// The values of one source that is on, a row per point it gives.
#[component]
fn SourceTable(source: SourceView) -> impl IntoView {
    let values = source.values.clone().unwrap_or_default();
    let rows = POINTS
        .iter()
        .filter(|p| values.get(p.key).is_some_and(|value| !value.is_null() || source.writable.iter().any(|key| key == p.key)))
        .map(|point| {
            let current = RwSignal::new(values[point.key].clone());
            let editable = source.writable.iter().any(|k| k == point.key);
            let id = source.id.clone();
            view! {
                <tr data-point=point.key>
                    <th scope="row">{move || point_name(point.key)}</th>
                    <td class="value">{move || point_text(point, &current.get())}</td>
                    <td class="edit">{editable.then(|| view! { <PointEditor source=id.clone() point=point current=current /> })}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <div class="scroll">
            <table class="points">
                <colgroup>
                    <col class="col-point" />
                    <col class="col-value" />
                    <col class="col-edit" />
                </colgroup>
                <thead>
                    <tr>
                        <th scope="col">{move || t("control.point")}</th>
                        <th scope="col">{move || t("control.value")}</th>
                        <th scope="col">{move || t("control.change")}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

#[component]
pub fn ControlPage() -> impl IntoView {
    let answer = RwSignal::new(None::<Result<SourcesAnswer, Failure>>);
    let load = move || {
        spawn_local(async move {
            let result = get::<SourcesAnswer>("/api/sources").await;
            let _ = answer.try_set(Some(result));
        });
    };
    load();
    let body = move || match answer.get() {
        None => view! { <p class="message info" role="status">{t("value.loading")}</p> }.into_any(),
        Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
        Some(Ok(a)) => a
            .sources
            .into_iter()
            .map(|source| {
                let id = source.id.clone();
                let heading = format!("source-{id}");
                let content = if !source.enabled {
                    view! { <p class="message info" data-source-state="off">{t(&format!("control.off_{id}"))}</p> }.into_any()
                } else {
                    let (state, text) = source_state(&source);
                    view! {
                        <p class=format!("message {state}") data-source-state=state>{text}</p>
                        <SourceTable source=source />
                    }
                    .into_any()
                };
                let labelled_by = heading.clone();
                let name = source_name(&id);
                view! {
                    <section class="source" data-source=id aria-labelledby=labelled_by>
                        <h2 id=heading>{name}</h2>
                        {content}
                    </section>
                }
            })
            .collect_view()
            .into_any(),
    };
    view! {
        <section class="control-page">
            <h1>{move || t("control.title")}</h1>
            <p>{move || t("control.intro")}</p>
            <button type="button" class="refresh" on:click=move |_| load()>{move || t("control.refresh")}</button>
            {body}
        </section>
    }
}
