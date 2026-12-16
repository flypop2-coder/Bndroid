//! Ownership of Activity records and references. Authorization lives in
//! bndr-sm. A pending operation is a single state, never independent flags.
mod client;
pub use client::oneway;
mod overview;
mod permissions;
mod recent;
mod reorder;
mod transitions;
use crate::{
    package::{self, Call, Package, bit, check},
    services,
};
use bndr_binder::{codes::*, *};
use bndr_sm::android_navigation::Launch;
use bndr_sm::application_lifecycle::{
    Application, FinishEvent, MAX_VISITS, Peer, Phase, TaskEvent,
};

#[derive(Default)]
struct Preferences {
    orientation: Option<i32>,
    show_locked: bool,
    turn_on: bool,
    hide_preview: bool,
    enter_complete: bool,
}
struct Visit {
    token: Handle,
    call: Call,
    number: u32,
    on_top: bool,
    display: Preferences,
}
#[derive(Default)]
enum Pending {
    #[default]
    Idle,
    Entry {
        call: Call,
        peer: Peer,
    },
    Redirect {
        call: Call,
        token: Handle,
        destroying: bool,
    },
    PermissionQueued(permissions::Request),
    PermissionPausing(permissions::Request),
    PermissionReturning(Option<permissions::Request>),
    PermissionFinishing,
    FinishOnReturn(Peer),
    Intent(Call),
    Reorder {
        call: Call,
        depth: usize,
    },
    Moved,
    Clear {
        call: Call,
        depth: usize,
    },
    Recreated,
    Leaving,
    Retiring,
    Promoting(Option<permissions::Request>),
    Forwarding {
        call: Call,
        peer: Peer,
    },
    Skipping {
        destroying: bool,
    },
}
#[derive(Default, PartialEq, Eq)]
enum Overview {
    #[default]
    Active,
    Pausing,
    Stopping,
    Parked,
    Resuming,
}

pub struct Stack {
    class: Class,
    finish_class: Class,
    pub template: Handle,
    root: Option<(Handle, String)>,
    root_display: Preferences,
    visits: Vec<Visit>,
    serial: u32,
    pending: Pending,
    pub resumed: bool,
    recreating: bool,
    pub draining: bool,
    exiting: bool,
    overview: Overview,
    home_ready: bool,
    #[cfg(feature = "paired")]
    generation: i32,
    #[cfg(feature = "paired")]
    inbox_kind: i32,
    description: Option<Frame>,
    last_visible: i64,
    excluded: bool,
    sizes: Option<Frame>,
}
pub struct Context<'a> {
    pub app: &'a Handle,
    pub pkg: &'a mut Package,
    pub owner: &'a mut Application,
    pub seq: u64,
    pub peer: Peer,
    pub redirect: &'a Handle,
}

impl Context<'_> {
    fn started(&self) -> bool {
        self.owner.snapshot().0 == Phase::Started
    }
    fn event(&mut self, caller: &Handle, child: &Handle, event: TaskEvent) -> Result {
        self.owner
            .task_event(self.peer, self.seq, caller.id(), child.id(), event)
            .map_err(|_| INVALID_OPERATION)
    }
}

