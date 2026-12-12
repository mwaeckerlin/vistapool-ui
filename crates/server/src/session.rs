//! Sessions in server memory.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct Session {
    active: Active,
    created: Instant,
    last: Instant,
}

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

pub struct Sessions {
    map: Mutex<HashMap<String, Session>>,
    /// Idle and absolute timeout, `None` for no limit; the settings dialog changes both.
    timeouts: Mutex<(Option<Duration>, Option<Duration>)>,
    /// The ids of sessions that expired, with the time: every later request of such a cookie
    /// names the expiry, also after the sweep took the session out of memory.
    ended_ids: Mutex<HashMap<String, Instant>>,
}

/// Why a cookie no longer opens a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookup {
    Unknown,
    Expired,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the operating system provides random numbers");
    hex(&bytes)
}

impl Sessions {
    pub fn new(idle: Option<Duration>, max_age: Option<Duration>) -> Sessions {
        Sessions { map: Mutex::new(HashMap::new()), timeouts: Mutex::new((idle, max_age)), ended_ids: Mutex::new(HashMap::new()) }
    }

    /// Changes the timeouts; they apply to every session from its next request on.
    pub fn set_timeouts(&self, idle: Option<Duration>, max_age: Option<Duration>) {
        *self.timeouts.lock().expect("timeout lock") = (idle, max_age);
    }

    /// Whether a timeout ended the session; a timeout without limit never does.
    fn expired(&self, session: &Session, now: Instant) -> bool {
        let (idle, max_age) = *self.timeouts.lock().expect("timeout lock");
        idle.is_some_and(|idle| now.duration_since(session.last) > idle) || max_age.is_some_and(|max_age| now.duration_since(session.created) > max_age)
    }

    pub fn create(&self, user: Option<String>, id_token: Option<String>, may_configure: bool) -> Active {
        let now = Instant::now();
        let active = Active { id: random_token(), csrf: random_token(), user, id_token, may_configure };
        let session = Session { active: active.clone(), created: now, last: now };
        self.map.lock().expect("session lock").insert(active.id.clone(), session);
        active
    }

    /// Finds a session and counts the request as activity.
    pub fn touch(&self, id: &str) -> Result<Active, Lookup> {
        self.find(id, true)
    }

    /// Finds a session without counting the request as activity: a read the page makes on its
    /// own, such as the state of the controller in the header, leaves the idle timeout running.
    pub fn peek(&self, id: &str) -> Result<Active, Lookup> {
        self.find(id, false)
    }

    fn find(&self, id: &str, activity: bool) -> Result<Active, Lookup> {
        let now = Instant::now();
        let mut map = self.map.lock().expect("session lock");
        let Some(session) = map.get_mut(id) else {
            let ended = self.ended_ids.lock().expect("ended lock").contains_key(id);
            return Err(if ended { Lookup::Expired } else { Lookup::Unknown });
        };
        if self.expired(session, now) {
            map.remove(id);
            self.ended_ids.lock().expect("ended lock").insert(id.to_owned(), now);
            return Err(Lookup::Expired);
        }
        if activity {
            session.last = now;
        }
        Ok(session.active.clone())
    }

    /// Ends a session at the user's request; its id reads as unknown afterwards.
    pub fn remove(&self, id: &str) {
        self.map.lock().expect("session lock").remove(id);
    }

    /// Removes every expired session and keeps its id for as long as a session may last, so its
    /// next request reads as expired; without an absolute timeout the id is kept without limit.
    pub fn sweep(&self) {
        let now = Instant::now();
        let mut map = self.map.lock().expect("session lock");
        let mut ended_ids = self.ended_ids.lock().expect("ended lock");
        let gone: Vec<String> = map.iter().filter(|(_, session)| self.expired(session, now)).map(|(id, _)| id.clone()).collect();
        for id in gone {
            map.remove(&id);
            ended_ids.insert(id, now);
        }
        let (_, max_age) = *self.timeouts.lock().expect("timeout lock");
        if let Some(max_age) = max_age {
            ended_ids.retain(|_, at| now.duration_since(*at) <= max_age);
        }
    }

    pub fn count(&self) -> usize {
        self.map.lock().expect("session lock").len()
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
