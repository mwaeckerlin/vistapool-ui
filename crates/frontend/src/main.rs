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
use ui_kit::header::{Header, NavEntry, NavLink};
use ui_kit::icons::Icon;
use ui_kit::view::{Level, level};

#[derive(Deserialize)]
struct LogoutAnswer {
    logout_url: Option<String>,
}

#[derive(Deserialize)]
struct AuthAnswer {
    mode: String,
}

/// The header of every page: the pages, the state of the pool controller, and the account menu
/// with the language, the level, the settings and the sign-out.
#[component]
fn Navigation() -> impl IntoView {
    let logout = move |_: ()| {
        spawn_local(async move {
            let answer = post::<LogoutAnswer>("/api/logout", &json!({})).await;
            if answer.is_ok() && state::oidc() { auth::signed_out(); }
            set_session(None);
            if let Some(target) = answer.ok().and_then(|a| a.logout_url) {
                if let Some(window) = web_sys::window() {
                    let _ = window.location().set_href(&target);
                }
            }
        });
    };
    let pathname = use_location().pathname;
    // a link is the current page when its path, below the base path, is the path of the address
    let is_current = Callback::new(move |href: String| {
        let prefix = base().trim_end_matches('/').to_owned();
        let relative = |path: &str| {
            let rest = path.strip_prefix(prefix.as_str()).filter(|r| r.is_empty() || r.starts_with('/')).unwrap_or(path);
            let rest = rest.trim_end_matches('/');
            if rest.is_empty() { "/".to_owned() } else { rest.to_owned() }
        };
        relative(&pathname.get()) == relative(&href)
    });
    // every level shows every page; «Profi» also lists the settings, which the account menu offers
    // at every level
    let nav = Signal::derive(move || {
        let page = |key: &str, path: &str, symbol: Icon| NavEntry::Link(NavLink { label: t(key), href: url(path), icon: Some(symbol) });
        let mut entries = vec![
            page("nav.overview", "", Icon::Overview),
            page("nav.control", "control", Icon::Parts),
            page("nav.changes", "changes", Icon::Changes),
            page("nav.errors", "errors", Icon::Errors),
            page("nav.system", "system", Icon::System),
        ];
        if level() == Level::Expert {
            entries.push(page("operating.title", "settings", Icon::Settings));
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
            settings=Signal::derive(|| NavLink { label: t("operating.title"), href: url("settings"), icon: Some(Icon::Settings) })
            on_logout=Callback::new(logout)
        />
    }
}

/// Reads the session; without OpenID Connect the service opens one for this browser.
pub fn open_session(checked: Option<RwSignal<bool>>) {
    spawn_local(async move {
        if state::auth_mode().is_none() {
            match get::<AuthAnswer>("/api/auth").await {
                Ok(auth) => {
                    mark_auth_mode(&auth.mode);
                    set_auth_mode(auth.mode);
                }
                Err(failure) => {
                    set_login_reason(Some(failure.code()));
                    if let Some(checked) = checked { checked.set(true); }
                    return;
                }
            }
        }
        let oidc = state::oidc();
        let landing = auth::landing();
        let result: Result<SessionInfo, Failure> = get("/api/session").await;
        match result {
            Ok(info) => {
                if oidc && auth::signed_in(landing.complete) { return; }
                set_login_reason(None);
                set_session(Some(info));
            }
            Err(Failure::Api { status: 401, body }) if oidc && body.code == "no_session" => {
                if let Some(error) = landing.error {
                    set_login_reason(Some(error));
                } else if landing.complete {
                    set_login_reason(Some("oidc_session".into()));
                } else if auth::start() {
                    return;
                }
            }
            Err(failure) => set_login_reason(Some(failure.code())),
        }
        if let Some(checked) = checked {
            checked.set(true);
        }
    });
}

/// Marks the sign-in mode on the page (`data-auth`): without OpenID Connect there is nothing to
/// sign out of, so the stylesheet hides the sign-out of the account menu.
fn mark_auth_mode(mode: &str) {
    if let Some(root) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.document_element()) {
        let _ = root.set_attribute("data-auth", mode);
    }
}

#[component]
fn App() -> impl IntoView {
    let checked = RwSignal::new(false);
    open_session(Some(checked));
    // with each session: the view of the user and the reads of the state of the pool controller;
    // the reads of an earlier session stop on their own (`state::is_current`)
    Effect::new(move |was: Option<u64>| {
        let signed_in = session().is_some();
        let now = state::generation();
        if signed_in && was != Some(now) {
            userview::load();
            status::start();
        }
        now
    });
    let view_ready = Memo::new(move |_| ui_kit::view::stored().is_some());
    let router_base = base().trim_end_matches('/').to_owned();
    view! {
        <Router base=router_base>
            {move || {
                if !checked.get() || (session().is_some() && !view_ready.get()) {
                    return view! { <p class="message info" role="status">{t("app.starting")}</p> }.into_any();
                }
                if session().is_none() {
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