impl Stack {
    pub fn new() -> Result<Self> {
        let class = Class::define(c"org.bndroid.core.IActivityToken")?;
        Ok(Self {
            class,
            finish_class: Class::define(c"android.app.IRequestFinishCallback")?,
            template: class.token()?,
            root: None,
            root_display: Preferences::default(),
            visits: Vec::new(),
            serial: 0,
            pending: Pending::Idle,
            resumed: false,
            recreating: false,
            draining: false,
            exiting: false,
            overview: Overview::Active,
            home_ready: false,
            #[cfg(feature = "paired")]
            generation: 0,
            #[cfg(feature = "paired")]
            inbox_kind: 0,
            description: None,
            last_visible: 0,
            excluded: false,
            sizes: None,
        })
    }
    pub fn root(&self) -> &Handle {
        self.root.as_ref().map_or(&self.template, |r| &r.0)
    }
    pub fn redirected(&self) -> bool {
        self.root.is_some()
    }
    pub fn tokens(&self) -> Vec<&Handle> {
        std::iter::once(self.root())
            .chain(self.visits.iter().map(|v| &v.token))
            .collect()
    }
    fn index(&self) -> usize {
        self.visits.len() - usize::from(self.visits.last().is_some_and(|v| !v.on_top))
    }
    fn token(&self, depth: usize) -> &Handle {
        if depth == 0 {
            self.root()
        } else {
            &self.visits[depth - 1].token
        }
    }
    fn top(&self) -> &Handle {
        self.token(self.index())
    }
    fn top_display_mut(&mut self) -> &mut Preferences {
        let depth = self.index();
        if depth == 0 {
            &mut self.root_display
        } else {
            &mut self.visits[depth - 1].display
        }
    }
    fn name<'a>(&'a self, pkg: &'a Package, depth: usize) -> &'a str {
        if depth == 0 {
            self.root.as_ref().map_or(&pkg.id.launcher, |r| &r.1)
        } else {
            &self.visits[depth - 1].call.target.name
        }
    }
    fn service_context<'a>(&'a self, cx: &'a Context<'_>) -> services::Context<'a> {
        services::Context {
            pkg: cx.pkg,
            app: cx.app,
            tokens: self.tokens(),
        }
    }
    fn visit_event(&self, cx: &mut Context, event: TaskEvent) -> Result {
        cx.event(
            self.top(),
            &self.visits.last().ok_or(INVALID_OPERATION)?.token,
            event,
        )
    }
    pub fn start(&mut self, cx: &mut Context, p: &Parcel, out: &mut Parcel) -> Result {
        // A splash Activity can finish before its replacement calls
        // onCreate. That replacement owns a fresh token and can request
        // permissions before the first presentation, too. Only the
        // original entry may redirect to another root. A new root
        // can queue a regular child for its first resumed callback.
        let opening = !self.resumed
            && matches!(self.pending, Pending::Idle)
            && cx.pkg.id.screen
            && (self.visits.is_empty() && cx.owner.snapshot().0 == Phase::StartingActivity
                || self.recreating && cx.started());
        let starting = opening && self.root.is_none() && !self.recreating;
        let seq = cx.seq;
        let reject = |out: &mut Parcel| -> Result {
            if starting {
                println!(
                    "APK_ENTRY_REJECTED seq={seq} targets={}",
                    cx.pkg.data()?.tasks()?.targets.len()
                )
            }
            println!("APK_TASK_REJECTED seq={seq}");
            out.success()?;
            out.put_int(-92)
        };
        if matches!(self.pending, Pending::Leaving) {
            let Ok(call) = cx.pkg.relaunch(cx.app, self.top(), p) else {
                return reject(out);
            };
            if self.serial >= MAX_VISITS as u32
                || !self.visits.is_empty()
                || self.exiting
                || self.resumed
                || self.overview != Overview::Active
            {
                return reject(out);
            }
            let token = self.class.token()?;
            if cx
                .owner
                .replace_finishing_root(cx.peer, seq, self.root().id(), token.id())
                .is_err()
            {
                return reject(out);
            }
            self.cover(call, token);
            self.record_open(seq);
            self.begin_replacement(seq)?;
            out.success()?;
            return out.put_int(0);
        }
        let returning =
            cx.owner.returning_to_parent() && !self.resumed && self.overview == Overview::Active;
        let child = cx.owner.launching_child() && !self.resumed;
        let chained = matches!(self.pending, Pending::PermissionReturning(None));
        let promoted =
            matches!(self.pending, Pending::Promoting(None)) && !self.resumed && cx.started();
        if !promoted
            && !chained
            && (!matches!(self.pending, Pending::Idle)
                || !opening && !returning && !self.resumed && !child)
        {
            return reject(out);
        }
        let at = p.pos();
        let permission = self.permission_request(cx, p);
        let permission_offset = p.pos() - at;
        if let Ok(request) = permission {
            if promoted {
                self.pending = Pending::Promoting(Some(request));
            } else if chained {
                self.pending = Pending::PermissionReturning(Some(request));
            } else if opening || child || returning {
                // Wait for first presentation. Client attachment must run
                // while the activity still owns a resumed display.
                self.pending = Pending::PermissionQueued(request);
                println!("APK_PERMISSION_QUEUED");
            } else {
                self.pause_permission(cx, request)?;
            }
            out.success()?;
            return out.put_int(0);
        }
        if chained {
            return reject(out);
        }
        p.seek(at)?;
        let Ok(call) = cx.pkg.destination(cx.app, self.top(), p, starting) else {
            eprintln!(
                "APK_TASK_UNRESOLVED offset={} request_prefix={permission_offset}",
                p.pos() - at
            );
            return reject(out);
        };
        if self.exiting {
            // Android's non-fatal START_ABORTED. Finishing a preview can
            // resume several parents that try to reopen the same child.
            // Validate the request above but admit no new work on exit.
            println!("APK_TASK_ABORTED reason=session-stop");
            out.success()?;
            return out.put_int(102);
        }
        if child {
            if cx.peer.pid == 0
                || self.exiting
                || self.visits.len() >= MAX_VISITS
                || self.serial == u32::MAX
                || call.launch != Launch::Push
                || call.nested
                || call.request != -1
                || call.target.name == self.name(cx.pkg, self.index())
            {
                return reject(out);
            }
            println!("APK_TASK_FORWARD seq={seq} component={}", call.target.name);
            self.pending = Pending::Forwarding {
                call,
                peer: cx.peer,
            };
            out.success()?;
            return out.put_int(0);
        }
        if promoted {
            if !self.visits.is_empty()
                || self.serial >= MAX_VISITS as u32
                || cx.peer.pid == 0
                || !call.target.ordinary_task
                || call.request != -1
                || call.nested
                || call.target.name == self.name(cx.pkg, 0)
                || !matches!(
                    call.launch,
                    Launch::SingleTask
                        | Launch::Push
                        | Launch::SingleTop
                        | Launch::Clear { .. }
                        | Launch::Reset
                )
            {
                return reject(out);
            }
            println!("APK_TASK_FORWARD seq={seq} component={}", call.target.name);
            self.pending = Pending::Forwarding {
                call,
                peer: cx.peer,
            };
            out.success()?;
            return out.put_int(0);
        }
        let before_resume = opening && !starting;
        if returning || before_resume {
            if cx.peer.pid == 0
                || call.launch != Launch::Push
                || call.nested
                || self.serial == u32::MAX
                || returning && self.visits.is_empty()
                || before_resume
                    && (self.visits.len() >= MAX_VISITS
                        || call.target.name == self.name(cx.pkg, self.index()))
            {
                return reject(out);
            }
            self.pending = Pending::Entry {
                call,
                peer: cx.peer,
            };
            let reason = if returning {
                "parent-resume"
            } else {
                "root-start"
            };
            println!("APK_TASK_QUEUED reason={reason}");
            out.success()?;
            return out.put_int(0);
        }
        let depth = self.visits.len();
        let root_name = self.name(cx.pkg, 0);
        let root = if call.launch == Launch::Reset {
            // A redirect or reorder may have promoted a non-default root.
            // Check both ends against the read-only installation catalog.
            call.target.ordinary_task
                && (root_name == cx.pkg.id.launcher
                    || cx
                        .pkg
                        .data()?
                        .tasks()?
                        .targets
                        .get(root_name)
                        .is_some_and(|t| t.ordinary_task))
        } else {
            root_name == call.target.name
        };
        let entry_reset = starting
            && call.launch == Launch::Reset
            && root
            && !call.nested
            && call.request == -1
            && call.target.name != root_name;
        // A same-affinity singleTask can be the next screen after
        // onboarding. First look through the entire live stack below.
        // A miss creates exactly one instance in the current task.
        let forward = entry_reset
            || call
                .launch
                .forwards(call.target.ordinary_task, root, call.nested, call.request);
        if !forward
            && !call
                .launch
                .admitted(starting, root, call.nested, call.request)
        {
            return reject(out);
        }
        if call.launch == Launch::Reset && !entry_reset {
            if !call
                .launch
                .preserves_results(0, self.visits.iter().map(|v| v.call.result_slot()))
            {
                return reject(out);
            }
            return self.begin_clear(cx, call, 0, out);
        }
        let same = self.name(cx.pkg, depth) == call.target.name;
        if same && !starting && call.launch.reuse() && call.request == -1 {
            return self.reuse(cx, call, out);
        }
        if same && (starting || call.launch.reuse()) {
            return reject(out);
        }
        if call.launch.searches()
            && !starting
            && let Some(target) = (0..=depth)
                .rev()
                .find(|&i| self.name(cx.pkg, i) == call.target.name)
        {
            // A result belongs to the original caller. Do not discard it
            // when removing children or replacing a standard target.
            if !call
                .launch
                .preserves_results(target, self.visits.iter().map(|v| v.call.result_slot()))
            {
                return reject(out);
            }
            if call.launch == Launch::Reorder {
                if target == 0 && self.serial == u32::MAX {
                    return reject(out);
                }
                return self.begin_reorder(cx, call, target, out);
            }
            return self.begin_clear(cx, call, target, out);
        }
        if depth >= MAX_VISITS || self.serial == u32::MAX {
            return reject(out);
        }
        if starting {
            if cx.peer.pid == 0 {
                return out.status(Security);
            }
            println!(
                "APK_ENTRY_QUEUED seq={seq} nested={} result={}",
                u8::from(call.nested),
                u8::from(call.request >= 0)
            );
            self.pending = Pending::Entry {
                call,
                peer: cx.peer,
            };
        } else if let Err(e) = self.push(cx, call, cx.peer) {
            if e == FAILED {
                return Err(e);
            }
            return out.status(IllegalState);
        }
        out.success()?;
        out.put_int(0)
    }
    pub fn send_activity(&mut self, cx: &mut Context, call: Call, out: &mut Parcel) -> Result {
        if !self.resumed
            || self.exiting
            || !cx.started()
            || self.overview != Overview::Active
            || !matches!(self.pending, Pending::Idle)
            || cx.pkg.data()?.catalog.disabled(&call.target.name)
        {
            out.success()?;
            return out.put_int(-1);
        }
        let depth = self.visits.len();
        if call.launch.reuse() && call.target.name == self.name(cx.pkg, depth) {
            return self.reuse(cx, call, out);
        }
        if call.launch == Launch::SingleTask
            && let Some(target) = (0..=depth)
                .rev()
                .find(|&i| self.name(cx.pkg, i) == call.target.name)
        {
            if !call
                .launch
                .preserves_results(target, self.visits.iter().map(|v| v.call.result_slot()))
            {
                out.success()?;
                return out.put_int(-1);
            }
            return self.begin_clear(cx, call, target, out);
        }
        if depth >= MAX_VISITS || self.serial == u32::MAX {
            out.success()?;
            return out.put_int(-1);
        }
        self.push(cx, call, cx.peer)?;
        out.success()?;
        out.put_int(0)
    }
    fn push(&mut self, cx: &mut Context, call: Call, peer: Peer) -> Result {
        check(self.resumed && self.visits.len() < MAX_VISITS && self.serial < u32::MAX)?;
        let child = self.class.token()?;
        cx.owner
            .task_event(peer, cx.seq, self.top().id(), child.id(), TaskEvent::Open)
            .map_err(|_| PERMISSION_DENIED)?;
        self.cover(call, child);
        self.resumed = false;
        self.record_open(cx.seq);
        cx.pkg
            .data()?
            .tasks()?
            .cover
            .lifecycle(cx.app, &self.template, self.top())
            .map_err(|_| FAILED)
    }
    fn record_open(&self, seq: u64) {
        println!("APK_TASK_OPEN seq={seq} visit={}", self.serial);
    }
    fn begin_replacement(&mut self, seq: u64) -> Result {
        let visit = self.visits.last().ok_or(FAILED)?.number;
        self.pending = Pending::Retiring;
        println!(
            "APK_TASK_REPLACE seq={seq} visit={visit} depth={}",
            self.visits.len()
        );
        Ok(())
    }
    fn cover(&mut self, call: Call, child: Handle) {
        self.serial += 1;
        self.visits.push(Visit {
            token: child,
            call,
            number: self.serial,
            on_top: false,
            display: Preferences::default(),
        });
    }
    pub fn after_start(&mut self, cx: &mut Context) -> Result {
        match std::mem::take(&mut self.pending) {
            Pending::Entry { call, peer } if call.launch == Launch::Reset => {
                check(self.visits.is_empty() && self.resumed)?;
                self.schedule_clear(cx, call, 0, peer)?;
            }
            Pending::Entry { call, peer } => self.push(cx, call, peer)?,
            other => self.pending = other,
        }
        Ok(())
    }
    pub fn early_exit(&self) -> bool {
        matches!(self.pending, Pending::Redirect { .. })
    }
    pub fn destroy_entry(&mut self, cx: &Context) -> Result {
        let Pending::Redirect { destroying, .. } = &mut self.pending else {
            return Err(INVALID_OPERATION);
        };
        check(
            !*destroying
                && self.root.is_none()
                && !self.resumed
                && cx.peer.pid == 0
                && cx.owner.snapshot().0 == Phase::StartingActivity,
        )?;
        *destroying = true;
        cx.pkg.data()?.tasks()?.children()?.destroy.lifecycle(
            cx.app,
            &self.template,
            &self.template,
        )?;
        println!("APK_ENTRY_DESTROY_REQUEST seq={}", cx.seq);
        Ok(())
    }
}
