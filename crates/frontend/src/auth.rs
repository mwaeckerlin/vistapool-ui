use crate::state::{base, url};
use web_sys::{Storage, Url, Window};

fn storage(window: &Window) -> Option<Storage> {
    window.session_storage().ok().flatten()
}

fn key(field: &str) -> String {
    format!("vistapool-ui.oidc.{field}:{}", base())
}

pub struct Landing {
    pub complete: bool,
    pub error: Option<String>,
}

pub fn landing() -> Landing {
    let location = web_sys::window().map(|window| window.location());
    let search = location.filter(|location| location.pathname().ok().as_deref() == Some(base().as_str()))
        .and_then(|location| location.search().ok()).unwrap_or_default();
    let parameters = search.trim_start_matches('?').split('&');
    let complete = parameters.clone().any(|parameter| parameter == "oidc_complete=1");
    let error = parameters.filter_map(|parameter| parameter.strip_prefix("login_error="))
        .find(|code| !code.is_empty() && code.chars().all(|ch| ch.is_ascii_lowercase() || ch == '_'))
        .map(str::to_owned);
    Landing { complete, error }
}

pub fn remember_destination() {
    let landing = landing();
    if landing.complete || landing.error.is_some() { return; }
    let Some(window) = web_sys::window() else { return; };
    if let (Some(storage), Ok(address)) = (storage(&window), window.location().href()) {
        let _ = storage.set_item(&key("destination"), &address);
    }
}

pub fn start() -> bool {
    let Some(window) = web_sys::window() else { return false; };
    if storage(&window).is_some_and(|storage| ["signed-out", "destination"].into_iter().any(|field| {
        storage.get_item(&key(field)).ok().flatten().is_some()
    })) { return false; }
    remember_destination();
    window.location().replace(&url("auth/login")).is_ok()
}

pub fn signed_out() {
    if let Some(storage) = web_sys::window().as_ref().and_then(storage) {
        let _ = storage.remove_item(&key("destination"));
        let _ = storage.set_item(&key("signed-out"), "1");
    }
}

/// Returns true while the browser loads the address that started the sign-in.
pub fn signed_in(complete: bool) -> bool {
    let Some(window) = web_sys::window() else { return false; };
    let address = storage(&window).and_then(|storage| {
        let address = storage.get_item(&key("destination")).ok().flatten();
        let _ = storage.remove_item(&key("destination"));
        let _ = storage.remove_item(&key("signed-out"));
        address
    });
    if !complete { return false; }
    if let Some(target) = address.and_then(|address| Url::new(&address).ok())
        && window.location().origin().ok().as_deref() == Some(target.origin().as_str())
        && target.username().is_empty() && target.password().is_empty()
        && target.pathname().starts_with(&base())
        && (target.pathname() != base() || !target.search().is_empty() || !target.hash().is_empty())
        && window.location().replace(&target.href()).is_ok() {
        return true;
    }
    if let Ok(history) = window.history() {
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&base()));
    }
    false
}
