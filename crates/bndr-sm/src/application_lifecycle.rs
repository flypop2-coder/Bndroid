//! Native application-thread admission. Android Binder is an adapter to this
//! state, not an independent owner of launch identity or lifecycle permission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Peer {
    pub pid: u32,
    pub uid: u32,
    pub profile: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LaunchPermit {
    pub uid: u32,
    pub profile: u32,
    pub sequence: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Vacant,
    AwaitingAttach,
    Attached,
    Responsive,
    Dead,
    BindingApplication,
    Bound,
    StartingActivity,
    Started,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidArgument,
    PermissionDenied,
    InvalidState,
    Stale,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Binding {
    peer: Peer,
    endpoint: u64,
    callback: u64,
}

pub struct Application {
    permit: Option<LaunchPermit>,
    binding: Option<Binding>,
    phase: Phase,
    activity: Option<(u64, u64)>,
}

impl Default for Application {
    fn default() -> Self {
        Self::new()
    }
}

impl Application {
    pub const fn new() -> Self {
        Self {
            permit: None,
            binding: None,
            phase: Phase::Vacant,
            activity: None,
        }
    }

    /// Called only by the native owner, never by the Android attach endpoint.
    pub fn authorize_launch(&mut self, permit: LaunchPermit) -> Result<(), Error> {
        if permit.sequence == 0 || permit.uid == u32::MAX || permit.profile == u32::MAX {
            return Err(Error::InvalidArgument);
        }
        if !matches!(self.phase, Phase::Vacant | Phase::Dead) {
            return Err(Error::InvalidState);
        }
        if self
            .permit
            .is_some_and(|old| permit.sequence <= old.sequence)
        {
            return Err(Error::Stale);
        }
        self.permit = Some(permit);
        self.binding = None;
        self.activity = None;
        self.phase = Phase::AwaitingAttach;
        Ok(())
    }

    pub fn attach(
        &mut self,
        peer: Peer,
        sequence: u64,
        endpoint: u64,
        callback: u64,
    ) -> Result<(), Error> {
        let permit = self.permit.ok_or(Error::PermissionDenied)?;
        if peer.uid != permit.uid || peer.profile != permit.profile {
            return Err(Error::PermissionDenied);
        }
        if sequence != permit.sequence {
            return Err(Error::Stale);
        }
        if self.phase != Phase::AwaitingAttach {
            return Err(Error::InvalidState);
        }
        if peer.pid == 0 || endpoint == 0 || callback == 0 {
            return Err(Error::InvalidArgument);
        }
        self.binding = Some(Binding {
            peer,
            endpoint,
            callback,
        });
        self.phase = Phase::Attached;
        Ok(())
    }

    /// Responsive proves a callback from the bound application thread's
    /// main Looper, not that an APK has been bound or an Activity launched.
    pub fn acknowledge(&mut self, peer: Peer, sequence: u64, callback: u64) -> Result<(), Error> {
        let binding = self.binding.ok_or(Error::InvalidState)?;
        if self.permit.is_none_or(|p| p.sequence != sequence) {
            return Err(Error::Stale);
        }
        // Binder's oneway callbacks report PID zero. Their authenticated UID
        // and native profile plus the per-launch callback capability remain
        // mandatory; a reported synchronous PID must also match the binding.
        if peer.uid != binding.peer.uid
            || peer.profile != binding.peer.profile
            || (peer.pid != 0 && peer.pid != binding.peer.pid)
        {
            return Err(Error::PermissionDenied);
        }
        if callback != binding.callback {
            return Err(Error::Stale);
        }
        if self.phase != Phase::Attached {
            return Err(Error::InvalidState);
        }
        self.phase = Phase::Responsive;
        Ok(())
    }

    /// Only the native manager can schedule a bind on the admitted thread.
    pub fn begin_bind(&mut self, sequence: u64, endpoint: u64) -> Result<(), Error> {
        let binding = self.binding.ok_or(Error::InvalidState)?;
        if self.permit.is_none_or(|p| p.sequence != sequence) || endpoint != binding.endpoint {
            return Err(Error::Stale);
        }
        if self.phase != Phase::Responsive {
            return Err(Error::InvalidState);
        }
        self.phase = Phase::BindingApplication;
        Ok(())
    }

    /// finishAttachApplication is synchronous. Unlike a one-way ping result,
    /// it must carry the exact PID of the still-live application.
    pub fn finish_bind(
        &mut self,
        peer: Peer,
        sequence: u64,
        on_create_ns: i64,
    ) -> Result<(), Error> {
        let binding = self.binding.ok_or(Error::InvalidState)?;
        if binding.peer != peer {
            return Err(Error::PermissionDenied);
        }
        if self.permit.is_none_or(|p| p.sequence != sequence) {
            return Err(Error::Stale);
        }
        if self.phase != Phase::BindingApplication {
            return Err(Error::InvalidState);
        }
        if on_create_ns <= 0 {
            return Err(Error::InvalidArgument);
        }
        self.phase = Phase::Bound;
        Ok(())
    }

    /// Only the supervisor can select the task token and completion endpoint.
    pub fn launch(
        &mut self,
        sequence: u64,
        endpoint: u64,
        token: u64,
        callback: u64,
    ) -> Result<(), Error> {
        let binding = self.binding.ok_or(Error::InvalidState)?;
        if self.permit.is_none_or(|p| p.sequence != sequence) || binding.endpoint != endpoint {
            return Err(Error::Stale);
        }
        if self.phase != Phase::Bound {
            return Err(Error::InvalidState);
        }
        if token == 0 || callback == 0 || callback == token || callback == binding.callback {
            return Err(Error::InvalidArgument);
        }
        self.activity = Some((token, callback));
        self.phase = Phase::StartingActivity;
        Ok(())
    }

    pub fn started(
        &mut self,
        peer: Peer,
        sequence: u64,
        token: u64,
        callback: u64,
    ) -> Result<(), Error> {
        let binding = self.binding.ok_or(Error::InvalidState)?;
        if self.permit.is_none_or(|p| p.sequence != sequence)
            || self.activity != Some((token, callback))
        {
            return Err(Error::Stale);
        }
        if self.phase != Phase::StartingActivity {
            return Err(Error::InvalidState);
        }
        if peer.uid != binding.peer.uid
            || peer.profile != binding.peer.profile
            || (peer.pid != 0 && peer.pid != binding.peer.pid)
        {
            return Err(Error::PermissionDenied);
        }
        self.phase = Phase::Started;
        Ok(())
    }

    /// The adapter retains the endpoint and captures its launch sequence in
    /// the death cookie. Reusing a PID or endpoint token cannot revive it.
    pub fn died(&mut self, sequence: u64, endpoint: u64) -> Result<(), Error> {
        let binding = self.binding.ok_or(Error::InvalidState)?;
        if self.permit.is_none_or(|p| p.sequence != sequence) {
            return Err(Error::Stale);
        }
        if endpoint != binding.endpoint {
            return Err(Error::Stale);
        }
        if !matches!(
            self.phase,
            Phase::Attached
                | Phase::Responsive
                | Phase::BindingApplication
                | Phase::Bound
                | Phase::StartingActivity
                | Phase::Started
        ) {
            return Err(Error::InvalidState);
        }
        self.phase = Phase::Dead;
        Ok(())
    }

    pub fn snapshot(&self) -> (Phase, Option<LaunchPermit>, Option<Peer>) {
        (self.phase, self.permit, self.binding.map(|b| b.peer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PERMIT: LaunchPermit = LaunchPermit {
        uid: 10000,
        profile: 2,
        sequence: 7,
    };
    const APP: Peer = Peer {
        pid: 4,
        uid: 10000,
        profile: 2,
    };

    #[test]
    fn admission_and_callback_require_native_identity_and_current_launch() {
        let mut app = Application::new();
        app.authorize_launch(PERMIT).unwrap();
        let before = app.snapshot();
        for peer in [Peer { uid: 1002, ..APP }, Peer { profile: 3, ..APP }] {
            assert_eq!(app.attach(peer, 7, 101, 201), Err(Error::PermissionDenied));
            assert_eq!(app.snapshot(), before);
        }
        assert_eq!(app.attach(APP, 6, 101, 201), Err(Error::Stale));
        assert_eq!(app.attach(APP, 7, 0, 201), Err(Error::InvalidArgument));
        app.attach(APP, 7, 101, 201).unwrap();
        assert_eq!(
            app.authorize_launch(LaunchPermit {
                sequence: 8,
                ..PERMIT
            }),
            Err(Error::InvalidState)
        );
        assert_eq!(app.attach(APP, 7, 102, 202), Err(Error::InvalidState));
        assert_eq!(
            app.acknowledge(Peer { pid: 5, ..APP }, 7, 201),
            Err(Error::PermissionDenied)
        );
        assert_eq!(app.acknowledge(APP, 7, 202), Err(Error::Stale));
        assert_eq!(app.snapshot().0, Phase::Attached);
        app.acknowledge(Peer { pid: 0, ..APP }, 7, 201).unwrap();
        assert_eq!(app.snapshot().0, Phase::Responsive);
        assert_eq!(app.acknowledge(APP, 7, 201), Err(Error::InvalidState));
    }

    #[test]
    fn bind_completion_is_single_use_and_synchronous() {
        let mut app = Application::new();
        app.authorize_launch(PERMIT).unwrap();
        app.attach(APP, 7, 101, 201).unwrap();
        assert_eq!(app.begin_bind(7, 101), Err(Error::InvalidState));
        app.acknowledge(APP, 7, 201).unwrap();
        assert_eq!(app.finish_bind(APP, 7, 1), Err(Error::InvalidState));
        assert_eq!(app.begin_bind(7, 102), Err(Error::Stale));
        assert_eq!(app.begin_bind(8, 101), Err(Error::Stale));
        app.begin_bind(7, 101).unwrap();
        assert_eq!(app.begin_bind(7, 101), Err(Error::InvalidState));
        for peer in [
            Peer { pid: 0, ..APP },
            Peer { pid: 5, ..APP },
            Peer { uid: 1002, ..APP },
            Peer { profile: 3, ..APP },
        ] {
            assert_eq!(app.finish_bind(peer, 7, 1), Err(Error::PermissionDenied));
        }
        assert_eq!(app.finish_bind(APP, 8, 1), Err(Error::Stale));
        assert_eq!(app.finish_bind(APP, 7, 0), Err(Error::InvalidArgument));
        assert_eq!(app.snapshot().0, Phase::BindingApplication);
        app.finish_bind(APP, 7, 42).unwrap();
        assert_eq!(app.finish_bind(APP, 7, 42), Err(Error::InvalidState));
        assert_eq!(app.snapshot().0, Phase::Bound);
        app.died(7, 101).unwrap();
        assert_eq!(app.finish_bind(APP, 7, 42), Err(Error::InvalidState));
        app.authorize_launch(LaunchPermit {
            sequence: 8,
            ..PERMIT
        })
        .unwrap();
        app.attach(APP, 8, 101, 201).unwrap();
        app.acknowledge(APP, 8, 201).unwrap();
        app.begin_bind(8, 101).unwrap();
        app.died(8, 101).unwrap();
        assert_eq!(app.finish_bind(APP, 8, 42), Err(Error::InvalidState));
    }

    #[test]
    fn activity_start_requires_bound_owner_and_separate_callback() {
        for finish in [false, true] {
            let mut app = Application::new();
            app.authorize_launch(PERMIT).unwrap();
            app.attach(APP, 7, 101, 201).unwrap();
            app.acknowledge(APP, 7, 201).unwrap();
            app.begin_bind(7, 101).unwrap();
            assert_eq!(app.launch(7, 101, 301, 401), Err(Error::InvalidState));
            app.finish_bind(APP, 7, 42).unwrap();
            assert_eq!(app.launch(7, 101, 301, 201), Err(Error::InvalidArgument));
            assert_eq!(app.launch(7, 102, 301, 401), Err(Error::Stale));
            app.launch(7, 101, 301, 401).unwrap();
            assert_eq!(app.launch(7, 101, 301, 401), Err(Error::InvalidState));
            assert_eq!(app.started(APP, 7, 302, 401), Err(Error::Stale));
            assert_eq!(app.started(APP, 7, 301, 201), Err(Error::Stale));
            assert_eq!(app.started(APP, 8, 301, 401), Err(Error::Stale));
            for peer in [
                Peer { uid: 1003, ..APP },
                Peer { profile: 1, ..APP },
                Peer { pid: 5, ..APP },
            ] {
                assert_eq!(app.started(peer, 7, 301, 401), Err(Error::PermissionDenied));
            }
            if finish {
                app.started(Peer { pid: 0, ..APP }, 7, 301, 401).unwrap();
                assert_eq!(app.snapshot().0, Phase::Started);
                assert_eq!(app.started(APP, 7, 301, 401), Err(Error::InvalidState));
            }
            app.died(7, 101).unwrap();
            assert_eq!(app.started(APP, 7, 301, 401), Err(Error::InvalidState));
        }
    }

    #[test]
    fn dead_binding_cannot_revoke_or_acknowledge_a_later_pid_reuse() {
        let mut app = Application::new();
        app.authorize_launch(PERMIT).unwrap();
        app.attach(APP, 7, 101, 201).unwrap();
        app.died(7, 101).unwrap();
        assert_eq!(app.acknowledge(APP, 7, 201), Err(Error::InvalidState));
        assert_eq!(app.authorize_launch(PERMIT), Err(Error::Stale));
        app.authorize_launch(LaunchPermit {
            sequence: 8,
            ..PERMIT
        })
        .unwrap();
        app.attach(APP, 8, 101, 201).unwrap();
        assert_eq!(app.died(7, 101), Err(Error::Stale));
        assert_eq!(app.acknowledge(APP, 7, 201), Err(Error::Stale));
        app.acknowledge(APP, 8, 201).unwrap();
        app.died(8, 101).unwrap();
        assert_eq!(app.snapshot().0, Phase::Dead);
    }
}
