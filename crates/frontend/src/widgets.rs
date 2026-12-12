//! The shared pieces of every page: the error message and the help of a name with the links of
//! its text. The help button and its popover come from ui-kit.

use crate::format::failure_text;
use crate::state::{Failure, t, url};
use leptos::prelude::*;
use std::sync::Arc;
use ui_kit::view::{Level, level};

/// A failed call: the sentence for the user, the technical detail below it.
#[component]
pub fn ErrorBox(failure: Failure) -> impl IntoView {
    let detail = failure.detail();
    let text = move || failure_text(&failure);
    view! {
        <div class="message error" role="alert">
            <p>{text}</p>
            {(!detail.is_empty()).then(|| view! {
                <details>
                    <summary>{move || t("error.details")}</summary>
                    <p class="detail">{detail.clone()}</p>
                </details>
            })}
        </div>
    }
}

/// The caption and the route of a page a help text names with `[[page:<name>]]` (`i18n::HELP_PAGES`).
fn help_page(name: &str) -> (&'static str, &'static str) {
    match name {
        "changes" => ("nav.changes", "changes"),
        "control" => ("nav.control", "control"),
        "errors" => ("nav.errors", "errors"),
        "system" => ("nav.system", "system"),
        "settings" => ("operating.title", "settings"),
        _ => ("nav.overview", ""),
    }
}

/// The links of the help texts of this interface: `[[page:<name>]]` leads to a page; following the
/// link closes the help.
struct Links;

impl ui_kit::help::HelpLinks for Links {
    fn link(&self, kind: &str, value: &str, close: Callback<()>) -> Option<AnyView> {
        if kind != "page" || !i18n::HELP_PAGES.contains(&value) {
            return None;
        }
        let (label, path) = help_page(value);
        let name = value.to_owned();
        Some(view! { <a href=url(path) data-page=name on:click=move |_| close.run(())>{t(label)}</a> }.into_any())
    }
}

/// The (i) button of a name and the popover with the name and the help text of `text_key` in the
/// language of the user. At the level «Einsteiger» the help shows its first paragraph and «Mehr
/// dazu». `caption` places the button inside a caption of ui-kit.
#[component]
pub fn Help(text_key: String, name: Signal<String>, #[prop(optional_no_strip)] caption: Option<ui_kit::help::HelpCaption>) -> impl IntoView {
    let text = Signal::derive(move || t(&text_key));
    let brief = Signal::derive(move || level() == Level::Beginner);
    let links: Arc<dyn ui_kit::help::HelpLinks> = Arc::new(Links);
    view! { <ui_kit::help::Help name=name text=text links=links brief=brief caption=caption /> }
}
