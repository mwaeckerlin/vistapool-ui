//! The change log: every change of an operating setting, newest first, with its user.

use crate::format::{date_time, point_text, source_name, source_point_name};
use crate::state::{Change, ChangesAnswer, get, t, tf};
use crate::widgets::ErrorBox;
use leptos::attr::{any_attribute::IntoAnyAttribute, custom::custom_attribute};
use leptos::prelude::*;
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
        Some((source, point)) => format!("{} · {}", source_point_name(source, point.key), source_name(source)),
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

    // a link from the settings sets the filter through the address
    Effect::new(move |_| {
        setting.set(query.read().get("setting").unwrap_or_default());
        page.set(0);
    });
    let answer = ui_kit::live::request_latest(move || {
        let chosen = setting.get();
        let mut path = format!("/api/changes?page={}", page.get());
        if !chosen.is_empty() {
            path.push_str("&setting=");
            path.push_str(&String::from(js_sys::encode_uri_component(&chosen)));
        }
        async move { get::<ChangesAnswer>(&path).await }
    });

    let filter = move |a: &ChangesAnswer| {
        let mut options = vec![(String::new(), Signal::derive(|| t("changes.all_settings")))];
        options.extend(a.settings.iter().map(|name| {
            let value = name.clone();
            (value.clone(), Signal::derive(move || setting_label(&value)))
        }));
        view! {
            <ui_kit::pages::ChangeLogFilters>
                <ui_kit::pages::FilterSelect name="setting" label=Signal::derive(|| t("changes.filter_setting"))
                    value=setting options=options on_change=Callback::new(move |()| page.set(0)) />
            </ui_kit::pages::ChangeLogFilters>
        }
    };

    let body = ui_kit::pages::request_view(answer, "changes.loading",
        |failure| view! { <ErrorBox failure=failure /> }.into_any(),
        move |a| {
            if !a.active {
                return view! { <ui_kit::pages::InactiveChangeLog reason=a.reason /> }.into_any();
            }
            let rows = a
                .entries
                .iter()
                .map(|c| {
                    let id = c.setting.clone();
                    let name = setting_label(&id).into_any();
                    let change = change_text(c);
                    let time = date_time(c.at);
                    let user = change_user(c);
                    let attributes = vec![custom_attribute("data-setting", id.clone()).into_any_attr()];
                    view! {
                        <ui_kit::pages::TableRow attributes=attributes>
                            <ui_kit::pages::ChangeCells name=name id=id change=change time=time user=user />
                        </ui_kit::pages::TableRow>
                    }
                })
                .collect_view();
            let empty = a.entries.is_empty();
            view! {
                <ui_kit::pages::ChangeLogTable filters=filter(&a).into_any() page=page
                    current=a.page page_size=a.page_size total=a.total empty=empty columns=ui_kit::pages::change_log_columns(&[
                    ("col-setting", "changes.setting"),
                ])>
                    {rows}
                </ui_kit::pages::ChangeLogTable>
            }
            .into_any()
        },
    );

    view! {
        <ui_kit::pages::ChangeLogFrame heading=ui_kit::pages::change_log_heading(crate::widgets::page_help_links())>
            {body}
        </ui_kit::pages::ChangeLogFrame>
    }
}
