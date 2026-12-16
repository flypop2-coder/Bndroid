//! Session-private provider snapshots for the Android instrumentation APK.
//! All sources use fixed guest paths and a digest from the installation.
use super::*;
use bndr_abi::android::installer::GRANT;
pub struct Preview {
    pub bundle: Option<Obj>,
    pub receive: i32,
    pub inbox: Option<String>,
}
pub fn provider(vm: &Vm, pkg: &Installed, kind: &str, authority: &str) -> Result<Obj> {
    let info = vm.empty("android/content/pm/ProviderInfo")?;
    vm.set_name(&info, "packageName", &vm.label(&pkg.pkg, "packageName")?)?;
    vm.set_name(&info, "processName", &vm.label(&pkg.app, "processName")?)?;
    vm.set(
        &info,
        "applicationInfo",
        "Landroid/content/pm/ApplicationInfo;",
        o(&pkg.app),
    )?;
    vm.set_name(&info, "authority", authority)?;
    vm.set_name(&info, "name", &format!("org.bndroid.preview.{kind}"))?;
    vm.set_flag(&info, "exported", false)?;
    Ok(info)
}

struct Options<'a, 'j> {
    vm: &'a Vm<'j>,
    bundle: Obj,
    spec: &'a Spec,
    pkg: &'a Installed,
    providers: &'a [Obj],
}
impl Options<'_, '_> {
    fn put(&self, method: &str, key: &str, ty: &str, value: Arg) -> Result<()> {
        self.vm.void(
            &self.bundle,
            method,
            &format!("(Ljava/lang/String;{ty})V"),
            &[o(&self.vm.string(key)?), value],
        )
    }
    fn int(&self, key: &str, x: i32) -> Result<()> {
        self.put("putInt", key, "I", n(x))
    }
    fn text(&self, key: &str, x: &str) -> Result<()> {
        self.put(
            "putString",
            key,
            "Ljava/lang/String;",
            o(&self.vm.string(x)?),
        )
    }
    fn flag(&self, key: &str, x: bool) -> Result<()> {
        self.put("putBoolean", key, "Z", z(x))
    }
    fn strings(&self, key: &str, x: &[&str]) -> Result<()> {
        self.put(
            "putStringArray",
            key,
            "[Ljava/lang/String;",
            o(&self.vm.strings(x)?),
        )
    }
    fn lengths(&self, key: &str, x: &[i64]) -> Result<()> {
        self.put("putLongArray", key, "[J", o(&self.vm.longs(x)?))
    }
    fn attach(&self, key: &str, info: &Obj) -> Result<()> {
        let vm = self.vm;
        let class = vm.label(info, "name")?;
        let authority = vm.label(info, "authority")?;
        for provider in self.providers {
            let claimed = vm.label(provider, "authority")?;
            ensure!(
                vm.label(provider, "name")? != class
                    && authority
                        .split(';')
                        .all(|id| !claimed.split(';').any(|a| a == id)),
                "local {key} provider conflict"
            );
        }
        self.put("putParcelable", key, "Landroid/os/Parcelable;", o(info))
    }
    fn snapshot(&self, path: &str, prefix: &str, total: &mut i64) -> Result<i64> {
        let size = self.spec.get(&format!("{prefix}size"))?.parse::<i64>()?;
        ensure!(
            (1..=8 * 1024 * 1024).contains(&size) && std::fs::metadata(path)?.len() == size as u64,
            "snapshot length"
        );
        *total += size;
        ensure!(*total <= 16 * 1024 * 1024, "snapshot collection size");
        self.spec.check(&format!("{prefix}sha256"), path)?;
        Ok(size)
    }
    fn label(&self, prefix: &str, picker: bool) -> Result<String> {
        let value = self.spec.decoded(&format!("{prefix}name"))?;
        ensure!(
            (1..=255).contains(&value.len())
                && !value.contains(['/', '\\'])
                && !matches!(value.as_str(), "." | "..")
                && !value.chars().any(char::is_control)
                && spec::digest(value.as_bytes())
                    == self.spec.get(&format!("{prefix}name_sha256"))?,
            "invalid document label"
        );
        if picker {
            ensure!(
                !self.vm.boolean(
                    &self.vm.string(&value)?,
                    "matches",
                    "(Ljava/lang/String;)Z",
                    &[o(&self.vm.string(r"(?s).*\p{C}.*")?)]
                )?,
                "invalid picker label"
            );
        }
        Ok(value)
    }
    fn album(&self, grants: i32) -> Result<()> {
        let spec = self.spec;
        let count = spec.num("album_count")?;
        ensure!(
            (1..=8).contains(&count)
                && grants & 1 != 0
                && [
                    "entry_wire",
                    "document_sha256",
                    "picker_count",
                    "peer",
                    "tcp_addresses"
                ]
                .iter()
                .all(|k| !spec.has(k)),
            "invalid album mode"
        );
        let (mut paths, mut types, mut sizes) = (Vec::new(), Vec::new(), Vec::new());
        let mut total = 0;
        for i in 0..count {
            let key = format!("photo_{i}_");
            let mime = spec.get(&format!("{key}mime"))?;
            let ext = match mime {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                "image/webp" => "webp",
                "image/gif" => "gif",
                _ => bail!("unknown photo type"),
            };
            let path = format!(
                "/storage/emulated/0/Pictures/Bndroid/Photo_0{}.{ext}",
                i + 1
            );
            sizes.push(self.snapshot(&path, &key, &mut total)?);
            paths.push(path);
            types.push(mime);
        }
        self.attach(
            "album",
            &provider(self.vm, self.pkg, "LocalAlbum", "media")?,
        )?;
        self.int("mediaGrants", grants)?;
        self.strings(
            "photoPaths",
            &paths.iter().map(String::as_str).collect::<Vec<_>>(),
        )?;
        self.strings("photoTypes", &types)?;
        self.lengths("photoSizes", &sizes)
    }

