//! Lifecycle for a single local Android Service token. Multiple clients
//! share the first publication. Stop requests clear the started lifetime
//! independently of the last client's binding.

const MAX_PENDING: u32 = 32;
const MAX_CLIENTS: u32 = 8;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u32)]
enum Binding {
    #[default]
    New,
    Publishing,
    Connected,
    Unbinding,
    Cached,
    NeedsRebind,
    Rebinding,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(C)]
pub struct Service {
    last: u32,
    completed: u32,
    created: u32,
    started: u32,
    destroying: u32,
    clients: u32,
    binding: Binding,
}

// Keep in sync with service_state and service_action in services.h.
const _: () = assert!(core::mem::size_of::<Service>() == 7 * 4);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum Action {
    Rejected,
    Accepted,
    Bind,
    Connect,
    Unbind,
    Rebind,
    Destroy,
    Destroyed,
}

impl Service {
    pub fn start(&mut self) -> Option<i32> {
        if self.destroying != 0
            || self.last - self.completed >= MAX_PENDING
            || self.last >= i32::MAX as u32
        {
            return None;
        }
        self.started = 1;
        self.last += 1;
        Some(self.last as i32)
    }

    /// An unqualified stop accepts -1. stopSelfResult must name the
    /// most recently issued command even before its callback finishes.
    pub fn stop(&mut self, id: i32) -> Action {
        if self.started == 0 || (id != -1 && id != self.last as i32) {
            return Action::Rejected;
        }
        self.started = 0;
        self.drain()
    }

    /// Only AUTO_CREATE may start a new lifetime.
    pub fn bind(&mut self, auto_create: bool) -> Action {
        if self.destroying != 0
            || self.clients >= MAX_CLIENTS
            || (!auto_create && self.started == 0)
        {
            return Action::Rejected;
        }
        self.clients += 1;
        self.connect()
    }

    fn connect(&mut self) -> Action {
        match self.binding {
            Binding::New => {
                self.binding = Binding::Publishing;
                Action::Bind
            }
            Binding::Cached | Binding::Connected => {
                self.binding = Binding::Connected;
                Action::Connect
            }
            Binding::NeedsRebind => {
                self.binding = Binding::Rebinding;
                Action::Rebind
            }
            _ => Action::Accepted,
        }
    }

    pub fn unbind(&mut self) -> Action {
        if self.clients == 0 {
            return Action::Rejected;
        }
        self.clients -= 1;
        self.drain()
    }

    fn drain(&mut self) -> Action {
        if self.clients != 0 {
            return Action::Accepted;
        }
        match self.binding {
            Binding::Connected => {
                self.binding = Binding::Unbinding;
                Action::Unbind
            }
            Binding::Publishing | Binding::Rebinding | Binding::Unbinding => Action::Accepted,
            _ if self.started == 0 => {
                self.destroying = 1;
                Action::Destroy
            }
            _ => Action::Accepted,
        }
    }

    pub fn finish(&mut self) -> Action {
        if self.destroying != 0 {
            return Action::Accepted;
        }
        self.clients = 0;
        self.started = 0;
        self.drain()
    }

    fn connected(&mut self) -> Action {
        self.binding = Binding::Connected;
        if self.clients == 0 {
            self.drain()
        } else {
            Action::Connect
        }
    }

    pub fn publish(&mut self) -> Action {
        if self.binding != Binding::Publishing {
            return Action::Rejected;
        }
        self.connected()
    }

    pub fn unbound(&mut self, rebind: bool) -> Action {
        if self.binding != Binding::Unbinding {
            return Action::Rejected;
        }
        self.binding = if rebind {
            Binding::NeedsRebind
        } else {
            Binding::Cached
        };
        if self.clients == 0 {
            self.drain()
        } else {
            self.connect()
        }
    }

    /// serviceDoneExecuting for create, start, destroy, rebind and
    /// onUnbind(false). onUnbind(true) has a separate unbindFinished call.
    pub fn done(&mut self, kind: i32, id: i32, result: i32) -> Action {
        match (kind, id, result) {
            (0, 0, 0) if self.created == 0 && (self.last > 0 || self.binding != Binding::New) => {
                self.created = 1;
            }
            (1, n, 0..=3)
                if self.created != 0
                    && self.completed < self.last
                    && n == (self.completed + 1) as i32 =>
            {
                self.completed += 1;
            }
            (2, 0, 0)
                if self.destroying != 0 && self.created != 0 && self.completed == self.last =>
            {
                *self = Self::default();
                return Action::Destroyed;
            }
            (3, 0, 0) if self.binding == Binding::Rebinding => return self.connected(),
            (4, 0, 0) => return self.unbound(false),
            _ => return Action::Rejected,
        }
        Action::Accepted
    }
}

#[cfg(test)]
mod tests {
    use super::{Action::*, *};

