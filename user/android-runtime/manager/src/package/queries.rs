//! Read-only package lookups, component overrides and Intent resolution.
//! Looking up a destination cannot create launch authority.
use super::*;
fn empty_list(out: &mut Parcel) -> Result {
    out.put_int(1)?;
    out.put_int(0)
}

impl Catalog {
    fn resolve(&self, code: u32, p: &Parcel, out: &mut Parcel, tasks: Option<&Tasks>) -> Result {
        let single = matches!(code, PM_RESOLVE_INTENT | PM_RESOLVE_SERVICE);
        let kind = match code {
            PM_RESOLVE_SERVICE | PM_QUERY_SERVICES => Kind::Service,
            PM_QUERY_RECEIVERS => Kind::Receiver,
            PM_QUERY_PROVIDERS => Kind::Provider,
            _ => Kind::Activity,
        };
        let start = p.pos();
        check((17..=65536).contains(&p.remaining()))?;
        for entry in self.resolutions.iter().filter(|r| r.kind == kind) {
            p.seek(start)?;
            let matched = match &entry.query {
                Query::Explicit(q) => p.remaining() - 16 == q.size() && matching(p, q).is_ok(),
                Query::Action(route) => route.query.parse(p).is_ok() && p.remaining() == 16,
            };
            if !matched {
                continue;
            }
            let (mime, flags, user) = (p.int()?, p.long()?, p.int()?);
            p.finish()?;
            let disabled = self.components[entry.component].state.get() == 2;
            if mime != -1
                || user != 0
                || flags & 0x10000 != 0 && !entry.default
                || flags & 0x200 == 0 && disabled
            {
                break;
            }
            out.success()?;
            if matches!(entry.query, Query::Action(_)) {
                println!(
                    "APK_ACTION_QUERY single={} disabled={}",
                    u8::from(single),
                    u8::from(disabled)
                )
            }
            if kind != Kind::Activity {
                println!(
                    "APK_RESOLVED_COMPONENT kind={} single={}",
                    kind as i32,
                    u8::from(single)
                )
            }
            return out.copy(if single {
                entry.single.as_deref().ok_or(BAD_VALUE)?
            } else {
                &entry.list
            });
        }
        if kind == Kind::Activity
            && let Some(tasks) = tasks
        {
            p.seek(start)?;
            if let Ok((disabled, result)) = tasks.targets.resolve(p, self, single) {
                let (mime, flags, user) = (p.int()?, p.long()?, p.int()?);
                p.finish()?;
                if mime == -1 && user == 0 && (!disabled || flags & 0x200 != 0) {
                    out.success()?;
                    return out.copy(&result);
                }
            }
        }
        out.success()?;
        if single {
            out.put_int(0)
        } else {
            empty_list(out)
        }
    }
}
impl Package {
    fn setting(&self, set: bool, p: &Parcel, out: &mut Parcel) -> Result {
        let name = self.id.name.as_str();
        p.expect(1)?;
        let package = p.name()?;
        if package != name {
            if !set
                && package == installer::webview::NAME
                && let Some(provider) = &self.data()?.catalog.webview
            {
                let component = p.name()?;
                p.expect(0)?;
                p.finish()?;
                if !provider.components.contains(&component) {
                    return out.status(IllegalArgument);
                }
                // The immutable provider has no per-user state overrides.
                out.success()?;
                return out.put_int(0);
            }
            return out.status(Security);
        }
        let Ok(component) = p.name() else {
            return out.status(Security);
        };
        let value = if set {
            let (Ok(state), Ok(_)) = (bounded(p, 0, 2), bounded(p, 0, 3)) else {
                return out.status(IllegalArgument);
            };
            Some(state)
        } else {
            None
        };
        if p.int() != Ok(0) || set && p.name().as_deref() != Ok(name) || !p.end() {
            return out.status(Security);
        }
        let Some(item) = self.data()?.catalog.component(&component) else {
            return out.status(IllegalArgument);
        };
        if let Some(state) = value {
            item.state.set(state);
            println!("APK_COMPONENT_SET state={state}");
            out.success()
        } else {
            out.success()?;
            out.put_int(item.state.get())
        }
    }
    pub fn query(&self, code: u32, p: &Parcel, out: &mut Parcel, uid: i32) -> Result {
        let pkg = self.id.name.as_str();
        let data = self.data()?;
        let c = &data.catalog;
        match code {
            PM_PROPERTY => {
                let key = p.name()?;
                let name = p.name()?;
                let class = p.optional()?.unwrap_or_default();
                let user = p.int()?;
                p.finish()?;
                out.success()?;
                if name == pkg
                    && user == 0
                    && let Some(property) = c.properties.get(&(key, class))
                {
                    return out.copy(property);
                }
                out.put_int(0)
            }
            PM_COMPONENT_STATE | PM_SET_COMPONENT => self.setting(code == PM_SET_COMPONENT, p, out),
            PM_RESOLVE_INTENT | PM_QUERY_ACTIVITIES | PM_RESOLVE_SERVICE | PM_QUERY_SERVICES
            | PM_QUERY_RECEIVERS | PM_QUERY_PROVIDERS => {
                c.resolve(code, p, out, data.tasks.as_ref())
            }
            PM_MODULE_INFO | PM_INSTALLED_MODULES => {
                if code == PM_MODULE_INFO {
                    p.name()?;
                }
                p.int()?;
                p.finish()?;
                out.success()?;
                println!(
                    "APK_MODULE_QUERY list={} count=0",
                    u8::from(code == PM_INSTALLED_MODULES)
                );
                out.put_int(0)
            }
            PM_QUERY_PROPERTY => {
                if p.name().as_deref()
                    != Ok("android.window.PROPERTY_COMPAT_ALLOW_SANDBOXING_VIEW_BOUNDS_APIS")
                    || p.int().is_err()
                    || !p.end()
                {
                    return out.status(IllegalArgument);
                }
                out.success()?;
                empty_list(out)
            }
            PM_INSTRUMENTATION => {
                if !self.id.screen
                    || p.int() != Ok(1)
                    || p.name().as_deref() != Ok("org.bndroid.preview")
                    || p.name().as_deref() != Ok("org.bndroid.preview.Preview")
                    || p.int().is_err()
                    || p.int() != Ok(0)
                    || !p.end()
                {
                    return out.status(IllegalArgument);
                }
                out.success()?;
                out.copy(&data.preview()?.instrumentation)
            }
            PM_PERMISSION_CONTROLLER => {
                p.finish()?;
                out.success()?;
                out.put_name(bndr_abi::android::installer::PERMISSION_CONTROLLER)
            }
            PM_SDK_SANDBOX => {
                p.finish()?;
                out.success()?;
                out.put_string(None)
            }
            PM_FEATURES => {
                p.finish()?;
                out.success()?;
                out.copy(&c.features)
            }
            PM_PACKAGES | PM_APPLICATIONS => {
                let flags = p.long()?;
                let user = p.int()?;
                p.finish()?;
                out.success()?;
                if user != 0 {
                    return empty_list(out);
                }
                if code == PM_PACKAGES {
                    data.info.reply(out, flags, Some(&c.packages))
                } else {
                    out.copy(&c.applications)
                }
            }
            PM_TARGET_SDK | PM_INSTALLER => {
                let own = p.name()? == pkg;
                p.finish()?;
                if code == PM_INSTALLER && !own {
                    return out.status(IllegalArgument);
                }
                out.success()?;
                if code == PM_TARGET_SDK {
                    out.put_int(if own { self.id.target } else { -1 })
                } else {
                    out.put_string(None)
                }
            }
            PM_SOURCE | PM_AVAILABLE | PM_ENABLED => {
                let (name, user) = (p.name()?, p.int()?);
                p.finish()?;
                let visible = user == 0 && name == pkg;
                if code == PM_ENABLED && !visible {
                    return out.status(IllegalArgument);
                }
                out.success()?;
                match code {
                    PM_AVAILABLE => out.put_bool(visible),
                    PM_SOURCE if visible => out.copy(&c.source),
                    _ => out.put_int(0),
                }
            }
            PM_CHECK_PERMISSION | PM_CHECK_UID_PERMISSION => {
                let perm = p.name()?;
                let visible = if code == PM_CHECK_PERMISSION {
                    let (name, user) = (p.name()?, p.int()?);
                    name == pkg && user == 0
                } else {
                    p.int()? == uid
                };
                p.finish()?;
                out.success()?;
                out.put_int(if visible && c.granted(&perm) { 0 } else { -1 })
            }
            PM_SIGNATURES | PM_UID_SIGNATURES => {
                let same = if code == PM_SIGNATURES {
                    let (a, b, user) = (p.name()?, p.name()?, p.int()?);
                    a == pkg && b == pkg && user == 0
                } else {
                    let (a, b) = (p.int()?, p.int()?);
                    a == uid && b == uid
                };
                p.finish()?;
                out.success()?;
                out.put_int(if same { 0 } else { -4 })
            }
            PM_HAS_SIGNER | PM_UID_HAS_SIGNER => {
                let visible = if code == PM_HAS_SIGNER {
                    p.name()? == pkg
                } else {
                    p.int()? == uid
                };
                let (Ok(Some(bytes)), Ok(format), true) = (p.bytes(16384), p.int(), p.end()) else {
                    return out.status(IllegalArgument);
                };
                if bytes.is_empty() {
                    return out.status(IllegalArgument);
                }
                out.success()?;
                out.put_bool(
                    visible
                        && c.signers.iter().any(|s| match format {
                            0 => bytes == s.raw,
                            1 => bytes == s.digest,
                            _ => false,
                        }),
                )
            }
            PM_NAMES_FOR_UIDS => {
                let n = bounded(p, 0, 1024)?;
                check(p.remaining() == n * 4)?;
                out.success()?;
                out.put_int(n)?;
                for _ in 0..n {
                    out.put_string((p.int()? == uid).then_some(pkg))?
                }
                Ok(())
            }
            PM_NAME_FOR_UID | PM_PACKAGES_FOR_UID => {
                let own = p.int()? == uid;
                p.finish()?;
                out.success()?;
                if !own {
                    return out.put_int(-1);
                }
                if code == PM_PACKAGES_FOR_UID {
                    out.put_int(1)?
                }
                out.put_name(pkg)
            }
            PM_HAS_FEATURE | PM_IS_INSTANT | PM_NOTIFY_USE => {
                let (name, value) = (p.name()?, p.int()?);
                p.finish()?;
                if code == PM_NOTIFY_USE {
                    if value < 0
                        || !(name == pkg || self.id.screen && name == "org.bndroid.preview")
                    {
                        return Err(PERMISSION_DENIED);
                    }
                    println!("APK_USE package={pkg} reason={value}");
                    return Ok(());
                }
                out.success()?;
                out.put_bool(
                    code == PM_HAS_FEATURE
                        && c.feature_versions
                            .iter()
                            .any(|(feature, v)| *feature == name && *v >= value),
                )
            }
            PM_PROVIDER_INFO | PM_SERVICE_INFO | PM_RECEIVER_INFO | PM_ACTIVITY_INFO
            | PM_RESOLVE_PROVIDER | PM_APPLICATION_INFO | PM_PACKAGE_INFO | PM_PACKAGE_UID
            | PM_PACKAGE_GIDS => self.metadata(code, p, out, uid),
            _ => {
                eprintln!("APK_PM_UNSUPPORTED code={code}");
                Err(UNKNOWN)
            }
        }
    }
    fn metadata(&self, code: u32, p: &Parcel, out: &mut Parcel, uid: i32) -> Result {
        let named = matches!(
            code,
            PM_PROVIDER_INFO | PM_SERVICE_INFO | PM_RECEIVER_INFO | PM_ACTIVITY_INFO
        );
        if named && p.expect(1).is_err() {
            return out.status(IllegalArgument);
        }
        let (Ok(name), Ok(component), Ok(flags), Ok(user), true) = (
            p.name(),
            named.then(|| p.name()).transpose(),
            p.long(),
            p.int(),
            p.end(),
        ) else {
            return out.status(IllegalArgument);
        };
        let component = component.as_deref().unwrap_or("");
        let data = self.data()?;
        let c = &data.catalog;
        out.success()?;
        if named && flags & 0x200 == 0 && c.disabled(component) {
            return out.put_int(0);
        }
        let own = user == 0 && name == self.id.name;
        if user == 0
            && name == installer::webview::NAME
            && let Some(provider) = &c.webview
        {
            match code {
                PM_SERVICE_INFO if component == installer::webview::RENDERER => {
                    return out.copy(&provider.service);
                }
                PM_PACKAGE_INFO => return out.copy(&provider.package),
                PM_APPLICATION_INFO => return out.copy(&provider.application),
                PM_PACKAGE_UID => return out.put_int(installer::webview::UID),
                PM_PACKAGE_GIDS => return out.put_int(0),
                _ => (),
            }
        }
        let value = match code {
            PM_PACKAGE_UID => return out.put_int(if own { uid } else { -1 }),
            PM_PACKAGE_GIDS => return out.put_int(if own { 0 } else { -1 }),
            PM_RECEIVER_INFO if own => c
                .receivers
                .iter()
                .find(|r| c.components[r.component].name == component)
                .map(|r| &r.info),
            PM_SERVICE_INFO if own => c
                .services
                .iter()
                .find(|r| r.name == component)
                .map(|r| &r.info),
            PM_ACTIVITY_INFO if own && component != self.id.launcher => data
                .tasks
                .as_ref()
                .and_then(|t| t.targets.get(component))
                .map(|r| &r.info),
            PM_PROVIDER_INFO | PM_RESOLVE_PROVIDER if user == 0 => {
                if c.contacts.is_some()
                    && if named {
                        own && component == "org.bndroid.preview.LocalContacts"
                    } else {
                        name == "com.android.contacts"
                    }
                {
                    c.contacts.as_ref()
                } else {
                    data.providers
                        .iter()
                        .find(|r| {
                            (flags & 0x200 != 0 || !c.disabled(&r.component))
                                && if named {
                                    own && component == r.component
                                } else {
                                    r.has(&name)
                                }
                        })
                        .map(|r| &r.info)
                }
            }
            PM_APPLICATION_INFO if user == 0 && self.id.screen && name == "org.bndroid.preview" => {
                Some(&data.preview()?.arguments)
            }
            PM_APPLICATION_INFO | PM_ACTIVITY_INFO | PM_PACKAGE_INFO if own => {
                println!("APK_QUERY package={name} code={code} flags={flags}");
                Some(match code {
                    PM_APPLICATION_INFO => &data.application,
                    PM_ACTIVITY_INFO => &data.activity,
                    _ => return data.info.reply(out, flags, None),
                })
            }
            _ => None,
        };
        if let Some(value) = value {
            out.copy(value)
        } else {
            out.put_int(0)
        }
    }
}
