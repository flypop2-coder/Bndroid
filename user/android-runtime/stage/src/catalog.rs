//! Serialize installation records in the same order as the manager's
//! bounded catalog reader. Use separate modules for grants and discovery.
use super::*;
use bndr_sm::verified_manifest::sha256;
use permissions::Grants;

pub struct Catalog {
    pub features: Vec<Obj>,
    pub webview: Option<webview::Provider>,
    pub signers: String,
    history: Vec<Vec<u8>>,
    pub grants: Grants,
    pub contacts: Option<Obj>,
    pub routes: i32,
}
fn certs(vm: &Vm, signing: &Obj, method: &str) -> Result<Vec<Vec<u8>>> {
    let signatures =
        vm.objects(&vm.object(signing, method, "()[Landroid/content/pm/Signature;", &[])?)?;
    ensure!(
        (1..=16).contains(&signatures.len()),
        "unsupported signing history"
    );
    signatures
        .iter()
        .map(|s| vm.bytes(&vm.object(s, "toByteArray", "()[B", &[])?))
        .collect()
}

impl Catalog {
    pub fn new(vm: &Vm, spec: &Spec, pkg: &Installed) -> Result<Self> {
        let webview = webview::Provider::read(vm, spec).context("WebView installation")?;
        let mut features = Vec::new();
        if spec.has("screen") {
            for key in [
                "FEATURE_TOUCHSCREEN",
                "FEATURE_FAKETOUCH",
                "FEATURE_SCREEN_PORTRAIT",
            ]
            .into_iter()
            .chain(webview.as_ref().map(|_| "FEATURE_WEBVIEW"))
            {
                let feature = vm.empty("android/content/pm/FeatureInfo")?;
                let name = vm.static_field(
                    "android/content/pm/PackageManager",
                    key,
                    "Ljava/lang/String;",
                )?;
                vm.set(&feature, "name", "Ljava/lang/String;", o(&name))?;
                features.push(feature)
            }
        }
        let signing = vm.field(&pkg.pkg, "signingInfo", "Landroid/content/pm/SigningInfo;")?;
        ensure!(!signing.is_null(), "unsigned APK");
        let current = certs(vm, &signing, "getApkContentsSigners")?;
        let mut hashes = current
            .iter()
            .map(|cert| spec::digest(cert))
            .collect::<Vec<_>>();
        hashes.sort_unstable();
        let signers = hashes.join(",");
        ensure!(
            spec.get("signer_sha256")? == signers,
            "host and Framework signer sets disagree"
        );
        let history = if vm.boolean(&signing, "hasMultipleSigners", "()Z", &[])? {
            current
        } else {
            certs(vm, &signing, "getSigningCertificateHistory")?
        };
        let grants = Grants::read(vm, spec, pkg)?;
        let contacts = if grants.contacts != 0 {
            let info = preview::provider(vm, pkg, "LocalContacts", "com.android.contacts")?;
            vm.set_name(&info, "readPermission", "android.permission.READ_CONTACTS")?;
            vm.set_name(
                &info,
                "writePermission",
                "android.permission.WRITE_CONTACTS",
            )?;
            Some(info)
        } else {
            None
        };
        Ok(Self {
            features,
            webview,
            signers,
            history,
            grants,
            contacts,
            routes: 0,
        })
    }

