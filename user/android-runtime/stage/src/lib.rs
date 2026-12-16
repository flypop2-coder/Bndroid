//! One-shot Android package preparer. app_process owns the VM and invokes
//! this Rust library via a minimal generated DEX entry. Applications run
//! later in separate processes, with none of the preparer on their path.
mod catalog;
mod discovery;
mod display;
mod filters;
mod input;
mod intents;
mod manifest;
mod network;
mod package_info;
mod parcel;
mod permissions;
mod preview;
mod properties;
mod spec;
mod splits;
mod tasks;
mod thread;
mod vm;
mod webview;

use anyhow::{Context, Result, bail, ensure};
use bndr_abi::android::installer::{self, CONTROL_SERVICE, VERSION};
use catalog::Catalog;
use filters::filter;
use intents::*;
use jni::{JNIEnv, objects::JClass};
use manifest::Installed;
use parcel::Wire;
use preview::Preview;
use spec::Spec;
use std::fmt::Write;
use vm::*;

fn publish(vm: &Vm, spec: &Spec, pkg: &Installed, catalog: &mut Catalog, fd: &Obj) -> Result<()> {
    let manager = vm.factory(
        "android/os/ServiceManager",
        "checkService",
        "(Ljava/lang/String;)Landroid/os/IBinder;",
        &[o(&vm.string(CONTROL_SERVICE.to_str()?)?)],
    )?;
    ensure!(!manager.is_null(), "application manager unavailable");
    let data = Wire::request(vm, &manager)?;
    let mut boundaries = vec![data.pos()?];
    data.int(VERSION)?;
    for key in ["package", "launcher", "sha256"] {
        data.string(spec.get(key)?)?
    }
    data.int(vm.num(&pkg.app, "uid")?)?;
    data.int(vm.num(&pkg.app, "targetSdkVersion")?)?;
    data.long(vm.long(&pkg.pkg, "getLongVersionCode", "()J", &[])?)?;
    data.item(&pkg.app)?;
    boundaries.push(data.pos()?);
    package_info::write(&data, pkg, &mut boundaries).context("PackageInfo")?;
    boundaries.push(data.pos()?);
    data.item(&pkg.launcher)?;
    catalog
        .write(&data, spec, pkg, &mut boundaries)
        .context("catalog")?;
    boundaries.push(data.pos()?);
    let tick = action(vm, "android.intent.action.TIME_TICK")?;
    add_flags(
        vm,
        &tick,
        vm.constant(INTENT, "FLAG_RECEIVER_REGISTERED_ONLY")?
            | vm.constant(INTENT, "FLAG_RECEIVER_FOREGROUND")?,
    )?;
    data.item(&tick)?;
    let providers = pkg.local_providers(vm)?;
    data.count(providers.len())?;
    for (index, info) in providers.iter().enumerate() {
        if index.is_multiple_of(16) {
            boundaries.push(data.pos()?);
        }
        data.string(&vm.label(info, "name")?)?;
        data.string(&vm.label(info, "authority")?)?;
        data.item(info)?;
    }
    let preview =
        Preview::new(vm, &manager, spec, pkg, catalog, &providers).context("preview options")?;
    boundaries.push(data.pos()?);
    thread::bind(
        &data,
        spec,
        &pkg.app,
        &providers,
        fd,
        preview.bundle.as_ref(),
    )
    .context("binding")?;
    if let Some(provider) = &catalog.webview {
        boundaries.push(data.pos()?);
        provider.bind(&data, spec, fd).context("renderer binding")?;
    }
    boundaries.push(data.pos()?);
    discovery::workers(&data, spec, pkg, fd, &mut boundaries)?;
    boundaries.push(data.pos()?);
    if spec.is("activity") {
        tasks::write(&data, &manager, spec, pkg, &preview, &mut boundaries)
            .context("activity transactions")?
    }
    data.publish(&manager, &mut boundaries)
}
fn shared_cache(vm: &Vm, spec: &Spec, pkg: &Installed, catalog: &mut Catalog) -> Result<()> {
    let cache = vm.construct(
        "android/content/pm/SystemFeaturesCache",
        "(Ljava/util/Collection;)V",
        &[o(&vm.list(&catalog.features)?)],
    )?;
    let versions = vm.object(&cache, "getSdkFeatureVersions", "()[I", &[])?;
    let shared = vm.factory(
        "com/android/internal/os/ApplicationSharedMemory",
        "create",
        "()Lcom/android/internal/os/ApplicationSharedMemory;",
        &[],
    )?;
    let result = (|| -> Result<()> {
        vm.void(
            &shared,
            "writeSystemFeaturesCache",
            "([I)V",
            &[o(&versions)],
        )?;
        let fd = vm.object(
            &shared,
            "getReadOnlyFileDescriptor",
            "()Ljava/io/FileDescriptor;",
            &[],
        )?;
        let result = publish(vm, spec, pkg, catalog, &fd);
        if !vm.pending() {
            vm.static_void(
                "android/system/Os",
                "close",
                "(Ljava/io/FileDescriptor;)V",
                &[o(&fd)],
            )?
        }
        result
    })();
    if !vm.pending() {
        vm.void(&shared, "close", "()V", &[])?
    }
    result
}

