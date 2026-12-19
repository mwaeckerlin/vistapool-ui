//! The operating settings, saved as the user edits them.

use crate::state::{Failure, generation, get, is_current, post, t};
use crate::widgets::{ErrorBox, Help};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;
use std::collections::BTreeMap;
use ui_kit::operating::{Drafts, OperatingFields, SettingsDraft, SettingsForm, SettingsFrame, acknowledge_drafts, drafts_of, operating_changes};
use ui_kit::pages::LoadingMessage;
pub use ui_kit::operating::OperatingAnswer;

/// The groups of the settings page with the variables of their fields, in the order of the page.
const GROUPS: [(&str, &[&str]); 5] = [
    ("operating.group_recording", &["RECORDER_INTERVAL", "RECORDER_KEEPALIVE"]),
    ("operating.group_retention", &["RECORDER_RAW_RETENTION", "RECORDER_AGGREGATE_RETENTION", "CHANGES_RETENTION"]),
    ("operating.group_charts", &["HISTORY_MAX_POINTS"]),
    ("operating.group_device", &["VISTAPOOL_TIMEOUT"]),
    ("operating.group_sessions", &["SESSION_IDLE_TIMEOUT", "SESSION_MAX_AGE"]),
];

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

    let applied = Callback::new(move |name: String| operating.with(|answer| answer.as_ref()
        .and_then(|answer| answer.fields.iter().find(|field| field.name == name)).cloned()));
    let help = Callback::new(|(text_key, label, caption)| view! {
        <Help text_key=text_key name=label caption=Some(caption) />
    }.into_any());
    let show_error = Callback::new(|failure| view! { <ErrorBox failure=failure /> }.into_any());
    let body = move || match initial.get() {
        None => view! { <LoadingMessage text=Signal::derive(|| t("value.loading")) /> }.into_any(),
        Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
        Some(Ok(answer)) => view! {
            <OperatingFields answer=answer groups=&GROUPS applied=applied drafts=drafts errors=errors help=help show_error=show_error />
        }.into_any(),
    };
    view! {
        <SettingsFrame>
            <SettingsForm dirty=dirty saved=saved.into() on_edit=Callback::new(edited)
                on_save=Callback::new(move |()| save())>
                <SettingsDraft service=ViewFn::from(move || view! { {body} }) />
            </SettingsForm>
        </SettingsFrame>
    }
}
