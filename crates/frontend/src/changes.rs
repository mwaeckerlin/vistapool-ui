//! The change log: every change of an operating setting, newest first, with its user.

use crate::format::{date_time, point_name, point_text, source_name};
use crate::state::{Change, ChangesAnswer, Failure, get, t, tf};
use crate::widgets::ErrorBox;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_query_map;

fn setting_text(value: Option<&serde_json::Value>) -> String {
    match value {
        Some(serde_json::Value::String(text)) if text.is_empty() => t("operating.unlimited"),
        Some(value) => i18n::plain_value(crate::state::lang(), value),
        None => t("changes.unknown_old"),
    }
}

/// The source and the point of a write to a source: `modbus.ph_high`.
fn written_point(setting: &str) -> Option<(&str, &'static readings::points::Point)> {
    let (source, key) = setting.split_once('.')?;
    Some((source, readings::points::point(key)?))
}

/// `old → new`; a write to a source names its points' values, and where the read-back did not
/// confirm it the value sent.
pub fn change_text(change: &Change) -> String {
    let Some((_, point)) = written_point(&change.setting) else {
        return format!("{} → {}", setting_text(change.old.as_ref()), setting_text(Some(&change.new)));
    };
    let old = change.old.as_ref().map(|v| point_text(point, v)).unwrap_or_else(|| t("changes.unknown_old"));
    let text = format!("{old} → {}", point_text(point, &change.new));
    match (change.outcome.as_deref(), &change.requested) {
        (Some("differs"), Some(requested)) => format!("{text} ({})", tf("changes.outcome_differs", &[("requested", point_text(point, requested))])),
        (Some("readback_failed"), _) => format!("{text} ({})", t("changes.outcome_readback_failed")),
        _ => text,
    }
}

/// The name of a changed setting: the label of an operating setting, or the point and its source.
pub fn setting_label(setting: &str) -> String {
    match written_point(setting) {
        Some((source, point)) => format!("{} · {}", point_name(point.key), source_name(source)),
        None => t(&format!("operating.{setting}")),
    }
}

/// The user of a change: the name of the sign-in, or «ohne Anmeldung».
pub fn change_user(change: &Change) -> String {
    change.username.clone().unwrap_or_else(|| t("changes.no_sign_in"))
}

#[component]
pub fn ChangesPage() -> impl IntoView {
    let query = use_query_map();
    let setting = RwSignal::new(String::new());
    let page = RwSignal::new(0i64);
    let answer = RwSignal::new(None::<Result<ChangesAnswer, Failure>>);
    let generation = RwSignal::new(0u32);

    // a link from the settings sets the filter through the address
    Effect::new(move |_| {
        setting.set(query.read().get("setting").unwrap_or_default());
        page.set(0);
    });
    Effect::new(move |_| {
        let chosen = setting.get();
        let text = if chosen.is_empty() { format!("page={}", page.get()) } else { format!("page={}&setting={chosen}", page.get()) };
        let current = generation.get_untracked() + 1;
        generation.set(current);
        spawn_local(async move {
            let result = get::<ChangesAnswer>(&format!("/api/changes?{text}")).await;
            // an older request that answers late does not replace the newer one
            if generation.get_untracked() == current {
                let _ = answer.try_set(Some(result));
            }
        });
    });

    let filter = move |a: &ChangesAnswer| {
        let options = a.settings.clone();
        view! {
            <div class="filters">
                <label>
                    <span>{t("changes.filter_setting")}</span>
                    <select
                        name="setting"
                        prop:value=move || setting.get()
                        on:change=move |ev| {
                            setting.set(event_target_value(&ev));
                            page.set(0);
                        }
                    >
                        <option value="">{t("changes.all_settings")}</option>
                        {options
                            .into_iter()
                            .map(|name| {
                                let label = setting_label(&name);
                                let value = name.clone();
                                view! { <option value=value selected=move || setting.get() == name>{label}</option> }
                            })
                            .collect_view()}
                    </select>
                </label>
            </div>
        }
    };

    let body = move || match answer.get() {
        None => view! { <p class="message info" role="status">{t("changes.loading")}</p> }.into_any(),
        Some(Err(failure)) => view! { <ErrorBox failure=failure /> }.into_any(),
        Some(Ok(a)) if !a.active => {
            let reason = a.reason.clone().unwrap_or_else(|| "no_database".into());
            view! { <p class="message info" data-changes="inactive" data-reason=reason.clone()>{t(&format!("changes.{reason}"))}</p> }.into_any()
        }
        Some(Ok(a)) => {
            let pages = ((a.total + a.page_size.max(1) - 1) / a.page_size.max(1)).max(1);
            let current = a.page;
            let rows = a
                .entries
                .iter()
                .map(|c| {
                    view! {
                        <tr data-setting=c.setting.clone()>
                            // a row stacked on a phone names its cells with `data-label` (style.css)
                            <td class="time" data-label=t("changes.time")>{date_time(c.at)}</td>
                            <th scope="row">{setting_label(&c.setting)}<span class="id">{c.setting.clone()}</span></th>
                            <td class="change">{change_text(c)}</td>
                            <td class="user" data-label=t("changes.user") data-signed-in=c.username.is_some().to_string()>{change_user(c)}</td>
                        </tr>
                    }
                })
                .collect_view();
            let empty = a.entries.is_empty();
            view! {
                {filter(&a)}
                {empty.then(|| view! { <p class="message info" data-changes="empty">{t("changes.empty")}</p> })}
                <div class="scroll">
                    <table class="changes" data-changes="active">
                        <colgroup>
                            <col class="col-time" />
                            <col class="col-setting" />
                            <col class="col-change" />
                            <col class="col-user" />
                        </colgroup>
                        <thead>
                            <tr>
                                <th scope="col">{t("changes.time")}</th>
                                <th scope="col">{t("changes.setting")}</th>
                                <th scope="col">{t("changes.change")}</th>
                                <th scope="col">{t("changes.user")}</th>
                            </tr>
                        </thead>
                        <tbody>{rows}</tbody>
                    </table>
                </div>
                <nav class="pages" aria-label=t("changes.title")>
                    <button type="button" disabled={current == 0} on:click=move |_| page.update(|p| *p = (*p - 1).max(0))>{t("changes.newer")}</button>
                    <span>{tf("changes.page", &[("page", (current + 1).to_string()), ("pages", pages.to_string()), ("total", a.total.to_string())])}</span>
                    <button type="button" disabled={current + 1 >= pages} on:click=move |_| page.update(|p| *p += 1)>{t("changes.older")}</button>
                </nav>
            }
            .into_any()
        }
    };

    view! {
        <section class="changes-page">
            <h1>{move || t("changes.title")}</h1>
            <p>{move || t("changes.intro")}</p>
            {body}
        </section>
    }
}