fn report(vm: &Vm, spec: &Spec, pkg: &Installed, catalog: &Catalog, flags: &str) -> Result<()> {
    let pid = vm.static_int("android/os/Process", "myPid", "()I", &[])?;
    let uid = vm.static_int("android/os/Process", "myUid", "()I", &[])?;
    let g = &catalog.grants;
    let mut log = format!(
        "PACKAGE_STAGE_OK pid={pid} uid={uid} package={} sha256={} signers={} features={}",
        spec.get("package")?,
        spec.get("sha256")?,
        catalog.signers,
        catalog.features.len()
    );
    if let Some(entry) = spec.opt("entry_sha256") {
        write!(log, " entry_intent={entry}")?
    }
    write!(
        log,
        " aconfig={flags} network_state={}",
        u8::from(g.network_state)
    )?;
    if spec.has("tcp_addresses") {
        write!(log, " network_routes={}", catalog.routes)?
    }
    write!(log, " loopback={}", u8::from(g.loopback))?;
    if g.notifications {
        log.push_str(" notifications=1")
    }
    write!(log, " contact_grants={}", g.contacts)?;
    if g.media != 0 {
        write!(log, " media_grants={}", g.media)?
    }
    for (key, label) in [
        ("vcard_sha256", "vcard"),
        ("document_sha256", "document"),
        ("album_count", "album"),
        ("picker_count", "picker"),
    ] {
        if let Some(value) = spec.opt(key) {
            write!(log, " {label}={value}")?
        }
    }
    for key in ["create_document", "edit_copy"] {
        if spec.is(key) {
            write!(log, " {key}=1")?
        }
    }
    write!(
        log,
        " wake_lock={} sync_settings={} sync_stats={} timezone={} locale={}",
        u8::from(g.wake_lock),
        u8::from(g.sync_settings),
        u8::from(g.sync_stats),
        spec.get("timezone")?,
        spec.get("locale")?
    )?;
    if let Some(count) = spec.opt("split_count") {
        write!(
            log,
            " splits={count} install={}{}",
            spec.get("install_sha256")?,
            pkg.split_proof
        )?;
    }
    vm.log(&log)
}
fn run(vm: &Vm) -> Result<()> {
    let spec = Spec::load().context("reading installation record")?;
    let flags = spec.verify(vm).context("guest flags")?;
    let pkg = Installed::parse(vm, &spec).context("package parsing")?;
    let mut catalog = Catalog::new(vm, &spec, &pkg).context("signatures and grants")?;
    shared_cache(vm, &spec, &pkg, &mut catalog).context("package handoff")?;
    report(vm, &spec, &pkg, &catalog, &flags)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_PackageStage_prepare(env: JNIEnv, _class: JClass) {
    let vm = Vm::new(env);
    if let Err(error) = run(&vm) {
        vm.error(&error)
    }
}
