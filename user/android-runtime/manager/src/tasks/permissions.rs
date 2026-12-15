//! Activity permission requests use the authenticated foreground token.
//! Keep the reply tied to that token until the pause has been acknowledged.
use super::*;
use bndr_abi::android::installer::PERMISSION_WHO;
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct Request {
    token: Handle,
    code: i32,
    result: Rc<Frame>,
    count: usize,
    granted: usize,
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
        let (response, count, granted) =
            installed.tasks()?.permission.reply(&installed.catalog, p)?;
        p.expect(-1)?;
        package::application(p, self.top())?;
        check(p.name()? == PERMISSION_WHO)?;
        let code = package::bounded(p, 0, i32::MAX)?;
        p.expect(0)?;
        p.expect(0)?;
        p.expect(0)?;
        p.finish()?;
        Ok(Request {
            token: self.top().clone(),
            code,
            result: Rc::new(response),
            count,
            granted,
        })
    }

    pub(super) fn pause_permission(&mut self, cx: &Context, request: Request) -> Result {
        check(
            self.resumed
                && cx.started()
                && request.token == *self.top()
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

    pub(super) fn resume_permission(
        &mut self,
        cx: &Context,
        request: Request,
        out: &mut Parcel,
    ) -> Result {
        check(!self.resumed && cx.started() && request.token == *self.top())?;
        cx.pkg
            .data()?
            .tasks()?
            .permission
            .deliver(
                cx.app,
                &self.template,
                self.top(),
                request.code,
                &request.result,
            )
            .map_err(|_| FAILED)?;
        self.pending = Pending::PermissionReturning(None);
        println!(
            "APK_PERMISSION_RESULT count={} granted={}",
            request.count, request.granted
        );
        out.success()
    }

    pub(super) fn queued_permission(&mut self, cx: &Context) -> Result {
        if let Pending::PermissionQueued(ref request) = self.pending {
            self.pause_permission(cx, request.clone())?;
        }
        Ok(())
    }
}
