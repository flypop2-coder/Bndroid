//! Immutable lifecycle transactions. The manager owns the actual stack,
//! tokens, routing policy and any permitted extras or result substitutions.
use super::*;
mod recent;
use bndr_abi::android::installer::ENDPOINTS;

const LAUNCH: &str = concat!(
    "(Landroid/os/IBinder;Landroid/content/Intent;ILandroid/content/pm/ActivityInfo;",
    "Landroid/content/res/Configuration;Landroid/content/res/Configuration;ILjava/lang/String;",
    "Lcom/android/internal/app/IVoiceInteractor;ILandroid/os/Bundle;Landroid/os/PersistableBundle;",
    "Ljava/util/List;Ljava/util/List;Landroid/app/ActivityOptions$SceneTransitionInfo;ZLandroid/app/ProfilerInfo;",
    "Landroid/os/IBinder;Landroid/app/IActivityClientController;Landroid/os/IBinder;ZLandroid/os/IBinder;",
    "Landroid/os/IBinder;Landroid/window/ActivityWindowInfo;I)V"
);

fn ordinary(vm: &Vm, info: &Obj, package: &str) -> Result<bool> {
    Ok(bndr_sm::android_navigation::ordinary_task(
        package,
        vm.maybe(info, "taskAffinity")?.as_deref(),
        vm.num(info, "documentLaunchMode")?,
    ))
}

pub fn destinations(vm: &Vm, root: &Obj, activities: &[Obj], uid: i32) -> Result<Vec<Obj>> {
    let mut out = Vec::new();
    let name = vm.label(root, "packageName")?;
    let entry = vm.label(root, "name")?;
    let process = vm.label(root, "processName")?;
    let ordinary_root = ordinary(vm, root, &name)?;
    // Multiple modules of one APK can contribute the same declaration.
    // Collapse byte-identical records. Do not choose between conflicting
    // declarations, even when only one would pass the checks below.
    let mut first = std::collections::BTreeMap::new();
    let mut conflicting = std::collections::BTreeSet::new();
    for info in activities {
        let class = vm.label(info, "name")?;
        if let Some(other) = first.get(&class) {
            let current = Wire::new(vm)?;
            let prior = Wire::new(vm)?;
            current.typed(info)?;
            prior.typed(other)?;
            if current.flat()? != prior.flat()? {
                conflicting.insert(class);
            }
            continue;
        }
        first.insert(class.clone(), info.clone());
        if !vm.flag(info, "enabled")?
            || vm.maybe(info, "targetActivity")?.is_some()
            || vm.maybe(info, "permission")?.is_some()
            || bndr_sm::android_navigation::Mode::read(
                vm.num(info, "launchMode")?,
                entry == class || ordinary_root && ordinary(vm, info, &name)?,
            )
            .is_none()
            || name != vm.label(info, "packageName")?
            || process != vm.label(info, "processName")?
            || vm.num(
                &vm.field(
                    info,
                    "applicationInfo",
                    "Landroid/content/pm/ApplicationInfo;",
                )?,
                "uid",
            )? != uid
            || class.encode_utf16().count() > 255
        {
            continue;
        }
        out.push((class, info.clone()));
    }
    Ok(out
        .into_iter()
        .filter_map(|(name, info)| (!conflicting.contains(&name)).then_some(info))
        .collect())
}

fn software(vm: &Vm, info: &Obj) -> Result<Obj> {
    let class = "android/content/pm/ActivityInfo";
    let copy = vm.construct(class, "(Landroid/content/pm/ActivityInfo;)V", &[o(info)])?;
    vm.set_num(
        &copy,
        "flags",
        vm.num(info, "flags")? & !vm.constant(class, "FLAG_HARDWARE_ACCELERATED")?,
    )?;
    Ok(copy)
}
fn size(vm: &Vm, items: &[&Obj]) -> Result<i32> {
    let data = Wire::new(vm)?;
    for item in items {
        data.typed(item)?
    }
    data.size()
}
fn item(vm: &Vm, kind: &str, sig: &str, args: &[Arg]) -> Result<Obj> {
    vm.construct(
        &format!("android/app/servertransaction/{kind}Item"),
        sig,
        args,
    )
}

