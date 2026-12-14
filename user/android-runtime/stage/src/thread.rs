//! Use the system IApplicationThread proxy as the source of truth for the
//! bind and transaction bodies. This local Binder never delivers app code.
use super::*;
use jni::{
    JNIEnv,
    objects::JObject,
    sys::{JNI_FALSE, JNI_TRUE, jboolean, jint},
};
const BIND: &str = concat!(
    "(Ljava/lang/String;Landroid/content/pm/ApplicationInfo;Ljava/lang/String;Ljava/lang/String;Z",
    "Landroid/content/pm/ProviderInfoList;Landroid/content/ComponentName;Landroid/app/ProfilerInfo;",
    "Landroid/os/Bundle;Landroid/app/IInstrumentationWatcher;Landroid/app/IUiAutomationConnection;IZZZZ",
    "Landroid/content/res/Configuration;Landroid/content/res/CompatibilityInfo;Ljava/util/Map;",
    "Landroid/os/Bundle;Ljava/lang/String;Landroid/content/AutofillOptions;Landroid/content/ContentCaptureOptions;",
    "[J[JZLandroid/os/SharedMemory;Ljava/io/FileDescriptor;JJ)V"
);

fn capture(vm: &Vm, writer: &Obj, code: i32, data: &Wire, flags: i32) -> Result<()> {
    ensure!(
        !vm.flag(writer, "written")? && vm.num(writer, "expected")? == code && flags == 1,
        "thread transaction contract"
    );
    vm.void(
        &data.obj,
        "enforceInterface",
        "(Ljava/lang/String;)V",
        &[o(&vm.string("android.app.IApplicationThread")?)],
    )?;
    let binding = vm.flag(writer, "binding")?;
    let start = data.pos()?;
    // The manager supplies both timestamps only after the parser is gone.
    let len = data.size()? - start - if binding { 16 } else { 0 };
    ensure!(
        len > 0 && data.has_fds()? == binding,
        "thread parcel descriptors"
    );
    let target = Wire::borrowed(vm, vm.field(writer, "target", "Landroid/os/Parcel;")?);
    target.int(len)?;
    target.append(data, start, len)?;
    vm.set_flag(writer, "written", true)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_PackageStage_onTransact(
    env: JNIEnv,
    writer: JObject,
    code: jint,
    data: JObject,
    _reply: JObject,
    flags: jint,
) -> jboolean {
    let vm = Vm::new(env);
    let result = (|| {
        capture(
            &vm,
            &vm.global(&writer)?,
            code,
            &Wire::borrowed(&vm, vm.global(&data)?),
            flags,
        )
    })();
    match result {
        Ok(()) => JNI_TRUE,
        Err(e) => {
            vm.error(&e);
            JNI_FALSE
        }
    }
}

fn proxy(target: &Wire, code: i32, binding: bool) -> Result<(Obj, Obj)> {
    let vm = target.vm;
    let writer = vm.empty("PackageStage")?;
    vm.set(&writer, "target", "Landroid/os/Parcel;", o(&target.obj))?;
    vm.set_num(&writer, "expected", code)?;
    vm.set_flag(&writer, "binding", binding)?;
    let proxy = vm.factory(
        "android/app/IApplicationThread$Stub",
        "asInterface",
        "(Landroid/os/IBinder;)Landroid/app/IApplicationThread;",
        &[o(&writer)],
    )?;
    Ok((writer, proxy))
}

pub fn schedule(target: &Wire, code: i32, items: &[&Obj]) -> Result<()> {
    let vm = target.vm;
    let tx = vm.empty("android/app/servertransaction/ClientTransaction")?;
    for item in items {
        vm.void(
            &tx,
            "addTransactionItem",
            "(Landroid/app/servertransaction/ClientTransactionItem;)V",
            &[o(item)],
        )?
    }
    let (writer, proxy) = proxy(target, code, false)?;
    vm.void(
        &proxy,
        "scheduleTransaction",
        "(Landroid/app/servertransaction/ClientTransaction;)V",
        &[o(&tx)],
    )?;
    ensure!(
        vm.flag(&writer, "written")?,
        "client transaction serialization"
    );
    Ok(())
}

pub fn bind(
    target: &Wire,
    spec: &Spec,
    app: &Obj,
    installed: &[Obj],
    fd: &Obj,
    preview: Option<&Obj>,
) -> Result<()> {
    let vm = target.vm;
    let config = display::configuration(vm, spec)?;
    let compat = display::compatibility(vm, app, &config)?;
    let providers = vm.factory(
        "android/content/pm/ProviderInfoList",
        "fromList",
        "(Ljava/util/List;)Landroid/content/pm/ProviderInfoList;",
        &[o(&vm.list(installed)?)],
    )?;
    let settings = vm.empty("android/os/Bundle")?;
    vm.void(
        &settings,
        "putBundle",
        "(Ljava/lang/String;Landroid/os/Bundle;)V",
        &[o(&vm.string("0")?), o(&vm.empty("android/os/Bundle")?)],
    )?;
    let instr = preview
        .map(|_| component(vm, display::PREVIEW, display::PREVIEW_CLASS))
        .transpose()?;
    let (writer, proxy) = proxy(target, spec.num("bind")?, true)?;
    vm.void(
        &proxy,
        "bindApplication",
        BIND,
        &[
            o(&vm.field(app, "processName", "Ljava/lang/String;")?),
            o(app),
            nil(),
            nil(),
            z(false),
            o(&providers),
            opt(instr.as_ref()),
            nil(),
            opt(preview),
            nil(),
            nil(),
            n(0),
            z(false),
            z(false),
            z(false),
            z(false),
            o(&config),
            o(&compat),
            nil(),
            o(&settings),
            o(&vm.static_field("android/os/Build", "UNKNOWN", "Ljava/lang/String;")?),
            nil(),
            nil(),
            o(&vm.empty_longs()?),
            o(&vm.empty_longs()?),
            z(false),
            nil(),
            o(fd),
            long(0),
            long(0),
        ],
    )?;
    ensure!(
        vm.flag(&writer, "written")? && target.has_fds()?,
        "bind serialization"
    );
    Ok(())
}
