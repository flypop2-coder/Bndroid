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
        "finishAttachApplication": ("ACTIVITY_FINISH_ATTACH", "(JJ)V"),
    },
    "android/app/IApplicationThread": {
        "bindApplication": ("APPLICATION_BIND",
            "(Ljava/lang/String;Landroid/content/pm/ApplicationInfo;Ljava/lang/String;Ljava/lang/String;ZLandroid/content/pm/ProviderInfoList;Landroid/content/ComponentName;Landroid/app/ProfilerInfo;Landroid/os/Bundle;Landroid/app/IInstrumentationWatcher;Landroid/app/IUiAutomationConnection;IZZZZLandroid/content/res/Configuration;Landroid/content/res/CompatibilityInfo;Ljava/util/Map;Landroid/os/Bundle;Ljava/lang/String;Landroid/content/AutofillOptions;Landroid/content/ContentCaptureOptions;[J[JZLandroid/os/SharedMemory;Ljava/io/FileDescriptor;JJ)V"),
    },
    "android/content/pm/IPackageManager": {
        "getApplicationInfo": ("PM_APPLICATION_INFO", "(Ljava/lang/String;JI)Landroid/content/pm/ApplicationInfo;"),
        "getActivityInfo": ("PM_ACTIVITY_INFO", "(Landroid/content/ComponentName;JI)Landroid/content/pm/ActivityInfo;"),
        "getPackageInfo": ("PM_PACKAGE_INFO", "(Ljava/lang/String;JI)Landroid/content/pm/PackageInfo;"),
        "getPackageUid": ("PM_PACKAGE_UID", "(Ljava/lang/String;JI)I"),
        "getPackagesForUid": ("PM_PACKAGES_FOR_UID", "(I)[Ljava/lang/String;"),
        "hasSystemFeature": ("PM_HAS_FEATURE", "(Ljava/lang/String;I)Z"),
        "notifyPackageUse": ("PM_NOTIFY_USE", "(Ljava/lang/String;I)V"),
        "isInstantApp": ("PM_IS_INSTANT", "(Ljava/lang/String;I)Z"),
    },
    "android/permission/IPermissionManager": {
        "getSplitPermissions": ("PERMISSION_SPLITS", "()Ljava/util/List;"),
    },
}.items():
    for method, (constant, signature) in methods.items():
        WANTED[(f"L{interface}$Stub;", "TRANSACTION_" + method)] = constant
        SIGNATURES[(f"L{interface};", method)] = signature


def extract(lines):
    owner = field = None
    codes = {}
    signatures = set()
    for line in lines:
        if line.startswith("Class #"):
            owner = field = None
        match = re.search(r"Class descriptor\s+: '([^']+)'", line)
        if match:
            owner = match[1]
        match = re.search(r"name\s+: '([^']+)'", line)
        if match:
            field = match[1]
        match = re.search(r"type\s+: '([^']+)'", line)
        if match and (owner, field) in SIGNATURES:
            if match[1] != SIGNATURES[owner, field] or (owner, field) in signatures:
                raise ValueError("Unexpected ActivityThread method signature")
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