struct Task<'a, 'b, 'j> {
    target: &'a Wire<'b, 'j>,
    token: Obj,
    client: Obj,
    container: Obj,
    code: i32,
    spec: &'a Spec,
}
impl Task<'_, '_, '_> {
    fn launch(&self, info: &Obj, intent: &Obj, ident: i32) -> Result<Obj> {
        let vm = self.target.vm;
        let info = software(vm, info)?;
        let config = self.window_configuration()?;
        let bounds = display::bounds(vm)?;
        let details = vm.empty("android/window/ActivityWindowInfo")?;
        vm.void(
            &details,
            "set",
            "(ZLandroid/graphics/Rect;Landroid/graphics/Rect;)V",
            &[z(false), o(&bounds), o(&bounds)],
        )?;
        let caller = (ident != 1)
            .then(|| vm.field(&info, "packageName", "Ljava/lang/String;"))
            .transpose()?;
        item(
            vm,
            "LaunchActivity",
            LAUNCH,
            &[
                o(&self.token),
                o(intent),
                n(ident),
                o(&info),
                o(&config),
                o(&vm.empty(display::CONFIG)?),
                n(0),
                opt(caller.as_ref()),
                nil(),
                n(2),
                nil(),
                nil(),
                nil(),
                nil(),
                nil(),
                z(true),
                nil(),
                nil(),
                o(&self.client),
                nil(),
                z(false),
                nil(),
                nil(),
                o(&details),
                n(0),
            ],
        )
    }
    fn pause(&self, finishing: bool) -> Result<Obj> {
        item(
            self.target.vm,
            "PauseActivity",
            "(Landroid/os/IBinder;ZZZZ)V",
            &[o(&self.token), z(finishing), z(false), z(false), z(false)],
        )
    }
    fn transaction(&self, tail: i32, items: &[&Obj]) -> Result<()> {
        let target = self.target;
        let vm = target.vm;
        let layout = Wire::new(vm)?;
        layout.int(1)?;
        layout.count(items.len())?;
        let mut patch = -1;
        for (i, record) in items.iter().enumerate() {
            layout.string(&vm.class_name(record)?)?;
            target.int(layout.pos()?)?;
            vm.void(
                record,
                "writeToParcel",
                "(Landroid/os/Parcel;I)V",
                &[o(&layout.obj), n(0)],
            )?;
            if i == 0 {
                patch = layout.pos()? - tail
            }
        }
        if tail > 0 {
            ensure!(patch >= 0, "invalid patch offset");
            target.int(patch)?
        }
        let before = target.pos()?;
        thread::schedule(target, self.code, items)?;
        ensure!(
            target.pos()? - before == layout.size()? + 4,
            "unexpected task parcel layout"
        );
        Ok(())
    }

    fn permission_results(&self, resume: &Obj) -> Result<()> {
        use bndr_abi::android::installer::{PERMISSION_CONTROLLER, PERMISSION_WHO};
        let vm = self.target.vm;
        let record = |who: &Obj| {
            vm.construct(
                "android/app/ResultInfo",
                "(Ljava/lang/String;IILandroid/content/Intent;)V",
                &[o(who), n(0x12567a34), n(0x234589ab), nil()],
            )
        };
        // Keep the Framework's who and caller token intact. Only the request
        // code, result status and returned Intent are substituted.
        let plain = vm.construct(
            "android/app/ResultInfo",
            "(Ljava/lang/String;IILandroid/content/Intent;)V",
            &[nil(), n(0), n(0), nil()],
        )?;
        let result = record(&vm.string(PERMISSION_WHO)?)?;
        let delivery = item(
            vm,
            "ActivityResult",
            "(Landroid/os/IBinder;Ljava/util/List;)V",
            &[o(&self.token), o(&vm.list(std::slice::from_ref(&result))?)],
        )?;
        self.transaction(size(vm, &[&plain])? - 8, &[&delivery, resume])?;
        // Measure the outer Intent once. Permission arrays belong to the
        // individual call and are checked by the package manager.
        let request = action(vm, "android.content.pm.action.REQUEST_PERMISSIONS")?;
        intent_text(vm, &request, "setPackage", PERMISSION_CONTROLLER)?;
        filters::filter(self.target, &request, Some(true))?;
        filters::filter(self.target, &vm.empty(INTENT)?, None)
    }

    fn result(&self, resume: &Obj) -> Result<()> {
        let vm = self.target.vm;
        let record = vm.construct(
            "android/app/ResultInfo",
            "(Ljava/lang/String;IILandroid/content/Intent;)V",
            &[nil(), n(0x12567a34), n(0x234589ab), nil()],
        )?;
        let delivery = item(
            vm,
            "ActivityResult",
            "(Landroid/os/IBinder;Ljava/util/List;)V",
            &[o(&self.token), o(&vm.list(std::slice::from_ref(&record))?)],
        )?;
        self.transaction(size(vm, &[&record])? - 8, &[&delivery, resume])?;
        filter(self.target, &vm.empty(INTENT)?, Some(true))
    }
    fn new_intent(&self, caller: &str, resume: &Obj) -> Result<()> {
        let vm = self.target.vm;
        let plain = vm.empty(INTENT)?;
        let record = vm.construct(
            "com/android/internal/content/ReferrerIntent",
            "(Landroid/content/Intent;Ljava/lang/String;)V",
            &[o(&plain), o(&vm.string(caller)?)],
        )?;
        let delivery = item(
            vm,
            "NewIntent",
            "(Landroid/os/IBinder;Ljava/util/List;Z)V",
            &[
                o(&self.token),
                o(&vm.list(std::slice::from_ref(&record))?),
                z(false),
            ],
        )?;
        self.target.item(&plain)?;
        self.transaction(size(vm, &[&record])?, &[&delivery, resume])
    }
    fn share(&self, root: &Obj, resume: &Obj, preview: &Preview) -> Result<()> {
        let vm = self.target.vm;
        self.target.int(preview.receive)?;
        if preview.receive == 0 {
            return Ok(());
        }
        self.new_intent(self.spec.get("peer")?, resume)?;
        for (i, mime) in SHARE_TYPES.iter().enumerate() {
            if preview.receive & (1 << i) == 0 {
                continue;
            }
            let send = action(vm, SEND)?;
            set_type(vm, &send, mime)?;
            set_component(vm, &send, &component_for(vm, root)?)?;
            add_flags(vm, &send, 0x30000000)?;
            if i == 0 {
                let sample = clone_intent(vm, &send)?;
                put_text(vm, &sample, "android.intent.extra.TEXT", "text")?;
                filters::encode(self.target, &send, &sample)?;
            } else {
                let path = format!(
                    "{}00000000.{}",
                    preview.inbox.as_ref().context("no inbox")?,
                    EXTENSIONS[i]
                );
                let uri = vm.factory(
                    "android/net/Uri",
                    "parse",
                    "(Ljava/lang/String;)Landroid/net/Uri;",
                    &[o(&vm.string(&path)?)],
                )?;
                add_flags(vm, &send, 1)?;
                vm.object(
                    &send,
                    "putExtra",
                    "(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;",
                    &[o(&vm.string("android.intent.extra.STREAM")?), o(&uri)],
                )?;
                let entry = vm.construct(
                    "android/content/ClipData$Item",
                    "(Landroid/net/Uri;)V",
                    &[o(&uri)],
                )?;
                let clip = vm.construct(
                    "android/content/ClipData",
                    "(Ljava/lang/CharSequence;[Ljava/lang/String;Landroid/content/ClipData$Item;)V",
                    &[nil(), o(&vm.strings(&[mime])?), o(&entry)],
                )?;
                vm.void(
                    &send,
                    "setClipData",
                    "(Landroid/content/ClipData;)V",
                    &[o(&clip)],
                )?;
                self.target.item(&send)?;
            }
        }
        Ok(())
    }

    fn lifecycle(
        &self,
        pkg: &Installed,
        preview: &Preview,
        entry: &Obj,
        start: &Obj,
        resume: &Obj,
        boundaries: &mut Vec<i32>,
    ) -> Result<()> {
        let target = self.target;
        let vm = target.vm;
        let pause = self.pause(true)?;
        let stop = item(
            vm,
            "StopActivity",
            "(Landroid/os/IBinder;)V",
            &[o(&self.token)],
        )?;
        let destroy = item(
            vm,
            "DestroyActivity",
            "(Landroid/os/IBinder;Z)V",
            &[o(&self.token), z(true)],
        )?;
        for step in [&pause, &stop, &destroy] {
            thread::schedule(target, self.code, &[step])?
        }
        let destinations = &pkg.destinations;
        target.count(destinations.len())?;
        self.recent(pkg, entry)?;
        for step in [&self.pause(false)?, &stop, resume] {
            self.transaction(0, &[step])?
        }
        self.permission_results(resume)?;
        if destinations.is_empty() {
            return Ok(());
        }
        for step in [&pause, &stop, &destroy] {
            self.transaction(0, &[step])?
        }
        self.result(resume)?;
        self.new_intent(self.spec.get("package")?, resume)?;
        self.share(&pkg.launcher, resume, preview)?;
        let forwarded = clone_intent(vm, entry)?;
        vm.object(
            &forwarded,
            "replaceExtras",
            "(Landroid/os/Bundle;)Landroid/content/Intent;",
            &[nil()],
        )?;
        filter(target, &forwarded, Some(false))?;
        // For an explicit local document, constrain a forwarding Activity
        // to the same session URI, MIME, original flags and basic options.
        let document = self.spec.has("document_sha256");
        target.int(i32::from(document))?;
        if document {
            target.string(&vm.name(entry, "getType")?)?;
            let options = vm.factory(
                "android/app/ActivityOptions",
                "makeBasic",
                "()Landroid/app/ActivityOptions;",
                &[],
            )?;
            target.item(&vm.object(&options, "toBundle", "()Landroid/os/Bundle;", &[])?)?;
        }
        use bndr_sm::android_navigation as navigation;
        for (field, value) in [
            ("LAUNCH_MULTIPLE", 0),
            ("LAUNCH_SINGLE_TOP", 1),
            ("LAUNCH_SINGLE_TASK", 2),
        ] {
            ensure!(
                vm.constant("android/content/pm/ActivityInfo", field)? == value,
                "changed launch mode {field}"
            );
        }
        for (name, value) in [
            ("FLAG_ACTIVITY_NEW_TASK", navigation::NEW_TASK),
            ("FLAG_ACTIVITY_CLEAR_TOP", navigation::CLEAR_TOP),
            ("FLAG_ACTIVITY_CLEAR_TASK", navigation::CLEAR_TASK),
            ("FLAG_ACTIVITY_SINGLE_TOP", navigation::SINGLE_TOP),
            (
                "FLAG_ACTIVITY_REORDER_TO_FRONT",
                navigation::REORDER_TO_FRONT,
            ),
            ("FLAG_ACTIVITY_NO_ANIMATION", navigation::NO_ANIMATION),
        ] {
            ensure!(
                vm.constant(INTENT, name)? == value,
                "changed Activity flag {name}"
            );
        }
        let package = self.spec.get("package")?;
        let root_ordinary = ordinary(vm, &pkg.launcher, package)?;
        let model = &destinations[0];
        let component = component_for(vm, model)?;
        let intent = vm.empty(INTENT)?;
        set_component(vm, &intent, &component)?;
        // One measured transaction for all same-process launches. Only its
        // two adjacent typed fields vary. Keep every Binder object intact.
        boundaries.push(target.pos()?);
        target.string(&vm.label(model, "name")?)?;
        filters::activity(target, &intent)?;
        let main = pkg.entry.is_none();
        target.int(i32::from(main))?;
        if main {
            let forwarded = clone_intent(vm, entry)?;
            set_component(vm, &forwarded, &component)?;
            vm.object(
                &forwarded,
                "setFlags",
                "(I)Landroid/content/Intent;",
                &[n(0)],
            )?;
            filters::activity(target, &forwarded)?;
        }
        if document {
            let forwarded = clone_intent(vm, entry)?;
            set_component(vm, &forwarded, &component)?;
            filter(target, &forwarded, Some(false))?;
        }
        let sample = software(vm, model)?;
        target.item(&sample)?;
        let launch = self.launch(model, &intent, 2)?;
        self.transaction(size(vm, &[&intent, &sample])?, &[&launch, start, resume])?;

        // The ActivityInfo in a PM reply retains its installed flags. The
        // display copy changes only the platform's acceleration bit. Prove
        // the offset by comparing the two Framework encodings at install.
        let flag = vm.constant(
            "android/content/pm/ActivityInfo",
            "FLAG_HARDWARE_ACCELERATED",
        )?;
        target.int(flag)?;
        for (index, info) in destinations.iter().enumerate() {
            if index.is_multiple_of(8) {
                boundaries.push(target.pos()?);
            }
            target.string(&vm.label(info, "name")?)?;
            target.int(vm.num(info, "launchMode")?)?;
            target.int(i32::from(root_ordinary && ordinary(vm, info, package)?))?;
            let flags = vm.num(info, "flags")?;
            if flags & flag == 0 {
                target.int(-1)?;
                target.item(info)?;
                continue;
            }
            let original = Wire::new(vm)?;
            original.typed(info)?;
            let live = Wire::new(vm)?;
            live.typed(&software(vm, info)?)?;
            let at = bndr_sm::android_navigation::changed_word(
                &original.flat()?,
                &live.flat()?,
                flags,
                flags & !flag,
            )
            .context("ambiguous ActivityInfo flags")?;
            target.count(at)?;
            let length = original.size()?;
            target.int(length)?;
            target.append(&original, 0, length)?;
        }
        Ok(())
    }
}
fn initial(vm: &Vm, spec: &Spec, pkg: &Installed) -> Result<Obj> {
    let component = component_for(vm, &pkg.launcher)?;
    let new_task = vm.constant(INTENT, "FLAG_ACTIVITY_NEW_TASK")?;
    let intent = if let Some(entry) = &pkg.entry {
        let intent = clone_intent(vm, entry)?;
        set_component(vm, &intent, &component)?;
        add_flags(vm, &intent, new_task)?;
        intent
    } else {
        let intent = if spec.is("explicit_main") {
            let i = action(vm, MAIN)?;
            set_component(vm, &i, &component)?;
            i
        } else {
            vm.factory(
                INTENT,
                "makeMainActivity",
                "(Landroid/content/ComponentName;)Landroid/content/Intent;",
                &[o(&component)],
            )?
        };
        add_flags(
            vm,
            &intent,
            new_task | vm.constant(INTENT, "FLAG_ACTIVITY_RESET_TASK_IF_NEEDED")?,
        )?;
        intent
    };
    Ok(intent)
}