    fn picker(&self) -> Result<()> {
        let spec = self.spec;
        let count = spec.num("picker_count")?;
        let create = spec.is("create_document");
        ensure!(
            ((1..=8).contains(&count) || count == 0 && create)
                && !spec.has("entry_wire")
                && !spec.has("tcp_addresses")
                && !spec.has("peer"),
            "invalid picker mode"
        );
        let (mut names, mut types, mut sizes) = (Vec::new(), Vec::new(), Vec::new());
        let mut total = 0;
        for i in 0..count {
            let key = format!("pick_{i}_");
            sizes.push(self.snapshot(
                &format!("/system/etc/bndroid-pick-{i}.bin"),
                &key,
                &mut total,
            )?);
            names.push(self.label(&key, true)?);
            let mime = spec.get(&format!("{key}mime"))?;
            ensure!(
                !mime.is_empty() && spec::valid_mime(mime),
                "invalid picker type"
            );
            types.push(mime)
        }
        let edit = spec.is("edit_copy");
        ensure!(
            !edit || create && count == 1 && sizes[0] <= 6 * 1024 * 1024,
            "invalid edit source"
        );
        self.flag("editCopy", edit)?;
        self.flag("createDocument", create)?;
        self.flag("saveTo", spec.is("save_to"))?;
        self.flag(
            "verifyWrites",
            spec.get("screen")? == "capture" && spec.is("verify_writes"),
        )?;
        self.attach(
            "picker",
            &provider(
                self.vm,
                self.pkg,
                "PickedFiles",
                "org.bndroid.session.picker",
            )?,
        )?;
        self.strings(
            "pickLabels",
            &names.iter().map(String::as_str).collect::<Vec<_>>(),
        )?;
        self.strings("pickTypes", &types)?;
        self.lengths("pickSizes", &sizes)
    }

    fn document(&self, grants: i32) -> Result<()> {
        let digest = self.spec.get("document_sha256")?;
        let size = self.snapshot("/system/etc/bndroid-document.bin", "document_", &mut 0)?;
        let entry = self.pkg.entry.as_ref().context("missing document action")?;
        let uri = self.vm.name(entry, "getDataString")?;
        let prefix = format!("content://org.bndroid.session.files/inbox/{digest}/item.");
        ensure!(
            self.vm.name(entry, "getAction")? == "android.intent.action.VIEW"
                && !self.spec.has("tcp_addresses")
                && uri.strip_prefix(&prefix).is_some_and(|s| !s.is_empty()
                    && s.bytes()
                        .all(|x| x.is_ascii_lowercase() || x.is_ascii_digit())),
            "invalid read-only document"
        );
        let authority = if grants == 0 {
            "org.bndroid.session.files"
        } else {
            "org.bndroid.session.files;media"
        };
        self.attach(
            "document",
            &provider(self.vm, self.pkg, "LocalDocument", authority)?,
        )?;
        self.int("mediaGrants", grants)?;
        self.text("documentUri", &uri)?;
        self.text("documentType", &self.vm.name(entry, "getType")?)?;
        self.text("documentName", &self.label("document_", false)?)?;
        self.text("documentDigest", digest)?;
        self.put("putLong", "documentSize", "J", long(size))
    }
    fn contacts(&self, info: &Obj, grants: i32) -> Result<()> {
        self.attach("contacts", info)?;
        self.int("contactGrants", grants)?;
        if let Some(digest) = self.spec.opt("vcard_sha256") {
            let file = "/system/etc/bndroid-contacts.bin";
            ensure!(
                (8..=96 * 1024).contains(&std::fs::metadata(file)?.len()),
                "address book size"
            );
            self.spec.check("vcard_sha256", file)?;
            self.text("vcard", digest)?;
            self.flag("contactSearch", self.spec.is("contact_search"))?;
        }
        Ok(())
    }

