//! Package visibility is intentionally separate from service and broadcast
//! execution rights. Optional query records share a bounded byte budget.
use super::*;

#[derive(Clone, Copy, PartialEq)]
#[repr(i32)]
enum Kind {
    Activity,
    Service,
    Receiver,
    Provider,
    Action,
}
use Kind::*;

pub fn list(target: &Wire, items: &[Obj]) -> Result<()> {
    let vm = target.vm;
    let slice = vm.construct(
        "android/content/pm/ParceledListSlice",
        "(Ljava/util/List;)V",
        &[o(&vm.list(items)?)],
    )?;
    // An almost-full outer Parcel could otherwise force a continuation
    // Binder owned by the soon-to-exit preparer.
    let body = Wire::new(vm)?;
    body.typed(&slice)?;
    let len = body.size()?;
    target.int(len)?;
    target.append(&body, 0, len)
}
fn resolution(
    data: &Wire,
    query: &Obj,
    kind: Kind,
    component: &Obj,
    matching: Option<&Obj>,
) -> Result<()> {
    let vm = data.vm;
    let info = vm.empty("android/content/pm/ResolveInfo")?;
    let (key, ty) = match kind {
        Provider => ("providerInfo", "Landroid/content/pm/ProviderInfo;"),
        Service => ("serviceInfo", "Landroid/content/pm/ServiceInfo;"),
        _ => ("activityInfo", "Landroid/content/pm/ActivityInfo;"),
    };
    vm.set(&info, key, ty, o(component))?;
    let class = "android/content/IntentFilter";
    vm.set_num(
        &info,
        "match",
        vm.constant(class, "MATCH_CATEGORY_EMPTY")?
            + vm.constant(class, "MATCH_ADJUSTMENT_NORMAL")?,
    )?;
    let mut default = true;
    if let Some(f) = matching {
        default = category(vm, f, DEFAULT)?;
        vm.set_num(&info, "priority", vm.int(f, "getPriority", "()I", &[])?)?;
        vm.set_flag(&info, "isDefault", default)?;
        vm.set(&info, "filter", "Landroid/content/IntentFilter;", o(f))?;
    }
    data.int(kind as i32)?;
    data.string(&vm.label(component, "name")?)?;
    data.int(i32::from(default))?;
    if kind == Action {
        filter(data, query, None)?
    } else {
        data.item(query)?
    }
    if matches!(kind, Activity | Service | Action) {
        data.item(&info)?
    }
    list(data, &[info])
}
fn explicit(vm: &Vm, info: &Obj) -> Result<Obj> {
    let query = vm.empty(INTENT)?;
    set_component(vm, &query, &component_for(vm, info)?)?;
    Ok(query)
}
fn directed(data: &Wire, pkg: &Installed, visible: &[Obj]) -> Result<i32> {
    let vm = data.vm;
    let start = data.pos()?;
    let mut count = 0;
    for (key, route) in &pkg.routes.matches {
        let Some(route) = route else { continue };
        for info in visible {
            if vm.label(info, "name")? != route.name {
                continue;
            }
            let query = action(vm, key)?;
            intent_text(vm, &query, "setPackage", &vm.label(info, "packageName")?)?;
            let row = Wire::new(vm)?;
            resolution(
                &row,
                &query,
                Action,
                info,
                Some(&copy_filter(vm, &route.filter)?),
            )?;
            filter(&row, &clone_intent(vm, &query)?, Some(false))?;
            let delivered = clone_intent(vm, &query)?;
            set_component(vm, &delivered, &component_for(vm, info)?)?;
            // The caller must match the unmodified, package-scoped Intent.
            // Only the Framework copy delivered to the existing root changes.
            if vm.num(info, "launchMode")? == 2 {
                add_flags(vm, &delivered, bndr_sm::android_navigation::NEW_TASK)?;
            }
            filter(&row, &delivered, Some(false))?;
            let size = row.size()?;
            if size + data.pos()? - start > 65536 {
                continue;
            }
            data.append(&row, 0, size)?;
            count += 1;
            if count == 16 {
                return Ok(count);
            }
        }
    }
    Ok(count)
}
fn local(vm: &Vm, pkg: &Installed, info: &Obj) -> Result<bool> {
    Ok(vm.flag(info, "enabled")?
        && vm.label(&pkg.pkg, "packageName")? == vm.label(info, "packageName")?
        && vm.label(&pkg.app, "processName")? == vm.label(info, "processName")?
        && vm.num(
            &vm.field(
                info,
                "applicationInfo",
                "Landroid/content/pm/ApplicationInfo;",
            )?,
            "uid",
        )? == vm.num(&pkg.app, "uid")?)
}
pub fn write(data: &Wire, pkg: &Installed, boundaries: &mut Vec<i32>, screen: bool) -> Result<()> {
    let vm = data.vm;
    let at = data.pos()?;
    data.int(0)?;
    let mut count = directed(data, pkg, &pkg.destinations)?;
    // For a displayed task, one explicit ResolveInfo (and its list)
    // describes the envelope for every ActivityInfo in the task index.
    // The separate MAIN action queries remain unchanged.
    let limit = if screen {
        1
    } else {
        installer::MAX_INLINE_COMPONENTS as usize
    };
    let mut visible: Vec<_> = pkg.destinations.iter().take(limit).cloned().collect();
    let launcher = vm.label(&pkg.launcher, "name")?;
    let mut found = false;
    for item in &visible {
        found |= vm.label(item, "name")? == launcher
    }
    if !found {
        visible.push(pkg.launcher.clone())
    }
    // Resolution records are object-free. Group them independently of
    // the Binder-heavy lifecycle records sent later.
    for (index, info) in visible.into_iter().enumerate() {
        if index.is_multiple_of(8) {
            boundaries.push(data.pos()?);
        }
        resolution(data, &explicit(vm, &info)?, Activity, &info, None)?;
        count += 1;
    }
    for name in ["android.intent.category.INFO", LAUNCHER] {
        let query = action(vm, MAIN)?;
        intent_text(vm, &query, "addCategory", name)?;
        for f in &pkg.routes.main {
            if !accepts(vm, f, &query)? {
                continue;
            }
            resolution(data, &query, Activity, &pkg.launcher, Some(f))?;
            let directed = clone_intent(vm, &query)?;
            intent_text(
                vm,
                &directed,
                "setPackage",
                &vm.label(&pkg.pkg, "packageName")?,
            )?;
            resolution(data, &directed, Activity, &pkg.launcher, Some(f))?;
            count += 2;
            break;
        }
    }
    let start = data.pos()?;
    for (kind, items) in [
        (Provider, &pkg.providers),
        (Service, &pkg.services),
        (Receiver, &pkg.receivers),
    ] {
        let mut accepted = 0;
        for info in items {
            if accepted == 16 || data.pos()? - start >= 98304 {
                break;
            }
            if !local(vm, pkg, info)? {
                continue;
            }
            let sample = Wire::new(vm)?;
            resolution(&sample, &explicit(vm, info)?, kind, info, None)?;
            let len = sample.size()?;
            if len + data.pos()? - start > 98304 {
                continue;
            }
            data.append(&sample, 0, len)?;
            accepted += 1;
            count += 1;
        }
    }
    data.patch(at, count)
}
pub fn callbacks(
    data: &Wire,
    spec: &Spec,
    pkg: &Installed,
    boundaries: &mut Vec<i32>,
) -> Result<()> {
    let vm = data.vm;
    for (kind, items) in [(Service, &pkg.services), (Receiver, &pkg.receivers)] {
        let mut eligible = Vec::new();
        if spec.has("screen") {
            for (index, item) in items.iter().enumerate() {
                if !local(vm, pkg, item)?
                    || vm.maybe(item, "permission")?.is_some()
                    || vm.label(item, "name")?.encode_utf16().count() > 255
                {
                    continue;
                }
                let flags = vm.num(item, "flags")?;
                if kind == Service {
                    if flags
                        & !vm.constant("android/content/pm/ServiceInfo", "FLAG_STOP_WITH_TASK")?
                        != 0
                    {
                        continue;
                    }
                } else if vm.maybe(item, "targetActivity")?.is_some() || flags & 0x60000000 != 0 {
                    continue;
                }
                eligible.push((index, item));
                let limit = if kind == Service {
                    installer::MAX_SERVICES
                } else {
                    installer::MAX_RECEIVERS
                };
                ensure!(
                    eligible.len() <= limit as usize,
                    "too many eligible callbacks"
                );
            }
        }
        data.count(eligible.len())?;
        if eligible.is_empty() {
            continue;
        }
        data.item(&display::compatibility(
            vm,
            &pkg.app,
            &display::configuration(vm, spec)?,
        )?)?;
        for (i, (index, item)) in eligible.into_iter().enumerate() {
            if i.is_multiple_of(16) {
                boundaries.push(data.pos()?);
            }
            if kind == Service {
                data.count(index)?;
                data.int(vm.int(item, "getForegroundServiceType", "()I", &[])?)?;
            } else {
                data.string(&vm.label(item, "name")?)?;
                data.item(item)?
            }
            filter(data, &explicit(vm, item)?, Some(false))?;
        }
    }
    Ok(())
}

