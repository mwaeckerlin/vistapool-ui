//! The browser application: Leptos, rendered on the client, served by the backend. The header,
//! the overview board, the charts, the help and the editors come from ui-kit, the shared design of
//! the Meier Tobler interface.

mod auth;
mod changes;
mod control;
mod errors;
mod format;
mod operating;
mod overview;
mod pages;
mod state;
mod status;
mod userview;
mod widgets;

use crate::state::{Failure, SessionInfo, base, get, post, session, set_session, t, url};
use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::hooks::use_location;
use leptos_router::path;
use serde_json::json;
use ui_kit::header::{Header, NavEntry, NavLink, device_account_links, navigation_route};
use ui_kit::icons::Icon;
use ui_kit::session::{AuthMode, AuthModeSource};

/// The header of every page: the pages, the state of the pool controller, and the account menu
/// with the language, the level, the settings and the sign-out.
#[component]
fn Navigation() -> impl IntoView {
    let (logout, logout_failure) = ui_kit::oidc::logout_action(
        ui_kit::oidc::LogoutFailure::Report,
        state::generation,
        state::is_current,
        || async { post::<serde_json::Value>("/api/logout", &json!({})).await.map(drop) },
        || set_session(None),
        auth::browser,
    );
    let location = use_location();
    let is_current = navigation_route(base(), location.pathname.into(), location.hash.into());
    let nav = Signal::derive(move || {
        let page = |key, path, icon| NavEntry::Link(NavLink { label: t(key), href: url(path), icon });
        let mut entries = vec![page("nav.overview", "", Icon::Overview)];
        if status::control_available() {
            entries.push(page("nav.control", "control", Icon::Parts));
        }
        entries
    });
    view! {
        <Header
            brand=Signal::derive(|| t("app.title"))
            brand_image=url("mrw-pool.png")
            home=url("")
            nav=nav
            is_current=is_current
            status=Signal::derive(status::status)
            user=Signal::derive(|| session().and_then(|s| s.username).unwrap_or_else(|| t("changes.no_sign_in")))
            account_links=Signal::derive(|| device_account_links(url, url("settings")))
            logout_available=Signal::derive(state::oidc)
            on_logout=logout
            account_notice=ViewFn::from(move || {
                (move || logout_failure.get().map(|failure| view! { <widgets::ErrorBox failure=failure /> })).into_any()
            })
        />
    }
}

/// Reads the session; without OpenID Connect the service opens one for this browser.
pub fn open_session(
    startup: Option<(RwSignal<bool>, RwSignal<Option<Failure>>)>,
) {
    ui_kit::session::open_session(
        startup,
        AuthModeSource::Configuration,
        auth::browser(),
        || get::<AuthMode>("/api/auth"),
        || get::<SessionInfo>("/api/session"),
        |info| set_session(Some(info)),
    );
}

#[component]
fn App() -> impl IntoView {
    ui_kit::labels::install(format::label_default);
    let checked = RwSignal::new(false);
    let startup_failure = RwSignal::new(None::<Failure>);
    open_session(Some((checked, startup_failure)));
    // with each session: the view of the user and the reads of the state of the pool controller;
    // the reads of an earlier session stop on their own (`state::is_current`)
    ui_kit::session::watch_session(
        || session().is_some(), state::generation,
        || { userview::load(); status::start(); }, status::stop,
    );
    let view_ready = Memo::new(move |_| ui_kit::view::stored().is_some());
    let opening = ui_kit::startup::while_opening(checked, startup_failure, || session().is_some(),
        move || view_ready.get() && status::ready(), format::failure_text);
    let router_base = base().trim_end_matches('/').to_owned();
    view! {
        <Router base=router_base>
            <ui_kit::pages::ApplicationShell opening=opening.into() signed_in=Signal::derive(|| session().is_some())
                use_identity_provider=Signal::derive(|| state::oidc() || state::auth_mode().is_none())
                identity_provider=ViewFn::from(|| view! { <pages::OidcStatus /> })
                login=ViewFn::from(|| view! { <pages::Login /> })
                header=ViewFn::from(|| view! { <Navigation /> })
                routes=ViewFn::from(|| view! {
                    <Routes fallback=|| view! { <ui_kit::pages::NotFound home=url("") /> }>
                        <Route path=path!("/") view=overview::Overview />
                        <Route path=path!("/control") view=control::ControlPage />
                        <Route path=path!("/changes") view=changes::ChangesPage />
                        <Route path=path!("/errors") view=errors::ErrorsPage />
                        <Route path=path!("/system") view=pages::SystemPage />
                        <Route path=path!("/settings") view=operating::OperatingPage />
                    </Routes>
                }) />
        </Router>
    }
}

fn main() {
    ui_kit::startup::install_console_panic_hook();
    ui_kit::text::install(ui_kit::text::LANGUAGES_CH.to_vec(), state::translate, state::LANGUAGE_KEY);
    leptos::mount::mount_to_body(App);
}
