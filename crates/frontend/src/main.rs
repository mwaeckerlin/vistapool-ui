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

use crate::state::{Failure, SessionInfo, base, get, post, session, set_auth_mode, set_login_reason, set_session, t, url};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::hooks::use_location;
use leptos_router::path;
use serde::Deserialize;
use serde_json::json;
use ui_kit::header::{Header, NavEntry, NavLink, device_account_links, navigation_route};
use ui_kit::icons::Icon;

#[derive(Deserialize)]
struct AuthAnswer {
    mode: String,
}

/// The header of every page: the pages, the state of the pool controller, and the account menu
/// with the language, the level, the settings and the sign-out.
#[component]
fn Navigation() -> impl IntoView {
    let logout_failure = RwSignal::new(None::<Failure>);
    let logout = move |_: ()| {
        let Some(pending) = ui_kit::oidc::PendingLogout::begin() else { return };
        let generation = state::generation();
        logout_failure.set(None);
        spawn_local(async move {
            let _pending = pending;
            let answer = post::<serde_json::Value>("/api/logout", &json!({})).await;
            if !state::is_current(generation) { return; }
            if let Err(failure) = answer {
                let ended = matches!(&failure, Failure::Api { status: 401, body }
                    if matches!(body.code.as_str(), "no_session" | "session_expired"));
                if !ended {
                    let _ = logout_failure.try_set(Some(failure));
                    return;
                }
            }
            set_login_reason(None);
            set_session(None);
            if state::oidc() && !auth::browser().after_logout() {
                set_login_reason(Some("oidc_session".into()));
            }
        });
    };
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
            on_logout=Callback::new(logout)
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
    spawn_local(async move {
        if state::auth_mode().is_none() {
            match get::<AuthAnswer>("/api/auth").await {
                Ok(auth) => {
                    set_auth_mode(auth.mode);
                }
                Err(failure) => {
                    if let Some((checked, error)) = startup {
                        error.set(Some(failure));
                        checked.set(true);
                    } else {
                        set_login_reason(Some(failure.code()));
                    }
                    return;
                }
            }
        }
        let oidc = state::oidc();
        let browser = auth::browser();
        let landing = browser.landing();
        let result: Result<SessionInfo, Failure> = get("/api/session").await;
        match result {
            Ok(info) => {
                if oidc && browser.signed_in(landing.completed) { return; }
                set_login_reason(None);
                set_session(Some(info));
            }
            Err(Failure::Api { status: 401, body }) if oidc && matches!(body.code.as_str(), "no_session" | "session_expired") => {
                if let Some(error) = landing.failure {
                    set_login_reason(Some(error));
                } else if landing.completed || !browser.start() {
                    set_login_reason(Some("oidc_session".into()));
                } else {
                    return;
                }
            }
            Err(failure) => {
                if let Some((_, error)) = startup {
                    error.set(Some(failure));
                } else {
                    set_login_reason(Some(failure.code()));
                }
            }
        }
        if let Some((checked, _)) = startup {
            checked.set(true);
        }
    });
}

#[component]
fn App() -> impl IntoView {
    ui_kit::labels::install(format::label_default);
    let checked = RwSignal::new(false);
    let startup_failure = RwSignal::new(None::<Failure>);
    open_session(Some((checked, startup_failure)));
    // with each session: the view of the user and the reads of the state of the pool controller;
    // the reads of an earlier session stop on their own (`state::is_current`)
    Effect::new(move |was: Option<u64>| {
        let signed_in = session().is_some();
        let now = state::generation();
        if signed_in && was != Some(now) {
            userview::load();
            status::start();
        } else if !signed_in && was != Some(now) {
            status::stop();
        }
        now
    });
    let view_ready = Memo::new(move |_| ui_kit::view::stored().is_some());
    let opening = Memo::new(move |_| !checked.get() || startup_failure.get().is_some()
        || (session().is_some() && (!view_ready.get() || !status::ready())));
    ui_kit::startup::show(opening.into(), Signal::derive(move || {
        startup_failure.get().as_ref().map(format::failure_text)
    }));
    let router_base = base().trim_end_matches('/').to_owned();
    view! {
        <Router base=router_base>
            {move || {
                if opening.get() {
                    return ().into_any();
                }
                if session().is_none() {
                    if state::oidc() || state::auth_mode().is_none() {
                        return view! { <pages::OidcStatus /> }.into_any();
                    }
                    return view! { <pages::Login /> }.into_any();
                }
                view! {
                    <div class="app-layout">
                        <Navigation />
                        <main id="main" class="app-main">
                            <Routes fallback=|| view! { <pages::NotFound /> }>
                                <Route path=path!("/") view=overview::Overview />
                                <Route path=path!("/control") view=control::ControlPage />
                                <Route path=path!("/changes") view=changes::ChangesPage />
                                <Route path=path!("/errors") view=errors::ErrorsPage />
                                <Route path=path!("/system") view=pages::SystemPage />
                                <Route path=path!("/settings") view=operating::OperatingPage />
                            </Routes>
                        </main>
                    </div>
                }
                .into_any()
            }}
        </Router>
    }
}

fn main() {
    console_error_panic_hook();
    ui_kit::text::install(state::languages(), state::translate, state::LANGUAGE_KEY);
    leptos::mount::mount_to_body(App);
}

fn console_error_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        web_sys_log(&info.to_string());
    }));
}

#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn web_sys_log(message: &str);
}
