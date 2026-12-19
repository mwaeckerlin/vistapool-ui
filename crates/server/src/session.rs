//! VistaPool identities stored with the common in-memory sessions.

use live_server::sessions::MemorySessions;
use std::ops::Deref;
use std::time::Duration;

pub use live_server::secrets::{hex, random_token};
pub use live_server::sessions::Lookup;

/// What a request handler needs of its session.
#[derive(Clone, Debug)]
pub struct Active {
    pub id: String,
    pub csrf: String,
    /// The name from OpenID Connect; `None` for a session without sign-in.
    pub user: Option<String>,
    /// The ID token of an OpenID Connect sign-in, for the logout at the provider.
    pub id_token: Option<String>,
    /// Whether this user may change the operating settings.
    pub may_configure: bool,
}

pub struct Sessions(MemorySessions<Active>);

impl Deref for Sessions {
    type Target = MemorySessions<Active>;

    fn deref(&self) -> &Self::Target { &self.0 }
}

impl Sessions {
    pub fn new(idle: Option<Duration>, max_age: Option<Duration>) -> Self {
        Self(MemorySessions::new(idle, max_age))
    }

    pub fn create(&self, user: Option<String>, id_token: Option<String>, may_configure: bool) -> Active {
        self.create_with(|id, csrf| Active { id, csrf, user, id_token, may_configure })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_lifecycle() {
        let sessions = Sessions::new(None, None);
        let active = sessions.create(Some("home-user".into()), None, true);
        assert_eq!(active.id.len(), 64);
        assert_ne!(active.id, active.csrf);
        assert_eq!(sessions.touch(&active.id).unwrap().user.as_deref(), Some("home-user"));
        sessions.remove(&active.id);
        assert_eq!(sessions.touch(&active.id).unwrap_err(), Lookup::Unknown);
    }

    #[test]
    fn idle_and_absolute_timeouts() {
        let idle = Sessions::new(Some(Duration::from_millis(30)), None);
        let a = idle.create(None, None, true);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(idle.touch(&a.id).unwrap_err(), Lookup::Expired);
        assert_eq!(idle.touch(&a.id).unwrap_err(), Lookup::Expired, "also on the next request");
        let absolute = Sessions::new(None, Some(Duration::from_millis(50)));
        let b = absolute.create(None, None, true);
        std::thread::sleep(Duration::from_millis(20));
        assert!(absolute.touch(&b.id).is_ok());
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(absolute.touch(&b.id).unwrap_err(), Lookup::Expired);
        let unlimited = Sessions::new(None, None);
        let c = unlimited.create(None, None, true);
        std::thread::sleep(Duration::from_millis(30));
        unlimited.sweep();
        assert_eq!(unlimited.count(), 1, "a session without limits never expires by time");
        unlimited.set_timeouts(Some(Duration::from_millis(10)), None);
        std::thread::sleep(Duration::from_millis(30));
        unlimited.sweep();
        assert_eq!(unlimited.count(), 0, "a limit set later applies to the sessions that exist");
        assert_eq!(unlimited.touch(&c.id).unwrap_err(), Lookup::Expired);
    }

    #[test]
    fn a_peek_finds_the_session_and_leaves_the_idle_timeout_running() {
        let sessions = Sessions::new(Some(Duration::from_millis(3000)), None);
        let a = sessions.create(Some("home-user".into()), None, true);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(sessions.peek(&a.id).unwrap().user.as_deref(), Some("home-user"));
        std::thread::sleep(Duration::from_millis(2000));
        assert_eq!(sessions.peek(&a.id).err(), Some(Lookup::Expired), "the peek 2s earlier did not renew the session");
        assert_eq!(sessions.touch(&a.id).unwrap_err(), Lookup::Expired, "also for a request of the user");
        let b = sessions.create(None, None, true);
        std::thread::sleep(Duration::from_millis(1500));
        assert!(sessions.touch(&b.id).is_ok());
        std::thread::sleep(Duration::from_millis(2000));
        assert!(sessions.peek(&b.id).is_ok(), "a request of the user renews the session");
    }
}
