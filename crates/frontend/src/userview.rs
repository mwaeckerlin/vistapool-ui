//! The view of the signed-in user for ui-kit: the display level and his overview. The service keeps
//! no view, so this browser keeps it, per address of the service and per user.

use crate::state::{base, session, t};
use ui_kit::view::{Done, Layout, Stored, install, install_reload, loaded, local_load, local_save};

const LOCAL_KEY: &str = "vistapool-ui.view";

/// The entry of the view in this browser: the address of the service and the user, empty without
/// sign-in.
fn key() -> String {
    let user = session().and_then(|s| s.username).unwrap_or_default();
    format!("{LOCAL_KEY}:{}:{user}", base())
}

fn save(level: ui_kit::view::Level, layout: &Layout, done: Done) {
    done(local_save(&key(), level, layout));
}

fn storage_available() -> bool {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten()).is_some()
}

/// Hands the view this browser keeps for the signed-in user to ui-kit, once per session. A browser
/// without storage shows the default view with the reason and stores no change.
pub fn load() {
    install(save);
    install_reload(load);
    let user = session().and_then(|s| s.username).unwrap_or_default();
    let stored = if storage_available() {
        let (level, layout) = local_load(&key()).unwrap_or_default();
        Stored { on_server: false, user, level, layout, load_error: None }
    } else {
        Stored { on_server: false, user, level: None, layout: Layout::default(), load_error: Some(t("ui.view.browser_failed")) }
    };
    loaded(stored);
}
