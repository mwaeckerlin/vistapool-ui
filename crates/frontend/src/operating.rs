//! The settings dialog: the operating settings with the value in effect and its source, each
//! changeable and resettable to its variable.

use crate::state::{Failure, get, post, t, tf, url};
use crate::widgets::{ErrorBox, Help};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Deserialize;
use serde_json::{Value, json};
use ui_kit::editors::FormRow;
use ui_kit::help::HelpCaption;

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct OperatingField {
    pub name: String,
    pub default: String,
    pub variable: Option<String>,
    pub value: String,
    pub source: String,
    /// `{"duration": …}`, `{"retention": …}`, `{"limit": …}` or `{"count": …}`.
    #[serde(default)]
    pub kind: Value,
}

impl OperatingField {
    /// Whether an empty field means no limit: a retention and a time limit.
    fn empty_is_unlimited(&self) -> bool {
        self.kind.get("retention").is_some() || self.kind.get("limit").is_some()
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct OperatingAnswer {
    pub enabled: bool,
    pub reason: Option<String>,
    pub may_configure: bool,
    pub fields: Vec<OperatingField>,
}

/// A value as the dialog shows it: an empty retention is «unbefristet».
pub fn shown(value: &str) -> String {
    if value.trim().is_empty() { t("operating.unlimited") } else { value.to_owned() }
}

#[component]
fn FieldRow(field: OperatingField, editable: bool, answer: RwSignal<Option<Result<OperatingAnswer, Failure>>>) -> impl IntoView {
    let draft = RwSignal::new(field.value.clone());
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<Failure>);
    let name = field.name.clone();
    let send = move |value: Value| {
        let name = name.clone();
        busy.set(true);
        failure.set(None);
        spawn_local(async move {
            let result = post::<OperatingAnswer>("/api/operating", &json!({ "name": name, "value": value })).await;
            let _ = busy.try_set(false);
            match result {
                Ok(next) => {
                    let _ = answer.try_set(Some(Ok(next)));
                }
                Err(error) => {
                    let _ = failure.try_set(Some(error));
                }
            }
        });
    };
    let save = {
        let send = send.clone();
        move |ev: leptos::ev::SubmitEvent| {
            ev.prevent_default();
            send(Value::String(draft.get_untracked()));
        }
    };
    let reset = move |_| send(Value::Null);
    let input_id = format!("operating-{}", field.name);
    let source = t(&format!("operating.source_{}", field.source));
    let from_dialog = field.source == "dialog";
    // a reset lets the variable apply, or the default where no variable is set
    let reset_label = t(if field.variable.is_some() { "operating.reset" } else { "operating.reset_default" });
    // beside a value of the dialog, the value that applies after a reset
    let fallback = from_dialog.then(|| match &field.variable {
        Some(variable) => format!(" · {}", tf("operating.variable_is", &[("value", shown(variable))])),
        None => format!(" · {}", tf("operating.default_is", &[("value", shown(&field.default))])),
    });
    // an empty field means no limit where the setting allows it; elsewhere the hint is the value in effect
    let placeholder = if field.empty_is_unlimited() { t("operating.unlimited") } else { shown(&field.value) };
    let label_key = format!("operating.{}", field.name);
    let label = Signal::derive(move || t(&label_key));
    let help_key = format!("help.operating.{}", field.name);
    let help = Callback::new(move |caption: HelpCaption| view! { <Help text_key=help_key.clone() name=label caption=Some(caption) /> }.into_any());
    // the value in effect is no change: Save waits until the field differs from it
    let in_effect = field.value.trim().to_owned();
    let unchanged = move || draft.with(|d| d.trim() == in_effect);
    let variable = field.name.clone();
    let after = move || {
        view! {
            {editable.then(|| view! {
                // every field has an equal button: each saves its own field, none outranks the others
                <button type="submit" class="save" disabled={
                    let unchanged = unchanged.clone();
                    move || busy.get() || unchanged()
                }>{t("operating.save")}</button>
                {from_dialog.then(|| view! { <button type="button" class="reset" disabled=move || busy.get() on:click=reset.clone()>{reset_label.clone()}</button> })}
            })}
            <p class="source"><code>{variable.clone()}</code>" · "<span data-field="source">{source.clone()}</span>{fallback.clone()}</p>
            {move || failure.get().map(|f| view! { <ErrorBox failure=f /> })}
        }
    };
    // the children of the form row are drawn by a closure, which takes its own copies
    let name = field.name.clone();
    let input_name = field.name.clone();
    let control = input_id.clone();
    view! {
        <form class="operating-field" data-setting=field.name.clone() data-source=field.source.clone() on:submit=save>
            <FormRow label=label control=control help=Some(help) after=after field=name>
                <input id=input_id.clone() name=input_name.clone() placeholder=placeholder.clone() disabled=!editable prop:value=move || draft.get() on:input=move |ev| draft.set(event_target_value(&ev)) />
            </FormRow>
        </form>
    }
}

/// The groups of the settings page with the variables of their fields, in the order of the page.
const GROUPS: [(&str, &[&str]); 5] = [
    ("operating.group_recording", &["RECORDER_INTERVAL", "RECORDER_KEEPALIVE"]),
    ("operating.group_retention", &["RECORDER_RAW_RETENTION", "RECORDER_AGGREGATE_RETENTION", "CHANGES_RETENTION"]),
    ("operating.group_charts", &["HISTORY_MAX_POINTS"]),
    ("operating.group_device", &["VISTAPOOL_TIMEOUT"]),
    ("operating.group_sessions", &["SESSION_IDLE_TIMEOUT", "SESSION_MAX_AGE"]),
];

/// The fields of the service in their groups; a field of no group stands in a last group of its
/// own, so a setting the service adds is never left out. Empty groups are dropped.
fn grouped(mut rest: Vec<OperatingField>) -> Vec<(&'static str, Vec<OperatingField>)> {
    let mut groups: Vec<(&'static str, Vec<OperatingField>)> = GROUPS
        .iter()
        .map(|(key, names)| {
            let members = names.iter().filter_map(|name| rest.iter().position(|f| f.name == *name).map(|i| rest.remove(i))).collect();
            (*key, members)
        })
        .collect();
    groups.push(("operating.group_other", rest));
    groups.retain(|(_, members)| !members.is_empty());
    groups
}

#[component]
pub fn OperatingPage() -> impl IntoView {
    let answer = RwSignal::new(None::<Result<OperatingAnswer, Failure>>);
    spawn_local(async move {
        let result = get::<OperatingAnswer>("/api/operating").await;
        let _ = answer.try_set(Some(result));
    });
    let body = move || match answer.get() {
        None => view! { <p class="message info" role="status">{t("value.loading")}</p> }.into_any(),
        Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
        Some(Ok(a)) => {
            let note = match (&a.reason, a.may_configure) {
                (Some(reason), _) => Some(view! { <p class="message info" data-operating="off" data-reason=reason.clone()>{t(&format!("operating.off_{reason}"))}</p> }.into_any()),
                (None, false) => Some(view! { <p class="message info" data-operating="read_only" data-reason="forbidden">{t("operating.forbidden")}</p> }.into_any()),
                (None, true) => None,
            };
            let editable = a.enabled && a.may_configure;
            // with the dialog off, its fields are hidden and only the variables apply
            let fields = a.enabled.then(|| {
                grouped(a.fields.clone())
                    .into_iter()
                    .map(|(key, members)| {
                        let heading = format!("operating-{}", key.trim_start_matches("operating."));
                        view! {
                            <section class="operating-group" aria-labelledby=heading.clone()>
                                <h2 id=heading.clone()>{t(key)}</h2>
                                <div class="operating-fields">{members.into_iter().map(|field| view! { <FieldRow field=field editable=editable answer=answer /> }).collect_view()}</div>
                            </section>
                        }
                    })
                    .collect_view()
            });
            view! {
                {note}
                <div class="operating" data-operating=if a.enabled { "on" } else { "off" }>{fields}</div>
            }
            .into_any()
        }
    };
    view! {
        <section class="operating-page">
            <h1>{move || t("operating.title")}</h1>
            <p>{move || t("operating.intro")}</p>
            {body}
            <p><a href=url("changes")>{move || t("operating.changes")}</a></p>
        </section>
    }
}
