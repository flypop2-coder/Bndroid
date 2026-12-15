//! Build the one optional provider entry from the read-only boot image.
//! The package parser runs under the installer identity before any app code.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use installer::webview::*;

const PARSER: &str = "android/content/pm/PackageParser";
const INFO: &str = "android/content/pm/ApplicationInfo";
const APP_TYPE: &str = "Landroid/content/pm/ApplicationInfo;";
const SUPPORT: &str = "/system/app/TrichromeLibrary/TrichromeLibrary.apk";
const WEB_CERT: &str = "6faf3c4140407473400934d117815a21af1cfefc5c0bee61c858bc3d72ba6fe5";
const TRI_CERT: &str = "b6198a8d5689b62b96a0aa3829ce2cc67d59497f78c469f8792b2cd9255490a1";

pub struct Provider {
    package: Obj,
    application: Obj,
    descriptor: Obj,
    components: Vec<String>,
    service: Obj,
    external: Obj,
    isolated: Obj,
}

fn package(
    vm: &Vm,
    path: &str,
    name: &str,
    id: i32,
    cert: &str,
) -> Result<(Obj, Vec<u8>, Vec<String>)> {
    let file = vm.construct(
        "java/io/File",
        "(Ljava/lang/String;)V",
        &[o(&vm.string(path)?)],
    )?;
    let parsed = vm.object(
        &vm.empty(PARSER)?,
        "parseMonolithicPackage",
        "(Ljava/io/File;I)Landroid/content/pm/PackageParser$Package;",
        &[o(&file), n(0)],
    )?;
    let app = vm.field(&parsed, "applicationInfo", APP_TYPE)?;
    ensure!(
        vm.label(&parsed, "packageName")? == name
            && vm.label(&app, "packageName")? == name
            && vm.flag(&app, "enabled")?,
        "provider identity"
    );
    vm.set_num(&app, "uid", id)?;
    vm.set_num(
        &app,
        "flags",
        vm.num(&app, "flags")? | vm.constant(INFO, "FLAG_INSTALLED")?,
    )?;
    vm.set_name(&app, "primaryCpuAbi", "arm64-v8a")?;
    vm.set_name(&app, "nativeLibraryDir", &format!("{path}!/lib/arm64-v8a"))?;
    for key in [
        "setCodePath",
        "setResourcePath",
        "setBaseCodePath",
        "setBaseResourcePath",
    ] {
        vm.void(&app, key, "(Ljava/lang/String;)V", &[o(&vm.string(path)?)])?;
    }
    if name == NAME {
        vm.set(
            &parsed,
            "usesLibraryFiles",
            "[Ljava/lang/String;",
            o(&vm.strings(&[SUPPORT])?),
        )?;
    }
    vm.void(&app, "initForUser", "(I)V", &[n(0)])?;
    vm.static_void(
        PARSER,
        "collectCertificates",
        "(Landroid/content/pm/PackageParser$Package;Z)V",
        &[o(&parsed), z(false)],
    )?;
    let mut flags = 0;
    for key in [
        "GET_META_DATA",
        "GET_SIGNATURES",
        "GET_SERVICES",
        "MATCH_DISABLED_COMPONENTS",
        "GET_SHARED_LIBRARY_FILES",
        "MATCH_DIRECT_BOOT_AWARE",
        "MATCH_DIRECT_BOOT_UNAWARE",
    ] {
        flags |= vm.constant("android/content/pm/PackageManager", key)?;
    }
    let pkg=vm.factory(PARSER,"generatePackageInfo","(Landroid/content/pm/PackageParser$Package;Landroid/apex/ApexInfo;I)Landroid/content/pm/PackageInfo;",&[o(&parsed),nil(),n(flags)])?;
    ensure!(
        vm.long(&pkg, "getLongVersionCode", "()J", &[])? == 699813532,
        "provider library version"
    );
    let sigs = vm.entries(&pkg, "signatures", "android/content/pm/Signature")?;
    ensure!(sigs.len() == 1, "unexpected provider signer set");
    let raw = vm.bytes(&vm.object(&sigs[0], "toByteArray", "()[B", &[])?)?;
    ensure!(spec::digest(&raw) == cert, "unexpected provider signer");
    let mut components = Vec::new();
    if name == NAME {
        manifest::declarations(vm, &parsed, name, &mut components)?;
    }
    Ok((pkg, raw, components))
}