    pub fn write(
        &mut self,
        data: &Wire,
        spec: &Spec,
        pkg: &Installed,
        boundaries: &mut Vec<i32>,
    ) -> Result<()> {
        let vm = data.vm;
        device(data)?;
        filter(data, &vm.empty(INTENT)?, Some(true))?;
        let own = vm.empty(INTENT)?;
        intent_text(vm, &own, "setPackage", spec.get("package")?)?;
        filter(data, &own, Some(false))?;
        let accounts = vm.empty("android/os/Bundle")?;
        let key = vm.static_field(
            "android/accounts/AccountManager",
            "KEY_ACCOUNTS",
            "Ljava/lang/String;",
        )?;
        vm.void(
            &accounts,
            "putParcelableArray",
            "(Ljava/lang/String;[Landroid/os/Parcelable;)V",
            &[o(&key), o(&vm.array("android/accounts/Account", &[])?)],
        )?;
        data.item(&accounts)?;
        let g = &self.grants;
        for flag in [
            g.sync_settings,
            g.sync_stats,
            g.loopback,
            g.notifications,
            g.change_network,
            g.detect_recording,
        ] {
            data.int(i32::from(flag))?
        }
        data.int(g.media)?;
        data.int(g.contacts)?;
        if let Some(info) = &self.contacts {
            data.item(info)?
        }
        data.count(pkg.declared.len())?;
        for (i, class) in pkg.declared.iter().enumerate() {
            if i.is_multiple_of(512) {
                boundaries.push(data.pos()?);
            }
            data.string(class)?
        }
        discovery::widgets(data, spec, pkg)?;
        data.int(i32::from(g.wake_lock))?;
        data.int(i32::from(g.foreground))?;
        data.int(i32::from(g.media_playback))?;
        ensure!(
            pkg.services.len() <= installer::MAX_SERVICES as usize,
            "too many declared services"
        );
        data.count(pkg.services.len())?;
        for (i, service) in pkg.services.iter().enumerate() {
            if i.is_multiple_of(16) {
                boundaries.push(data.pos()?);
            }
            data.string(&vm.label(service, "name")?)?;
            data.item(service)?;
        }
        boundaries.push(data.pos()?);
        discovery::callbacks(data, spec, pkg, boundaries)?;
        data.int(i32::from(g.network_state))?;
        if g.network_state {
            self.routes = network::write(
                data,
                spec.opt("tcp_addresses"),
                spec.num("uid")?,
                g.change_network,
            )?
        }
        boundaries.push(data.pos()?);
        discovery::write(data, pkg, boundaries, spec.has("screen"))?;
        boundaries.push(data.pos()?);
        discovery::list(data, std::slice::from_ref(&pkg.summary))?;
        boundaries.push(data.pos()?);
        discovery::list(data, std::slice::from_ref(&pkg.app))?;
        let origin=vm.construct("android/content/pm/InstallSourceInfo","(Ljava/lang/String;Landroid/content/pm/SigningInfo;Ljava/lang/String;Ljava/lang/String;)V",&[nil(),nil(),nil(),nil()])?;
        data.item(&origin)?;
        discovery::list(data, &self.features)?;
        data.count(self.features.len())?;
        for feature in &self.features {
            data.string(&vm.label(feature, "name")?)?;
            data.int(vm.num(feature, "version")?)?;
        }
        data.int(i32::from(self.webview.is_some()))?;
        if let Some(provider) = &self.webview {
            provider.write(data, spec)?;
        }
        properties::write(data, pkg, boundaries).context("manifest properties")?;
        data.count(self.history.len())?;
        for cert in &self.history {
            for bytes in [cert.as_slice(), sha256(cert).as_slice()] {
                vm.void(
                    &data.obj,
                    "writeByteArray",
                    "([B)V",
                    &[o(&vm.byte_array(bytes)?)],
                )?;
            }
        }
        data.count(g.permissions.len())?;
        for (i, (name, permission)) in g.permissions.iter().enumerate() {
            if i.is_multiple_of(64) {
                boundaries.push(data.pos()?);
            }
            data.string(name)?;
            data.item(permission)?;
            data.int(i32::from(g.runtime.contains(name)))?;
        }
        Ok(())
    }
}

fn device(data: &Wire) -> Result<()> {
    let vm = data.vm;
    let id = vm.string("emulated;0")?;
    let primary = vm.construct(
        "java/io/File",
        "(Ljava/lang/String;)V",
        &[o(&vm.string("/storage/emulated/0")?)],
    )?;
    let user = vm.factory(
        "android/os/Process",
        "myUserHandle",
        "()Landroid/os/UserHandle;",
        &[],
    )?;
    let uuid = vm.static_field(
        "android/os/storage/StorageManager",
        "UUID_DEFAULT",
        "Ljava/util/UUID;",
    )?;
    let storage=vm.construct("android/os/storage/StorageVolume",
        "(Ljava/lang/String;Ljava/io/File;Ljava/io/File;Ljava/lang/String;ZZZZZJLandroid/os/UserHandle;Ljava/util/UUID;Ljava/lang/String;Ljava/lang/String;)V",
        &[o(&id),o(&primary),o(&primary),o(&vm.string("Bndroid")?),z(true),z(false),z(true),z(false),z(false),long(0),o(&user),o(&uuid),nil(),o(&vm.string("mounted")?)])?;
    data.item(&storage)?;
    let class = "android/os/storage/VolumeInfo";
    let volume = vm.construct(
        class,
        "(Ljava/lang/String;ILandroid/os/storage/DiskInfo;Ljava/lang/String;)V",
        &[
            o(&id),
            n(vm.constant(class, "TYPE_EMULATED")?),
            nil(),
            nil(),
        ],
    )?;
    let flags = vm.constant(class, "MOUNT_FLAG_PRIMARY")?
        | vm.constant(class, "MOUNT_FLAG_VISIBLE_FOR_READ")?
        | vm.constant(class, "MOUNT_FLAG_VISIBLE_FOR_WRITE")?;
    vm.set_num(&volume, "mountUserId", 0)?;
    vm.set_num(&volume, "mountFlags", flags)?;
    vm.set_num(&volume, "state", vm.constant(class, "STATE_MOUNTED")?)?;
    for key in ["path", "internalPath"] {
        vm.set_name(&volume, key, "/storage/emulated")?
    }
    data.item(&volume)?;
    // QEMU has fixed power, no physical battery or fuel gauge.
    let battery = action(vm, "android.intent.action.BATTERY_CHANGED")?;
    add_flags(
        vm,
        &battery,
        vm.constant(INTENT, "FLAG_RECEIVER_REGISTERED_ONLY")?
            | vm.constant(INTENT, "FLAG_RECEIVER_REPLACE_PENDING")?,
    )?;
    vm.object(
        &battery,
        "putExtra",
        "(Ljava/lang/String;Z)Landroid/content/Intent;",
        &[o(&vm.string("present")?), z(false)],
    )?;
    for (key, value) in [
        ("plugged", 1),
        ("status", 1),
        ("health", 1),
        ("level", -1),
        ("scale", 100),
    ] {
        vm.object(
            &battery,
            "putExtra",
            "(Ljava/lang/String;I)Landroid/content/Intent;",
            &[o(&vm.string(key)?), n(value)],
        )?;
    }
    data.item(&battery)
}
