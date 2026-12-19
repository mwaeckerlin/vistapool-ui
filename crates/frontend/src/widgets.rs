//! The shared pieces of every page: the error message and the help of a name with the links of
//! its text. The help button and its popover come from ui-kit.

use crate::format::failure_text;
use crate::state::{Failure, t, url};
use leptos::prelude::*;
use std::sync::Arc;
use ui_kit::feedback::{HelpLink, HelpTarget};
use ui_kit::view::{Level, level};

/// A failed call: the sentence for the user, the technical detail below it.
#[component]
pub fn ErrorBox(failure: Failure) -> impl IntoView {
    let detail = failure.detail();
    view! {
        <ui_kit::pages::ErrorMessage text=Signal::derive(move || failure_text(&failure))
            detail_label=Signal::derive(|| t("error.details")) detail=detail />
    }
}

/// The caption and the route of a page a help text names with `[[page:<name>]]` (`i18n::HELP_PAGES`).
fn help_page(name: &str) -> (&'static str, &'static str) {
    match name {
        "control" => ("nav.control", "control"),
        _ => ui_kit::help::device_help_page(name, "settings"),
    }
}

/// The links of the help texts of this interface: `[[page:<name>]]` leads to a page; following the
/// link closes the help.
struct Links;

pub fn page_help_links() -> Arc<dyn ui_kit::help::HelpLinks> {
    Arc::new(Links)
}

impl ui_kit::help::HelpLinks for Links {
    fn link(&self, kind: &str, value: &str, close: Callback<()>) -> Option<AnyView> {
        if kind != "page" || !i18n::HELP_PAGES.contains(&value) {
            return None;
        }
        let (label, path) = help_page(value);
        Some(view! {
            <HelpLink href=url(path) target=HelpTarget::Page(value.to_owned()) on_follow=Callback::new(move |_| close.run(()))>{t(label)}</HelpLink>
        }.into_any())
    }
}

/// The (i) button of a name and the popover with the name and the help text of `text_key` in the
/// language of the user. At the level «Einsteiger» the help shows its first paragraph and «Mehr
/// dazu». `caption` places the button inside a caption of ui-kit.
#[component]
pub fn Help(text_key: String, name: Signal<String>, #[prop(optional_no_strip)] caption: Option<ui_kit::help::HelpCaption>) -> impl IntoView {
    let text = Signal::derive(move || t(&text_key));
    let brief = Signal::derive(move || level() == Level::Beginner);
    let links = page_help_links();
    view! { <ui_kit::help::Help name=name text=text links=links brief=brief caption=caption /> }
}
