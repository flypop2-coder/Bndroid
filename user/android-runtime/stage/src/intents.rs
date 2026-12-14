//! Android resolves all manifest filters, including aliases and components
//! in other processes, before the task allowlist can narrow the candidates.
use super::*;

pub const INTENT: &str = "android/content/Intent";
pub const MAIN: &str = "android.intent.action.MAIN";
pub const SEND: &str = "android.intent.action.SEND";
pub const DEFAULT: &str = "android.intent.category.DEFAULT";
pub const LAUNCHER: &str = "android.intent.category.LAUNCHER";
pub const SHARE_TYPES: [&str; 6] = [
    "text/plain",
    "image/png",
    "image/jpeg",
    "image/webp",
    "application/pdf",
    "text/plain",
];
pub const EXTENSIONS: [&str; 6] = ["", "png", "jpg", "webp", "pdf", "txt"];
pub fn action(vm: &Vm, name: &str) -> Result<Obj> {
    vm.construct(INTENT, "(Ljava/lang/String;)V", &[o(&vm.string(name)?)])
}
pub fn clone_intent(vm: &Vm, obj: &Obj) -> Result<Obj> {
    vm.construct(INTENT, "(Landroid/content/Intent;)V", &[o(obj)])
}
pub fn component(vm: &Vm, package: &str, name: &str) -> Result<Obj> {
    vm.construct(
        "android/content/ComponentName",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        &[o(&vm.string(package)?), o(&vm.string(name)?)],
    )
}
pub fn component_for(vm: &Vm, info: &Obj) -> Result<Obj> {
    component(
        vm,
        &vm.label(info, "packageName")?,
        &vm.label(info, "name")?,
    )
}
pub fn set_component(vm: &Vm, intent: &Obj, target: &Obj) -> Result<()> {
    vm.object(
        intent,
        "setComponent",
        "(Landroid/content/ComponentName;)Landroid/content/Intent;",
        &[o(target)],
    )?;
    Ok(())
}
pub fn intent_text(vm: &Vm, intent: &Obj, method: &str, value: &str) -> Result<()> {
    vm.object(
        intent,
        method,
        "(Ljava/lang/String;)Landroid/content/Intent;",
        &[o(&vm.string(value)?)],
    )?;
    Ok(())
}
pub fn set_type(vm: &Vm, intent: &Obj, value: &str) -> Result<()> {
    intent_text(vm, intent, "setType", value)
}
pub fn put_text(vm: &Vm, intent: &Obj, key: &str, value: &str) -> Result<()> {
    vm.object(
        intent,
        "putExtra",
        "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
        &[o(&vm.string(key)?), o(&vm.string(value)?)],
    )?;
    Ok(())
}
pub fn add_flags(vm: &Vm, intent: &Obj, flags: i32) -> Result<()> {
    vm.object(
        intent,
        "addFlags",
        "(I)Landroid/content/Intent;",
        &[n(flags)],
    )?;
    Ok(())
}
pub fn category(vm: &Vm, filter: &Obj, key: &str) -> Result<bool> {
    vm.boolean(
        filter,
        "hasCategory",
        "(Ljava/lang/String;)Z",
        &[o(&vm.string(key)?)],
    )
}
pub fn copy_filter(vm: &Vm, filter: &Obj) -> Result<Obj> {
    vm.construct(
        "android/content/IntentFilter",
        "(Landroid/content/IntentFilter;)V",
        &[o(filter)],
    )
}
const MATCH: &str = "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Landroid/net/Uri;Ljava/util/Set;Ljava/lang/String;)I";
fn resolves(vm: &Vm, filter: &Obj, action: &Obj, kind: Option<&str>) -> Result<bool> {
    let mime = kind.map(|k| vm.string(k)).transpose()?;
    Ok(vm.int(
        filter,
        "match",
        MATCH,
        &[
            o(action),
            opt(mime.as_ref()),
            nil(),
            nil(),
            nil(),
            o(&vm.string("bndroid")?),
        ],
    )? >= 0)
}
pub fn accepts(vm: &Vm, filter: &Obj, entry: &Obj) -> Result<bool> {
    let get = |name| vm.object(entry, name, "()Ljava/lang/String;", &[]);
    Ok(vm.int(
        filter,
        "match",
        MATCH,
        &[
            o(&get("getAction")?),
            o(&get("getType")?),
            o(&get("getScheme")?),
            o(&vm.object(entry, "getData", "()Landroid/net/Uri;", &[])?),
            o(&vm.object(entry, "getCategories", "()Ljava/util/Set;", &[])?),
            o(&vm.string("bndroid")?),
        ],
    )? >= 0)
}
pub struct Route {
    pub name: String,
    pub filter: Obj,
}
#[derive(Default)]
pub struct Routes {
    pub main: Vec<Obj>,
    pub matches: Vec<(String, Option<Route>)>,
    pub receive: i32,
    launchable: bool,
    overflow: bool,
}

