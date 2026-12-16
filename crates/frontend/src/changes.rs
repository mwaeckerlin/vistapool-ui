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
        let mut options = vec![(String::new(), Signal::derive(|| t("changes.all_settings")))];
        options.extend(a.settings.iter().map(|name| {
            let value = name.clone();
            (value.clone(), Signal::derive(move || setting_label(&value)))
        }));
        view! {
            <div class="filters">
                <ui_kit::pages::FilterSelect name="setting" label=Signal::derive(|| t("changes.filter_setting"))
                    value=setting options=options on_change=Callback::new(move |()| page.set(0)) />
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
                <ui_kit::pages::ScrollTable kind=ui_kit::pages::ListKind::Changes columns=vec![
                    ("col-time", "changes.time"),
                    ("col-setting", "changes.setting"),
                    ("col-change", "changes.change"),
                    ("col-user", "changes.user"),
                ]>
                    {rows}
                </ui_kit::pages::ScrollTable>
                <ui_kit::pages::Pagination page=page current=current pages=pages
                    label=Signal::derive(|| t("changes.title"))
                    summary=Signal::derive(move || tf("changes.page", &[("page", (current + 1).to_string()), ("pages", pages.to_string()), ("total", a.total.to_string())]))
                    newer=Signal::derive(|| t("changes.newer")) older=Signal::derive(|| t("changes.older")) />
            }
            .into_any()
        }
    };

    let title = Signal::derive(|| t("changes.title"));
    view! {
        <section class="changes-page">
            <header class="with-help">
                <crate::widgets::Help text_key="changes.intro".to_owned() name=title
                    caption=Some(Callback::new(move |trigger| view! {
                        <h1 aria-label=move || title.get()>
                            {ui_kit::help::label_with_help(title, trigger)}
                        </h1>
                    }.into_any())) />
            </header>
            {body}
        </section>
    }
}
