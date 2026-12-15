//! One portrait display and one set of system insets for all app windows.
use super::*;
pub use bndr_abi::android::display::{DENSITY, HANDLE_HEIGHT, HEIGHT, STATUS_HEIGHT, WIDTH};
pub const PREVIEW: &str = "org.bndroid.preview";
pub const PREVIEW_CLASS: &str = "org.bndroid.preview.Preview";
pub const CONFIG: &str = "android/content/res/Configuration";

pub fn configuration(vm: &Vm, spec: &Spec) -> Result<Obj> {
    let c = vm.empty(CONFIG)?;
    vm.void(&c, "setToDefaults", "()V", &[])?;
    let locale = vm.factory(
        "java/util/Locale",
        "forLanguageTag",
        "(Ljava/lang/String;)Ljava/util/Locale;",
        &[o(&vm.string(spec.get("locale")?)?)],
    )?;
    ensure!(
        vm.name(&locale, "toLanguageTag")? == spec.get("locale")?,
        "locale mismatch"
    );
    vm.void(&c, "setLocale", "(Ljava/util/Locale;)V", &[o(&locale)])?;
    let layout = vm.constant(CONFIG, "SCREENLAYOUT_SIZE_NORMAL")?
        | vm.constant(CONFIG, "SCREENLAYOUT_LONG_YES")?
        | vm.constant(CONFIG, "SCREENLAYOUT_LAYOUTDIR_LTR")?;
    let mode =
        vm.constant(CONFIG, "UI_MODE_TYPE_NORMAL")? | vm.constant(CONFIG, "UI_MODE_NIGHT_NO")?;
    for (key, value) in [
        ("densityDpi", DENSITY),
        ("screenWidthDp", WIDTH / 2),
        ("screenHeightDp", HEIGHT / 2),
        ("smallestScreenWidthDp", WIDTH / 2),
        ("screenLayout", layout),
        ("uiMode", mode),
    ] {
        vm.set_num(&c, key, value)?
    }
    for (field, key) in [
        ("orientation", "ORIENTATION_PORTRAIT"),
        ("touchscreen", "TOUCHSCREEN_FINGER"),
        ("keyboard", "KEYBOARD_QWERTY"),
        ("keyboardHidden", "KEYBOARDHIDDEN_NO"),
        ("hardKeyboardHidden", "HARDKEYBOARDHIDDEN_NO"),
        ("navigation", "NAVIGATION_NONAV"),
    ] {
        vm.set_num(&c, field, vm.constant(CONFIG, key)?)?
    }
    Ok(c)
}
pub fn compatibility(vm: &Vm, app: &Obj, config: &Obj) -> Result<Obj> {
    vm.construct(
        "android/content/res/CompatibilityInfo",
        "(Landroid/content/pm/ApplicationInfo;IIZ)V",
        &[
            o(app),
            n(vm.num(config, "screenLayout")?),
            n(vm.num(config, "smallestScreenWidthDp")?),
            z(false),
        ],
    )
}
fn display(vm: &Vm) -> Result<Obj> {
    let d = vm.empty("android/view/DisplayInfo")?;
    let mode = vm.construct(
        "android/view/Display$Mode",
        "(IIIF)V",
        &[n(1), n(WIDTH), n(HEIGHT), float(60.)],
    )?;
    for prefix in ["logical", "app", "smallestNominalApp", "largestNominalApp"] {
        vm.set_num(&d, &format!("{prefix}Width"), WIDTH)?;
        vm.set_num(&d, &format!("{prefix}Height"), HEIGHT)?;
    }
    vm.set_name(&d, "name", "Bndroid")?;
    vm.set_name(&d, "uniqueId", "local:0")?;
    vm.set_num(&d, "logicalDensityDpi", DENSITY)?;
    for key in ["physicalXDpi", "physicalYDpi"] {
        vm.set(&d, key, "F", float(DENSITY as f32))?
    }
    let on = vm.constant("android/view/Display", "STATE_ON")?;
    for field in ["state", "committedState"] {
        vm.set_num(&d, field, on)?
    }
    for field in ["type", "modeId", "defaultModeId"] {
        vm.set_num(&d, field, 1)?
    }
    vm.set_flag(&d, "canHostTasks", true)?;
    vm.set_num(
        &d,
        "flags",
        vm.constant("android/view/Display", "FLAG_TOUCH_FEEDBACK_DISABLED")?,
    )?;
    let modes = vm.array("android/view/Display$Mode", &[mode])?;
    for field in ["supportedModes", "appsSupportedModes"] {
        vm.set(&d, field, "[Landroid/view/Display$Mode;", o(&modes))?
    }
    vm.set(&d, "supportedRefreshRates", "[F", o(&vm.floats(&[60.])?))?;
    vm.set(&d, "renderFrameRate", "F", float(60.))?;
    vm.set(&d, "presentationDeadlineNanos", "J", long(16_666_667))?;
    Ok(d)
}
fn rect(vm: &Vm, top: i32, right: i32, bottom: i32) -> Result<Obj> {
    vm.construct(
        "android/graphics/Rect",
        "(IIII)V",
        &[n(0), n(top), n(right), n(bottom)],
    )
}
pub fn bounds(vm: &Vm) -> Result<Obj> {
    rect(vm, 0, WIDTH, HEIGHT)
}
fn insets(vm: &Vm, bars: bool) -> Result<Obj> {
    let state = vm.empty("android/view/InsetsState")?;
    vm.void(
        &state,
        "setDisplayFrame",
        "(Landroid/graphics/Rect;)V",
        &[o(&bounds(vm)?)],
    )?;
    if bars {
        for (source, top, bottom) in [
            ("statusBars", 0, STATUS_HEIGHT),
            ("navigationBars", HEIGHT - HANDLE_HEIGHT, HEIGHT),
        ] {
            let kind = vm.static_int("android/view/WindowInsets$Type", source, "()I", &[])?;
            let id = vm.static_int(
                "android/view/InsetsSource",
                "createId",
                "(Ljava/lang/Object;II)I",
                &[nil(), n(0), n(kind)],
            )?;
            let band = vm.object(
                &state,
                "getOrCreateSource",
                "(II)Landroid/view/InsetsSource;",
                &[n(id), n(kind)],
            )?;
            vm.object(
                &band,
                "setFrame",
                "(Landroid/graphics/Rect;)Landroid/view/InsetsSource;",
                &[o(&rect(vm, top, WIDTH, bottom)?)],
            )?;
            vm.object(
                &band,
                "setVisible",
                "(Z)Landroid/view/InsetsSource;",
                &[z(true)],
            )?;
        }
    }
    Ok(state)
}
fn settings(vm: &Vm, endpoint: &Obj) -> Result<Obj> {
    let info = vm.empty("android/content/pm/ProviderInfo")?;
    let app = vm.empty("android/content/pm/ApplicationInfo")?;
    for item in [&info, &app] {
        vm.set_name(item, "processName", "bndroid-app-manager")?;
        vm.set_name(item, "packageName", "org.bndroid.settings")?;
    }
    vm.set_num(&app, "uid", 1001)?;
    vm.set_name(&info, "authority", "settings")?;
    vm.set_name(&info, "name", "org.bndroid.settings.ReadOnlySettings")?;
    vm.set_flag(&info, "exported", true)?;
    vm.set(
        &info,
        "applicationInfo",
        "Landroid/content/pm/ApplicationInfo;",
        o(&app),
    )?;
    let holder = vm.construct(
        "android/app/ContentProviderHolder",
        "(Landroid/content/pm/ProviderInfo;)V",
        &[o(&info)],
    )?;
    let provider = vm.factory(
        "android/content/ContentProviderNative",
        "asInterface",
        "(Landroid/os/IBinder;)Landroid/content/IContentProvider;",
        &[o(endpoint)],
    )?;
    vm.set(
        &holder,
        "provider",
        "Landroid/content/IContentProvider;",
        o(&provider),
    )?;
    vm.set_flag(&holder, "noReleaseNeeded", true)?;
    Ok(holder)
}

