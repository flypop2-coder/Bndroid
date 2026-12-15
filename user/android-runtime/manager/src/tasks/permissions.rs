//! A permission request is a transient, result-bearing system interaction,
//! not an installed Activity. Never let a caller construct the return Intent.
//! A matching request gets a real pause, ActivityResultItem and resume.
use super::*;
use bndr_abi::android::installer::{OFFLINE_REQUESTS, PERMISSION_WHO};

#[derive(Clone, Copy)]
pub(super) struct Request {
    variant: usize,
    code: i32,
}

impl Stack {
    pub(super) fn permission_request(&self, cx: &Context, p: &Parcel) -> Result<Request> {
        check(
            cx.pkg.id.screen
                && !self.exiting
                && !self.draining
                && self.overview == Overview::Active,
        )?;
        package::application(p, cx.app)?;
        check(p.name()? == cx.pkg.id.name)?;
        p.expect(-1)?;
        let installed = cx.pkg.data()?;
        let replies = &installed.tasks()?.permission;
        let variant = replies
            .variants
            .iter()
            .position(|(template, _)| package::matching(p, template).is_ok())
            .ok_or(BAD_VALUE)?;
        for &permission in OFFLINE_REQUESTS[variant] {
            check(cx.pkg.offline_permission(permission))?;
        }
        p.expect(-1)?;
        package::application(p, self.top())?;
        check(p.name()? == PERMISSION_WHO)?;
        let code = package::bounded(p, 0, i32::MAX)?;
        p.expect(0)?;
        p.expect(0)?;
        p.expect(0)?;
        p.finish()?;
        Ok(Request { variant, code })
    }

    pub(super) fn pause_permission(&mut self, cx: &Context, request: Request) -> Result {
        check(
            self.resumed
                && cx.started()
                && matches!(self.pending, Pending::Idle | Pending::PermissionQueued(_)),
        )?;
        cx.pkg
            .data()?
            .tasks()?
            .cover
            .lifecycle(cx.app, &self.template, self.top())
            .map_err(|_| FAILED)?;
        self.pending = Pending::PermissionPausing(request);
        self.resumed = false;
        println!("APK_PERMISSION_PAUSE depth={}", self.visits.len());
        Ok(())
    }

    pub(super) fn deny_permission(
        &mut self,
        cx: &Context,
        request: Request,
        out: &mut Parcel,
    ) -> Result {
        check(!self.resumed && cx.started())?;
        cx.pkg
            .data()?
            .tasks()?
            .permission
            .deny(
                cx.app,
                &self.template,
                self.top(),
                request.variant,
                request.code,
            )
            .map_err(|_| FAILED)?;
        self.pending = Pending::PermissionReturning;
        println!(
            "APK_PERMISSION_RESULT count={} granted=0",
            OFFLINE_REQUESTS[request.variant].len()
        );
        out.success()
    }
}
