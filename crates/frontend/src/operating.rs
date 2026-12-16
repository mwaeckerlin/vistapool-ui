//! The operating settings, saved as the user edits them.

use crate::state::{Failure, generation, get, is_current, post, t};
use crate::widgets::{ErrorBox, Help};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;
use std::collections::BTreeMap;
use ui_kit::operating::{Drafts, OperatingField, OperatingFieldRow, SettingsForm, acknowledge_drafts, drafts_of, operating_changes};
pub use ui_kit::operating::OperatingAnswer;

#[component]
fn FieldRow(
    field: OperatingField,
    operating: RwSignal<Option<OperatingAnswer>>,
    editable: bool,
    drafts: RwSignal<Drafts>,
    errors: RwSignal<BTreeMap<String, Failure>>,
) -> impl IntoView {
    let name = StoredValue::new(field.name.clone());
    let initial = field.clone();
    let applied = Signal::derive(move || operating.with(|answer| answer.as_ref()
        .and_then(|answer| answer.fields.iter().find(|field| field.name == initial.name)).cloned().unwrap_or_else(|| initial.clone())));
    let invalid = Signal::derive(move || errors.with(|errors| errors.contains_key(&name.get_value())));
    let error = ViewFn::from(move || (move || errors.with(|errors| errors.get(&name.get_value()).cloned())
        .map(|failure| view! { <ErrorBox failure=failure /> })).into_any());
    let help = Callback::new(|(text_key, label, caption)| view! {
        <Help text_key=text_key name=label caption=Some(caption) />
    }.into_any());
    view! { <OperatingFieldRow name=field.name applied=applied editable=editable drafts=drafts invalid=invalid help=help error=error /> }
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
    let initial = RwSignal::new(None::<Result<OperatingAnswer, Failure>>);
    let operating = RwSignal::new(None::<OperatingAnswer>);
    let drafts = RwSignal::new(Drafts::new());
    let errors = RwSignal::new(BTreeMap::<String, Failure>::new());
    let edits = RwSignal::new(0u32);
    let busy = RwSignal::new(false);
    let saved = RwSignal::new(false);
    let started = generation();
    spawn_local(async move {
        let result = get::<OperatingAnswer>("/api/operating").await;
        if !is_current(started) || initial.try_get_untracked().is_none() { return; }
        if let Ok(answer) = &result {
            drafts.set(drafts_of(&answer.fields));
            operating.set(Some(answer.clone()));
        }
        initial.set(Some(result));
    });

    let changes = move || operating.with(|answer| match answer {
        Some(answer) if answer.enabled && answer.may_configure => drafts.with(|drafts| operating_changes(&answer.fields, drafts)),
        _ => BTreeMap::new(),
    });
    let dirty = Signal::derive(move || !changes().is_empty());
    let retry = Trigger::new();
    let save = move || {
        if busy.try_get_untracked() != Some(false) { return; }
        let changes = untrack(changes);
        if changes.is_empty() { return; }
        let sent = drafts.get_untracked();
        let revision = edits.get_untracked();
        busy.set(true);
        saved.set(false);
        errors.set(BTreeMap::new());
        let started = generation();
        spawn_local(async move {
            let mut accepted = None;
            let mut refusals = BTreeMap::new();
            // Each response contains all fields. Submit sequentially so an older full response
            // cannot overwrite a later save, and retain any draft edited while the request ran.
            for (name, value) in changes {
                if !is_current(started) || busy.try_get_untracked().is_none() { return; }
                if drafts.with_untracked(|current| current.get(&name) != sent.get(&name)) { continue; }
                match post::<OperatingAnswer>("/api/operating", &json!({ "name": name, "value": value })).await {
                    Ok(answer) => accepted = Some(answer),
                    Err(failure) => { refusals.insert(name, failure); }
                }
            }
            if !is_current(started) || busy.try_get_untracked().is_none() { return; }
            if let Some(answer) = accepted {
                let accepted: Vec<_> = answer.fields.iter().filter(|field| !refusals.contains_key(&field.name)).cloned().collect();
                drafts.update(|current| acknowledge_drafts(current, &sent, &accepted));
                operating.set(Some(answer));
            }
            refusals.retain(|name, _| drafts.with_untracked(|drafts| drafts.get(name) == sent.get(name)));
            saved.set(refusals.is_empty() && !dirty.get_untracked());
            errors.set(refusals);
            busy.set(false);
            if edits.get_untracked() != revision { retry.notify(); }
        });
    };
    Effect::new(move |_| { retry.track(); untrack(save); });
    let edited = move |()| {
        edits.update(|n| *n += 1);
        if dirty.get_untracked() { saved.set(false); }
        errors.update(|errors| {
            let changes = untrack(changes);
            errors.retain(|name, _| changes.contains_key(name));
        });
    };

    let body = move || match initial.get() {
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
                                <div class="operating-fields">{members.into_iter().map(|field| view! { <FieldRow field=field editable=editable operating=operating drafts=drafts errors=errors /> }).collect_view()}</div>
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
            <SettingsForm dirty=dirty saved=saved.into() on_edit=Callback::new(edited)
                on_save=Callback::new(move |()| save())>
                <fieldset class="settings-draft">
                    <div class="service-settings">{body}</div>
                </fieldset>
            </SettingsForm>
        </section>
    }
}