fn valid_action(s: &str) -> bool {
    s.len() <= 255
        && s != MAIN
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.$-".contains(&b))
}
impl Routes {
    fn collect(&mut self, vm: &Vm, name: &str, filter: &Obj) -> Result<()> {
        if self.overflow {
            return Ok(());
        }
        for i in 0..vm.int(filter, "countActions", "()I", &[])? {
            let key = vm.object(filter, "getAction", "(I)Ljava/lang/String;", &[n(i)])?;
            if key.is_null() {
                continue;
            }
            let action = vm.text(&key)?;
            if !valid_action(&action) || !resolves(vm, filter, &key, None)? {
                continue;
            }
            if let Some((_, slot)) = self.matches.iter_mut().find(|(a, _)| a == &action) {
                if let Some(previous) = slot {
                    if previous.name != name {
                        *slot = None
                    } else if vm.int(&previous.filter, "getPriority", "()I", &[])?
                        < vm.int(filter, "getPriority", "()I", &[])?
                    {
                        previous.filter = filter.clone()
                    }
                }
            } else if self.matches.len() >= 256 {
                self.overflow = true;
                self.matches.clear();
                break;
            } else {
                self.matches.push((
                    action,
                    Some(Route {
                        name: name.into(),
                        filter: filter.clone(),
                    }),
                ))
            }
        }
        Ok(())
    }
    pub fn resolve(
        vm: &Vm,
        spec: &Spec,
        activities: &[(Obj, Obj)],
        entry: Option<&Obj>,
    ) -> Result<Self> {
        let mut routes = Self::default();
        for (parsed, info) in activities {
            let name = vm.label(info, "name")?;
            let exported = name == spec.get("launcher")?
                && vm.flag(info, "enabled")?
                && vm.flag(info, "exported")?
                && vm.maybe(info, "permission")?.is_none()
                && vm.label(info, "processName")? == spec.get("package")?;
            let share = exported
                && spec.has("peer")
                && vm.maybe(info, "targetActivity")?.is_none()
                && matches!(vm.num(info, "launchMode")?, 0 | 1);
            let filters = vm.field(parsed, "intents", "Ljava/util/ArrayList;")?;
            for filter in vm.contents(&filters, 4096)? {
                let default = category(vm, &filter, DEFAULT)?;
                if default {
                    routes.collect(vm, &name, &filter)?
                }
                if !exported {
                    continue;
                }
                if default && share {
                    let send = vm.string(SEND)?;
                    for (index, mime) in SHARE_TYPES.iter().enumerate() {
                        if resolves(vm, &filter, &send, Some(mime))? {
                            routes.receive |= 1 << index
                        }
                    }
                }
                if default
                    && let Some(e) = entry
                    && accepts(vm, &filter, e)?
                {
                    routes.launchable = true
                }
                if vm.boolean(
                    &filter,
                    "hasAction",
                    "(Ljava/lang/String;)Z",
                    &[o(&vm.string(MAIN)?)],
                )? {
                    if entry.is_none()
                        && (spec.is("explicit_main") || category(vm, &filter, LAUNCHER)?)
                    {
                        routes.launchable = true
                    }
                    routes.main.push(copy_filter(vm, &filter)?)
                }
            }
        }
        ensure!(
            routes.launchable,
            "no enabled, public, permission-free activity matches this intent"
        );
        Ok(routes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routes_only_contain_unambiguous_action_names() {
        assert!(valid_action("com.app.action.PICK_FILE"));
        for action in [MAIN, "", "1A", "odd char", "https://"] {
            assert!(!valid_action(action))
        }
    }
}