pub fn widgets(data: &Wire, spec: &Spec, pkg: &Installed) -> Result<()> {
    const BASE: &str = "android.appwidget.provider";
    let vm = data.vm;
    let start = data.pos()?;
    data.int(0)?;
    if !spec.has("screen") {
        return Ok(());
    }
    let mut count = 0;
    for info in &pkg.receivers {
        if !vm.flag(info, "enabled")? {
            continue;
        }
        let metadata = vm.field(info, "metaData", "Landroid/os/Bundle;")?;
        if metadata.is_null() {
            continue;
        }
        let id = vm.int(
            &metadata,
            "getInt",
            "(Ljava/lang/String;I)I",
            &[o(&vm.string(BASE)?), n(0)],
        )?;
        let name = vm.label(info, "name")?;
        if id == 0
            || vm.label(info, "packageName")? != spec.get("package")?
            || !pkg.declared.contains(&name)
            || vm.num(
                &vm.field(
                    info,
                    "applicationInfo",
                    "Landroid/content/pm/ApplicationInfo;",
                )?,
                "uid",
            )? != spec.num("uid")?
        {
            continue;
        }
        count += 1;
        ensure!(count <= 64, "too many widget providers");
        data.string(&name)?;
        let kind = (id as u32) >> 16;
        let set = vm.object(&metadata, "keySet", "()Ljava/util/Set;", &[])?;
        let mut keys = vec![vm.string(BASE)?];
        for key in vm.objects(&vm.object(&set, "toArray", "()[Ljava/lang/Object;", &[])?)? {
            if key.is_null() {
                continue;
            }
            let label = vm.text(&key)?;
            if label == BASE || label.is_empty() || label.encode_utf16().count() > 127 {
                continue;
            }
            let item = vm.object(
                &metadata,
                "get",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[o(&key)],
            )?;
            if !item.is_null()
                && vm.class_name(&item)? == "java.lang.Integer"
                && kind != 0
                && (vm.int(&item, "intValue", "()I", &[])? as u32) >> 16 == kind
            {
                keys.push(key)
            }
        }
        ensure!(keys.len() <= 32, "too many widget metadata keys");
        vm.void(
            &data.obj,
            "writeStringList",
            "(Ljava/util/List;)V",
            &[o(&vm.list(&keys)?)],
        )?;
    }
    data.patch(start, count)
}

