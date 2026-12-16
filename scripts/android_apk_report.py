#!/usr/bin/env python3
"""Summarize APK evidence and API gaps without running a guest or copying app logs."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import sys

from android_properties import SUPPORTED_LOCALES
from android_catalog import THREAD_CAPACITIES, catalog_proof, preview_heap_mib
from android_vcard import valid_facts


# These are observations from the manager and display broker. Reaching
# a stage does not prove that the application behaves correctly.
STAGES = (
    ("APK_REGISTERED ", "registered", "已校验并注册安装包"),
    ("APK_BIND_SENT ", "initializing", "已开始初始化应用"),
    ("APK_BOUND ", "initialized", "应用初始化完成"),
    ("APK_ACTIVITY_SENT ", "launching", "已请求启动页面"),
    ("APK_FRAME seq=1 ", "frame", "已显示首帧"),
    ("APK_SCREEN_CLOSED ", "closed", "已关闭显示窗口"),
    ("APK_ACTIVITY_DESTROYED ", "destroyed", "页面已销毁"),
)
STAGE_LABELS = {key: label for _, key, label in STAGES}
STAGE_LABELS["before-frame"] = "首屏前已销毁页面"


def runtime_progress(text):
    """Retain only fixed phase labels and kernel counts, never app log messages."""
    phase = 0
    pool = None
    early_destroy = early_close = False
    for line in text.splitlines():
        if phase < len(STAGES) and line.startswith(STAGES[phase][0]):
            phase += 1
        if phase and STAGES[phase - 1][1] == "launching":
            early_destroy |= line.startswith("APK_ACTIVITY_DESTROYED ")
            early_close |= line.startswith("APK_BEFORE_FRAME ")
        if line.startswith("LINUX_THREAD_POOL "):
            hit = re.fullmatch(r"LINUX_THREAD_POOL capacity=(\d{1,3}) peak=(\d{1,3}) exhausted=(\d{1,20})", line)
            if pool is not None or not hit:
                raise ValueError("invalid thread pool record")
            capacity, peak, exhausted = map(int, hit.groups())
            if capacity not in THREAD_CAPACITIES or not 0 <= peak <= capacity or exhausted >= 2**64:
                raise ValueError("invalid thread pool counts")
            pool = dict(capacity=capacity, peak=peak, exhausted=exhausted)
    stage = STAGES[phase - 1][1] if phase else None
    if stage == "launching" and early_close and early_destroy:
        stage = "before-frame"
    return dict(stage=stage, thread_pool=pool)


def progress_text(row):
    fields = []
    stage = STAGE_LABELS.get(row.get("stage"))
    if stage:
        fields.append(stage)
    pool = row.get("thread_pool")
    if pool:
        fields.append(f'并发线程峰值 {pool["peak"]} / {pool["capacity"]}')
        if pool["exhausted"]:
            fields.append(f'达到线程上限 {pool["exhausted"]} 次')
    return " · ".join(fields)


def gaps(text):
    result = set()
    if re.search(r"^APK_BEFORE_FRAME ", text, re.MULTILINE) and re.search(
            r"^ANDROID_LOG pid=\d+ buffer=0 priority=2 tag=Activity message=No requestable permission in the request\.", text, re.MULTILINE):
        result.add("No requestable permissions before close")
    if re.search(r"^LINUX_THREAD_POOL capacity=\d+ peak=\d+ exhausted=[1-9]\d*$", text, re.MULTILINE):
        result.add("Thread limit reached")
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=0 priority=\d+ tag=libc message=pthread_create failed: "
                 r"clone failed: Try again", text, re.MULTILINE):
        result.add("Thread creation failed")
    for name, code in re.findall(r"^APK_([A-Z_]+)_UNSUPPORTED code=(\d+)$", text, re.MULTILINE):
        result.add(f"Binder {name} #{int(code)}")
    for code in re.findall(r"^LINUX_SYSCALL_UNSUPPORTED pid=\d+ number=(\d+)$", text, re.MULTILINE):
        result.add(f"arm64 syscall #{int(code)}")
    for service in re.findall(r"^ANDROID_LOG pid=\d+ buffer=0 priority=\d+ tag=SystemServiceRegistry "
                              r"message=No service published for: ([a-zA-Z0-9_./-]{1,128}) *$", text, re.MULTILINE):
        result.add(f"Unavailable service {service}")
    for name in re.findall(r"^ANDROID_LOG pid=\d+ buffer=\d+ priority=\d+ tag=[^ ]+ message="
                           r"Failed to registerForNotifications in waitForService for ([a-zA-Z0-9_./-]+):",
                           text, re.MULTILINE):
        result.add(f"Unavailable service {name}")
    for soname in re.findall(r'^ANDROID_LOG pid=\d+ buffer=0 priority=\d+ tag=nativeloader message=Load '
                             r'[^\n]+: dlopen failed: library "(lib[a-zA-Z0-9_.+-]{1,96}\.so)" not found',
                             text, re.MULTILINE):
        result.add(f"Missing native library {soname}")
    for name in re.findall(r"^ANDROID_LOG pid=\d+ buffer=4 priority=[67] tag=AndroidRuntime "
                           r"message=FATAL EXCEPTION: .*? PID: \d+ ([a-zA-Z0-9_.$]+)", text, re.MULTILINE):
        result.add(f"Java {name}")
    for name in re.findall(r"^ANDROID_LOG pid=\d+ buffer=0 priority=6 tag=bndroid-preview "
                           r"message=PREVIEW_EXCEPTION \S+ ([a-zA-Z0-9_.$]+)", text, re.MULTILINE):
        result.add(f"Java {name}")
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=0 priority=\d+ tag=GooglePlayServicesUtil "
                 r"message=[A-Za-z0-9_.]+ requires the Google Play Store, but it is missing\.", text, re.MULTILINE):
        result.add("Play Store missing")
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=0 priority=5 tag=PlatformAconfigPackage "
                 r"message=android\.os\.flagging\.AconfigStorageReadException: ERROR_CANNOT_READ_STORAGE_FILE:", text, re.M):
        result.add("Platform flag storage unavailable")
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=0 priority=6 tag=FeatureFlagsImplExport "
                 r"message=android\.os\.flagging\.AconfigStorageReadException: ERROR_PACKAGE_NOT_FOUND: "
                 r"package android\.xr cannot be found on the device$", text, re.M):
        result.add("XR flags unavailable")
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=0 priority=6 tag=bndroid-package "
                 r"message=Package preparation failed .*?Failed to collect certificates from ", text, re.MULTILINE):
        result.add("Framework certificate verification failed")
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=0 priority=6 tag=bndroid-package "
                 r"message=Package preparation failed android\.os\.TransactionTooLargeException:", text, re.M):
        result.add("Package handoff exceeded Binder window")
    if re.search(r"^APK_RECEIVER_REJECTED add=[01] offset=\d+ size=\d+ error=-?\d+$", text, re.M):
        result.add("Receiver registration rejected")
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=\d+ priority=7 tag=GraphicBufferMapper ", text, re.MULTILINE):
        result.add("Graphics allocator failure")
    for number in re.findall(r"^(?:LINUX_SIGNAL_FATAL pid=\d+ tid=\d+ signal=|"
                             r"ANDROID_LOG pid=\d+ buffer=4 priority=7 tag=libc message=Fatal signal )(\d+)",
                             text, re.MULTILINE):
        result.add(f"Signal {int(number)}")
    return sorted(result)


# Require the reviewed install, entry and independently re-hashed screen.
# A Play Store warning alone also appears in working offline apps.
REVIEWED_BLOCKERS = {
    ("9fd3e3ba6843825728872cc9e7ca236450fb207c69fe7423b7aeb83dca42da67",
     "org.fossify.gallery.activities.PhotoActivity",
     "1aa05c0a9349212ed98cf5118eb6d93fa5627b0f5b62ebc8b27f7ca1fb9ef772"): "照片和视频读取权限",
    ("f838873683a9ae8517feee349aca117832c218a841e9e070a3192de3db20a8d1",
     "com.android.calendar.AllInOneActivity",
     "348f26979b5821490cd5da5b7cccd26df518985b28857bc310233c18f5a31393"): "Google Play services",
}


def inspected_blocker(digest, entry, screenshot):
    return REVIEWED_BLOCKERS.get((digest, entry, screenshot))


def inspect(folder, *, pending_summary=None):
    """The runner may validate an in-memory receipt before publishing it."""
    summary = pending_summary if pending_summary is not None else json.loads((folder / "summary.json").read_text())
    if summary.get("mode") != "framework-apk":
        return None
    root = json.loads((folder / "rootfs.json").read_text())
    package = summary["package"]
    if root["mode"] != "framework-apk" or package != root["package"]:
        raise ValueError("different package receipts")
    name, digest = package["package"], package["sha256"]
    if (not re.fullmatch(r"[A-Za-z][A-Za-z0-9_.]*", name) or not re.fullmatch("[0-9a-f]{64}", digest)
            or package["inputs"]["data/app/" + name + "/base.apk"] != digest):
        raise ValueError("invalid APK identity")
    if "gestures" in package and (package["gestures"] is not True or package.get("screen") != "capture"
                                   or name != "org.bndroid.notes" or package.get("notes_demo")
                                   or "entry_intent" in package or "flow" in package):
        raise ValueError("invalid gesture demo")
    if "home_check" in package and (package["home_check"] not in ("draft", "apk")
            or (package["home_check"] == "draft") != bool(package.get("gestures"))
            or package.get("screen") != "capture" or any(package.get(field) for field in (
                "notes_demo", "counter_demo", "flow", "share_out", "temporary_contacts", "tcp", "vcard"))
            or "app_files" in summary):
        raise ValueError("invalid Home session")
    from android_document import valid as valid_document
    if "document" in package and not valid_document(package["document"]):
        raise ValueError("invalid document receipt")
    if "reader_demo" in package:
        from android_reader import verify_session
        verify_session(package)
    from android_entry import valid_receipt
    if "entry_intent" in package and not valid_receipt(package["entry_intent"]):
        raise ValueError("invalid entry receipt")
    entry = package["launcher"]
    if not re.fullmatch(r"[A-Za-z_$][A-Za-z0-9_$]*(?:\.[A-Za-z_$][A-Za-z0-9_$]*)+", entry):
        raise ValueError("invalid activity identity")
    from android_aconfig import check_source
    check_source(root["source"], package)
    from android_cacerts import check_source as check_trust
    check_trust(root["source"], package)
    text = (folder / "serial.log").read_text(errors="replace")
    mode = package.get("screen") or ("activity" if package.get("activity") else "application")
    status = summary["status"]
    # A reused kernel can run many app-manager builds. Identify the actual
    # userspace binary independently, including for mixed historical reviews.
    manager_digest = None
    manager = folder / "bndroid-app-manager"
    recorded = root.get("owned_inputs_sha256", {}).get("/system/bin/bndroid-app-manager")
    if recorded is not None:
        if not isinstance(recorded, str) or not re.fullmatch("[0-9a-f]{64}", recorded):
            raise ValueError("invalid app manager digest")
        if manager.is_symlink():
            raise ValueError("invalid app manager artifact")
        if manager.exists():
            if not manager.is_file() or manager.stat().st_size > 16 * 1024**2:
                raise ValueError("invalid app manager artifact")
            manager_digest = hashlib.sha256(manager.read_bytes()).hexdigest()
            if manager_digest != recorded:
                raise ValueError("different app manager binary")
    kernel_digest = summary.get("kernel_sha256")
    if "boot_identity_sha256" in package:
        from android_boot import identity_proof, verify_files
        verify_files(folder, package)
        if not isinstance(kernel_digest, str) or not re.fullmatch("[0-9a-f]{64}", kernel_digest):
            raise ValueError("missing APK kernel digest")
        if status in ("framework-apk-passed", "apk-closed-before-frame", "apk-closed-after-permission") and not identity_proof(text, package):
            raise ValueError("missing boot record proof")
    elif kernel_digest or "launch_policy_sha256" in package or re.search(r"^LINUX_APK_IDENTITY ", text, re.MULTILINE):
        raise ValueError("unexpected APK kernel receipt")
    flow_digest = None
    if "flow" in package:
        from android_flow import encoded, identity
        encoded(package["flow"], package)
        flow_digest = identity(package["flow"])
    if mode not in ("application", "activity", "window", "capture") or not re.fullmatch(r"[a-z0-9-]+", status):
        raise ValueError("invalid mode or result")
    if package["native"] not in ("true", "false") or not isinstance(package["counter_demo"], bool):
        raise ValueError("invalid package flags")
    checks = []
    blocker = None
    sizes = {}
    if "vcard" in package and (not package.get("temporary_contacts") or not valid_facts(package["vcard"])):
        raise ValueError("invalid contact file profile")
    if "contact_detail" in package and (package.get("contact_search") is not True or package["contact_detail"] is not True):
        raise ValueError("invalid contact detail profile")
    if "contact_search" in package and (not package.get("contacts_demo") or package["contact_search"] is not True):
        raise ValueError("invalid contact search profile")
    if "temporary_contacts" in package and (mode not in ("window", "capture")
            or type(package["temporary_contacts"]) is not int or package["temporary_contacts"] != 1
            or "signer_sha256" not in package):
        raise ValueError("invalid temporary contacts profile")
    if "device_set" in package:
        from android_package_set import MAX_ITEMS
        from android_splits import MAX_SPLITS
        device = package["device_set"]
        if (not isinstance(device, dict) or device.keys() != {"variant", "locale", "selected", "skipped"}
                or device["locale"] not in SUPPORTED_LOCALES or device["locale"] != package.get("locale")
                or any(type(device[k]) is not int for k in ("variant", "selected", "skipped"))
                or not 0 <= device["variant"] <= 0xffffffff or not 1 <= device["selected"] <= MAX_SPLITS + 1
                or not 0 <= device["skipped"] < MAX_ITEMS - device["selected"]
                or type(package.get("split_count", 0)) is not int
                or device["selected"] != package.get("split_count", 0) + 1):
            raise ValueError("inconsistent APKS device selection")
    has_expansion = "expansions" in package or any(k.startswith("system/etc/bndroid-obb-") for k in package["inputs"])
    if "rootfs_capacity" in root or "installed_bytes" in package or has_expansion:
        from android_apk_input import MAX_APK_BYTES, MAX_INSTALLED, MAX_UNPACKED, archive_capacity
        keys = ("size", "unpacked_bytes", "native_bytes", "installed_bytes")
        if any(type(package.get(k)) is not int for k in keys) or type(root.get("bytes")) is not int:
            raise ValueError("missing APK sizes")
        sizes = {k: package[k] for k in keys}
        capacity = archive_capacity(root["bytes"], framework=True, apk=True,
                                    webview=bool(package.get("webview") and root.get("webview")))
        if "seed" in package:
            from android_apk_input import EXPANDED_ROOTFS
            seed = package["seed"]
            entries = seed["files"]
            if (not isinstance(entries, list) or not 1 <= len(entries) <= 16
                    or type(seed["bytes"]) is not int or not 0 < seed["bytes"] <= 96 * 1024 * 1024
                    or any(type(f["bytes"]) is not int or f["bytes"] <= 0
                           or not re.fullmatch("[a-f0-9]{64}", f["sha256"]) for f in entries)
                    or seed["bytes"] != sum(f["bytes"] for f in entries)
                    or seed["bytes"] + sizes["installed_bytes"] > root["bytes"]):
                raise ValueError("inconsistent initial data size")
            capacity = max(capacity, EXPANDED_ROOTFS)
            sizes["initial_bytes"] = seed["bytes"]
        if (root.get("rootfs_capacity") != capacity or not 0 < sizes["size"] <= MAX_APK_BYTES
                or not 0 <= sizes["native_bytes"] < sizes["unpacked_bytes"] <= MAX_UNPACKED
                or (sizes["native_bytes"] != 0) != (package["native"] == "true")
                or sizes["installed_bytes"] != sizes["size"] + sizes["native_bytes"]
                or sizes["installed_bytes"] > min(root["bytes"], MAX_INSTALLED)):
            raise ValueError("inconsistent APK sizes")
        if has_expansion:
            from android_expansion import check_receipt
            sizes["expansion_bytes"] = check_receipt(package, MAX_APK_BYTES, MAX_INSTALLED)
            if sizes["installed_bytes"] + sizes["expansion_bytes"] > root["bytes"]:
                raise ValueError("inconsistent expansion size")
        sizes.update(rootfs_bytes=root["bytes"], rootfs_capacity=capacity)
    if status == "framework-apk-passed":
        if "seed" in package:
            expected = f"LINUX_APK_DATA files={len(package['seed']['files'])} bytes={sizes['initial_bytes']} private=1"
            if [line for line in text.splitlines() if line.startswith("LINUX_APK_DATA ")] != [expected]:
                raise ValueError("missing app data import")
            checks.append("app-file-copies")
        if has_expansion:
            expected = f"LINUX_APK_OBB count={len(package['expansions'])} bytes={sizes['expansion_bytes']} readonly=1"
            if text.splitlines().count(expected) != 1:
                raise ValueError("missing expansion mount")
            checks.append("expansions")
        if sizes:
            from linux_runtime_evidence import parse_marker
            loaded = parse_marker(text, "LINUX_ROOTFS_OK")
            if (not loaded or loaded.get("bytes") != str(sizes["rootfs_bytes"])
                    or loaded.get("capacity") != str(sizes["rootfs_capacity"]) or loaded.get("writable") != "0"):
                raise ValueError("different guest archive extent")
        if summary["disk_unchanged"] is not True or summary["apk_application_bound_verified"] is not True:
            raise ValueError("a pass lacks binding or disk proof")
        checks.append("bind")
        policy = package["counter_demo"] and int(package["version"]) >= 4
        if ("signer_sha256" in package or policy or "configuration_splits" in package
                or "split_apks" in package or "device_set" in package):
            if summary.get("apk_signers_verified") is not True or not catalog_proof(text, package):
                raise ValueError("missing or inconsistent signer or package policy evidence")
            checks.append("signers")
            if "entry_intent" in package:
                checks.append("entry-" + package["entry_intent"]["kind"])
            if package.get("create_document"):
                checks.append("documents-ready")
                if package.get("edit_copy"):
                    checks.append("edit-copy-ready")
            if "notifications" in package:
                checks.append("notifications-ready")
            if "picker" in package:
                checks.append("picker-ready")
            if "album" in package:
                checks += ["temporary-media", "album-ready"]
                if "tag=bndroid-preview message=PREVIEW_ALBUM_QUERY " in text:
                    checks.append("album-query")
            if "document" in package:
                checks.append("document-ready")
                if package.get("media_grants"):
                    checks.append("temporary-media")
                if "tag=bndroid-preview message=PREVIEW_DOCUMENT_OPEN " in text:
                    checks.append("document-open")
            if "aconfig" in package:
                checks.append("Aconfig")
            if "APK_PACKAGE_ASSEMBLED " in text:
                checks.append("multipart")
            heap = root.get("boot_properties", {}).get("dalvik.vm.heapsize")
            if heap is not None or "message=PREVIEW_HEAP " in text:
                if heap != f"{preview_heap_mib(package)}m" or "message=PREVIEW_HEAP " not in text or mode not in ("capture", "window"):
                    raise ValueError("inconsistent managed heap evidence")
                checks.append("heap-" + heap)
            if package.get("temporary_contacts"):
                checks.append("temporary-contacts")
                if "vcard" in package:
                    checks.append("vcard-import")
            if "timezone" in package or "locale" in package:
                if any(package.get(key) != root.get("boot_properties", {}).get("persist.sys." + key)
                       for key in ("timezone", "locale")):
                    raise ValueError("different boot time zone or locale")
                checks.append("region")
            if "device_set" in package:
                checks.append("device-selection")
            if package.get("configuration_splits") or package.get("split_apks"):
                checks.append(f"splits={package['split_count']}")
            if package.get("split_apks"):
                checks.append("isolated-modules" if package["isolated_splits"] else "shared-modules")
                if any(module["kind"] == "code" for module in package["split_apks"]):
                    checks.append("feature-dex")
        elif summary.get("apk_signers_verified"):
            raise ValueError("unexpected signer evidence")
        if policy:
            if summary.get("counter_policy_verified") is not True:
                raise ValueError("missing Counter package queries")
            checks.extend(["policy", "resolve"])
            if package.get("screen"):
                checks.append("denial")
        elif summary.get("counter_policy_verified"):
            raise ValueError("unexpected Counter package queries")
        offline = policy and int(package["version"]) >= 5
        denied = bool(package.get("offline_services") and package.get("notes_demo") and mode == "capture")
        if (offline != (summary.get("counter_offline_verified") is True)
                or denied != (summary.get("notes_network_denied_verified") is True)):
            raise ValueError("inconsistent offline service evidence")
        if offline:
            checks.extend(["AppOps", "offline", "traffic", "callbacks"])
        if denied:
            checks.append("network-denied")
            if int(package["version"]) >= 7:
                checks.append("loopback-denied")
            if int(package["version"]) >= 5:
                checks.append("power-denied")
        for flag, label in (("counter_provider_query_verified", "provider"),
                            ("counter_private_files_verified", "files"), ("counter_jni_verified", "JNI"),
                            ("activity_started_verified", "start"), ("software_preview_verified", "frame"),
                            ("input_devices_verified", "devices"),
                            ("window_attachment_verified", "attached"), ("counter_input_verified", "taps"),
                            ("notes_keyboard_verified", "keyboard"), ("notes_sqlite_verified", "SQLite"),
                            ("paint_stroke_verified", "stroke"),
                            ("counter_navigation_verified", "navigation"), ("counter_results_verified", "results"),
                            ("counter_back_verified", "back"),
                            ("activity_finished_verified", "finish")):
            if summary.get(flag) is True:
                checks.append(label)
        if package.get("native_demo") and "JNI" not in checks:
            raise ValueError("a native Counter pass lacks JNI proof")
        if policy and int(package["version"]) >= 22:
            if package.get("native_demo"):
                checks.append("NDK assets")
                if int(package["version"]) >= 23:
                    checks.append("shared counter")
            if mode == "capture":
                checks.append("FileObserver")
            if int(package["version"]) >= 25:
                checks.append("component queries")
            if int(package["version"]) >= 26 and mode == "capture":
                checks.append("loopback IPv4/IPv6")
            if int(package["version"]) >= 28:
                checks.append("FileChannel COW")
            if int(package["version"]) >= 27:
                checks.append("action queries")
                if mode == "capture":
                    checks.append("action launch")
            if int(package["version"]) >= 24 and package.get("screen"):
                from android_task import entry_proof
                from linux_runtime_evidence import parse_marker
                end = parse_marker(text, "APK_PROCESS_END")
                attached = parse_marker(text, "ACTIVITY_THREAD_ATTACHED")
                if not end or not attached or not entry_proof(text, end["pid"], attached["seq"]):
                    raise ValueError("missing Counter entry handoff")
                checks.append("entry handoff")
        if mode in ("activity", "window", "capture") and "start" not in checks:
            raise ValueError("a pass lacks launcher proof")
        if mode in ("window", "capture") and "frame" not in checks:
            raise ValueError("a pass lacks a frame")
        # Archived summaries predate the finish check. Never label those
        # runs as finished or silently accept a failed check on a new one.
        if mode in ("window", "capture") and "activity_finished_verified" in summary and "finish" not in checks:
            raise ValueError("a preview lacks lifecycle completion")
        if package.get("input_devices") and "devices" not in checks:
            raise ValueError("missing input device proof")
        if "devices" in checks and (mode not in ("window", "capture") or not package.get("input_devices")):
            raise ValueError("invalid input devices")
        metrics = bool(package.get("window_metrics"))
        focus = policy and int(package["version"]) >= 6 and mode == "capture"
        if (metrics != (summary.get("window_metrics_verified") is True)
                or focus != (summary.get("counter_focus_verified") is True)):
            raise ValueError("inconsistent window receipt")
        if metrics or focus:
            from android_window import focus_proof, window_proof
            from linux_runtime_evidence import parse_marker
            process = parse_marker(text, "APK_PROCESS_END")
            if (not metrics or "attached" not in checks or "devices" not in checks or not process
                    or not window_proof(text, process["pid"], package.get("system_bars", 0))):
                raise ValueError("missing window metrics")
            checks.append("insets")
            if focus:
                if not focus_proof(text, process["pid"]):
                    raise ValueError("missing keyboard navigation")
                checks.append("focus")
        if "finish" in checks and mode not in ("window", "capture"):
            raise ValueError("only a foreground Activity can verify finish")
        nested = mode == "capture" and package["counter_demo"] and int(package["version"]) >= 7
        observers = nested and int(package["version"]) >= 8
        alarms = observers and int(package["version"]) >= 9
        power = alarms and int(package["version"]) >= 10
        panel = power and int(package["version"]) >= 11
        profile = panel and int(package["version"]) >= 19
        if profile != (summary.get("counter_profile_verified") is True):
            raise ValueError("inconsistent guest profile receipt")
        if profile:
            checks.extend(["accounts", "profiles", "sync", "component-state"])
        broadcast = panel and int(package["version"]) >= 17
        pending = broadcast and int(package["version"]) >= 18
        if pending != (summary.get("counter_pending_verified") is True):
            raise ValueError("inconsistent pending sender receipt")
        if broadcast != (summary.get("counter_broadcast_verified") is True):
            raise ValueError("inconsistent broadcast receipt")
        if broadcast:
            from android_catalog import broadcast_proof
            from linux_runtime_evidence import parse_marker
            process = parse_marker(text, "APK_PROCESS_END")
            peers = int(package["version"]) >= 20
            manifest = int(package["version"]) >= 21
            if not process or not broadcast_proof(text, process["pid"], pending, peers, manifest):
                raise ValueError("missing local broadcast receipts")
            if peers:
                from android_catalog import configuration_proof
                if not configuration_proof(text, process["pid"]):
                    raise ValueError("missing user or UI mode evidence")
                checks.extend(["user", "restrictions", "UI mode", "absent peer"])
            if manifest:
                checks.extend(["widget queries", "manifest receiver", "alarm identifiers"])
            checks.append("broadcast")
            if pending:
                checks.append("PendingIntent")
        pipes = panel and int(package["version"]) >= 16
        if pipes != (summary.get("counter_pipe_verified") is True):
            raise ValueError("inconsistent pipe receipt")
        if pipes:
            checks.extend(["pipe", "socketpair"])
        device = panel and int(package["version"]) >= 15
        if device != (summary.get("counter_device_verified") is True):
            raise ValueError("inconsistent device receipt")
        if device:
            from android_catalog import device_proof
            from linux_runtime_evidence import parse_marker
            process = parse_marker(text, "APK_PROCESS_END")
            if not process or not device_proof(text, process["pid"]):
                raise ValueError("missing emulated storage or power source proof")
            checks.extend(["scoped-files", "battery"])
        started_services = panel and int(package["version"]) >= 14
        if started_services != (summary.get("counter_services_verified") is True):
            raise ValueError("inconsistent started service receipt")
        if started_services:
            from android_catalog import service_proof
            from linux_runtime_evidence import parse_marker
            process = parse_marker(text, "APK_PROCESS_END")
            if not process or not service_proof(text, process["pid"]):
                raise ValueError("missing started or bound service lifecycle")
            checks.extend(["started-services", "bound-services"])
        if (panel and int(package["version"]) >= 13) != (summary.get("counter_channels_verified") is True):
            raise ValueError("inconsistent notification channel receipt")
        if panel and int(package["version"]) >= 13:
            checks.extend(["channels", "post-blocked"])
        if (panel and int(package["version"]) >= 12) != (summary.get("counter_background_verified") is True):
            raise ValueError("inconsistent background policy receipt")
        if panel != (summary.get("counter_panel_verified") is True):
            raise ValueError("inconsistent panel receipt")
        if power != (summary.get("counter_power_verified") is True):
            raise ValueError("inconsistent power receipt")
        if power:
            checks.extend(["power", "thermal", "process"])
            if int(package["version"]) >= 12:
                checks.extend(["jobs-declined", "shortcuts-off"])
        if alarms != (summary.get("counter_alarm_verified") is True):
            raise ValueError("inconsistent alarm receipt")
        if alarms:
            checks.append("alarm")
        if observers != (summary.get("counter_observers_verified") is True):
            raise ValueError("inconsistent ContentObserver receipt")
        if observers:
            checks.extend(["observer", "TextClock"])
        if nested != (summary.get("counter_stack_verified") is True):
            raise ValueError("inconsistent task stack receipt")
        if "navigation" in checks and ("back" not in checks or int(package["version"]) < 2):
            raise ValueError("invalid task navigation receipt")
        if "results" in checks and ("navigation" not in checks or int(package["version"]) < 3):
            raise ValueError("invalid Activity result receipt")
        if "back" in checks and (mode != "capture" or not package["counter_demo"] or "finish" not in checks):
            raise ValueError("invalid back navigation proof")
        if "SQLite" in checks and (mode != "capture" or not package.get("notes_demo") or int(package["version"]) not in range(2, 16)):
            raise ValueError("invalid notebook database proof")
        clipboard = mode == "capture" and package.get("notes_demo", False) and int(package["version"]) >= 3
        if clipboard != (summary.get("notes_clipboard_verified") is True):
            raise ValueError("inconsistent clipboard receipt")
        touch_keys = clipboard and int(package["version"]) >= 8
        if touch_keys != (summary.get("notes_touch_keys_verified") is True):
            raise ValueError("inconsistent touch keyboard receipt")
        pinyin = clipboard and int(package["version"]) >= 6
        if pinyin != (summary.get("notes_pinyin_verified") is True):
            raise ValueError("inconsistent pinyin receipt")
        toast = clipboard and int(package["version"]) >= 4
        if toast != (summary.get("notes_toast_verified") is True):
            raise ValueError("inconsistent toast receipt")
        if ("exercise" in package) != (summary.get("exercise_verified") is True):
            raise ValueError("inconsistent exercise receipt")
        if ("flow" in package) != (summary.get("flow_verified") is True):
            raise ValueError("inconsistent interaction receipt")
        if bool(package.get("contacts_demo")) != (summary.get("contacts_navigation_verified") is True):
            raise ValueError("inconsistent Contacts receipt")
        if bool(package.get("clock_demo")) != (summary.get("clock_navigation_verified") is True):
            raise ValueError("inconsistent Clock receipt")
        if mode == "capture":
            shots = summary["screenshots"]
            required = {"activity.png"}
            if "exercise" in package:
                from android_exercise import review as review_exercise
                required.update(review_exercise(folder, text, package))
                checks.append("app-interaction")
            if package["counter_demo"]:
                if "taps" not in checks or ("finish" in checks and "back" not in checks):
                    raise ValueError("a Counter capture lacks input proof")
                required.update(("increment.png", "reset.png"))
                if int(package["version"]) >= 2:
                    from android_task import counter_taps, navigation_proof
                    from linux_runtime_evidence import parse_marker
                    end = parse_marker(text, "APK_PROCESS_END")
                    closed = parse_marker(text, "APK_SCREEN_CLOSED")
                    attached = parse_marker(text, "ACTIVITY_THREAD_ATTACHED")
                    version = int(package["version"])
                    if ("navigation" not in checks or name != "org.bndroid.counter"
                            or not end or not closed or not attached or closed["touches"] != str(counter_taps(version))
                            or shots.get("details.png") == shots.get("returned.png")
                            or not navigation_proof(text, end["pid"], attached["seq"], int(closed["frames"]), version)):
                        raise ValueError("missing Counter task navigation")
                    required.update(("details.png", "returned.png"))
                    if version >= 3:
                        if "results" not in checks or shots.get("updated.png") in {shots.get(s) for s in required}:
                            raise ValueError("missing Activity result capture")
                        required.add("updated.png")
                    if nested:
                        if (shots.get("chosen.png") in {shots.get("details.png"), shots.get("steps.png")}
                                or shots.get("kept.png") == shots.get("steps.png")):
                            raise ValueError("missing nested Activity result capture")
                        checks.append("stack")
                        required.update(("steps.png", "chosen.png", "kept.png"))
                        if version >= 29:
                            from android_task import range_pixels
                            from android_preview import capture_pixels
                            ranges = ("steps.png", "large.png", "small.png")
                            if not all(s in shots for s in ranges) or not range_pixels(
                                    *(capture_pixels(folder / s) for s in ranges)):
                                raise ValueError("missing in-place step selection")
                            required.update(ranges)
                            checks.append("singleTop")
                        if panel:
                            if shots.get("confirm.png") in {shots.get("updated.png"), shots.get("retained.png")}:
                                raise ValueError("missing Counter reset confirmation")
                            required.update(("confirm.png", "retained.png"))
                            checks.append("panel")
            if package.get("notes_demo"):
                if "keyboard" not in checks or name != "org.bndroid.notes":
                    raise ValueError("missing notebook input proof")
                required.update(("typed.png", "saved.png", "cleared.png", "restored.png"))
                if int(package["version"]) >= 2:
                    from android_notes import database_proof
                    from linux_runtime_evidence import parse_marker
                    end = parse_marker(text, "APK_PROCESS_END")
                    if "SQLite" not in checks or not end or not database_proof(text, end["pid"]):
                        raise ValueError("missing notebook database proof")
                    required.update(("first.png", "previous.png", "latest.png"))
                    if clipboard:
                        from android_notes import editor_proof
                        closed = parse_marker(text, "APK_SCREEN_CLOSED")
                        if (not closed or shots.get("cut.png") == shots.get("pasted.png")
                                or not editor_proof(text, end["pid"], int(closed["frames"]), True, pinyin, touch_keys,
                                                    int(package["version"]) >= 9, int(package["version"]) >= 13)):
                            raise ValueError("missing notebook clipboard and edit proof")
                        checks.extend(["clipboard", "undo", "redo"])
                        required.update(("cut.png", "pasted.png", "undone.png"))
                        if pinyin:
                            if shots.get("pinyin.png") in {shots.get("typed.png"), shots.get("first.png")}:
                                raise ValueError("missing distinct pinyin capture")
                            checks.append("pinyin")
                            required.add("pinyin.png")
                        if touch_keys:
                            from android_touch_keys import IMAGES, LANGUAGE_IMAGES, verify_keys
                            if int(package["version"]) >= 13:
                                from android_preview import capture_pixels
                                verify_keys({item: capture_pixels(folder / (item + ".png")) for item in LANGUAGE_IMAGES}, True)
                                required.update(item + ".png" for item in LANGUAGE_IMAGES)
                                checks.extend(["kana", "hangul", "ime-insets"])
                            if len({shots.get(image + ".png") for image in IMAGES}) != len(IMAGES):
                                raise ValueError("missing distinct touch keyboard captures")
                            checks.append("touch-keyboard")
                            required.update(image + ".png" for image in IMAGES)
                        if int(package["version"]) >= 9:
                            from android_note_search import IMAGES as SEARCH_IMAGES
                            from android_notes import text_lines
                            from android_preview import capture_pixels
                            required.update(image + ".png" for image in SEARCH_IMAGES)
                            if (len({shots.get(image + ".png") for image in SEARCH_IMAGES}) != len(SEARCH_IMAGES)
                                    or text_lines(capture_pixels(folder / "first.png"), True)
                                    != text_lines(capture_pixels(folder / "found.png"), True)):
                                raise ValueError("invalid notebook search captures")
                            if int(package["version"]) >= 14:
                                from android_note_search import ime_proof, verify_search_keyboard
                                if not ime_proof(text, end["pid"]):
                                    raise ValueError("missing IME focus or show/hide callbacks")
                                verify_search_keyboard(capture_pixels(folder / "versions.png"), capture_pixels(folder / "matches.png"))
                                checks.append("ime-focus")
                            checks.append("appsearch")
                        if toast:
                            from android_notes import toast_proof
                            if (shots.get("toast.png") == shots.get("saved.png")
                                    or not toast_proof(text, end["pid"], int(closed["frames"]))):
                                raise ValueError("missing toast visibility or callbacks")
                            checks.append("toast")
                            required.add("toast.png")
            if package.get("reader_demo"):
                from android_reader import review as review_reader
                required.update(review_reader(folder, text, package))
                checks.extend(["pdf-render", "pdf-pages"])
            if package.get("album_tour"):
                from android_album import review as review_album
                required.update(review_album(folder, text, package))
                checks.append("album-navigation")
                if package["album_tour"] >= 2:
                    checks.append("album-viewer")
            if package.get("textpad_demo"):
                from android_documents import review as review_editor
                required.update(review_editor(folder, text, package))
                checks.append("document-rewrite")
                if package.get("edit_copy"):
                    checks.append("edit-copy")
            if package.get("notification_demo"):
                from android_notifications import review as review_notifications
                required.update(review_notifications(folder, text))
                checks.extend(["notification-action", "calendar", "stopwatch", "wallpaper", "system-languages"])
                if "PREVIEW_FINDER_FRAME" in text:
                    checks.extend(["launcher-search", "app-library"])
            if package.get("picker_demo"):
                from android_picker import review as review_picker
                required.update(review_picker(folder, text))
                checks.append("picker-result")
            if package.get("share_action"):
                from android_share import screens
                required.update(screens(folder))
            if package.get("home_check"):
                from android_home import review
                required.update(review(folder, text, package["home_check"]))
                checks.extend(["home-return", "task-resume"])
                if package["home_check"] == "draft":
                    checks.extend(["shade", "edge-back", "draft-restored", "calculator-paste"])
            elif package.get("gestures"):
                from android_gestures import NAMES, proof as gesture_proof, screens
                from android_preview import capture_pixels as gesture_pixels
                from linux_runtime_evidence import parse_marker
                closed, end = parse_marker(text, "APK_SCREEN_CLOSED"), parse_marker(text, "APK_PROCESS_END")
                required.update(name + ".png" for name in NAMES)
                if (not closed or not end or not gesture_proof(text, end["pid"], closed)
                        or not screens(*(gesture_pixels(folder / (name + ".png")) for name in NAMES))):
                    raise ValueError("missing gesture or task restoration evidence")
                checks.extend(["shade", "edge-back", "task-resume", "draft-restored"])
            if "flow" in package:
                from android_flow import names, proof
                from linux_runtime_evidence import parse_marker
                closed, end = parse_marker(text, "APK_SCREEN_CLOSED"), parse_marker(text, "APK_PROCESS_END")
                if not closed or not end or not proof(package, text, end["pid"], closed):
                    raise ValueError("missing interaction and visible text evidence")
                required.update(step + ".png" for step in names(package["flow"]))
                checks.extend(["flow", "text"])
                if any("tap" in step for step in package["flow"]["steps"]):
                    checks.append("taps")
                if any("type" in step for step in package["flow"]["steps"]):
                    checks.append("typed-input")
            if package.get("entry_intent") and package.get("vcard"):
                from android_contacts import card_capture, card_proof, card_screen
                if card_capture(package):
                    from android_preview import capture_pixels
                    from linux_runtime_evidence import parse_marker
                    end = parse_marker(text, "APK_PROCESS_END")
                    closed = parse_marker(text, "APK_SCREEN_CLOSED")
                    if (not end or not closed or not card_proof(text, end["pid"], closed)
                            or not card_screen(capture_pixels(folder / "activity.png"))):
                        raise ValueError("missing QuickContact record or detail screen")
                    checks.append("contact-card")
            if package.get("contacts_demo"):
                from android_contacts import TABS, proof as contacts_navigation
                from linux_runtime_evidence import parse_marker
                closed, app = parse_marker(text, "APK_SCREEN_CLOSED"), parse_marker(text, "APK_PROCESS_END")
                if (not app or not closed or not contacts_navigation(package, text, app["pid"], closed)
                        or shots.get("organize.png") in (shots.get("activity.png"), shots.get("contacts.png"))):
                    raise ValueError("missing Contacts navigation")
                required.update(tab + ".png" for tab, _ in TABS)
                checks.extend(["tabs", "organize"])
                if package.get("contact_search"):
                    required.update(("search.png", "filtered.png", "cleared.png"))
                    from android_contacts import ime_proof, keyboard_top, search_screens
                    from android_preview import capture_pixels
                    search_images = [capture_pixels(folder / (name + ".png"))
                                     for name in ("activity", "search", "filtered", "cleared")]
                    if not search_screens(*search_images):
                        raise ValueError("missing contact search result")
                    if package.get("contact_detail") and keyboard_top(search_images[1]) == 1076:
                        if not ime_proof(text, app["pid"]):
                            raise ValueError("missing Contacts input method request or presentation")
                        checks.append("ime-focus")
                    checks.append("contact-search")
                    if package.get("contact_detail"):
                        from android_contacts import body_difference, detail_screen, matches
                        required.update(("list.png", "detail.png", "returned.png"))
                        first = capture_pixels(folder / "activity.png")
                        if not detail_screen(first, capture_pixels(folder / "detail.png")):
                            raise ValueError("missing contact details")
                        for shot in ("list.png", "returned.png"):
                            shown = capture_pixels(folder / shot)
                            if not matches(shown, TABS[1][1]) or body_difference(first, shown) >= 400:
                                raise ValueError("contact list was not restored")
                        checks.append("contact-detail")
                        if "ROLE_SMS" in root["activitythread_contract"].get("transactions", {}):
                            from android_contacts import role_proof
                            if not role_proof(text):
                                raise ValueError("missing Contacts role queries")
                            checks.extend(["role-query", "sms-default"])
            if package.get("clock_demo"):
                from android_clock import SCREENS, clock_proof
                from linux_runtime_evidence import parse_marker
                closed, app = parse_marker(text, "APK_SCREEN_CLOSED"), parse_marker(text, "APK_PROCESS_END")
                if (not app or not closed or not clock_proof(package, text, app["pid"], closed)
                        or len({shots.get(tab + ".png") for tab in SCREENS if tab != "zero"}) != len(SCREENS) - 1):
                    raise ValueError("missing Clock tab evidence")
                required.update(tab + ".png" for tab in SCREENS)
                checks.extend(["tabs", "stopwatch"])
            if package.get("paint_demo"):
                from android_paint import COMPONENT, EXPECTED
                if ("stroke" not in checks or digest != EXPECTED or entry != COMPONENT
                        or shots.get("stroke.png") == shots.get("activity.png")):
                    raise ValueError("missing or inconsistent SDK stroke evidence")
                required.add("stroke.png")
            if set(shots) != required or any(hashlib.sha256((folder / shot).read_bytes()).hexdigest()
                                             != shots[shot] for shot in required):
                raise ValueError("missing or mismatched capture")
            blocker = inspected_blocker(package.get("install_sha256", digest), entry, shots["activity.png"])
            layers = re.findall(r"^ANDROID_LOG pid=\d+ buffer=0 priority=4 tag=bndroid-preview "
                                r"message=PREVIEW_LAYER_MISSING value=([01])$", text.partition("\nAPK_ACTIVITY_FINISH ")[0], re.MULTILINE)
            if layers and layers[-1] == "1":
                blocker = "SurfaceView 图形合成支持"
    contract = root["activitythread_contract"]["sha256"]
    if (not re.fullmatch("[0-9a-f]{64}", contract)
            or contract != root["source"]["files"]["/system/framework/framework.jar"]["sha256"]):
        raise ValueError("different Framework receipts")
    if package.get("offline_services"):
        from android_framework_inputs import BASE_SERVICE_JARS, LOCATION_JAR, LOCATION_METHODS, SERVICE_JARS
        api = root["activitythread_contract"]
        sources = api.get("sources", {})
        # Earlier runs predate the role interface in the permission APEX.
        added = {"ROLE_AVAILABLE", "ROLE_HELD", "SPELL_CURRENT", "SPELL_SUBTYPE", "SPELL_LIST", "SPELL_ENABLED"}
        transactions = api.get("transactions", {})
        network_api = {"NET_ACTIVE_LINK", "NET_TYPE_LINK", "NET_UID_INFO", "MESSENGER_SEND"}
        network_methods = network_api.intersection(transactions)
        if ((network_methods and network_methods != network_api)
                or ("network_api" in package) != bool(package.get("tcp") and network_methods)):
            raise ValueError("incomplete connectivity interface")
        present = added.intersection(transactions)
        if "ROLE_SMS" in transactions and not present:
            raise ValueError("missing base role interface")
        required = SERVICE_JARS if present else BASE_SERVICE_JARS
        location = LOCATION_METHODS.intersection(transactions)
        if location:
            if not present or location != LOCATION_METHODS:
                raise ValueError("incomplete location interface")
            required += (LOCATION_JAR,)
        if (present and present != added) or set(sources) != set(required):
            raise ValueError("incomplete service API receipts")
        for source in required:
            if (not re.fullmatch("[0-9a-f]{64}", sources.get(source, ""))
                    or sources[source] != root["source"]["files"][source]["sha256"]):
                raise ValueError("different service API receipts")
    app_files = tcp = share = None
    if status == "framework-apk-passed":
        from android_tcp import proof as tcp_proof
        tcp = tcp_proof(text, package, summary.get("tcp_host"))
        if tcp:
            checks.append("TCP mapping")
            if tcp.get("network", {}).get("callbacks"):
                checks.append("network callback")
            if tcp.get("network", {}).get("bound"):
                checks.append("network sockets")
            if tcp.get("resolver", {}).get("mapped"):
                checks.append("hostname")
            if "cacerts" in package:
                checks.append("factory CAs")
            services = tcp.get("routes", [tcp])
            exchanges = sum(bool(r["host"]["sent"] and r["guest"]["received"]) for r in services)
            if exchanges:
                checks.append("TCP exchange")
            if exchanges > 1:
                checks.append("multiple TCP services")
        from android_checkpoint import proof as checkpoint_proof
        app_files = checkpoint_proof(text, package, summary)
        if "save_to" in package:
            from android_documents import output
            share = output(text, package, app_files)
            if share:
                checks.append("document-export")
        elif "share_out" in package or "share_action" in package:
            from android_share import proof as share_proof
            share = share_proof(text, package, app_files)
            if share:
                checks.append("share-export")
                if package.get("share_action") and share["kind"] == "text":
                    checks.append("share-copy")
        elif app_files:
            checks.append("app-files")
    elif "app_files" in summary:
        raise ValueError("failed session cannot commit files")
    runtime = summary.get("runtime") or {}
    return dict(run=folder.name, tcp=tcp, tcp_policy=package.get("tcp"), cacerts=package.get("cacerts"),
                share_out=package.get("share_out"), share=share, share_action=package.get("share_action"),
                app_files=app_files, flow_sha256=flow_digest, kernel_sha256=kernel_digest,
                notifications=package.get("notifications"), create_document=package.get("create_document"),
                save_to=package.get("save_to"), edit_copy=package.get("edit_copy"),
                gestures=package.get("gestures"), home_check=package.get("home_check"), picker=package.get("picker"),
                entry_intent=package.get("entry_intent"), document=package.get("document"),
                reader_demo=package.get("reader_demo"),
                media_grants=package.get("media_grants"), album=package.get("album"),
                expansions=package.get("expansions"),
                manager_sha256=manager_digest, network_api=package.get("network_api"),
                aconfig=package.get("aconfig"),
                temporary_contacts=package.get("temporary_contacts"), contacts_demo=package.get("contacts_demo"),
                vcard=package.get("vcard"), contact_search=package.get("contact_search"),
                contact_detail=package.get("contact_detail"),
                launch_policy_sha256=package.get("launch_policy_sha256"), storage=sizes, blocker=blocker, package=name, component=entry, explicit_main=bool(package.get("explicit_main")),
                version=int(package["version"]), sha256=digest, install_sha256=package.get("install_sha256", digest),
                configuration_splits=package.get("configuration_splits", []),
                split_apks=package.get("split_apks", []), isolated_splits=package.get("isolated_splits"),
                minimum=int(package["minimum"]), target=int(package["target"]),
                abi="arm64-v8a" if package["native"] == "true" else "DEX", mode=mode,
                framework_sha256=contract, build=root["source"]["source"]["build_fingerprint"],
                acceleration=summary.get("acceleration"), status=status, checks=checks,
                timezone=package.get("timezone"), locale=package.get("locale"),
                disk_unchanged=summary.get("disk_unchanged") is True,
                linux_calls=int(runtime["linux_calls"]) if "linux_calls" in runtime else None,
                elapsed_seconds=summary.get("elapsed_seconds"), gaps=gaps(text),
                **({"device_set": package["device_set"]} if "device_set" in package else {}), **runtime_progress(text))


def markdown(rows):
    yield "# Bndroid APK observations"
    yield ""
    yield "Each row describes one guest run. Empty checks indicate no verified pass."
    yield "Diagnostics include optional API calls. These observations do not establish general compatibility."
    yield ""
    yield "| Run | Package | Activity | Install SHA-256 prefix | Min / target | Payload | Mode | Runtime | Blocked by | Last stage | Peak workers | Verified | Diagnostics |"
    yield "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"
    for row in rows:
        activity = row["component"].removeprefix(row["package"] + ".") if row["mode"] != "application" else ""
        fields = [row["run"], row["package"], activity, row.get("install_sha256", row["sha256"])[:12], f"{row['minimum']} / {row['target']}",
                  row["abi"], row["mode"], row["status"], row.get("blocker") or "", row.get("stage") or "",
                  str(row["thread_pool"]["peak"]) if row.get("thread_pool") else "",
                  ", ".join(row["checks"]), ", ".join(row["gaps"])]
        yield "| " + " | ".join(field.replace("|", r"\|").replace("\n", " ") or "—" for field in fields) + " |"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", nargs="+", type=Path, help="Evidence directories containing summary.json")
    parser.add_argument("--json", action="store_true", help="Include full hashes, build IDs and counters")
    args = parser.parse_args()
    rows = []
    invalid = False
    for folder in args.runs:
        try:
            row = inspect(folder)
            if row:
                rows.append(row)
        except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
            print(f"{folder.name} skipped ({error})", file=sys.stderr)
            invalid = True
    if not rows:
        parser.error("no usable framework-apk runs")
    if args.json:
        print(json.dumps({"schema": 1, "runs": rows}, indent=2))
    else:
        print("\n".join(markdown(rows)))
    return int(invalid)


if __name__ == "__main__":
    raise SystemExit(main())
