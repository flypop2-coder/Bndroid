#!/usr/bin/env python3
"""Derive selected AIDL transaction codes from the verified local Framework DEX."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile

WANTED = {
    ("Landroid/app/IActivityManager$Stub;", "TRANSACTION_attachApplication"): "ACTIVITY_ATTACH",
    ("Landroid/app/IApplicationThread$Stub;", "TRANSACTION_schedulePing"): "APPLICATION_PING",
    ("Landroid/os/IRemoteCallback$Stub;", "TRANSACTION_sendResult"): "CALLBACK_RESULT",
}
SIGNATURES = {
    ("Landroid/app/IActivityManager;", "attachApplication"): "(Landroid/app/IApplicationThread;J)V",
    ("Landroid/app/IApplicationThread;", "schedulePing"): "(Landroid/os/RemoteCallback;)V",
    ("Landroid/os/IRemoteCallback;", "sendResult"): "(Landroid/os/Bundle;)V",
}


# Keep wire layouts tied to the installed Android build. Fail closed on
# renamed methods, changed signatures or transaction-code drift in the stubs.
for interface, methods in {
    "android/app/IActivityManager": {
        "publishContentProviders": ("ACTIVITY_PUBLISH_PROVIDERS", "(Landroid/app/IApplicationThread;Ljava/util/List;)V"),
        "getContentProvider": ("ACTIVITY_PROVIDER", "(Landroid/app/IApplicationThread;Ljava/lang/String;Ljava/lang/String;IZ)Landroid/app/ContentProviderHolder;"),
        "getCurrentUserId": ("ACTIVITY_CURRENT_USER", "()I"),
        "isUserAMonkey": ("ACTIVITY_MONKEY", "()Z"),
        "checkPermissionForDevice": ("ACTIVITY_CHECK_DEVICE", "(Ljava/lang/String;III)I"),
        "frozenBinderTransactionDetected": ("ACTIVITY_FROZEN", "(IIII)V"),
        "reportOptimizationInfo": ("ACTIVITY_OPTIMIZATION", "(Landroid/os/IBinder;Ljava/lang/String;Ljava/lang/String;)V"),
        "finishAttachApplication": ("ACTIVITY_FINISH_ATTACH", "(JJ)V"),
    },
    "android/app/IApplicationThread": {
        "scheduleTransaction": ("APPLICATION_TRANSACTION", "(Landroid/app/servertransaction/ClientTransaction;)V"),
        "bindApplication": ("APPLICATION_BIND",
            "(Ljava/lang/String;Landroid/content/pm/ApplicationInfo;Ljava/lang/String;Ljava/lang/String;ZLandroid/content/pm/ProviderInfoList;Landroid/content/ComponentName;Landroid/app/ProfilerInfo;Landroid/os/Bundle;Landroid/app/IInstrumentationWatcher;Landroid/app/IUiAutomationConnection;IZZZZLandroid/content/res/Configuration;Landroid/content/res/CompatibilityInfo;Ljava/util/Map;Landroid/os/Bundle;Ljava/lang/String;Landroid/content/AutofillOptions;Landroid/content/ContentCaptureOptions;[J[JZLandroid/os/SharedMemory;Ljava/io/FileDescriptor;JJ)V"),
    },
    "android/content/pm/IPackageManager": {
        "getSdkSandboxPackageName": ("PM_SDK_SANDBOX", "()Ljava/lang/String;"),
        "getApplicationInfo": ("PM_APPLICATION_INFO", "(Ljava/lang/String;JI)Landroid/content/pm/ApplicationInfo;"),
        "getInstrumentationInfoAsUser": ("PM_INSTRUMENTATION", "(Landroid/content/ComponentName;II)Landroid/content/pm/InstrumentationInfo;"),
        "queryProperty": ("PM_QUERY_PROPERTY", "(Ljava/lang/String;I)Landroid/content/pm/ParceledListSlice;"),
        "getProviderInfo": ("PM_PROVIDER_INFO", "(Landroid/content/ComponentName;JI)Landroid/content/pm/ProviderInfo;"),
        "resolveContentProvider": ("PM_RESOLVE_PROVIDER", "(Ljava/lang/String;JI)Landroid/content/pm/ProviderInfo;"),
        "getActivityInfo": ("PM_ACTIVITY_INFO", "(Landroid/content/ComponentName;JI)Landroid/content/pm/ActivityInfo;"),
        "getPackageInfo": ("PM_PACKAGE_INFO", "(Ljava/lang/String;JI)Landroid/content/pm/PackageInfo;"),
        "getPackageUid": ("PM_PACKAGE_UID", "(Ljava/lang/String;JI)I"),
        "getPackagesForUid": ("PM_PACKAGES_FOR_UID", "(I)[Ljava/lang/String;"),
        "hasSystemFeature": ("PM_HAS_FEATURE", "(Ljava/lang/String;I)Z"),
        "notifyPackageUse": ("PM_NOTIFY_USE", "(Ljava/lang/String;I)V"),
        "isInstantApp": ("PM_IS_INSTANT", "(Ljava/lang/String;I)Z"),
    },
    "android/app/IActivityTaskManager": {
        "startActivity": ("TASK_START",
            "(Landroid/app/IApplicationThread;Ljava/lang/String;Ljava/lang/String;Landroid/content/Intent;"
            "Ljava/lang/String;Landroid/os/IBinder;Ljava/lang/String;IILandroid/app/ProfilerInfo;Landroid/os/Bundle;)I"),
    },
    "android/app/IRequestFinishCallback": {
        "requestFinish": ("REQUEST_FINISH", "()V"),
    },
    "android/app/IActivityClientController": {
        "onBackPressed": ("CLIENT_BACK", "(Landroid/os/IBinder;Landroid/app/IRequestFinishCallback;)V"),
        "finishActivity": ("CLIENT_FINISH", "(Landroid/os/IBinder;ILandroid/content/Intent;I)Z"),
        "activityPaused": ("CLIENT_PAUSED", "(Landroid/os/IBinder;)V"),
        "activityStopped": ("CLIENT_STOPPED",
            "(Landroid/os/IBinder;Landroid/os/Bundle;Landroid/os/PersistableBundle;"
            "Landroid/app/HandoffActivityData;Ljava/lang/CharSequence;)V"),
        "activityDestroyed": ("CLIENT_DESTROYED", "(Landroid/os/IBinder;)V"),
        "activityResumed": ("CLIENT_RESUMED", "(Landroid/os/IBinder;Z)V"),
        "activityIdle": ("CLIENT_IDLE", "(Landroid/os/IBinder;Landroid/content/res/Configuration;Z)V"),
        "getDisplayId": ("CLIENT_DISPLAY", "(Landroid/os/IBinder;)I"),
        "getTaskForActivity": ("CLIENT_TASK", "(Landroid/os/IBinder;Z)I"),
        "isTopOfTask": ("CLIENT_TOP", "(Landroid/os/IBinder;)Z"),
        "getCallingPackage": ("CLIENT_CALLER_PACKAGE", "(Landroid/os/IBinder;)Ljava/lang/String;"),
        "getCallingActivity": ("CLIENT_CALLER_ACTIVITY", "(Landroid/os/IBinder;)Landroid/content/ComponentName;"),
        "getLaunchedFromUid": ("CLIENT_UID", "(Landroid/os/IBinder;)I"),
        "getLaunchedFromPackage": ("CLIENT_SOURCE", "(Landroid/os/IBinder;)Ljava/lang/String;"),
        "setTaskDescription": ("CLIENT_DESCRIPTION", "(Landroid/os/IBinder;Landroid/app/ActivityManager$TaskDescription;)V"),
        "reportSizeConfigurations": ("CLIENT_SIZES", "(Landroid/os/IBinder;Landroid/window/SizeConfigurationBuckets;)V"),
    },
    "android/view/IWindowManager": {
        "getCurrentAnimatorScale": ("WINDOW_ANIMATOR_SCALE", "()F"),
        "getAnimationScale": ("WINDOW_SCALE", "(I)F"),
        "getInitialDisplayDensity": ("WINDOW_INITIAL_DENSITY", "(I)I"),
        "getBaseDisplayDensity": ("WINDOW_BASE_DENSITY", "(I)I"),
        "hasNavigationBar": ("WINDOW_NAVIGATION", "(I)Z"),
        "isInTouchMode": ("WINDOW_TOUCH_MODE", "(I)Z"),
    },
    "android/hardware/display/IDisplayManager": {
        "getOverlaySupport": ("DISPLAY_OVERLAY", "()Landroid/hardware/OverlayProperties;"),
        "getPreferredWideGamutColorSpaceId": ("DISPLAY_GAMUT", "()I"),
        "getDisplayInfo": ("DISPLAY_INFO", "(I)Landroid/view/DisplayInfo;"),
        "getDisplayIds": ("DISPLAY_IDS", "(Z)[I"),
        "isUidPresentOnDisplay": ("DISPLAY_UID", "(II)Z"),
        "registerCallback": ("DISPLAY_REGISTER", "(Landroid/hardware/display/IDisplayManagerCallback;)V"),
        "registerCallbackWithEventMask": ("DISPLAY_MASK", "(Landroid/hardware/display/IDisplayManagerCallback;J)V"),
    },
    "android/hardware/input/IInputManager": {
        "getVelocityTrackerStrategy": ("INPUT_VELOCITY", "()Ljava/lang/String;"),
        "getInputDeviceIds": ("INPUT_IDS", "()[I"),
        "getInputDevice": ("INPUT_DEVICE", "(I)Landroid/view/InputDevice;"),
        "registerInputDevicesChangedListener": ("INPUT_LISTENER", "(Landroid/hardware/input/IInputDevicesChangedListener;)V"),
        "hasKeys": ("INPUT_HAS_KEYS", "(II[I[Z)Z"),
        "getKeyCodeForKeyLocation": ("INPUT_KEY_LOCATION", "(II)I"),
    },
    "com/android/internal/view/IInputMethodManager": {
        "addClient": ("IME_ADD", "(Lcom/android/internal/inputmethod/IInputMethodClient;Lcom/android/internal/inputmethod/IRemoteInputConnection;I)V"),
        "getCurrentInputMethodInfoAsUser": ("IME_CURRENT", "(I)Landroid/view/inputmethod/InputMethodInfo;"),
        "isStylusHandwritingAvailableAsUser": ("IME_HANDWRITING", "(IZ)Z"),
        "getImeTrackerService": ("IME_TRACKER", "()Lcom/android/internal/inputmethod/IImeTracker;"),
        "isImeTraceEnabled": ("IME_TRACE", "()Z"),
        "isInputMethodPickerShownForTest": ("IME_PICKER", "()Z"),
    },
    "android/os/IUserManager": {
        "isUserRunning": ("USER_RUNNING", "(I)Z"),
        "isUserVisible": ("USER_VISIBLE", "(I)Z"),
        "isUserForeground": ("USER_FOREGROUND", "(I)Z"),
        "isUserUnlockingOrUnlocked": ("USER_UNLOCKING", "(I)Z"),
        "isUserUnlocked": ("USER_UNLOCKED", "(I)Z"),
        "isMainUser": ("USER_MAIN", "(I)Z"),
        "isDemoUser": ("USER_DEMO", "(I)Z"),
        "isQuietModeEnabled": ("USER_QUIET", "(I)Z"),
    },
    "android/permission/IPermissionManager": {
        "getSplitPermissions": ("PERMISSION_SPLITS", "()Ljava/util/List;"),
    },
}.items():
    for method, (constant, signature) in methods.items():
        WANTED[(f"L{interface}$Stub;", "TRANSACTION_" + method)] = constant
        SIGNATURES[(f"L{interface};", method)] = signature


# This interface predates AIDL and carries its own transaction constants.
WANTED[("Landroid/content/IContentProvider;", "CALL_TRANSACTION")] = "PROVIDER_CALL"
SIGNATURES[("Landroid/content/ContentProviderProxy;", "call")] = (
    "(Landroid/content/AttributionSource;Ljava/lang/String;Ljava/lang/String;"
    "Ljava/lang/String;Landroid/os/Bundle;)Landroid/os/Bundle;")


def extract(lines):
    owner = field = None
    codes = {}
    signatures = set()
    owners = {key[0] for key in (*WANTED, *SIGNATURES)}
    for line in lines:
        if line.startswith("Class #"):
            owner = field = None
        if "Class descriptor" in line:
            match = re.search(r"Class descriptor\s+: '([^']+)'", line)
            if match:
                owner, field = match[1], None
        if owner not in owners:
            continue
        match = re.search(r"name\s+: '([^']+)'", line)
        if match:
            field = match[1]
        match = re.search(r"type\s+: '([^']+)'", line)
        if match and (owner, field) in SIGNATURES:
            if match[1] != SIGNATURES[owner, field] or (owner, field) in signatures:
                raise ValueError(f"Unexpected method signature for {owner}.{field}: {match[1]}")
            signatures.add((owner, field))
        match = re.search(r"value\s+: ([0-9]+)\s*$", line)
        if match and (owner, field) in WANTED:
            key = WANTED[owner, field]
            number = int(match[1])
            if key in codes or not 1 <= number <= 0xffffff:
                raise ValueError("Invalid or duplicate AIDL transaction code")
            codes[key] = number
    if set(codes) != set(WANTED.values()) or signatures != set(SIGNATURES):
        raise ValueError("Missing frozen ActivityThread AIDL metadata")
    return codes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runtime", type=Path, required=True)
    parser.add_argument("--dexdump", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    provenance = json.loads((args.runtime / "art-provenance.json").read_text())
    name = "/system/framework/framework.jar"
    source = args.runtime / "root" / name.lstrip("/")
    data = source.read_bytes()
    receipt = provenance["files"][name]
    digest = hashlib.sha256(data).hexdigest()
    if len(data) != receipt["size"] or digest != receipt["sha256"]:
        raise SystemExit("Framework changed since verification")
    with tempfile.TemporaryFile() as errors:
        process = subprocess.Popen([str(args.dexdump), str(source)], stdout=subprocess.PIPE,
                                   stderr=errors, text=True, errors="replace")
        try:
            codes = extract(process.stdout)
            if process.wait() != 0:
                raise SystemExit("SDK DEX inspection failed")
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            process.stdout.close()
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text("// Derived from verified Framework DEX; do not hand-edit.\n" +
                           "\n".join(f"#define {key} {value}" for key, value in sorted(codes.items())) + "\n")
    args.output.with_suffix(".json").write_text(json.dumps({"source": name, "sha256": digest,
                                                          "transactions": codes}, indent=2) + "\n")


if __name__ == "__main__":
    main()