impl Provider {
    pub fn read(vm: &Vm, spec: &Spec) -> Result<Option<Self>> {
        if !spec.has("screen") || !std::path::Path::new(PROVIDER).try_exists()? {
            return Ok(None);
        }
        ensure!(
            ![NAME, LIBRARY].contains(&spec.get("package")?)
                && ![UID, UID + 1].contains(&spec.num("uid")?),
            "reserved package identity"
        );
        vm.log("Verifying WebView static library")?;
        package(vm, SUPPORT, LIBRARY, UID + 1, TRI_CERT).context("static library")?;
        vm.log("Verifying WebView provider")?;
        let (package, raw, components) =
            package(vm, PROVIDER, NAME, UID, WEB_CERT).context("provider")?;
        let application = vm.field(&package, "applicationInfo", APP_TYPE)?;
        let metadata = vm.field(&application, "metaData", "Landroid/os/Bundle;")?;
        let so = vm.object(
            &metadata,
            "getString",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[o(&vm.string("com.android.webview.WebViewLibrary")?)],
        )?;
        ensure!(
            vm.text(&so)? == "libmonochrome_64.so"
                && vm.strings_field(&application, "sharedLibraryFiles")? == [SUPPORT],
            "provider code paths"
        );
        let mut renderer = None;
        for service in vm.entries(&package, "services", "android/content/pm/ServiceInfo")? {
            if vm.label(&service, "name")? == RENDERER {
                ensure!(renderer.is_none(), "duplicate renderer");
                renderer = Some(service);
            }
        }
        let service = renderer.context("missing renderer")?;
        let info = "android/content/pm/ServiceInfo";
        let required = vm.constant(info, "FLAG_EXTERNAL_SERVICE")?
            | vm.constant(info, "FLAG_ISOLATED_PROCESS")?;
        ensure!(
            vm.num(&service, "flags")? & required == required
                && vm.flag(&service, "exported")?
                && vm.flag(&service, "enabled")?
                && vm.label(&service, "packageName")? == NAME,
            "renderer declaration"
        );
        // Avoid sending every service and its ApplicationInfo with every
        // PackageManager lookup. Retain just the authorized declaration.
        vm.set(
            &package,
            "services",
            "[Landroid/content/pm/ServiceInfo;",
            nil(),
        )?;
        vm.set(&service, "applicationInfo", APP_TYPE, o(&application))?;
        let external = vm.construct(info, "(Landroid/content/pm/ServiceInfo;)V", &[o(&service)])?;
        let isolated = vm.construct(
            INFO,
            "(Landroid/content/pm/ApplicationInfo;)V",
            &[o(&application)],
        )?;
        let client = spec.get("package")?;
        vm.set_name(&isolated, "packageName", client)?;
        vm.set_name(
            &isolated,
            "processName",
            &format!("{client}:sandboxed_process0"),
        )?;
        vm.set_num(&isolated, "uid", spec.num("uid")?)?;
        vm.set(&external, "applicationInfo", APP_TYPE, o(&isolated))?;
        let descriptor = vm.construct(
            "android/webkit/WebViewProviderInfo",
            "(Ljava/lang/String;Ljava/lang/String;ZZ[Ljava/lang/String;)V",
            &[
                o(&vm.string(NAME)?),
                o(&vm.string("Android System WebView")?),
                z(true),
                z(false),
                o(&vm.strings(&[&STANDARD.encode(raw)])?),
            ],
        )?;
        Ok(Some(Self {
            package,
            application,
            descriptor,
            components,
            service,
            external,
            isolated,
        }))
    }

    pub fn bind(&self, data: &Wire, spec: &Spec, fd: &Obj) -> Result<()> {
        thread::bind(data, spec, &self.isolated, &[], fd, None)
    }

    pub fn write(&self, data: &Wire, spec: &Spec) -> Result<()> {
        data.item(&self.package)?;
        data.item(&self.application)?;
        data.item(&self.descriptor)?;
        data.item(&self.service)?;
        data.item(&self.external)?;
        let vm = data.vm;
        let config = display::configuration(vm, spec)?;
        data.item(&display::compatibility(vm, &self.isolated, &config)?)?;
        for pkg in [NAME, spec.get("package")?] {
            let intent = vm.empty(INTENT)?;
            set_component(vm, &intent, &component(vm, pkg, RENDERER)?)?;
            filter(data, &intent, Some(true))?;
        }
        data.count(self.components.len())?;
        for name in &self.components {
            data.string(name)?;
        }
        Ok(())
    }
}
