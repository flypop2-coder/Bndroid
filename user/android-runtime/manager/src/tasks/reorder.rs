//! Bring an existing Activity forward without finishing the Activities
//! above it. The display token and per-window preferences travel together.
use super::*;
use TaskEvent::*;

impl Stack {
    pub(super) fn begin_reorder(
        &mut self,
        cx: &mut Context,
        call: Call,
        depth: usize,
        out: &mut Parcel,
    ) -> Result {
        if depth >= self.visits.len() || cx.event(self.top(), self.token(depth), Reorder).is_err() {
            return out.status(IllegalState);
        }
        println!(
            "APK_REORDER_BEGIN seq={} depth={} target={depth}",
            cx.seq,
            self.visits.len()
        );
        self.pending = Pending::Reorder { call, depth };
        self.resumed = false;
        cx.pkg
            .data()?
            .tasks()?
            .cover
            .lifecycle(cx.app, &self.template, self.top())
            .map_err(|_| FAILED)?;
        out.success()?;
        out.put_int(2)
    }
    pub(super) fn reorder_paused(&mut self, cx: &mut Context, out: &mut Parcel) -> Result {
        let Pending::Reorder { depth, .. } = self.pending else {
            return out.status(IllegalState);
        };
        if cx
            .event(self.top(), self.token(depth), ReorderPaused)
            .is_err()
        {
            return out.status(IllegalState);
        }
        println!("APK_REORDER_PAUSED seq={}", cx.seq);
        cx.pkg
            .data()?
            .tasks()?
            .stop
            .lifecycle(cx.app, &self.template, self.top())
            .map_err(|_| FAILED)?;
        out.success()
    }
    pub(super) fn reorder_stopped(&mut self, cx: &mut Context) -> Result {
        let Pending::Reorder { depth, .. } = self.pending else {
            return Err(INVALID_OPERATION);
        };
        cx.event(self.top(), self.token(depth), ReorderStopped)?;
        let Pending::Reorder { call, .. } = std::mem::take(&mut self.pending) else {
            return Err(FAILED);
        };
        let steps = cx.pkg.data()?.tasks()?.children()?;
        let token = self.token(depth).clone();
        if depth == 0 {
            // The old root had no child record. Give it one patchable
            // slot and a new visit serial, keeping its exact Binder token.
            let first = self.visits.remove(0);
            self.root = Some((first.token, first.call.target.name.clone()));
            let display = std::mem::replace(&mut self.root_display, first.display);
            self.serial += 1;
            self.visits.push(Visit {
                token,
                call,
                number: self.serial,
                on_top: true,
                display,
            });
        } else {
            self.visits[depth - 1..].rotate_left(1);
            self.visits.last_mut().ok_or(FAILED)?.call = call;
        }
        self.pending = Pending::Moved;
        let moved = self.visits.last().ok_or(FAILED)?;
        println!("APK_REORDER_STOPPED seq={} visit={}", cx.seq, moved.number);
        steps
            .new_intent(cx.app, &self.template, &moved.token, &moved.call)
            .map_err(|_| FAILED)
    }
    pub(super) fn reorder_resumed(&mut self, cx: &mut Context) -> Result {
        cx.event(self.top(), self.top(), ReorderResumed)?;
        println!(
            "APK_REORDER_RESUMED seq={} depth={}",
            cx.seq,
            self.visits.len()
        );
        self.pending = Pending::Idle;
        self.resumed = true;
        Ok(())
    }
}