fn instrumentation(target: &Wire, app: &Obj) -> Result<()> {
    let vm = target.vm;
    let info = vm.empty("android/content/pm/InstrumentationInfo")?;
    let preview = vm.empty("android/content/pm/ApplicationInfo")?;
    vm.set_name(&info, "name", PREVIEW_CLASS)?;
    vm.set_name(&info, "targetPackage", &vm.label(app, "packageName")?)?;
    vm.set(
        &info,
        "primaryCpuAbi",
        "Ljava/lang/String;",
        o(&vm.field(app, "primaryCpuAbi", "Ljava/lang/String;")?),
    )?;
    for item in [&info, &preview] {
        vm.set_name(item, "packageName", PREVIEW)?;
        for path in ["sourceDir", "publicSourceDir"] {
            vm.set_name(item, path, "/system/preview.apk")?
        }
        for field in ["nativeLibraryDir", "dataDir"] {
            vm.set_name(item, field, &vm.label(app, field)?)?
        }
    }
    vm.set_num(&preview, "uid", vm.num(app, "uid")?)?;
    vm.set_name(&preview, "processName", &vm.label(app, "processName")?)?;
    // LoadedApk already prepends the instrumentation APK to the target
    // class path. The instrumentation context inherits that loader. A second
    // code loader here would unpack every DEX in both APKs a second time.
    let flags = vm.constant("android/content/pm/ApplicationInfo", "FLAG_INSTALLED")?;
    vm.set_num(&preview, "flags", flags)?;
    vm.set_num(&preview, "targetSdkVersion", 36)?;
    target.item(&info)?;
    target.item(&preview)
}
pub fn write(target: &Wire, spec: &Spec, app: &Obj, provider: &Obj) -> Result<()> {
    let vm = target.vm;
    if spec.has("screen") {
        instrumentation(target, app)?;
        input::write(target, WIDTH, HEIGHT)?;
    }
    let bars = spec.is("system_bars");
    target.item(&configuration(vm, spec)?)?;
    target.item(&display(vm)?)?;
    target.item(&insets(vm, bars)?)?;
    target.item(&vm.construct("android/graphics/Point", "(II)V", &[n(WIDTH), n(HEIGHT)])?)?;
    target.item(&if bars {
        rect(vm, STATUS_HEIGHT, 0, HANDLE_HEIGHT)?
    } else {
        vm.empty("android/graphics/Rect")?
    })?;
    target.item(&settings(vm, provider)?)?;
    let scale = vm.empty("android/os/Bundle")?;
    vm.void(
        &scale,
        "putString",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        &[o(&vm.string("value")?), o(&vm.string("1.0")?)],
    )?;
    target.item(&scale)
}
