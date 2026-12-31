//! Whether Melt may use the local network right now.
//!
//! Desktop is always active. Android reports foreground state and the
//! local-network permission from `MainActivity`; each stretch where both hold
//! is one session, and work started in an earlier session is discarded.

use std::{
    sync::{Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum Permission {
    Unknown,
    Granted,
    Denied,
}

/// What the interface needs to explain why printers are not updating.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Access {
    pub foreground: bool,
    pub permission: Permission,
    pub active: bool,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Change {
    Started(u64),
    Stopped,
    Unchanged,
}

pub struct Lifecycle {
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    foreground: bool,
    permission: Permission,
    /// Desktop never stops.
    fixed: bool,
    session: Option<u64>,
    sessions: u64,
}

impl Lifecycle {
    pub fn always_active() -> Self {
        Self::new(true, Permission::Granted, true)
    }

    /// Android starts in the background with the permission not yet checked.
    pub fn waiting() -> Self {
        Self::new(false, Permission::Unknown, false)
    }

    fn new(foreground: bool, permission: Permission, fixed: bool) -> Self {
        Self {
            state: Mutex::new(State {
                foreground,
                permission,
                fixed,
                session: fixed.then_some(0),
                sessions: 0,
            }),
            changed: Condvar::new(),
        }
    }

    /// Records what Android reported; `None` keeps the current value.
    pub fn update(&self, foreground: Option<bool>, permission: Option<Permission>) -> Change {
        let mut state = self.lock();
        if state.fixed {
            return Change::Unchanged;
        }
        state.foreground = foreground.unwrap_or(state.foreground);
        state.permission = permission.unwrap_or(state.permission);
        let allowed = state.foreground && state.permission == Permission::Granted;
        let change = match (allowed, state.session) {
            (true, None) => Change::Started(Self::begin(&mut state)),
            (false, Some(_)) => {
                state.session = None;
                Change::Stopped
            }
            _ => Change::Unchanged,
        };
        self.notify(change)
    }

    /// Network recovery: replaces an active session so in-flight work from the
    /// dead network is discarded and polling starts over.
    pub fn restart(&self) -> Change {
        let mut state = self.lock();
        if state.fixed || state.session.is_none() {
            return Change::Unchanged;
        }
        let change = Change::Started(Self::begin(&mut state));
        self.notify(change)
    }

    pub fn access(&self) -> Access {
        let state = self.lock();
        Access {
            foreground: state.foreground,
            permission: state.permission,
            active: state.session.is_some(),
        }
    }

    pub fn session(&self) -> Option<u64> {
        self.lock().session
    }

    /// Whether work admitted in `session` may still touch the network.
    pub fn is_current(&self, session: u64) -> bool {
        self.lock().session == Some(session)
    }

    pub fn wait_for_session(&self) -> u64 {
        let mut state = self.lock();
        loop {
            if let Some(session) = state.session {
                return session;
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(|error| error.into_inner());
        }
    }

    /// Sleeps up to `duration`, waking early when `session` ends. Returns
    /// whether it is still the current session.
    pub fn sleep(&self, session: u64, duration: Duration) -> bool {
        let deadline = Instant::now() + duration;
        let mut state = self.lock();
        loop {
            if state.session != Some(session) {
                return false;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return true;
            }
            state = self
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(|error| error.into_inner())
                .0;
        }
    }

    fn begin(state: &mut State) -> u64 {
        state.sessions += 1;
        state.session = Some(state.sessions);
        state.sessions
    }

    fn notify(&self, change: Change) -> Change {
        if change != Change::Unchanged {
            self.changed.notify_all();
        }
        change
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, thread, time::Duration};

    use super::*;

    #[test]
    fn desktop_is_one_endless_session() {
        let lifecycle = Lifecycle::always_active();
        let session = lifecycle.session().expect("active");
        assert_eq!(
            lifecycle.update(Some(false), Some(Permission::Denied)),
            Change::Unchanged
        );
        assert_eq!(lifecycle.session(), Some(session));
        assert!(lifecycle.access().active);
    }

    #[test]
    fn a_session_needs_both_foreground_and_permission() {
        let lifecycle = Lifecycle::waiting();
        assert_eq!(lifecycle.session(), None);
        assert_eq!(lifecycle.update(Some(true), None), Change::Unchanged);
        assert_eq!(
            lifecycle.access(),
            Access {
                foreground: true,
                permission: Permission::Unknown,
                active: false
            }
        );
        let Change::Started(first) = lifecycle.update(None, Some(Permission::Granted)) else {
            panic!("grant in the foreground starts a session");
        };
        assert_eq!(
            lifecycle.update(Some(true), Some(Permission::Granted)),
            Change::Unchanged
        );
        assert_eq!(lifecycle.update(Some(false), None), Change::Stopped);
        assert_eq!(lifecycle.update(Some(false), None), Change::Unchanged);
        let Change::Started(second) = lifecycle.update(Some(true), None) else {
            panic!("resume starts a new session");
        };
        assert_ne!(first, second);
        assert_eq!(
            lifecycle.update(None, Some(Permission::Denied)),
            Change::Stopped
        );
        assert_eq!(lifecycle.session(), None);
    }

    #[test]
    fn work_admitted_in_a_session_ends_with_it() {
        let lifecycle = Lifecycle::waiting();
        let Change::Started(admitted) = lifecycle.update(Some(true), Some(Permission::Granted))
        else {
            panic!();
        };
        assert!(lifecycle.is_current(admitted));
        lifecycle.update(Some(false), None);
        assert!(!lifecycle.is_current(admitted), "suspended");
        lifecycle.update(Some(true), None);
        assert!(
            !lifecycle.is_current(admitted),
            "resumed into a new session"
        );
    }

    #[test]
    fn restart_replaces_only_an_active_session() {
        let lifecycle = Lifecycle::waiting();
        assert_eq!(lifecycle.restart(), Change::Unchanged);
        let Change::Started(first) = lifecycle.update(Some(true), Some(Permission::Granted)) else {
            panic!();
        };
        let Change::Started(second) = lifecycle.restart() else {
            panic!("network recovery starts a fresh session");
        };
        assert_ne!(first, second);
        assert_eq!(lifecycle.session(), Some(second));
    }

    #[test]
    fn waiters_wake_when_a_session_starts_or_ends() {
        let lifecycle = Arc::new(Lifecycle::waiting());
        let waiter = {
            let lifecycle = lifecycle.clone();
            thread::spawn(move || lifecycle.wait_for_session())
        };
        thread::sleep(Duration::from_millis(50));
        let Change::Started(session) = lifecycle.update(Some(true), Some(Permission::Granted))
        else {
            panic!();
        };
        assert_eq!(waiter.join().unwrap(), session);

        let sleeper = {
            let lifecycle = lifecycle.clone();
            thread::spawn(move || lifecycle.sleep(session, Duration::from_secs(30)))
        };
        thread::sleep(Duration::from_millis(50));
        lifecycle.update(Some(false), None);
        assert!(
            !sleeper.join().unwrap(),
            "backgrounding cuts the sleep short"
        );
        assert!(Lifecycle::always_active().sleep(0, Duration::from_millis(1)));
    }
}