    #[test]
    fn repeated_start_requires_latest_id_and_ordered_callbacks() {
        let mut service = Service::default();
        assert_eq!(service.start(), Some(1));
        assert_eq!(service.start(), Some(2));
        assert_eq!(service.done(1, 1, 2), Rejected);
        assert_eq!(service.done(0, 0, 0), Accepted);
        assert_eq!(service.done(0, 0, 0), Rejected);
        assert_eq!(service.stop(1), Rejected);
        assert_eq!(service.done(1, 2, 2), Rejected);
        assert_eq!(service.done(1, 1, 2), Accepted);
        assert_eq!(service.done(1, 1, 2), Rejected);
        assert_eq!(service.done(1, 2, 4), Rejected);
        assert_eq!(service.done(2, 0, 0), Rejected);
        assert_eq!(service.stop(2), Destroy);
        assert_eq!(service.stop(2), Rejected);
        assert_eq!(service.start(), None);
        assert_eq!(service.done(2, 0, 0), Rejected);
        assert_eq!(service.done(1, 2, 3), Accepted);
        assert_eq!(service.done(2, 0, 0), Destroyed);
        assert_eq!(service.done(2, 0, 0), Rejected);
        assert_eq!(service.start(), Some(1));
    }

    #[test]
    fn stop_during_creation_drains_previously_issued_starts() {
        let mut service = Service::default();
        assert_eq!(service.stop(-1), Rejected);
        assert_eq!(service.done(0, 0, 0), Rejected);
        assert_eq!(service.start(), Some(1));
        assert_eq!(service.stop(-1), Destroy);
        assert_eq!(service.done(2, 0, 0), Rejected);
        assert_eq!(service.done(0, 0, 0), Accepted);
        assert_eq!(service.done(1, 1, 0), Accepted);
        assert_eq!(service.done(2, 0, 0), Destroyed);
    }

    #[test]
    fn completions_reopen_only_one_queue_slot() {
        let mut service = Service::default();
        for id in 1..=MAX_PENDING {
            assert_eq!(service.start(), Some(id as i32));
        }
        assert_eq!(service.start(), None);
        assert_eq!(service.done(0, 0, 0), Accepted);
        assert_eq!(service.done(1, 1, 1), Accepted);
        assert_eq!(service.start(), Some(MAX_PENDING as i32 + 1));
        assert_eq!(service.start(), None);
        assert_eq!(service.stop(0), Rejected);
        assert_eq!(service.stop(-2), Rejected);
    }

    #[test]
    fn shared_publication_is_released_after_last_unbind() {
        let mut s = Service::default();
        assert_eq!(s.bind(false), Rejected);
        assert_eq!(s.publish(), Rejected);
        assert_eq!(s.bind(true), Bind);
        assert_eq!(s.bind(true), Accepted);
        assert_eq!(s.done(0, 0, 0), Accepted);
        assert_eq!(s.publish(), Connect);
        assert_eq!(s.publish(), Rejected);
        assert_eq!(s.bind(true), Connect);
        assert_eq!(s.stop(-1), Rejected);
        assert_eq!(s.unbind(), Accepted);
        assert_eq!(s.unbind(), Accepted);
        assert_eq!(s.unbind(), Unbind);
        assert_eq!(s.unbind(), Rejected);
        assert_eq!(s.done(4, 0, 0), Destroy);
        assert_eq!(s.bind(true), Rejected);
        assert_eq!(s.done(2, 0, 0), Destroyed);
    }

    #[test]
    fn queued_client_waits_for_rebind_even_if_started_lifetime_ends() {
        let mut s = Service::default();
        assert_eq!(s.start(), Some(1));
        assert_eq!(s.done(0, 0, 0), Accepted);
        assert_eq!(s.bind(false), Bind);
        assert_eq!(s.publish(), Connect);
        assert_eq!(s.unbind(), Unbind);
        assert_eq!(s.bind(true), Accepted);
        assert_eq!(s.unbound(true), Rebind);
        assert_eq!(s.stop(1), Accepted);
        assert_eq!(s.done(3, 0, 1), Rejected);
        assert_eq!(s.done(3, 0, 0), Connect);
        assert_eq!(s.unbind(), Unbind);
        assert_eq!(s.done(4, 0, 0), Destroy);
        assert_eq!(s.done(1, 1, 2), Accepted);
        assert_eq!(s.done(2, 0, 0), Destroyed);
    }

    #[test]
    fn cached_binder_and_last_client_cancel_during_creation() {
        let mut s = Service::default();
        assert_eq!(s.start(), Some(1));
        assert_eq!(s.bind(true), Bind);
        assert_eq!(s.unbind(), Accepted);
        assert_eq!(s.done(0, 0, 0), Accepted);
        assert_eq!(s.publish(), Unbind);
        assert_eq!(s.done(4, 0, 0), Accepted);
        assert_eq!(s.bind(true), Connect);
        assert_eq!(s.finish(), Unbind);
        assert_eq!(s.unbound(true), Destroy);
        assert_eq!(s.finish(), Accepted);
    }

    #[test]
    fn shutdown_during_publish_waits_for_unbind_ack() {
        let mut s = Service::default();
        assert_eq!(s.bind(true), Bind);
        for _ in 1..MAX_CLIENTS {
            assert_eq!(s.bind(true), Accepted);
        }
        assert_eq!(s.bind(true), Rejected);
        assert_eq!(s.finish(), Accepted);
        assert_eq!(s.done(0, 0, 0), Accepted);
        assert_eq!(s.publish(), Unbind);
        assert_eq!(s.done(2, 0, 0), Rejected);
        assert_eq!(s.done(4, 0, 0), Destroy);
        assert_eq!(s.done(2, 0, 0), Destroyed);
    }
}