pub fn write(
    target: &Wire,
    manager: &Obj,
    spec: &Spec,
    pkg: &Installed,
    preview: &Preview,
    boundaries: &mut Vec<i32>,
) -> Result<()> {
    let vm = target.vm;
    // All capabilities belong to the manager, which outlives this process.
    let reply = Wire::request(vm, manager)?.transact(manager, ENDPOINTS)?;
    let token = reply.binder()?;
    let controller = reply.binder()?;
    let provider = reply.binder()?;
    let container = reply.binder()?;
    reply.end()?;
    let client = vm.factory(
        "android/app/IActivityClientController$Stub",
        "asInterface",
        "(Landroid/os/IBinder;)Landroid/app/IActivityClientController;",
        &[o(&controller)],
    )?;
    let task = Task {
        target,
        token,
        client,
        container,
        code: spec.num("transaction")?,
        spec,
    };
    let intent = initial(vm, spec, pkg)?;
    let launch = task.launch(&pkg.launcher, &intent, 1)?;
    let start = item(
        vm,
        "StartActivity",
        "(Landroid/os/IBinder;Landroid/app/ActivityOptions$SceneTransitionInfo;)V",
        &[o(&task.token), nil()],
    )?;
    display::write(target, spec, &pkg.app, &provider)?;
    if preview.bundle.is_some() {
        let resume = item(
            vm,
            "ResumeActivity",
            "(Landroid/os/IBinder;ZZ)V",
            &[o(&task.token), z(true), z(false)],
        )?;
        thread::schedule(target, task.code, &[&launch, &start, &resume])?;
        task.lifecycle(pkg, preview, &intent, &start, &resume, boundaries)
    } else {
        thread::schedule(target, task.code, &[&launch, &start])
    }
}