/// Prepare only explicit, same-package, same-UID private services. A
/// service requiring an isolated runtime or a private provider graph must
/// never be silently executed in the owner process.
pub fn workers(
    data: &Wire,
    spec: &Spec,
    pkg: &Installed,
    fd: &Obj,
    boundaries: &mut Vec<i32>,
) -> Result<()> {
    if spec.opt("workers") != Some("1") {
        return data.count(0);
    }
    let vm = data.vm;
    let package = spec.get("package")?;
    ensure!(
        spec.has("screen") && !spec.has("peer") && spec.num("uid")? == 10000,
        "invalid worker owner"
    );
    let mut with_providers = std::collections::BTreeSet::new();
    for provider in &pkg.providers {
        if vm.flag(provider, "enabled")? {
            with_providers.insert(vm.label(provider, "processName")?);
        }
    }
    let allowed_flags = vm.constant("android/content/pm/ServiceInfo", "FLAG_STOP_WITH_TASK")?;
    let mut eligible = Vec::new();
    for (index, info) in pkg.services.iter().enumerate() {
        let process = vm.label(info, "processName")?;
        if !installer::workers::private_name(package, &process)
            || with_providers.contains(&process)
            || !vm.flag(info, "enabled")?
            || vm.flag(info, "exported")?
            || vm.maybe(info, "permission")?.is_some()
            || vm.num(info, "flags")? & !allowed_flags != 0
            || vm.label(info, "packageName")? != package
            || vm.label(info, "name")?.len() > 255
        {
            continue;
        }
        let app = vm.field(
            info,
            "applicationInfo",
            "Landroid/content/pm/ApplicationInfo;",
        )?;
        ensure!(
            vm.num(&app, "uid")? == spec.num("uid")?,
            "worker UID mismatch"
        );
        eligible.push((index, process, info));
    }
    data.count(eligible.len())?;
    if eligible.is_empty() {
        return Ok(());
    }
    // The IApplicationThread proxy writes one template including the
    // framework-owned FD. The first string is replaced at dispatch with
    // a validated manifest process name, never with a caller-supplied path.
    thread::bind(data, spec, &pkg.app, &[], fd, None)?;
    data.item(&display::compatibility(
        vm,
        &pkg.app,
        &display::configuration(vm, spec)?,
    )?)?;
    for (i, (index, process, info)) in eligible.into_iter().enumerate() {
        if i.is_multiple_of(16) {
            boundaries.push(data.pos()?);
        }
        data.count(index)?;
        data.string(&process)?;
        filter(data, &explicit(vm, info)?, Some(false))?;
    }
    Ok(())
}
