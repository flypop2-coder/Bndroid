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
#[repr(u8)]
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
    Pausing,
    Stopping,
    Destroying,
    Finished,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FinishEvent {
    Request,
    Paused,
    Stopped,
    Destroyed,
}

/// Only the foreground Activity can cover itself or finish. One transition
/// at a time is allowed, including while the caller is being restored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum TaskEvent {
    Open = 1,
    ParentPaused,
    ParentStopped,
    ChildResumed,
    Close,
    ChildPaused,
    ChildStopped,
    ChildDestroyed,
    ParentResumed,
    NewIntent,
    IntentPaused,
    IntentResumed,
    ReplaceParent,
    ReplacingPaused,
    ReplacingStopped,
    ReplacingDestroyed,
    ReplacementResumed,
    ClearTop,
    ClearPaused,
    ClearStopped,
    ClearDestroyed,
    ClearResumed,
    RecreateTop,
    ClearRecreated,
    Reorder,
    ReorderPaused,
    ReorderStopped,
    ReorderResumed,
    ForwardRoot,
    SkippedResume,
    ForwardChild,
}

#[derive(Clone, Copy)]
struct Clearance {
    target: u64,
    recreate: bool,
}

// The manager retains a matching number of live Binder tokens. The root
// occupies the first screen in the task, outside this array of visits.
pub const MAX_VISITS: usize = 7;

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
    redirected: bool,
    visits: [u64; MAX_VISITS],
    depth: usize,
    expected: TaskEvent,
    clearance: Option<Clearance>,
    moving: Option<u64>,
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
            redirected: false,
            visits: [0; MAX_VISITS],
            depth: 0,
            expected: TaskEvent::Open,
            clearance: None,
            moving: None,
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
        self.redirected = false;
        self.visits.fill(0);
        self.depth = 0;
        self.expected = TaskEvent::Open;
        self.clearance = None;
        self.moving = None;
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

    /// The launching root may hand off once, before its first resume.
    /// Switch both capabilities so its queued callback cannot publish
    /// readiness for the replacement. Only the supervisor creates tokens.
    pub fn redirect(
        &mut self,
        peer: Peer,
        sequence: u64,
        previous: u64,
        token: u64,
        callback: u64,
    ) -> Result<(), Error> {
        let binding = self.binding.ok_or(Error::InvalidState)?;
        if binding.peer != peer {
            return Err(Error::PermissionDenied);
        }
        if self.phase != Phase::StartingActivity || self.redirected {
            return Err(Error::InvalidState);
        }
        let (root, old_callback) = self.activity.ok_or(Error::InvalidState)?;
        if previous != root || self.permit.is_none_or(|p| p.sequence != sequence) {
            return Err(Error::Stale);
        }
        let reserved = [0, root, old_callback, binding.callback, binding.endpoint];
        if token == callback || reserved.contains(&token) || reserved.contains(&callback) {
            return Err(Error::InvalidArgument);
        }
        self.activity = Some((token, callback));
        self.redirected = true;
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

    pub fn task_event(
        &mut self,
        peer: Peer,
        sequence: u64,
        caller: u64,
        child: u64,
        event: TaskEvent,
    ) -> Result<(), Error> {
        use TaskEvent::*;
        let binding = self.binding.ok_or(Error::InvalidState)?;
        let (root, _) = self.activity.ok_or(Error::InvalidState)?;
        if self.phase != Phase::Started {
            return Err(Error::InvalidState);
        }
        if self.permit.is_none_or(|permit| permit.sequence != sequence) {
            return Err(Error::Stale);
        }
        let asynchronous = matches!(
            event,
            ParentStopped
                | ChildResumed
                | ChildStopped
                | ChildDestroyed
                | ParentResumed
                | IntentResumed
                | ReplacingStopped
                | ReplacingDestroyed
                | ReplacementResumed
                | SkippedResume
                | ClearStopped
                | ClearDestroyed
                | ClearResumed
                | ClearRecreated
                | ReorderStopped
                | ReorderResumed
        );
        if peer.uid != binding.peer.uid
            || peer.profile != binding.peer.profile
            || (peer.pid != binding.peer.pid && !(asynchronous && peer.pid == 0))
        {
            return Err(Error::PermissionDenied);
        }
        let live = &self.visits[..self.depth];
        if matches!(
            event,
            Reorder | ReorderPaused | ReorderStopped | ReorderResumed
        ) {
            return self.reorder(root, caller, child, event);
        }
        // CLEAR_TOP first drops stopped ancestors in reverse order. A
        // standard target is destroyed too and must acquire a distinct,
        // supervisor-issued token before it can resume in its original slot.
        if matches!(
            event,
            ClearTop
                | RecreateTop
                | ClearPaused
                | ClearStopped
                | ClearDestroyed
                | ClearRecreated
                | ClearResumed
        ) {
            if caller != live.last().copied().unwrap_or(root) {
                return Err(Error::Stale);
            }
            if matches!(event, ClearTop | RecreateTop) {
                if !matches!(self.expected, Open | Close) || self.clearance.is_some() {
                    return Err(Error::InvalidState);
                }
                if (event == ClearTop && caller == child)
                    || (child != root && !live.contains(&child))
                {
                    return Err(Error::Stale);
                }
                self.clearance = Some(Clearance {
                    target: child,
                    recreate: event == RecreateTop,
                });
                self.expected = ClearPaused;
                return Ok(());
            }
            if self.expected != event {
                return Err(Error::InvalidState);
            }
            let active = self.clearance.ok_or(Error::InvalidState)?;
            if event == ClearRecreated {
                if !active.recreate
                    || caller != active.target
                    || child == 0
                    || child == root
                    || live.contains(&child)
                {
                    return Err(Error::Stale);
                }
                if self.depth == 0 {
                    self.activity.as_mut().ok_or(Error::InvalidState)?.0 = child;
                } else {
                    self.visits[self.depth - 1] = child;
                }
                self.clearance = Some(Clearance {
                    target: child,
                    recreate: false,
                });
                self.expected = ClearResumed;
                return Ok(());
            }
            if active.target != child {
                return Err(Error::Stale);
            }
            self.expected = match event {
                ClearPaused => ClearStopped,
                ClearStopped if caller == child && active.recreate => ClearRecreated,
                ClearStopped => ClearDestroyed,
                ClearDestroyed => {
                    if live.is_empty() || caller == child {
                        return Err(Error::InvalidState);
                    }
                    self.depth -= 1;
                    self.visits[self.depth] = 0;
                    if self.visits[..self.depth].last().copied().unwrap_or(root) != child {
                        ClearDestroyed
                    } else if active.recreate {
                        ClearRecreated
                    } else {
                        ClearResumed
                    }
                }
                ClearResumed => {
                    if caller != child {
                        return Err(Error::Stale);
                    }
                    self.clearance = None;
                    if live.is_empty() { Open } else { Close }
                }
                _ => unreachable!(),
            };
            return Ok(());
        }
        // A new Intent consumes no stack slot. Keep the exact foreground token
        // throughout pause, delivery and resume, including at the depth limit.
        if matches!(event, NewIntent | IntentPaused | IntentResumed) {
            if caller != live.last().copied().unwrap_or(root) || child != caller {
                return Err(Error::Stale);
            }
            self.expected = match (self.expected, event) {
                (Open | Close, NewIntent) => IntentPaused,
                (IntentPaused, IntentPaused) => IntentResumed,
                (IntentResumed, IntentResumed) => {
                    if live.is_empty() {
                        Open
                    } else {
                        Close
                    }
                }
                _ => return Err(Error::InvalidState),
            };
            return Ok(());
        }
        // An Activity may forward and finish in onCreate. Only the
        // authenticated foreground token can install its replacement. The
        // pending resume acknowledgment must still name the old token.
        if matches!(event, ForwardRoot | ForwardChild) {
            if live.len() == MAX_VISITS
                || (event == ForwardRoot
                    && (self.expected != ReplacementResumed || self.depth != 0))
                || (event == ForwardChild && (self.expected != ChildResumed || self.depth == 0))
            {
                return Err(Error::InvalidState);
            }
            if caller != live.last().copied().unwrap_or(root)
                || child == 0
                || child == root
                || live.contains(&child)
            {
                return Err(Error::Stale);
            }
            self.visits[self.depth] = child;
            self.depth += 1;
            self.expected = SkippedResume;
            return Ok(());
        }
        if event == ReplacementResumed {
            if self.expected != event {
                return Err(Error::InvalidState);
            }
            if caller != live.last().copied().unwrap_or(root) || child != caller {
                return Err(Error::Stale);
            }
            self.expected = if live.is_empty() { Open } else { Close };
            return Ok(());
        }
        if child == 0 || child == root {
            return Err(Error::InvalidArgument);
        }
        if event == Open {
            if !matches!(self.expected, Open | Close) || live.len() == MAX_VISITS {
                return Err(Error::InvalidState);
            }
            if caller != live.last().copied().unwrap_or(root) || live.contains(&child) {
                return Err(Error::Stale);
            }
            self.visits[self.depth] = child;
            self.depth += 1;
            self.expected = ParentPaused;
            return Ok(());
        }
        let (&current, parents) = live.split_last().ok_or(Error::InvalidState)?;
        let owner = if matches!(
            event,
            ParentPaused
                | ParentStopped
                | ParentResumed
                | ReplaceParent
                | SkippedResume
                | ReplacingPaused
                | ReplacingStopped
                | ReplacingDestroyed
        ) {
            parents.last().copied().unwrap_or(root)
        } else {
            current
        };
        if current != child || owner != caller {
            return Err(Error::Stale);
        }
        // A caller can finish immediately after startActivity. Its cover
        // transaction is already queued. Consume that pause and stop before
        // destroying the old token and moving the queued child into its slot.
        if self.expected == ParentPaused && event == ReplaceParent {
            self.expected = ReplacingPaused;
            return Ok(());
        }
        if self.expected != event {
            return Err(Error::InvalidState);
        }
        self.expected = match event {
            Open | NewIntent | IntentPaused | IntentResumed | ReplaceParent
            | ReplacementResumed | ClearTop | ClearPaused | ClearStopped | ClearDestroyed
            | ClearResumed | RecreateTop | ClearRecreated | Reorder | ReorderPaused
            | ReorderStopped | ReorderResumed | ForwardRoot | ForwardChild => unreachable!(),
            SkippedResume => ReplacingDestroyed,
            ReplacingPaused => ReplacingStopped,
            ReplacingStopped => ReplacingDestroyed,
            ReplacingDestroyed => {
                self.depth -= 1;
                self.visits[self.depth] = 0;
                if self.depth == 0 {
                    self.activity.as_mut().unwrap().0 = child;
                } else {
                    self.visits[self.depth - 1] = child;
                }
                ReplacementResumed
            }
            ParentPaused => ParentStopped,
            ParentStopped => ChildResumed,
            ChildResumed => Close,
            Close => ChildPaused,
            ChildPaused => ChildStopped,
            ChildStopped => ChildDestroyed,
            ChildDestroyed => ParentResumed,
            ParentResumed => {
                self.depth -= 1;
                self.visits[self.depth] = 0;
                if self.depth == 0 { Open } else { Close }
            }
        };
        Ok(())
    }

    /// A move does not grant a new token or destroy the old top. Keep the
    /// original order through pause. After the matching stop, rotate only
    /// the suffix beginning with the chosen Activity. A root move promotes
    /// the first child to be the new owner of final teardown.
    fn reorder(
        &mut self,
        root: u64,
        caller: u64,
        target: u64,
        event: TaskEvent,
    ) -> Result<(), Error> {
        use TaskEvent::*;
        let live = &mut self.visits[..self.depth];
        let current = live.last().copied().ok_or(Error::InvalidState)?;
        if caller != current {
            return Err(Error::Stale);
        }
        if event == Reorder {
            if self.expected != Close || self.moving.is_some() {
                return Err(Error::InvalidState);
            }
            if target == current || (target != root && !live.contains(&target)) {
                return Err(Error::Stale);
            }
            self.moving = Some(target);
            self.expected = ReorderPaused;
            return Ok(());
        }
        if self.expected != event {
            return Err(Error::InvalidState);
        }
        if self.moving != Some(target) {
            return Err(Error::Stale);
        }
        self.expected = match event {
            ReorderPaused => ReorderStopped,
            ReorderStopped => {
                if target == root {
                    self.activity.as_mut().ok_or(Error::InvalidState)?.0 = live[0];
                    live.rotate_left(1);
                    live[self.depth - 1] = root;
                } else {
                    let start = live
                        .iter()
                        .position(|&token| token == target)
                        .ok_or(Error::Stale)?;
                    live[start..].rotate_left(1);
                }
                ReorderResumed
            }
            ReorderResumed => {
                if target != current {
                    return Err(Error::Stale);
                }
                self.moving = None;
                Close
            }
            _ => return Err(Error::InvalidState),
        };
        Ok(())
    }

    /// One task, one final transition. A finish request and activityPaused
    /// are synchronous. Only the final two reports use one-way Binder.
    pub fn finish_activity(
        &mut self,
        peer: Peer,
        sequence: u64,
        token: u64,
        event: FinishEvent,
    ) -> Result<(), Error> {
        let binding = self.binding.ok_or(Error::InvalidState)?;
        if self.permit.is_none_or(|permit| permit.sequence != sequence)
            || self.activity.is_none_or(|activity| activity.0 != token)
        {
            return Err(Error::Stale);
        }
        let oneway = matches!(event, FinishEvent::Stopped | FinishEvent::Destroyed);
        if peer.uid != binding.peer.uid
            || peer.profile != binding.peer.profile
            || (peer.pid != binding.peer.pid && !(oneway && peer.pid == 0))
        {
            return Err(Error::PermissionDenied);
        }
        if self.depth != 0 || self.expected != TaskEvent::Open {
            return Err(Error::InvalidState);
        }
        self.phase = match (self.phase, event) {
            (Phase::Started, FinishEvent::Request) => Phase::Pausing,
            (Phase::Pausing, FinishEvent::Paused) => Phase::Stopping,
            (Phase::Stopping, FinishEvent::Stopped) => Phase::Destroying,
            (Phase::Destroying, FinishEvent::Destroyed) => Phase::Finished,
            _ => return Err(Error::InvalidState),
        };
        Ok(())
    }

    /// The root called finish() and immediately relaunched the app from
    /// the same main-thread callback. Reuse the queued pause, but never
    /// accept another start after the client acknowledges that pause.
    pub fn replace_finishing_root(
        &mut self,
        peer: Peer,
        sequence: u64,
        root: u64,
        next: u64,
    ) -> Result<(), Error> {
        if self.phase != Phase::Pausing
            || self.depth != 0
            || self.expected != TaskEvent::Open
            || self.clearance.is_some()
            || self.moving.is_some()
        {
            return Err(Error::InvalidState);
        }
        let binding = self.binding.ok_or(Error::InvalidState)?;
        if peer != binding.peer || peer.pid == 0 {
            return Err(Error::PermissionDenied);
        }
        if self.permit.is_none_or(|p| p.sequence != sequence)
            || self.activity.is_none_or(|a| a.0 != root)
        {
            return Err(Error::Stale);
        }
        if next == 0 || next == root {
            return Err(Error::InvalidArgument);
        }
        self.phase = Phase::Started;
        self.visits[0] = next;
        self.depth = 1;
        self.expected = TaskEvent::ReplacingPaused;
        Ok(())
    }
    /// A destroyed task does not imply a dead process. A worker may still
    /// finish a synchronous package lookup or notification-channel setup.
    /// The service adapter must still restrict the operation and payload.
    pub fn finishing_process(&self, peer: Peer, sequence: u64) -> bool {
        self.phase == Phase::Finished
            && peer.pid != 0
            && self.permit.is_some_and(|p| p.sequence == sequence)
            && self.binding.is_some_and(|b| b.peer == peer)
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
                | Phase::Pausing
                | Phase::Stopping
                | Phase::Destroying
                | Phase::Finished
        ) {
            return Err(Error::InvalidState);
        }
        self.phase = Phase::Dead;
        Ok(())
    }

    pub fn launching_child(&self) -> bool {
        self.phase == Phase::Started && self.depth > 0 && self.expected == TaskEvent::ChildResumed
    }

    /// Only a destroyed child lets a parent queue work from its resume
    /// callback. The ack for that callback still has to match the old pair.
    pub fn returning_to_parent(&self) -> bool {
        self.phase == Phase::Started && self.depth > 0 && self.expected == TaskEvent::ParentResumed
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
    fn replacement_root_invalidates_the_old_start_and_finish_authority() {
        let mut app = Application::new();
        app.authorize_launch(PERMIT).unwrap();
        app.attach(APP, 7, 101, 201).unwrap();
        app.acknowledge(APP, 7, 201).unwrap();
        app.begin_bind(7, 101).unwrap();
        app.finish_bind(APP, 7, 42).unwrap();
        app.launch(7, 101, 301, 401).unwrap();
        assert_eq!(
            app.redirect(Peer { pid: 0, ..APP }, 7, 301, 302, 402),
            Err(Error::PermissionDenied)
        );
        assert_eq!(app.redirect(APP, 8, 301, 302, 402), Err(Error::Stale));
        assert_eq!(app.redirect(APP, 7, 302, 302, 402), Err(Error::Stale));
        for bad in [0, 101, 201, 301, 401, 402] {
            assert_eq!(
                app.redirect(APP, 7, 301, bad, 402),
                Err(Error::InvalidArgument)
            );
        }
        app.redirect(APP, 7, 301, 302, 402).unwrap();
        assert_eq!(
            app.redirect(APP, 7, 302, 303, 403),
            Err(Error::InvalidState)
        );
        assert_eq!(app.started(APP, 7, 301, 401), Err(Error::Stale));
        assert_eq!(app.started(APP, 7, 302, 401), Err(Error::Stale));
        app.started(Peer { pid: 0, ..APP }, 7, 302, 402).unwrap();
        assert_eq!(
            app.finish_activity(APP, 7, 301, FinishEvent::Request),
            Err(Error::Stale)
        );
        app.finish_activity(APP, 7, 302, FinishEvent::Request)
            .unwrap();
    }

    fn started_application() -> Application {
        let mut app = Application::new();
        app.authorize_launch(PERMIT).unwrap();
        app.attach(APP, 7, 101, 201).unwrap();
        app.acknowledge(APP, 7, 201).unwrap();
        app.begin_bind(7, 101).unwrap();
        app.finish_bind(APP, 7, 42).unwrap();
        app.launch(7, 101, 301, 401).unwrap();
        app.started(APP, 7, 301, 401).unwrap();
        app
    }

    #[test]
    fn forwarding_in_child_on_create_preserves_the_suspended_parent() {
        use TaskEvent::*;
        let mut app = started_application();
        let async_peer = Peer { pid: 0, ..APP };
        app.task_event(APP, 7, 301, 501, Open).unwrap();
        app.task_event(APP, 7, 301, 501, ParentPaused).unwrap();
        app.task_event(async_peer, 7, 301, 501, ParentStopped)
            .unwrap();
        assert!(app.launching_child());
        assert_eq!(
            app.task_event(async_peer, 7, 501, 502, ForwardChild),
            Err(Error::PermissionDenied)
        );
        for (old, next) in [(301, 502), (501, 301), (501, 501), (501, 0)] {
            assert_eq!(
                app.task_event(APP, 7, old, next, ForwardChild),
                Err(Error::Stale)
            );
        }
        app.task_event(APP, 7, 501, 502, ForwardChild).unwrap();
        assert!(
            app.task_event(async_peer, 7, 301, 501, ChildResumed)
                .is_err()
        );
        app.task_event(async_peer, 7, 501, 502, SkippedResume)
            .unwrap();
        app.task_event(async_peer, 7, 501, 502, ReplacingDestroyed)
            .unwrap();
        app.task_event(async_peer, 7, 502, 502, ReplacementResumed)
            .unwrap();
        assert!(app.task_event(APP, 7, 501, 501, Close).is_err());
        app.task_event(APP, 7, 502, 502, Close).unwrap();
        app.task_event(APP, 7, 502, 502, ChildPaused).unwrap();
        app.task_event(async_peer, 7, 502, 502, ChildStopped)
            .unwrap();
        app.task_event(async_peer, 7, 502, 502, ChildDestroyed)
            .unwrap();
        app.task_event(async_peer, 7, 301, 502, ParentResumed)
            .unwrap();
        assert!(app.task_event(APP, 7, 301, 503, Open).is_ok());
    }

    #[test]
    fn finish_after_launch_retires_only_the_immediate_caller() {
        use TaskEvent::*;
        let mut app = started_application();
        let one_way = Peer { pid: 0, ..APP };
        for (old, new) in [(301, 501), (501, 502)] {
            app.task_event(APP, 7, old, new, Open).unwrap();
            assert_eq!(
                app.task_event(one_way, 7, old, new, ReplaceParent),
                Err(Error::PermissionDenied)
            );
            assert_eq!(
                app.task_event(APP, 7, old, new + 1, ReplaceParent),
                Err(Error::Stale)
            );
            app.task_event(APP, 7, old, new, ReplaceParent).unwrap();
            assert_eq!(
                app.task_event(APP, 7, old, new, ParentPaused),
                Err(Error::InvalidState)
            );
            app.task_event(APP, 7, old, new, ReplacingPaused).unwrap();
            assert!(
                app.task_event(one_way, 7, old, new, ReplacingDestroyed)
                    .is_err()
            );
            app.task_event(one_way, 7, old, new, ReplacingStopped)
                .unwrap();
            app.task_event(one_way, 7, old, new, ReplacingDestroyed)
                .unwrap();
            assert_eq!(
                app.finish_activity(APP, 7, old, FinishEvent::Request),
                Err(Error::Stale)
            );
            assert!(
                app.task_event(APP, 7, old, new, ReplacementResumed)
                    .is_err()
            );
            app.task_event(one_way, 7, new, new, ReplacementResumed)
                .unwrap();
            assert_eq!(app.depth, 0);
            assert_eq!(app.activity.unwrap().0, new);
        }
        for (who, what) in [
            (502, Open),
            (502, ParentPaused),
            (502, ParentStopped),
            (600, ChildResumed),
        ] {
            app.task_event(APP, 7, who, 600, what).unwrap();
        }
        for what in [
            Open,
            ReplaceParent,
            ReplacingPaused,
            ReplacingStopped,
            ReplacingDestroyed,
        ] {
            app.task_event(APP, 7, 600, 601, what).unwrap();
        }
        assert_eq!(app.depth, 1);
        app.task_event(one_way, 7, 601, 601, ReplacementResumed)
            .unwrap();
        assert!(app.task_event(APP, 7, 600, 601, Close).is_err());
        for what in [Close, ChildPaused, ChildStopped, ChildDestroyed] {
            app.task_event(APP, 7, 601, 601, what).unwrap();
        }
        app.task_event(one_way, 7, 502, 601, ParentResumed).unwrap();
        app.finish_activity(APP, 7, 502, FinishEvent::Request)
            .unwrap();
    }

    #[test]
    fn moves_preserve_every_instance_and_restore_in_stack_order() {
        use TaskEvent::*;
        let asynchronous = Peer { pid: 0, ..APP };
        for depth in 1..=MAX_VISITS {
            for index in 0..depth {
                let mut app = started_application();
                let mut order = [0u64; MAX_VISITS + 1];
                order[0] = 301;
                for i in 1..=depth {
                    let before = order[i - 1];
                    let token = before + 1;
                    order[i] = token;
                    for step in [Open, ParentPaused, ParentStopped] {
                        app.task_event(APP, 7, before, token, step).unwrap();
                    }
                    app.task_event(asynchronous, 7, token, token, ChildResumed)
                        .unwrap();
                }
                let top = order[depth];
                let target = order[index];
                for bad in [top, 0, 501] {
                    assert_eq!(app.task_event(APP, 7, top, bad, Reorder), Err(Error::Stale));
                }
                assert_eq!(
                    app.task_event(asynchronous, 7, top, target, Reorder),
                    Err(Error::PermissionDenied)
                );
                app.task_event(APP, 7, top, target, Reorder).unwrap();
                assert_eq!(
                    app.task_event(APP, 7, top, target, ReorderStopped),
                    Err(Error::InvalidState)
                );
                assert_eq!(
                    app.task_event(APP, 7, top, target, ClearTop),
                    Err(Error::InvalidState)
                );
                assert_eq!(
                    app.task_event(APP, 7, top, top, ReorderPaused),
                    Err(Error::Stale)
                );
                assert_eq!(
                    app.task_event(APP, 6, top, target, ReorderPaused),
                    Err(Error::Stale)
                );
                app.task_event(APP, 7, top, target, ReorderPaused).unwrap();
                assert_eq!(&app.visits[..depth], &order[1..=depth]);
                assert!(app.task_event(APP, 7, target, top, ReorderStopped).is_err());
                app.task_event(asynchronous, 7, top, target, ReorderStopped)
                    .unwrap();
                order[index..=depth].rotate_left(1);
                assert_eq!(app.activity.unwrap().0, order[0]);
                assert_eq!(&app.visits[..depth], &order[1..=depth]);
                assert_eq!(
                    app.task_event(APP, 7, top, target, ReorderResumed),
                    Err(Error::Stale)
                );
                app.task_event(asynchronous, 7, target, target, ReorderResumed)
                    .unwrap();
                assert_eq!(app.expected, Close);
                assert_eq!(app.depth, depth);
                for i in (1..=depth).rev() {
                    let owner = order[i];
                    for step in [Close, ChildPaused, ChildStopped, ChildDestroyed] {
                        app.task_event(APP, 7, owner, owner, step).unwrap();
                    }
                    app.task_event(asynchronous, 7, order[i - 1], owner, ParentResumed)
                        .unwrap();
                }
                app.finish_activity(APP, 7, order[0], FinishEvent::Request)
                    .unwrap();
            }
        }
    }
    #[test]
    fn clear_top_checks_each_departing_token_and_retains_the_target() {
        use TaskEvent::*;
        let asynchronous = Peer { pid: 0, ..APP };
        for depth in 0..MAX_VISITS {
            let mut app = started_application();
            for i in 0..MAX_VISITS {
                let top = 301 + i as u64;
                for event in [Open, ParentPaused, ParentStopped] {
                    app.task_event(APP, 7, top, top + 1, event).unwrap();
                }
                app.task_event(asynchronous, 7, top + 1, top + 1, ChildResumed)
                    .unwrap();
            }
            let current = 301 + MAX_VISITS as u64;
            let target = 301 + depth as u64;
            for invalid in [0, current, current + 1] {
                assert_eq!(
                    app.task_event(APP, 7, current, invalid, ClearTop),
                    Err(Error::Stale)
                );
            }
            assert_eq!(
                app.task_event(asynchronous, 7, current, target, ClearTop),
                Err(Error::PermissionDenied)
            );
            app.task_event(APP, 7, current, target, ClearTop).unwrap();
            assert_eq!(
                app.task_event(APP, 7, current, target, ClearTop),
                Err(Error::InvalidState)
            );
            assert_eq!(
                app.task_event(APP, 7, current, target, ClearDestroyed),
                Err(Error::InvalidState)
            );
            assert_eq!(
                app.task_event(APP, 7, current, current, NewIntent),
                Err(Error::InvalidState)
            );
            assert_eq!(
                app.task_event(APP, 7, current, current, Close),
                Err(Error::InvalidState)
            );
            assert_eq!(
                app.task_event(APP, 8, current, target, ClearPaused),
                Err(Error::Stale)
            );
            app.task_event(APP, 7, current, target, ClearPaused)
                .unwrap();
            app.task_event(asynchronous, 7, current, target, ClearStopped)
                .unwrap();
            for token in (target + 1..=current).rev() {
                assert_eq!(
                    app.task_event(asynchronous, 7, token, target + 1, ClearDestroyed),
                    Err(Error::Stale)
                );
                app.task_event(asynchronous, 7, token, target, ClearDestroyed)
                    .unwrap();
                assert_eq!(
                    app.task_event(asynchronous, 7, token, target, ClearDestroyed),
                    Err(Error::Stale)
                );
            }
            assert_eq!(
                app.finish_activity(APP, 7, 301, FinishEvent::Request),
                Err(Error::InvalidState)
            );
            app.task_event(asynchronous, 7, target, target, ClearResumed)
                .unwrap();
            assert_eq!(app.depth, depth);
            assert!(app.clearance.is_none());
            app.task_event(APP, 7, target, target, NewIntent).unwrap();
        }
    }

    #[test]
    fn clear_top_recreates_standard_targets_even_at_root_or_top() {
        use TaskEvent::*;
        let asynchronous = Peer { pid: 0, ..APP };
        for count in 0..=MAX_VISITS {
            for depth in 0..=count {
                let mut app = started_application();
                for i in 0..count {
                    let top = 301 + i as u64;
                    for event in [Open, ParentPaused, ParentStopped] {
                        app.task_event(APP, 7, top, top + 1, event).unwrap();
                    }
                    app.task_event(asynchronous, 7, top + 1, top + 1, ChildResumed)
                        .unwrap();
                }
                let current = 301 + count as u64;
                let target = 301 + depth as u64;
                app.task_event(APP, 7, current, target, RecreateTop)
                    .unwrap();
                app.task_event(APP, 7, current, target, ClearPaused)
                    .unwrap();
                app.task_event(asynchronous, 7, current, target, ClearStopped)
                    .unwrap();
                for id in (target + 1..=current).rev() {
                    app.task_event(asynchronous, 7, id, target, ClearDestroyed)
                        .unwrap();
                }
                assert_eq!(
                    app.task_event(asynchronous, 7, target, target, ClearResumed),
                    Err(Error::InvalidState)
                );
                for old in [0, 301, target] {
                    assert_eq!(
                        app.task_event(asynchronous, 7, target, old, ClearRecreated),
                        Err(Error::Stale)
                    );
                }
                app.task_event(asynchronous, 7, target, 901, ClearRecreated)
                    .unwrap();
                assert_eq!(
                    app.task_event(asynchronous, 7, target, target, ClearResumed),
                    Err(Error::Stale)
                );
                app.task_event(asynchronous, 7, 901, 901, ClearResumed)
                    .unwrap();
                assert_eq!(app.depth, depth);
                if depth == 0 {
                    assert_eq!(
                        app.finish_activity(APP, 7, target, FinishEvent::Request),
                        Err(Error::Stale)
                    );
                    app.finish_activity(APP, 7, 901, FinishEvent::Request)
                        .unwrap();
                } else {
                    app.task_event(APP, 7, 901, 901, Close).unwrap();
                }
            }
        }
    }

    #[test]
    fn a_new_intent_keeps_the_resumed_token_and_original_parent() {
        use TaskEvent::*;
        let mut app = started_application();
        let asynchronous = Peer { pid: 0, ..APP };
        for depth in 0..=MAX_VISITS {
            let top = 301 + depth as u64;
            let child = top + 1;
            assert_eq!(
                app.task_event(APP, 7, top, child, NewIntent),
                Err(Error::Stale)
            );
            assert_eq!(
                app.task_event(APP, 7, top - 1, top - 1, NewIntent),
                Err(Error::Stale)
            );
            assert_eq!(
                app.task_event(asynchronous, 7, top, top, NewIntent),
                Err(Error::PermissionDenied)
            );
            assert_eq!(
                app.task_event(APP, 6, top, top, NewIntent),
                Err(Error::Stale)
            );
            app.task_event(APP, 7, top, top, NewIntent).unwrap();
            assert_eq!(
                app.finish_activity(APP, 7, 301, FinishEvent::Request),
                Err(Error::InvalidState)
            );
            assert_eq!(
                app.task_event(APP, 7, top, child, Open),
                Err(Error::InvalidState)
            );
            assert_eq!(
                app.task_event(APP, 7, top, top, NewIntent),
                Err(Error::InvalidState)
            );
            assert_eq!(
                app.task_event(APP, 7, top, top, IntentResumed),
                Err(Error::InvalidState)
            );
            assert_eq!(
                app.task_event(asynchronous, 7, top, top, IntentPaused),
                Err(Error::PermissionDenied)
            );
            app.task_event(APP, 7, top, top, IntentPaused).unwrap();
            assert_eq!(
                app.task_event(APP, 7, top, top, IntentPaused),
                Err(Error::InvalidState)
            );
            assert_eq!(
                app.task_event(asynchronous, 7, child, child, IntentResumed),
                Err(Error::Stale)
            );
            app.task_event(asynchronous, 7, top, top, IntentResumed)
                .unwrap();
            assert_eq!(app.depth, depth);
            if depth < MAX_VISITS {
                for event in [Open, ParentPaused, ParentStopped] {
                    app.task_event(APP, 7, top, child, event).unwrap();
                }
                app.task_event(asynchronous, 7, child, child, ChildResumed)
                    .unwrap();
            }
        }
        for depth in (1..=MAX_VISITS).rev() {
            let top = 301 + depth as u64;
            for event in [Close, ChildPaused, ChildStopped, ChildDestroyed] {
                app.task_event(APP, 7, top, top, event).unwrap();
            }
            app.task_event(asynchronous, 7, top - 1, top, ParentResumed)
                .unwrap();
        }
        app.finish_activity(APP, 7, 301, FinishEvent::Request)
            .unwrap();
    }

    #[test]
    fn a_subordinate_activity_must_return_to_its_own_parent_before_final_finish() {
        use TaskEvent::*;
        let mut app = started_application();
        let events = [
            Open,
            ParentPaused,
            ParentStopped,
            ChildResumed,
            Close,
            ChildPaused,
            ChildStopped,
            ChildDestroyed,
            ParentResumed,
        ];
        for child in [601, 602] {
            for event in events {
                let token = if matches!(event, Open | ParentPaused | ParentStopped | ParentResumed)
                {
                    301
                } else {
                    child
                };
                let sender = if matches!(event, Open | Close | ParentPaused | ChildPaused) {
                    assert_eq!(
                        app.task_event(Peer { pid: 0, ..APP }, 7, token, child, event),
                        Err(Error::PermissionDenied)
                    );
                    APP
                } else {
                    Peer { pid: 0, ..APP }
                };
                assert_eq!(
                    app.task_event(APP, 6, token, child, event),
                    Err(Error::Stale)
                );
                assert_eq!(app.task_event(APP, 7, 901, child, event), Err(Error::Stale));
                assert_eq!(
                    app.task_event(
                        Peer {
                            profile: 3,
                            ..sender
                        },
                        7,
                        token,
                        child,
                        event
                    ),
                    Err(Error::PermissionDenied)
                );
                if event != Open {
                    assert_eq!(
                        app.finish_activity(APP, 7, 301, FinishEvent::Request),
                        Err(Error::InvalidState)
                    );
                    assert_eq!(
                        app.task_event(APP, 7, token, child - 1, event),
                        Err(Error::Stale)
                    );
                }
                app.task_event(sender, 7, token, child, event).unwrap();
                assert_eq!(
                    app.task_event(sender, 7, token, child, event),
                    Err(Error::InvalidState)
                );
            }
        }
        app.finish_activity(APP, 7, 301, FinishEvent::Request)
            .unwrap();
        assert_eq!(
            app.task_event(APP, 7, 301, 604, Open),
            Err(Error::InvalidState)
        );
    }

    #[test]
    fn nested_visits_unwind_only_to_the_immediate_parent() {
        use TaskEvent::*;
        let mut app = started_application();
        let root = 301;
        for n in 1..=MAX_VISITS as u64 {
            let child = root + n;
            let parent = child - 1;
            if n > 1 {
                assert_eq!(app.task_event(APP, 7, root, child, Open), Err(Error::Stale));
                assert_eq!(
                    app.task_event(APP, 7, parent, parent, Open),
                    Err(Error::Stale)
                );
            }
            app.task_event(APP, 7, parent, child, Open).unwrap();
            app.task_event(APP, 7, parent, child, ParentPaused).unwrap();
            app.task_event(APP, 7, parent, child, ParentStopped)
                .unwrap();
            assert_eq!(
                app.task_event(APP, 7, child, child + 1, Open),
                Err(Error::InvalidState)
            );
            app.task_event(APP, 7, child, child, ChildResumed).unwrap();
        }
        let top = root + MAX_VISITS as u64;
        assert_eq!(
            app.task_event(APP, 7, top, top + 1, Open),
            Err(Error::InvalidState)
        );
        for child in (root + 1..=top).rev() {
            assert_eq!(
                app.finish_activity(APP, 7, root, FinishEvent::Request),
                Err(Error::InvalidState)
            );
            assert_eq!(
                app.task_event(APP, 7, child - 1, child, Close),
                Err(Error::Stale)
            );
            for event in [Close, ChildPaused, ChildStopped, ChildDestroyed] {
                app.task_event(APP, 7, child, child, event).unwrap();
                assert_eq!(
                    app.task_event(APP, 7, child, top + 1, Open),
                    Err(Error::InvalidState)
                );
            }
            if child > root + 1 {
                assert_eq!(
                    app.task_event(APP, 7, root, child, ParentResumed),
                    Err(Error::Stale)
                );
            }
            app.task_event(APP, 7, child - 1, child, ParentResumed)
                .unwrap();
        }
        app.finish_activity(APP, 7, root, FinishEvent::Request)
            .unwrap();
    }

    #[test]
    fn mid_visit_death_rejects_stale_returns() {
        let mut app = started_application();
        app.task_event(APP, 7, 301, 601, TaskEvent::Open).unwrap();
        app.died(7, 101).unwrap();
        assert_eq!(
            app.task_event(APP, 7, 301, 601, TaskEvent::ParentPaused),
            Err(Error::InvalidState)
        );
        app.authorize_launch(LaunchPermit {
            sequence: 8,
            ..PERMIT
        })
        .unwrap();
        assert_eq!(app.depth, 0);
        assert_eq!(app.expected, TaskEvent::Open);
    }

    const FINISH: [(FinishEvent, Phase); 4] = [
        (FinishEvent::Request, Phase::Pausing),
        (FinishEvent::Paused, Phase::Stopping),
        (FinishEvent::Stopped, Phase::Destroying),
        (FinishEvent::Destroyed, Phase::Finished),
    ];

    #[test]
    fn finishing_operations_require_the_live_process_and_launch() {
        let mut app = started_application();
        for (event, _) in FINISH {
            assert!(!app.finishing_process(APP, 7));
            app.finish_activity(APP, 7, 301, event).unwrap();
        }
        assert!(app.finishing_process(APP, 7));
        assert!(!app.finishing_process(APP, 8));
        for other in [
            Peer { pid: 0, ..APP },
            Peer { pid: 5, ..APP },
            Peer { uid: 10001, ..APP },
            Peer { profile: 3, ..APP },
        ] {
            assert!(!app.finishing_process(other, 7));
        }
        app.died(7, 101).unwrap();
        assert!(!app.finishing_process(APP, 7));
    }

    #[test]
    fn finish_accepts_each_report_once_for_the_attached_owner_in_order() {
        let mut app = started_application();
        for (event, next) in FINISH {
            let before = app.snapshot();
            let asynchronous = matches!(event, FinishEvent::Stopped | FinishEvent::Destroyed);
            let one_way_peer = Peer { pid: 0, ..APP };
            if !asynchronous {
                assert_eq!(
                    app.finish_activity(one_way_peer, 7, 301, event),
                    Err(Error::PermissionDenied)
                );
            }
            let sender = if asynchronous { one_way_peer } else { APP };
            for peer in [
                Peer {
                    uid: 1001,
                    ..sender
                },
                Peer {
                    profile: 3,
                    ..sender
                },
                Peer { pid: 5, ..sender },
            ] {
                assert_eq!(
                    app.finish_activity(peer, 7, 301, event),
                    Err(Error::PermissionDenied)
                );
            }
            assert_eq!(
                app.finish_activity(sender, 8, 301, event),
                Err(Error::Stale)
            );
            assert_eq!(
                app.finish_activity(sender, 7, 401, event),
                Err(Error::Stale)
            );
            for (other, _) in FINISH {
                if other != event {
                    assert_eq!(
                        app.finish_activity(APP, 7, 301, other),
                        Err(Error::InvalidState)
                    );
                }
            }
            assert_eq!(app.snapshot(), before);
            app.finish_activity(sender, 7, 301, event).unwrap();
            assert_eq!(app.snapshot().0, next);
            assert_eq!(
                app.finish_activity(sender, 7, 301, event),
                Err(Error::InvalidState)
            );
        }
        assert_eq!(
            app.authorize_launch(LaunchPermit {
                sequence: 8,
                ..PERMIT
            }),
            Err(Error::InvalidState)
        );
    }

    #[test]
    fn death_invalidates_an_in_progress_finish_before_pid_reuse() {
        for n in 0..=FINISH.len() {
            let mut app = started_application();
            for &(event, _) in &FINISH[..n] {
                app.finish_activity(APP, 7, 301, event).unwrap();
            }
            app.died(7, 101).unwrap();
            for (event, _) in FINISH {
                assert_eq!(
                    app.finish_activity(APP, 7, 301, event),
                    Err(Error::InvalidState)
                );
            }
            app.authorize_launch(LaunchPermit {
                sequence: 8,
                ..PERMIT
            })
            .unwrap();
            app.attach(APP, 8, 101, 201).unwrap();
            assert_eq!(
                app.finish_activity(APP, 7, 301, FinishEvent::Destroyed),
                Err(Error::Stale)
            );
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