    fn sharing(&self) -> Result<(i32, Option<String>)> {
        let vm = self.vm;
        if let Some(peer) = self.spec.opt("peer") {
            self.text("peer", peer)?;
            self.text("peerTitle", &self.spec.decoded("peer_title")?)?;
        }
        self.flag("shareOut", self.spec.is("share_out"))?;
        let mut authorities = Vec::new();
        for item in self.providers {
            for auth in vm.label(item, "authority")?.split(';') {
                authorities.push(vm.string(auth)?)
            }
        }
        self.put(
            "putStringArrayList",
            "shareAuthorities",
            "Ljava/util/ArrayList;",
            o(&vm.list(&authorities)?),
        )?;
        let receive = self.pkg.routes.receive;
        if receive & !1 == 0 {
            return Ok((receive, None));
        }
        let authority = "org.bndroid.session.inbox";
        for item in &self.pkg.providers {
            if vm
                .label(item, "authority")?
                .split(';')
                .any(|s| s == authority)
            {
                return Ok((receive & 1, None));
            }
        }
        let id = vm.factory("java/util/UUID", "randomUUID", "()Ljava/util/UUID;", &[])?;
        let prefix = format!("content://{authority}/{}/", vm.name(&id, "toString")?);
        self.attach("inbox", &provider(vm, self.pkg, "ShareInbox", authority)?)?;
        self.text("inboxPrefix", &prefix)?;
        self.strings("shareTypes", &SHARE_TYPES)?;
        self.strings("shareExtensions", &EXTENSIONS)?;
        Ok((receive, Some(prefix)))
    }
}
impl Preview {
    pub fn new(
        vm: &Vm,
        manager: &Obj,
        spec: &Spec,
        pkg: &Installed,
        catalog: &Catalog,
        providers: &[Obj],
    ) -> Result<Self> {
        if !spec.has("screen") {
            ensure!(
                ["album_count", "picker_count", "document_sha256", "peer"]
                    .iter()
                    .all(|k| !spec.has(k)),
                "missing preview"
            );
            return Ok(Self {
                bundle: None,
                receive: 0,
                inbox: None,
            });
        }
        let reply = Wire::request(vm, manager)?.transact(manager, GRANT)?;
        let surface = reply.binder()?;
        reply.end()?;
        let options = Options {
            vm,
            bundle: vm.empty("android/os/Bundle")?,
            spec,
            pkg,
            providers,
        };
        options.put("putBinder", "surface", "Landroid/os/IBinder;", o(&surface))?;
        options.text("locale", spec.get("locale")?)?;
        let (receive, inbox) = options.sharing()?;
        options.flag("notifications", catalog.grants.notifications)?;
        options.flag("webLinks", catalog.webview.is_some())?;
        options.flag("webNetwork", spec.has("tcp_addresses"))?;
        let bars = spec.is("system_bars");
        options.flag("gestures", bars)?;
        if bars {
            options.int("statusHeight", display::STATUS_HEIGHT)?;
            options.int("handleHeight", display::HANDLE_HEIGHT)?;
        }
        if spec.has("album_count") {
            options.album(catalog.grants.media)?
        }
        if spec.has("picker_count") {
            options.picker()?
        }
        if let Some(digest) = spec.opt("entry_sha256") {
            options.text("entryDigest", digest)?
        }
        if spec.has("document_sha256") {
            options.document(catalog.grants.media)?
        }
        if let Some(info) = &catalog.contacts {
            options.contacts(info, catalog.grants.contacts)?
        }
        if spec.get("screen")? == "capture"
            && let Some(flow) = spec.opt("flow")
        {
            options.text("flow", flow)?
        }
        Ok(Self {
            bundle: Some(options.bundle),
            receive,
            inbox,
        })
    }
}
