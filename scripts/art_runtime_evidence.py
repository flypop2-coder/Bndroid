#!/usr/bin/env python3
"""Run one owned QEMU process; retain honest ART bring-up evidence on failure."""
import hashlib
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

from android_catalog import THREAD_CAPACITIES, WORKER_CAPACITIES, WORKER_GENERATIONS, catalog_proof
from linux_runtime_evidence import parse_marker


def complete_lines(text, line):
    return len(re.findall("^" + re.escape(line + "\n"), text, re.MULTILINE))


def finishing_parent(text, prefix, sequence, finish):
    """Validate an already-stopped root closing inside its result handler."""
    before, boundary, after = text.partition("\n" + finish + "\n")
    marker = "APK_TASK_FINISH_ON_RETURN depth=0"
    if (not boundary or complete_lines(text, marker) != 1 or not complete_lines(after, marker)
            or any(complete_lines(text, prefix + m) for m in ("PREVIEW_PAUSED", "PREVIEW_STOPPED"))
            or complete_lines(text, "APK_PERMISSION_FINISH depth=0")):
        return False
    rows = before.splitlines()
    match = re.fullmatch(r"APK_TASK_STEP seq=(\d+) visit=(\d+) step=9", rows[-1]) if rows else None
    if not match or match[1] != str(sequence):
        return False
    key = f"seq={sequence} visit={match[2]}"
    step = f"APK_TASK_STEP {key} step="
    opened = "APK_TASK_OPEN " + key
    if rows.count(opened) != 1:
        return False
    records = rows[rows.index(opened):]
    steps = [r for r in records if r.startswith(step)]
    if steps != [step + str(i) for i in range(2, 10)]:
        return False
    required = [opened, prefix + "PREVIEW_PARENT_PAUSED", step + "2",
                prefix + "PREVIEW_PARENT_STOPPED", step + "3", step + "4", step + "5",
                prefix + "PREVIEW_CHILD_PAUSED", step + "6", prefix + "PREVIEW_CHILD_STOPPED",
                step + "7", prefix + "PREVIEW_CHILD_DESTROYED", step + "8",
                "APK_TASK_RESULT " + key, step + "9"]
    pos = 0
    for row in required:
        try:
            pos = records.index(row, pos) + 1
        except ValueError:
            return False
    return True


def apk_failure(text, package=None):
    """Classify supervised failures only after Init's complete teardown."""
    if "kernel panic:" in text or "panicked at" in text:
        return "guest-failure"
    try:
        marker = parse_marker(text, "APK_SESSION_FAILED")
        if not marker:
            return None
        cleanup = parse_marker(text, "LINUX_RUNTIME_FAILURE_CLEANUP")
        reason = marker["reason"]
        webview = bool(package and package.get("webview"))
        uid = {"package-stage": "1003", "application-exit": "10000", "manager-exit": "1001",
               "controller-exit": "1002", "renderer-exit": "99000", "worker-exit": "10000"}[reason]
        if reason == "renderer-exit" and not webview:
            return "invalid-apk-failure"
        renderers = len(re.findall(r"^APK_RENDERER_END pid=\d+ uid=99000 reason=\d+ code=\d+$", text, re.MULTILINE))
        if webview and reason != "package-stage" and renderers > 16:
            return "invalid-apk-failure"
        profiles = re.findall(r"^APK_WORKER_END pid=\d+ uid=10000 profile=(\d{1,2}) reason=\d+ code=\d+$", text, re.MULTILINE)
        workers = len(profiles)
        if workers or reason == "worker-exit":
            slots = (package or {}).get("workers")
            first = 6 if webview else 5
            if (type(slots) is not int or slots not in WORKER_CAPACITIES
                    or workers > slots * WORKER_GENERATIONS
                    or any(not first <= int(i) < first + slots for i in profiles)
                    or any(profiles.count(i) > WORKER_GENERATIONS for i in set(profiles))):
                return "invalid-apk-failure"
        reaped = "3" if reason == "package-stage" else str(5 + workers + (renderers if webview else 0))
        if (marker["uid"] != uid or not cleanup or cleanup["reaped"] != reaped
                or cleanup["live_processes"] != "1"
                or any(cleanup[k] != "0" for k in ("live_pages", "live_tables", "live_files"))):
            return "invalid-apk-failure"
    except (KeyError, ValueError):
        return "invalid-apk-failure"
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=0 priority=6 tag=bndroid-preview message=PREVIEW_EXCEPTION ", text, re.MULTILINE):
        return "apk-runtime-crash"
    if reason == "package-stage":
        if (re.search(r"^APK_SERVICE_SETUP_FAILED (?:stage=(?:package|activity)|status=-?[1-9]\d{0,9}) uid=1001$", text, re.MULTILINE)
                and "APPLICATION_MANAGER_READY " not in text):
            return "apk-service-setup"
        if re.search(r"^ANDROID_LOG pid=\d+ buffer=0 priority=6 tag=bndroid-package "
                     r"message=Package preparation failed (?:android\.os\.flagging\.AconfigStorageReadException:|"
                     r"java\.lang\.IllegalStateException: (?:Invalid|Inconsistent|Incomplete) feature flag )",
                     text, re.MULTILINE):
            return "apk-flag-storage"
        return "apk-package-rejected"
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=4 priority=[67] tag=AndroidRuntime message=FATAL EXCEPTION",
                 text, re.MULTILINE):
        return "apk-runtime-crash"
    return "apk-" + reason


def before_frame_status(text, attached, client, control):
    """Validate an app-initiated close separately from visible runs."""
    early = parse_marker(text, "APK_BEFORE_FRAME")
    if not early:
        return None
    if (early.get("pid") != client["pid"] or early.get("app_pid") != attached["pid"]
            or early.get("attached") not in ("0", "1") or control.get("phase") not in {"8", "9", "10", "11", "12"}
            or re.search(r"^(APK_FRAME |APK_SCREEN_CLOSED |APK_FINISH_DENIED |APK_SESSION_FAILED )", text, re.MULTILINE)
            or "message=PREVIEW_EXCEPTION " in text):
        return "invalid-before-frame"
    phases = []
    for stage, pid in (("FINISH", attached["pid"]), ("PAUSED", attached["pid"]), ("STOPPED", "0"), ("DESTROYED", "0")):
        phases.append(f"APK_ACTIVITY_{stage} uid={attached['uid']} seq={attached['seq']} caller_pid={pid}")
    phases.append("LINUX_PROPERTY_SET name=bndroid.application.ready bytes=8 profile=1")
    phases.append(f"APK_LIFECYCLE_COMPLETE pid={client['pid']} app_pid={attached['pid']} seq={attached['seq']}")
    if (any(complete_lines(text, stage) != 1 for stage in phases)
            or any(text.index(a) >= text.index(b) for a, b in zip(phases, phases[1:]))
            or not text.index(phases[0]) < text.index("APK_BEFORE_FRAME ") < text.index(phases[-1])):
        return "invalid-before-frame"
    return "apk-closed-before-frame"


def renderer_exits(text):
    """Only one renderer at a time. No stale process generation or lost exit."""
    rows = list(re.finditer(r"^APK_RENDERER_END pid=(\d+) uid=99000 reason=(\d+) code=(\d+)$", text, re.MULTILINE))
    joins = list(re.finditer(r"^APK_RENDERER_ATTACHED pid=(\d+) uid=99000 profile=5 seq=2$", text, re.MULTILINE))
    pools = re.findall(r"^APK_RENDERER_POOL (.*)$", text, re.MULTILINE)
    if pools and pools != [f"started={len(rows)} reaped={len(rows)}"]:
        return None
    if len(rows) > 16 or len(rows) != len(joins):
        return None
    if not rows:
        # A session without WebViews must have affirmative kernel evidence
        # that no renderer was created, and no client waiting for a service.
        if not pools or re.search(r"^APK_RENDERER_(?!POOL )", text, re.MULTILINE):
            return None
        return 0, set()
    owner_end = text.find("\nAPK_PROCESS_END ")
    seen, normal = set(), set()
    for i, (join, end) in enumerate(zip(joins, rows)):
        pid, reason, code = end.groups()
        start = 0 if i == 0 else rows[i - 1].end()
        if (pid in seen or int(pid) & 0xffffffff != int(join[1])
                or not start < join.start() < end.start()
                or (reason, code) not in (("1", "0"), ("3", "137"))):
            return None
        seen.add(pid)
        entry = (f"ANDROID_LOG pid={pid} buffer=0 priority=3 tag=AndroidRuntime "
                 "message=Calling main entry android.app.ActivityThread")
        if entry not in text[start:join.start()]:
            return None
        if reason == "1":
            normal.add(pid)
            exit_line = f"LINUX_PROCESS_EXIT pid={pid} code=0 native_handles=0"
            if complete_lines(text[join.start():end.start()], exit_line) != 1:
                return None
        elif i + 1 != len(rows) or not 0 <= owner_end < end.start():
            return None
    return len(rows), normal


def apk_status(text, package, attached, client, exits):
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=\d+ priority=[67] tag=AndroidRuntime message=FATAL EXCEPTION", text, re.MULTILINE):
        return "apk-runtime-crash"
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=\d+ priority=7 tag=(?:libc|GraphicBufferMapper|AndroidRuntime) ", text, re.MULTILINE):
        return "apk-native-failure"
    registered = parse_marker(text, "APK_REGISTERED")
    sent = parse_marker(text, "APK_BIND_SENT")
    bound = parse_marker(text, "APK_BOUND")
    control = parse_marker(text, "APK_CONTROL_OK")
    if not (package and registered and sent and bound and control):
        return "missing-apk-proof"
    early = before_frame_status(text, attached, client, control) if package.get("screen") else None
    if early == "invalid-before-frame":
        return early
    from android_boot import identity_proof
    if not identity_proof(text, package):
        return "invalid-apk-boot-record"
    if any(registered.get(k) != str(package[k]) for k in ("package", "sha256", "launcher", "target", "version", "uid")):
        return "invalid-apk-registration"
    stage = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-package message=(PACKAGE_STAGE_OK .*)\n", text, re.MULTILINE)
    if len(stage) != 1:
        return "missing-package-stage"
    owner, message = stage[0]
    proof = parse_marker(message + "\n", "PACKAGE_STAGE_OK")
    if (not proof or owner not in exits or int(owner) & 0xffffffff != int(registered["pid"])
            or proof.get("uid") != "1003" or any(proof.get(k) != registered[k] for k in ("pid", "package", "sha256"))):
        return "invalid-package-stage"
    if ("signer_sha256" in package or "configuration_splits" in package or "split_apks" in package
            or (package.get("counter_demo") and int(package["version"]) >= 4)):
        if not catalog_proof(text, package, before_frame=bool(early)):
            return "invalid-apk-catalog"
    shutdown = f"ANDROID_LOG pid={owner} buffer=0 priority=3 tag=AndroidRuntime message=Shutting down VM"
    if (len(re.findall("^" + re.escape(shutdown) + r" *\n", text, re.MULTILINE)) != 1
            or "Warning: VM did not shut down cleanly" in text or "Warning: unable to detach main thread" in text):
        return "missing-package-shutdown"
    exits.remove(owner)
    if package.get("workers"):
        from android_catalog import worker_exits
        children = worker_exits(text, package)
        if children is None:
            return "invalid-worker-cleanup"
        for child in children[1]:
            if child not in exits:
                return "invalid-worker-exit"
            exits.remove(child)
    if package.get("webview"):
        retired = renderer_exits(text)
        if retired is None:
            return "invalid-renderer-cleanup"
        for child in retired[1]:
            if child not in exits:
                return "invalid-renderer-exit"
            exits.remove(child)
    if (any(record.get(k) != attached[k] for record in (sent, bound) for k in ("pid", "uid", "seq"))
            or any(record.get("package") != registered["package"] for record in (sent, bound))
            or int(bound.get("on_create_ns", "0")) <= 0):
        return "invalid-apk-bind"
    if (control.get("pid") != client["pid"] or control.get("app_pid") != attached["pid"]
            or (not early and control.get("phase") != ("8" if package.get("activity") else "6"))
            or control.get("unauthorized_finish") != "1"):
        return "invalid-apk-controller"
    ready = "LINUX_PROPERTY_SET name=bndroid.application.ready bytes=4 profile=1"
    if complete_lines(text, ready) != 1:
        return "invalid-apk-readiness"
    ordered = ["APPLICATION_MANAGER_READY ", "APK_REGISTERED ", message, shutdown,
               f"LINUX_PROCESS_EXIT pid={owner} code=0 native_handles=0", "ACTIVITY_THREAD_ATTACHED ",
               "ACTIVITY_THREAD_LOOPER_OK ", "APK_BIND_SENT "]
    from android_catalog import application_entries
    entries = application_entries(text, package)
    if (len(entries) != 2 or entries[0] != (owner, "PackageStage") or entries[1][1] != "android.app.ActivityThread"
            or entries[1][0] == owner or int(entries[1][0]) & 0xffffffff != int(attached["pid"])):
        return "invalid-apk-entrypoints"
    count = int(registered["providers"])
    providers = parse_marker(text, "APK_PROVIDERS_READY")
    omitted = parse_marker(text, "APK_PROVIDERS_OMITTED")
    if not 0 <= count <= 96 or (package["counter_demo"] and count != 1):
        return "invalid-provider-registration"
    if count:
        if (not providers or not re.fullmatch(r"[1-9][0-9]?", providers.get("count", ""))
                or int(providers["count"]) > count
                or any(providers.get(k) != attached[k] for k in ("pid", "uid", "seq"))):
            return "invalid-provider-publication"
        missing = count - int(providers["count"])
        if missing:
            if omitted != dict(pid=attached["pid"], registered=str(count), missing=str(missing)):
                return "invalid-provider-publication"
            ordered.append("APK_PROVIDERS_OMITTED ")
        elif omitted is not None:
            return "invalid-provider-publication"
        ordered.append("APK_PROVIDERS_READY ")
    elif providers or omitted is not None:
        return "unexpected-provider-publication"
    if package["counter_demo"]:
        demo = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-counter message=(COUNTER_APPLICATION_OK .*)\n", text, re.MULTILINE)
        if len(demo) != 1:
            return "missing-apk-code-proof"
        app, line = demo[0]
        result = parse_marker(line + "\n", "COUNTER_APPLICATION_OK")
        if (not result or app != entries[1][0]
                or any(result.get(k) != bound[k] for k in ("pid", "uid", "package"))
                or any(result.get(k) != "1" for k in (
                    "resources", "package_info", "class_loader", "main_looper",
                    "private_files", "preferences", "provider_query"))):
            return "invalid-apk-code-proof"
        if package.get("native_demo"):
            path = f"/data/app/{package['package']}/lib/arm64/libcounter.so"
            native = re.findall(rf"^ANDROID_LOG pid={app} buffer=0 priority=4 tag=bndroid-counter "
                                rf"message=COUNTER_JNI_OK uid={bound['uid']} library={re.escape(path)} "
                                r"base=([0-9a-f]{1,16}) wx=1 relro=1$", text, re.MULTILINE)
            if (len(native) != 1 or int(native[0], 16) % 4096 or not 2**35 <= int(native[0], 16) < 2**39
                    or path[1:] not in package["inputs"] or package.get("native") != "true"):
                return "invalid-apk-jni"
            ordered.append("message=COUNTER_JNI_OK ")
        ordered.append(line)
    ordered.append("APK_BOUND ")
    if package.get("activity"):
        started = parse_marker(text, "APK_ACTIVITY_STARTED")
        launch = parse_marker(text, "APK_ACTIVITY_SENT")
        screen = parse_marker(text, "APK_DISPLAY_INFO")
        if (not started or not launch or any(record.get("launcher") != package["launcher"] or
                any(record.get(k) != attached[k] for k in ("pid", "uid", "seq")) for record in (started, launch))
                or started.get("callback_pid") != "0" or started.get("display") != "0"):
            return "invalid-activity-launch"
        if not screen or [screen.get(k) for k in ("id", "width", "height", "density")] != ["0", "720", "1600", "320"]:
            return "invalid-activity-display"
        ordered.append("APK_ACTIVITY_SENT ")
        if package["counter_demo"]:
            line = (f"ANDROID_LOG pid={entries[1][0]} buffer=0 priority=4 tag=bndroid-counter "
                    f"message=COUNTER_ACTIVITY_OK package={package['package']} pid={attached['pid']} layout=1 started=1")
            if complete_lines(text, line) != 1:
                return "missing-counter-activity"
            if package.get("screen") and int(package["version"]) >= 24:
                from android_task import entry_proof
                if not entry_proof(text, entries[1][0], attached["seq"]):
                    return "missing-entry-handoff"
            ordered.append(line)
        if package.get("screen"):
            ordered.append("APK_ACTIVITY_RESUMED ")
        ordered.append("APK_ACTIVITY_STARTED ")
    ordered.extend([ready, "APK_CONTROL_OK ", "ACTIVITY_THREAD_CLIENT_OK "])
    if package.get("screen") and not early:
        resumed = parse_marker(text, "APK_ACTIVITY_RESUMED")
        closed = parse_marker(text, "APK_SCREEN_CLOSED")
        if (not resumed or not closed or resumed.get("launcher") != package["launcher"]
                or resumed.get("seq") != attached["seq"] or closed.get("app_pid") != attached["pid"]
                or closed.get("pid") != client["pid"] or int(closed.get("frames", 0)) < 1
                or complete_lines(text, "APK_FRAME seq=1 touches=0") != 1):
            return "missing-screen-proof"
        prefix = f"ANDROID_LOG pid={entries[1][0]} buffer=0 priority=4 tag=bndroid-preview message="
        connected = prefix + "PREVIEW_ATTACHED display=0 focus=1"
        disconnected = prefix + "PREVIEW_DETACHED display=0"
        if complete_lines(text, connected) != 1 or complete_lines(text, disconnected) != 1:
            return "missing-window-attachment"
        input_client = parse_marker(text, "APK_INPUT_CLIENT")
        if (not input_client or input_client.get("pid") != attached["pid"]
                or input_client.get("display") != "0"):
            return "invalid-input-client"
        if package.get("input_devices"):
            devices = ["APK_INPUT_DEVICE id=0 display=0", "APK_INPUT_DEVICE id=-1 display=0",
                       prefix + "PREVIEW_INPUT_READY keyboard=-1 touch=0 display=0"]
            if (any(complete_lines(text, marker) != 1 for marker in devices)
                    or any(text.index(marker) > text.index(devices[-1]) for marker in devices[:2])):
                return "missing-input-devices"
            ordered.append(devices[-1])
        if package.get("window_metrics"):
            from android_window import window_proof
            if not window_proof(text, entries[1][0], package.get("system_bars", 0)):
                return "missing-window-metrics"
        ordered.extend([connected, "APK_FRAME seq=1 "])
        if package.get("notes_demo") and package["screen"] == "capture":
            from android_notes import ACTIONS, database_proof, editor_proof, entry_keys, toast_proof
            from android_touch_keys import steps as keyboard_steps
            multilingual = int(package["version"]) >= 13
            clipboard = int(package["version"]) >= 3
            pinyin = int(package["version"]) >= 6
            touch = int(package["version"]) >= 8
            touches = len(ACTIONS) + (len(keyboard_steps(multilingual)) if touch else 0)
            events = len(entry_keys(clipboard, pinyin))
            search = int(package["version"]) >= 9
            if search:
                from android_note_search import INPUT, TAPS
                touches += TAPS
                events += len(INPUT)
            keyboard = parse_marker(text, "APK_KEYBOARD")
            if (not keyboard or keyboard.get("display") != "0" or keyboard.get("events") != str(events)
                    or closed.get("touches") != str(touches) or count != 0
                    or not editor_proof(text, entries[1][0], int(closed["frames"]), clipboard, pinyin, touch, search, multilingual)):
                return "missing-keyboard-proof"
            if int(package["version"]) >= 14:
                from android_note_search import ime_proof
                if not ime_proof(text, entries[1][0]):
                    return "missing-input-method-focus"
            if not database_proof(text, entries[1][0]):
                return "missing-sqlite-io"
            if int(package["version"]) >= 4 and not toast_proof(text, entries[1][0], int(closed["frames"])):
                return "missing-toast-proof"
            editor = prefix + "PREVIEW_EDITOR_CONNECTED display=0"
            sample = f"ANDROID_LOG pid={entries[1][0]} buffer=0 priority=4 tag=bndroid-notes message=NOTE_SAMPLE_MATCH"
            if complete_lines(text, sample) != 1:
                return "invalid-notebook-text"
            if complete_lines(text, editor) != 1:
                return "missing-editor-connection"
            ordered.extend([editor, "APK_KEY_FRAME ", "message=NOTE_FIRST", "message=NOTE_SAVED", sample,
                            "message=NOTE_CLEARED", "message=NOTE_RESTORED", "message=NOTE_PREVIOUS",
                            "message=NOTE_LATEST", "message=NOTE_SQLITE_OK"])
        if package.get("textpad_demo") and package["screen"] == "capture":
            from android_documents import proof as document_edits
            if not document_edits(text, entries[1][0], closed, package):
                return "missing-document-rewrite"
        if package.get("notification_demo") and package["screen"] == "capture":
            from android_notifications import proof as notification_proof
            if not notification_proof(text, entries[1][0], closed):
                return "missing-notification-proof"
        if package.get("picker_demo") and package["screen"] == "capture":
            from android_picker import proof as picker_proof
            if not picker_proof(text, entries[1][0], closed):
                return "missing-picker-proof"
        if package.get("home_check"):
            from android_home import proof as home_proof
            if not home_proof(text, entries[1][0], closed, package["home_check"]):
                return "missing-home-proof"
        elif package.get("gestures"):
            from android_gestures import proof as gesture_proof
            if not gesture_proof(text, entries[1][0], closed):
                return "missing-gesture-proof"
        if "flow" in package:
            from android_flow import proof as flow_proof
            if not flow_proof(package, text, entries[1][0], closed):
                return "missing-flow-proof"
        if package.get("entry_intent") and package.get("vcard"):
            from android_contacts import card_capture, card_proof
            if card_capture(package) and not card_proof(text, entries[1][0], closed):
                return "missing-contact-card"
        if package.get("contacts_demo"):
            from android_contacts import proof as contacts_navigation
            if not contacts_navigation(package, text, entries[1][0], closed):
                return "missing-contacts-navigation"
        if package.get("clock_demo"):
            from android_clock import clock_proof
            if not clock_proof(package, text, entries[1][0], closed):
                return "missing-clock-navigation"
        if package.get("paint_demo"):
            if package["screen"] != "capture" or closed.get("touches") != "1" or count != 2:
                return "missing-paint-input"
            strokes = re.findall(r"^APK_FRAME seq=(\d+) touches=1$", text, re.MULTILINE)
            if not strokes or not 3 <= int(strokes[0]) <= int(closed["frames"]):
                return "missing-paint-frame"
            ordered.append(f"APK_FRAME seq={strokes[0]} touches=1")
        if package["counter_demo"] and package["screen"] == "capture":
            if int(package["version"]) >= 6:
                from android_window import focus_proof
                if not focus_proof(text, entries[1][0]):
                    return "missing-keyboard-navigation"
            from android_task import counter_taps, navigation_proof
            taps = counter_taps(int(package["version"]))
            if closed.get("touches") != str(taps) or int(closed["frames"]) < 7:
                return "missing-preview-input"
            if not navigation_proof(text, entries[1][0], attached["seq"], int(closed["frames"]), int(package["version"])):
                return "missing-task-navigation"
            for touches in (1, taps):
                frames = re.findall(rf"^APK_FRAME seq=(\d+) touches={touches}$", text, re.MULTILINE)
                if not frames or int(frames[0]) > int(closed["frames"]):
                    return "missing-preview-input"
                ordered.append(f"APK_FRAME seq={frames[0]} touches={touches}")
            back = f"APK_ACTIVITY_BACK seq={attached['seq']}"
            if complete_lines(text, back) != 1:
                return "missing-back-dispatch"
            ordered.append(back)

        # Each post-callback is from the app process. Each acknowledgement
        # is from the manager after validating the task token and peer.
        def report(name, synchronous):
            pid = attached["pid"] if synchronous else "0"
            return f"APK_ACTIVITY_{name} uid={attached['uid']} seq={attached['seq']} caller_pid={pid}"

        finished = "LINUX_PROPERTY_SET name=bndroid.application.ready bytes=8 profile=1"
        lifecycle = [
            report("FINISH", True), prefix + "PREVIEW_PAUSED", report("PAUSED", True),
            prefix + "PREVIEW_STOPPED", report("STOPPED", False), prefix + "PREVIEW_DESTROYED",
            disconnected, report("DESTROYED", False), finished,
            f"APK_LIFECYCLE_COMPLETE pid={client['pid']} app_pid={attached['pid']} seq={attached['seq']}",
            "LINUX_PROPERTY_SET name=bndroid.application.ready bytes=0 profile=1",
        ]
        return_finish = "APK_TASK_FINISH_ON_RETURN depth=0"
        if complete_lines(text, return_finish):
            # The stopped parent calls finish() in onActivityResult, before
            # Android can invoke onResume. Require the *original* pause/stop,
            # this exact child's destruction, delivery, and resume ack.
            if not finishing_parent(text, prefix, attached["seq"], lifecycle[0]):
                return "missing-return-finish"
            lifecycle[1] = return_finish
            lifecycle.remove(prefix + "PREVIEW_STOPPED")
            lifecycle.remove(prefix + "PREVIEW_DESTROYED")
            lifecycle.insert(lifecycle.index(disconnected) + 1, prefix + "PREVIEW_DESTROYED")
        permission_finish = "APK_PERMISSION_FINISH depth=0"
        if complete_lines(text, permission_finish):
            # The initial pause delivers the result. Android does not invoke
            # onPause a second time if the app finishes inside that callback.
            finish_at = text.find("\n" + report("FINISH", True) + "\n")
            boundary = text.rfind("\nAPK_PERMISSION_PAUSE depth=0\n", 0, finish_at)
            result = text[boundary:finish_at]
            paused = "\n" + prefix + "PREVIEW_PARENT_PAUSED\n"
            replies = re.findall(r"^APK_PERMISSION_RESULT count=(\d+) granted=(\d+)$", result, re.MULTILINE)
            if (boundary < text.index("APK_FRAME seq=1 ") or result.count(paused) != 1
                    or len(replies) != 1 or not 1 <= int(replies[0][0]) <= 64
                    or int(replies[0][1]) > int(replies[0][0])
                    or result.index(paused) >= result.index("\nAPK_PERMISSION_RESULT ")
                    or "\nAPK_PERMISSION_RESUMED " in result or complete_lines(text, prefix + "PREVIEW_PAUSED")):
                return "missing-permission-finish"
            lifecycle[1] = permission_finish
        if (any(complete_lines(text, line) != 1 for line in lifecycle) or "APK_FINISH_DENIED" in text
                or not text.index(disconnected) < text.index("APK_SCREEN_CLOSED ") < text.index(lifecycle[-2])):
            return "missing-activity-finish"
        # These records were checked as complete lines. Keep the same
        # boundary for ordering, e.g. STOPPED_REMOVED is a different event.
        ordered.extend("\n" + line + "\n" for line in lifecycle)
    positions = [text.index(marker) for marker in ordered]
    if positions != sorted(positions):
        return "invalid-apk-order"
    fds = 3 if package.get("screen") and not early else 2
    binder = parse_marker(text, "LINUX_BINDER_OK")
    if (not binder or any(int(binder.get(key, 0)) < minimum for key, minimum in
            (("opened", 5), ("oneway", 3), ("submitted", 20), ("replied", 16),
             ("fds_submitted", fds), ("fds_delivered", fds))) or binder.get("fd_install_failures") != "0"):
        return "missing-apk-transport-proof"
    return None


def activity_thread_status(text, package=None):
    try:
        manager = parse_marker(text, "APPLICATION_MANAGER_READY")
        attached = parse_marker(text, "ACTIVITY_THREAD_ATTACHED")
        looper = parse_marker(text, "ACTIVITY_THREAD_LOOPER_OK")
        dead = parse_marker(text, "ACTIVITY_THREAD_DEAD")
        client = parse_marker(text, "ACTIVITY_THREAD_CLIENT_OK")
        if not all((manager, attached, looper, dead, client)):
            return "missing-activity-thread-proof"
        if manager.get("uid") != "1001" or manager.get("target_uid") != "10000" or manager.get("profile") != "2" or manager.get("seq") != "1":
            return "invalid-native-launch-permit-proof"
        if any(record.get(key) != value for record in (attached, looper, dead)
               for key, value in (("uid", "10000"), ("profile", "2"), ("seq", "1"))):
            return "invalid-activity-thread-identity"
        if not attached.get("pid") or any(record.get("pid") != attached["pid"] for record in (looper, dead)):
            return "invalid-activity-thread-identity"
        if looper.get("callback_pid") != "0" or looper.get("original_handler") != "1":
            return "invalid-activity-thread-callback"
        if client.get("uid") != "1002" or client.get("app_pid") != attached["pid"] or client.get("seq") != "1" or any(client.get(k) != "1" for k in ("unauthorized_attach", "original_looper")):
            return "invalid-activity-thread-client-proof"
        positions = [text.index(marker + " ") for marker in ("ACTIVITY_THREAD_ATTACHED", "ACTIVITY_THREAD_LOOPER_OK", "ACTIVITY_THREAD_CLIENT_OK", "ACTIVITY_THREAD_DEAD")]
        if positions != sorted(positions):
            return "invalid-activity-thread-order"
        cleared = "LINUX_PROPERTY_SET name=bndroid.application.ready bytes=0 profile=1"
        if complete_lines(text, cleared) != 1 or not positions[2] < text.index(cleared) < positions[3]:
            return "missing-activity-thread-readiness-revocation"
        exits = re.findall(r"^LINUX_PROCESS_EXIT pid=(\d+) code=0 native_handles=0$", text, re.MULTILINE)
        if package is not None:
            error = apk_status(text, package, attached, client, exits)
            if error:
                return error
        owners = [int(manager["pid"]), int(client["pid"]), int(attached["pid"])]
        if any(pid <= 0 for pid in owners) or len(set(owners)) != 3 or sorted(int(pid) & 0xffffffff for pid in exits) != sorted(owners[:2]):
            return "invalid-activity-thread-exits"
        binder = parse_marker(text, "LINUX_BINDER_OK")
        # Four resident participants, with no provider restart in this mode.
        if not binder or any(int(binder.get(key, 0)) < minimum for key, minimum in (("opened", 4), ("oneway", 2), ("deaths", 1), ("security_contexts", 3))):
            return "missing-activity-thread-transport-proof"
    except (ValueError, KeyError):
        return "invalid-activity-thread-record"
    return None


def service_bridge_status(text, managed=False):
    """Require both provider instances, authority checks and generation cleanup."""
    try:
        ready = [parse_marker(line + "\n", "RUNTIME_SERVICE_READY") for line in text.splitlines()
                 if line.startswith("RUNTIME_SERVICE_READY ")]
        stopped = parse_marker(text, "RUNTIME_SERVICE_STOPPED")
        if managed:
            messages = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-service message=(.*)\n", text, re.MULTILINE)
            client = parse_marker("\n".join(message for _, message in messages) + "\n", "FRAMEWORK_SERVICE_CLIENT_OK")
        else:
            client = parse_marker(text, "SERVICE_BRIDGE_CLIENT_OK")
        controller = parse_marker(text, "SERVICE_BRIDGE_CONTROLLER_OK")
        if len(ready) != 2 or any(int(r["pid"]) <= 0 or r.get("uid") != "1001" or int(r["instance"]) <= 0 for r in ready):
            return "invalid-provider-start-proof"
        first, second = (r["instance"] for r in ready)
        if first == second or not stopped or stopped.get("instance") != first:
            return "invalid-provider-restart-proof"
        if not controller or controller.get("uid") != "1002" or controller.get("instance") != first or controller.get("control") != "authorized":
            return "missing-service-control-proof"
        if not client or client.get("uid") != "10000" or client.get("first") != first or client.get("second") != second or any(
                client.get(k) != "1" for k in ("facts", "identity", "add_denied", "stop_denied", "malformed", "death", "stale", "rediscovery", "daemon_ready")):
            return "missing-service-client-proof"
        exits = re.findall(r"^LINUX_PROCESS_EXIT pid=(\d+) code=0 native_handles=0$", text, re.MULTILINE)
        # Native wait uses generation-qualified IDs; Linux exposes their slots.
        exited_slots = sorted(int(pid) & 0xffffffff for pid in exits)
        owners = [int(ready[0]["pid"]), int(client["pid"]), int(controller["pid"])]
        if len(set(owners)) != 3 or sorted(owners) != exited_slots:
            return "invalid-service-owner-proof"
        if managed:
            owner = next(pid for pid in exits if int(pid) & 0xffffffff == int(client["pid"]))
            if any(pid != owner for pid, _ in messages) or client.get("looper") != "1" or any(
                    sum(message == "FRAMEWORK_SERVICE_STAGE " + stage for _, message in messages) != 1
                    for stage in ("snapshot", "authority", "death")):
                return "missing-framework-service-proof"
            shutdowns = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime message=Shutting down VM *\n", text, re.MULTILINE)
            if shutdowns != [owner] or "Warning: unable to detach main thread" in text or "Warning: VM did not shut down cleanly" in text:
                return "missing-framework-shutdown-proof"
        binder = parse_marker(text, "LINUX_BINDER_OK")
        if not binder or any(int(binder.get(k, 0)) < n for k, n in (("opened", 5), ("submitted", 12), ("replied", 12), ("security_contexts", 8), ("deaths", 2))):
            return "missing-service-bridge-transport-proof"
    except (ValueError, KeyError):
        return "invalid-service-bridge-record"
    return None


def poll_closed(poll):
    if not poll or any(poll.get(key) != "0" for key in ("live", "watches")):
        return False
    local = int(poll.get("local", 0))
    if local < 0 or local % 2:
        return False
    opened = int(poll["eventfds"]) + int(poll["epolls"]) + int(poll.get("external", 0)) + int(poll.get("timers", 0))
    watches = int(poll.get("inotify", 0))
    tcp = int(poll.get("tcp", 0))
    accepts = int(poll.get("accepts", 0))
    connects = int(poll.get("connects", 0))
    unix = int(poll.get("unix", 0))
    return (watches >= 0 and unix >= 0 and 0 <= accepts <= connects <= tcp
            and int(poll["closed"]) == opened + local + watches + tcp + unix)


def apk_thread_pool(text, created, required=False):
    try:
        pool = parse_marker(text, "LINUX_THREAD_POOL")
        if pool is None:
            return not required  # older receipts
        return (pool["capacity"] in map(str, THREAD_CAPACITIES) and pool["exhausted"] == "0"
                and 0 < int(pool["peak"]) <= min(int(created), int(pool["capacity"])))
    except (KeyError, TypeError, ValueError):
        return False


def completion_status(text, mode, package=None):
    try:
        proof = parse_marker(text, "BIONIC_DYNAMIC_RUNTIME_OK")
        threads = parse_marker(text, "LINUX_THREADS_OK")
    except ValueError:
        return "invalid-record"
    if proof is None:
        return None
    expected = {
        "memory": "ART_MEMORY_OK low_64m=1 protections=1 holes=1 shared_threads=1 kernel_isolation=1\n",
        "memfd": "ART_MEMFD_OK aliases=1 code=1 truncate=1 seals=1 lifetime=1 wx=1 cow=1 usercopy=1 discard=1\n",
        "binder": "BINDER_CLIENT_OK identity=1 reply=1 oneway=3 death=1 interrupted=1 fd_reuse=1 readonly=1\n",
        "poll": "POLL_NATIVE_OK counter=1 semaphore=1 epoll=1 vectors=1 nested=1 lifetime=1 race=1 signals=1 timeout=1 pending_exit=1\n",
        "properties": "ART_PROPERTIES_OK bionic_reader=1 callback=1 enumerate=1 wait=1 immutable=1\n",
        "help": "dalvikvm: [options] class [argument ...]\n",
        "framework-help": "dalvikvm: [options] class [argument ...]\n",
        "framework-identities": "LAUNCH_TIMERS_OK periodic=1 absolute=1 poll=1 lifetime=1 interrupted=1\n",
        "framework-services": "SERVICE_MANAGER_CLIENT_OK upstream=1 lookup=1 ping=1 uid=10000\n",
        "framework-bridge": "",
        "framework-client": "",
        "framework-activitythread": "",
        "framework-apk": "",
        "framework": "FRAMEWORK_MAIN_OK parcel=1 bundle=1 looper=1 delayed=1 wake=1\n",
        "java": "ART_JAVA_CORE_OK sum=4950 exceptions=1 collections=1\n",
        "managed": "ART_MANAGED_OK java_threads=3 monitors=1 interrupt=1 gc=1 jni=1 native_thread=1 clocks=1\n",
        "signals": "ART_SIGNALS_OK handlers=1 altstack=1 registers=1 masks=1 realtime=1 faults=1 threads=1 restart=1 waits=1\n",
    }[mode]
    if mode in ("framework-identities", "framework-services", "framework-bridge", "framework-client", "framework-activitythread", "framework-apk"):
        if mode in ("framework-activitythread", "framework-apk"):
            if mode == "framework-apk" and not package:
                return "missing-package-receipt"
            activity_error = activity_thread_status(text, package if mode == "framework-apk" else None)
            if activity_error:
                return activity_error
        elif mode in ("framework-bridge", "framework-client"):
            bridge_error = service_bridge_status(text, managed=mode == "framework-client")
            if bridge_error:
                return bridge_error
        elif complete_lines(text, expected.rstrip("\n")) != (2 if mode == "framework-identities" else 1):
            return "missing-service-launch-proof"
        if mode == "framework-identities":
            if complete_lines(text, "LAUNCH_PPOLL_OK invalid=1 ignored=1 timer_wake=1 timeout=1") != 2:
                return "missing-ppoll-proof"
            if complete_lines(text, "LAUNCH_SELECT_OK sets=2 invalid=1 timeout=1 timer_wake=1 remaining=1 interrupted=1 restored=1") != 2:
                return "missing-select-proof"
            if complete_lines(text, "LAUNCH_POLICY_OK context=1 find=1 add_authority=1 unknown_denied=1 property_authority=1 shared_property=1") != 2:
                return "missing-native-policy-proof"
            for role, uid in (("system", 1000), ("app", 10000)):
                if complete_lines(text, f"LAUNCH_IDENTITY_OK role={role} uid={uid} gid={uid} auxv=1 signals=1 binder=1 authority=1") != 1:
                    return "missing-distinct-identity-proof"
        elif mode == "framework-services" and complete_lines(text, "SERVICE_MANAGER_POLICY_OK ready=1 spoof_denied=1 unknown_service_denied=1") != 1:
            return "missing-native-policy-proof"
        try:
            binder = parse_marker(text, "LINUX_BINDER_OK")
            poll = parse_marker(text, "LINUX_POLL_OK")
            if not binder or int(binder.get("security_contexts", 0)) < 1:
                return "missing-binder-security-proof"
            if not binder or any(binder.get(key) != "0" for key in ("connections", "transactions", "buffers", "nodes", "references", "call_frames", "pending_fds")) or int(binder.get("submitted", 0)) < 1 or int(binder.get("replied", 0)) < 1 or binder.get("opened") != binder.get("closed"):
                return "invalid-service-binder-proof"
            if not poll_closed(poll):
                return "invalid-service-poll-proof"
            if mode == "framework-identities":
                signals = parse_marker(text, "LINUX_SIGNALS_OK")
                if (int(poll.get("timers", 0)) < 12 or int(poll.get("eventfds", 0)) < 2
                        or int(poll.get("ready", 0)) < 4 or int(poll.get("cancelled", 0)) < 4
                        or not signals or any(signals.get(k) != v for k, v in (
                            ("delivered", "6"), ("returned", "6"), ("pending", "0")))):
                    return "invalid-launch-timer-proof"
            elif int(poll.get("timers", 0)) < 1 or int(poll.get("external_delivered", 0)) < 1:
                return "missing-upstream-service-loop-proof"
        except (ValueError, KeyError):
            return "invalid-service-record"
    elif mode == "framework-help":
        records = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=(\d+) tag=([^ ]+) message=(.*)\n", text, re.MULTILINE)
        successes = [pid for pid, priority, tag, message in records
                     if priority == "4" and tag == "vm-printf" and message.rstrip() == expected.rstrip()]
        if len(successes) != 2 or len(set(successes)) != 2:
            return "exited-without-expected-proof"
        for owner in successes:
            for level, message in (("3", ">>>>>> START com.android.internal.os.RuntimeInit uid 10000 <<<<<<"),
                                   ("4", "VM exiting with result code 0.")):
                if sum(pid == owner and priority == level and tag == "AndroidRuntime" and value.rstrip() == message
                       for pid, priority, tag, value in records) != 1:
                    return "missing-framework-frontend-proof"
    elif mode == "framework":
        messages = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-framework message=(.*)\n", text, re.MULTILINE)
        successes = [pid for pid, message in messages if message == expected.rstrip("\n")]
        if len(successes) != 2 or len(set(successes)) != 2:
            return "exited-without-expected-proof"
        if any(sum(pid == owner and message == "FRAMEWORK_STAGE " + stage for pid, message in messages) != 1
               for owner in successes for stage in ("parcel", "wake", "looper")):
            return "missing-framework-stage"
        shutdowns = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime message=Shutting down VM *\n", text, re.MULTILINE)
        if sorted(shutdowns) != sorted(successes) or "Warning: unable to detach main thread" in text or "Warning: VM did not shut down cleanly" in text:
            return "missing-framework-shutdown-proof"
        try:
            poll = parse_marker(text, "LINUX_POLL_OK")
            if not poll or any(poll.get(key) != "0" for key in ("live", "watches")) or any(int(poll.get(key, 0)) < 2 for key in ("eventfds", "epolls", "reads", "writes", "delivered", "blocked", "ready")):
                return "missing-framework-wake-proof"
            binder = parse_marker(text, "LINUX_BINDER_OK")
            if not binder or any(binder.get(key) != "0" for key in ("connections", "transactions", "buffers", "nodes", "references", "call_frames", "pending_fds")) or int(binder.get("opened", 0)) < 4 or binder["opened"] != binder.get("closed") or int(binder.get("flush_returns", 0)) < 2:
                return "missing-framework-shutdown-proof"
            if not poll_closed(poll):
                return "missing-framework-shutdown-proof"
        except (ValueError, KeyError):
            return "invalid-poll-record"
    elif mode == "binder":
        if complete_lines(text, expected.rstrip("\n")) != 1 or complete_lines(text, "BINDER_SERVER_OK identity=1 reply=1 oneway=3 receive_pool=1 readonly=1 domains=3") != 1:
            return "missing-binder-process-proof"
        for marker in ("BINDER_OBJECT_CLIENT_OK export=2 handles=2 roundtrip=1 malformed=3 deaths=2 refs=1",
                       "BINDER_OBJECT_SERVER_OK export=2 callback=1 nested=2 per_node_oneway=1 refs=1"):
            if complete_lines(text, marker) != 1:
                return "missing-binder-object-proof"
        for marker in ("BINDER_FD_CLIENT_OK shared=1 offset=1 cloexec=1 truncate=1 regrow=1 seals=1 full=1 peer_exit=1 poll=1 cow=1",
                       "BINDER_FD_SERVER_OK accept=1 capture=1 full=1 copy_fault=1 cross_process_maps=1 poll=1 cow=1"):
            if complete_lines(text, marker) != 1:
                return "missing-binder-fd-proof"
        try:
            paging = parse_marker(text, "LINUX_PAGING_OK")
            if (not paging or int(paging.get("cow_usercopy", -1)) < 0
                    or int(paging.get("cow", 0)) - int(paging["cow_usercopy"]) < 4
                    or int(paging.get("discarded", 0)) < 2):
                return "invalid-binder-cow-proof"
            binder = parse_marker(text, "LINUX_BINDER_OK")
            if not binder or any(binder.get(key) != "0" for key in ("connections", "transactions", "buffers", "nodes", "references", "call_frames", "pending_fds")):
                return "invalid-binder-cleanup"
            if any(int(binder.get(key, 0)) < count for key, count in (("opened", 5), ("submitted", 25), ("replied", 14), ("oneway", 6), ("failed", 16), ("deaths", 3), ("flush_returns", 1), ("objects", 8), ("reference_events", 14), ("nested", 2), ("max_depth", 3), ("fds_submitted", 11), ("fds_delivered", 5), ("fd_install_failures", 2))) or binder["opened"] != binder["closed"]:
                return "missing-binder-transport-proof"
            poll = parse_marker(text, "LINUX_POLL_OK")
            if not poll or any(poll.get(key) != "0" for key in ("live", "watches")) or any(int(poll.get(key,0)) < count for key,count in (("external",5),("external_delivered",2),("epolls",4),("eventfds",1))):
                return "missing-binder-poll-proof"
            if not poll_closed(poll):
                return "invalid-binder-poll-cleanup"
        except (ValueError, KeyError):
            return "invalid-binder-record"
    elif complete_lines(text, expected.rstrip("\n")) != 2 or (mode == "help" and complete_lines(text, "The following ART arguments are supported:") != 2):
        return "exited-without-expected-proof"
    required = {"abi": "70", "native_processes": "2", "native_exits": "2", "native_reaped": "2",
                "remaining_processes": "1", "native_handles": "0", "live_anonymous_pages": "0",
                "live_anonymous_tables": "0", "live_file_descriptions": "0", "loader": "upstream-android-linker"}
    if mode == "framework-services":
        required.update(native_exits="1", native_killed="1")
    elif mode == "framework-apk" and package and package.get("webview"):
        retired = renderer_exits(text)
        if retired is None:
            return "invalid-renderer-cleanup"
        count, normal = retired
        required.update(native_processes=str(5 + count), native_exits=str(3 + len(normal)),
                        native_killed=str(2 + count - len(normal)), native_reaped=str(5 + count))
    elif mode in ("framework-bridge", "framework-client", "framework-apk"):
        required.update(native_processes="5", native_exits="3", native_killed="2", native_reaped="5")
    elif mode == "framework-activitythread":
        required.update(native_processes="4", native_exits="2", native_killed="2", native_reaped="4")
    if mode == "framework-apk" and package and package.get("workers"):
        from android_catalog import worker_exits
        children = worker_exits(text, package)
        if children is None:
            return "invalid-worker-cleanup"
        seen, retired = children
        for key, count in (("native_processes", len(seen)), ("native_reaped", len(seen)),
                           ("native_exits", len(retired)), ("native_killed", len(seen - retired))):
            required[key] = str(int(required[key]) + count)
    if any(proof.get(key) != value for key, value in required.items()):
        return "invalid-cleanup-proof"
    exits = re.findall(r"^LINUX_PROCESS_EXIT pid=(\d+) code=0 native_handles=0$", text, re.MULTILINE)
    if len(exits) != int(required["native_exits"]) or len(set(exits)) != len(exits) or not threads or any(threads.get(key) != "0" for key in ("live", "waiting")):
        return "invalid-process-proof"
    if mode in ("framework", "framework-help") and set(successes) != set(exits):
        return "invalid-process-proof"
    if not threads.get("created") or threads["created"] != threads.get("reaped"):
        return "invalid-thread-proof"
    if mode == "framework-apk":
        current = package.get("counter_demo") and int(package["version"]) >= 20
        if not apk_thread_pool(text, threads["created"], current):
            return "invalid-thread-pool"
    if mode == "poll":
        try:
            poll = parse_marker(text, "LINUX_POLL_OK")
            signals = parse_marker(text, "LINUX_SIGNALS_OK")
            if not poll_closed(poll):
                return "invalid-poll-cleanup"
            if any(int(poll.get(key, 0)) < count for key, count in (("eventfds", 20), ("epolls", 10), ("reads", 30), ("writes", 30), ("delivered", 20), ("blocked", 16), ("ready", 10), ("expired", 4), ("cancelled", 8))) or int(threads["created"]) < 20:
                return "missing-poll-transport-proof"
            if not signals or any(signals.get(key) != value for key, value in (("delivered", "8"), ("returned", "8"), ("pending", "0"))) or int(signals.get("interrupted", 0)) < 8:
                return "invalid-poll-signal-proof"
        except (ValueError, KeyError):
            return "invalid-poll-record"
    if mode == "binder":
        if {binder.get("first_sender"), binder.get("first_receiver")} != set(exits):
            return "invalid-binder-process-identity"
        try:
            signals = parse_marker(text, "LINUX_SIGNALS_OK")
            if not signals or signals.get("pending") != "0" or signals.get("delivered") != "5" or signals.get("returned") != "5" or int(signals.get("interrupted", 0)) < 1 or int(threads["created"]) < 3:
                return "invalid-binder-signal-proof"
        except ValueError:
            return "invalid-binder-signal-proof"
    if mode == "memfd":
        try:
            signals = parse_marker(text, "LINUX_SIGNALS_OK")
            if not signals or signals.get("pending") != "0" or int(signals.get("delivered", 0)) != 8 or signals.get("returned") != signals.get("delivered"):
                return "invalid-memfd-fault-proof"
            paging = parse_marker(text, "LINUX_PAGING_OK")
            # Per process: three direct COW stores (including an EOF
            # regrowth and a sealed fd), two syscall writes and three drops.
            copies = int((paging or {}).get("cow", 0))
            via_kernel = int((paging or {}).get("cow_usercopy", 0))
            if (via_kernel < 4 or copies - via_kernel < 6
                    or int((paging or {}).get("discarded", 0)) < 6):
                return "invalid-memfd-cow-proof"
            if not 16384 <= int(proof.get("peak_anonymous_pages", 0)) < 20000 or int(proof.get("reclaimed_anonymous_pages", 0)) < 32768:
                return "invalid-memfd-backing-proof"
        except ValueError:
            return "invalid-memfd-fault-proof"
    if mode == "properties":
        try:
            if int(threads.get("waits", 0)) < 2 or int(threads.get("timeouts", 0)) < 2:
                return "missing-property-wait-proof"
        except ValueError:
            return "missing-property-wait-proof"
    if mode == "managed":
        if complete_lines(text, "ART_APK_INPUT_OK dex=apk native=apk namespace=isolated") != 2:
            return "missing-apk-input-proof"
        if any(complete_lines(text, "ART_MANAGED_STAGE " + stage) != 2 for stage in ("clocks", "threads", "gc", "jni")):
            return "missing-managed-stage"
        try:
            paging = parse_marker(text, "LINUX_PAGING_OK")
            if int(threads["created"]) < 20 or not paging or int(paging.get("discarded", 0)) == 0 or int(paging.get("demand_zero", 0)) == 0:
                return "invalid-managed-runtime-proof"
        except ValueError:
            return "invalid-managed-runtime-proof"
    if mode == "signals":
        if complete_lines(text, "ART_SYNC_OK requeue=1 realtime_clock=1 absolute_wait=1") != 2:
            return "missing-sync-proof"
        try:
            signals = parse_marker(text, "LINUX_SIGNALS_OK")
            if not signals or signals.get("pending") != "0" or int(signals.get("delivered", 0)) < 24 or signals.get("returned") != signals.get("delivered") or int(signals.get("interrupted", 0)) < 8:
                return "invalid-signal-proof"
        except ValueError:
            return "invalid-signal-proof"
    if mode == "memory":
        if complete_lines(text, "ART_REMAP_OK fixed=1 replaced=1 readonly=1 growth_zero=1 source_unmapped=1 atomic_failure=1") != 2:
            return "missing-fixed-remap-proof"
        if complete_lines(text, "ART_PAGING_OK discard=1 rss=1 zero_fault=1 usercopy=1 protections=1 atomic_failure=1 cpu_time=1") != 2:
            return "missing-paging-proof"
        try:
            paging = parse_marker(text, "LINUX_PAGING_OK")
            if not paging or int(paging.get("discarded", 0)) < 4096 or int(paging.get("demand_zero", 0)) < 2048:
                return "invalid-paging-proof"
        except ValueError:
            return "invalid-paging-proof"
        if complete_lines(text, "ART_PROC_OK stack=1 maps=1 counters=1 snapshots=1 large_read=1 shared_ro=1 mremap=1 log=1") != 2:
            return "missing-proc-proof"
        logged = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-probe message=PROC_LOG_TRANSPORT_OK\n", text, re.MULTILINE)
        if len(logged) != 2 or set(logged) != set(exits):
            return "missing-log-proof"
        try:
            if int(proof["peak_anonymous_pages"]) < 16384 or int(proof["reclaimed_anonymous_pages"]) < 32768:
                return "invalid-memory-proof"
        except (KeyError, ValueError):
            return "invalid-memory-proof"
    if mode == "framework-apk" and package.get("screen") and re.search(r"^APK_BEFORE_FRAME ", text, re.MULTILINE):
        return "apk-closed-before-frame"
    if mode == "framework-apk" and package.get("screen") and complete_lines(text, "APK_PERMISSION_FINISH depth=0"):
        return "apk-closed-after-permission"
    return mode + "-passed"


def diagnostic_record(text, marker):
    try:
        return parse_marker(text, marker)
    except ValueError as error:
        return {"invalid_record": str(error)}


def signal_failure_status(text, mode):
    failed = diagnostic_record(text, "LINUX_RUNTIME_FAILURE_CLEANUP")
    if failed is None:
        return None
    fatal = diagnostic_record(text, "LINUX_SIGNAL_FATAL")
    expected_signal = "9" if mode == "signal-default" else "11"
    expected_threads = "1" if mode == "signal-default" else "0"
    armed = {"signal-default": "SIGNAL_DEFAULT_ARMED", "signal-guard": "SIGNAL_GUARD_ARMED"}.get(mode, "SIGNAL_BAD_FRAME_ARMED")
    fault = diagnostic_record(text, "LINUX_USER_FAULT")
    group = diagnostic_record(text, "LINUX_THREADS_FAILURE_CLEANUP")
    signals = diagnostic_record(text, "LINUX_SIGNALS_OK")
    valid = (complete_lines(text, armed) == 1 and fatal and fatal.get("signal") == expected_signal
             and fault and fault.get("reason") == "4" and fault.get("pid") == fatal.get("pid")
             and all(failed.get(key) == "0" for key in ("live_pages", "live_tables", "live_files"))
             and failed.get("live_processes") == "1" and failed.get("reaped") == "1" and failed.get("faulted") == "1"
             and group and group.get("live") == "0" and group.get("waiting") == "0"
             and group.get("created") == expected_threads and group.get("reaped") == expected_threads
             and signals and signals.get("pending") == "0")
    return mode + "-passed" if valid else "invalid-signal-containment"


def main():
    artifacts = Path(sys.argv[1])
    mode = os.environ.get("BNDROID_ART_MODE", "java")
    default_timeout = "720" if mode == "framework-apk" else "360" if mode.startswith("framework") else "120"
    timeout = float(os.environ.get("BNDROID_QEMU_TIMEOUT_SECONDS", default_timeout))
    package = json.loads((artifacts / "rootfs.json").read_text())["package"] if mode == "framework-apk" else None
    from android_checkpoint import session
    name = os.environ.get("BNDROID_APK_PROFILE") if package else None
    from android_share import destination
    try:
        with session(package, name) as files, destination(package) as directory:
            return execute(artifacts, mode, timeout, package, files, directory)
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        if name is None:
            raise
        print(f"存档会话出现错误，请检查终端中的保存结果。{error}", file=sys.stderr)
        return 1


def execute(artifacts, mode, timeout, package, files, share_directory=None):
    if not math.isfinite(timeout) or timeout <= 0:
        raise SystemExit("Timeout must be finite and positive")
    disk = artifacts / "storage.raw"
    original_hash = hashlib.sha256(disk.read_bytes()).hexdigest()
    process = None
    text = ""
    status = "timeout"
    if mode not in ("java", "managed", "memory", "memfd", "binder", "poll", "properties", "help", "framework", "framework-help", "framework-identities", "framework-services", "framework-bridge", "framework-client", "framework-activitythread", "framework-apk", "signals", "signal-bad-frame", "signal-bad-pc", "signal-bad-fp", "signal-default", "signal-guard"):
        raise SystemExit("Unknown ART mode")
    capture = package is not None and package.get("screen") == "capture"
    window = package is not None and package.get("screen") == "window"
    if window and "BNDROID_QEMU_TIMEOUT_SECONDS" not in os.environ:
        timeout += 6 * 3600  # Interactive broker lifetime plus boot and clean shutdown.
    screenshots = {}
    capture_error = None
    command = sys.argv[2:]
    kernel_sha256 = None
    if package and "boot_identity_sha256" in package:
        from android_boot import digest, verify_files
        verify_files(artifacts, package)
        kernel_sha256 = digest(Path(command[command.index("-kernel") + 1]).read_bytes())
        print(f"APK_KERNEL sha256={kernel_sha256} policy={package['launch_policy_sha256']}", flush=True)
    from android_tcp import broker
    with tempfile.TemporaryDirectory(prefix="bndroid-", dir="/tmp") as temporary, \
            broker(command, Path(temporary), package) as tcp_host, \
            tempfile.NamedTemporaryFile(prefix="bndroid-art-entropy-") as entropy:
        if kernel_sha256:
            # Private path without commas. QEMU reads it only at VM startup.
            from android_boot import record
            identity = Path(temporary) / "identity"
            identity.write_bytes(record(package))
            command += ["-fw_cfg", f"name=opt/bndroid/apk-identity,file={identity}"]
        if package and "peer" in package:
            from android_pair import supervise
            return supervise(artifacts, command, package, kernel_sha256, timeout, original_hash, Path(temporary))
        checkpoint = None
        if files:
            if not kernel_sha256 or not (capture or window):
                raise ValueError("存档需要已验证的 APK 窗口或截图会话。")
            files.prepare(command, Path(temporary))
        if capture or files or (window and os.environ.get("BNDROID_QEMU_INPUT") == "1"):
            socket = Path(temporary) / "qmp.sock"
            command += ["-qmp", f"unix:{socket},server=on,wait=off"]
        entropy.write(os.urandom(65536))
        entropy.flush()
        try:
            with (artifacts / "qemu.log").open("wb") as output:
                process = subprocess.Popen(command + ["-fw_cfg", f"name=opt/bndroid/entropy,file={entropy.name}"], stdout=output, stderr=subprocess.STDOUT)
            started = time.monotonic()
            deadline = started + timeout
            serial = artifacts / "serial.log"
            offset = 0
            pending = b""
            progress = [b"APK_REGISTERED", b"ACTIVITY_THREAD_ATTACHED", b"APK_BOUND"] if window or capture else []
            # Syscall traces can exceed 20 MiB. Scan newly completed UART
            # lines for terminal markers, then validate the full log once.
            while time.monotonic() < deadline:
                exited = process.poll() is not None
                if serial.exists():
                    with serial.open("rb") as stream:
                        stream.seek(offset)
                        pending += stream.read()
                        offset = stream.tell()
                lines, _, pending = pending.rpartition(b"\n")
                while progress and re.search(rb"^" + progress[0] + rb" pid=\d+ ", lines, re.MULTILINE):
                    print("ART_RUNTIME_STAGE " + progress.pop(0).decode("ascii"), flush=True)
                if not exited and re.search(rb"^APK_FRAME seq=1 touches=0\r?$", lines, re.MULTILINE):
                    if window:
                        print("Application visible. Click inside QEMU. Esc goes back. F12 finishes the session.", flush=True)
                    elif capture:
                        import android_preview
                        print("ART_RUNTIME_STAGE APK_CAPTURING", flush=True)
                        try:
                            screenshots = android_preview.capture(socket, artifacts, package,
                                                                  min(deadline, time.monotonic() + 120))
                        except (OSError, ValueError, RuntimeError, SystemExit) as error:
                            capture_error = str(error)
                            print(f"Preview capture failed: {error}", file=sys.stderr)
                if not exited and not any(marker in lines for marker in (
                        b"BIONIC_DYNAMIC_RUNTIME_OK ", b"LINUX_RUNTIME_FAILURE_CLEANUP ", b"APK_SESSION_FAILED ",
                        b"kernel panic:", b"panicked at", b"boot error:", b"fatal exception:")):
                    time.sleep(0.05)
                    continue
                text = serial.read_text(errors="replace").replace("\r", "") if serial.exists() else ""
                if mode == "framework-apk":
                    failure = apk_failure(text, package)
                    if failure is not None:
                        status = failure
                        break
                if mode.startswith("signal-"):
                    completed = signal_failure_status(text, mode)
                    if completed is not None:
                        status = completed
                        break
                if any(error in text for error in ("kernel panic:", "panicked at", "boot error:", "fatal exception:")):
                    status = "guest-failure"
                    break
                completed = completion_status(text, mode, package) if not mode.startswith("signal-") else None
                if completed is not None:
                    status = completed
                    if files and status == "framework-apk-passed" and not capture_error:
                        try:
                            checkpoint = files.collect(socket, text)
                        except (OSError, ValueError, RuntimeError) as error:
                            print(f"应用存档读取失败，保留旧版本。{error}", file=sys.stderr)
                            status = "checkpoint-failed"
                    break
                if process.poll() is not None:
                    status = "qemu-exited"
                    break
                time.sleep(0.05)
        finally:
            if process is not None and process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
    text = serial.read_text(errors="replace").replace("\r", "") if serial.exists() else ""
    unchanged = hashlib.sha256(disk.read_bytes()).hexdigest() == original_hash
    if capture and not screenshots and status == mode + "-passed":
        status = "capture-failed"
    if capture and status == "framework-apk-passed" and package.get("exercise"):
        from android_exercise import review
        try:
            if review(artifacts, text, package) != set(screenshots):
                raise ValueError("Unexpected app capture list")
        except (ValueError, KeyError, OSError, subprocess.SubprocessError) as error:
            status, capture_error = "capture-failed", str(error)
            print(f"App exercise failed: {error}", file=sys.stderr)
    if capture and status == "framework-apk-passed" and package.get("home_check"):
        from android_home import review
        try:
            if review(artifacts, text, package["home_check"]) != set(screenshots):
                raise ValueError("Unexpected Home capture list")
        except (ValueError, KeyError, OSError) as error:
            status, capture_error = "capture-failed", str(error)
            print(f"Home capture failed: {error}", file=sys.stderr)
    if not unchanged and status in (mode + "-passed", "apk-closed-before-frame", "apk-closed-after-permission"):
        status = "disk-modified"
    if package and status == "framework-apk-passed":
        from android_tcp import proof as tcp_proof
        try:
            result = tcp_proof(text, package, tcp_host)
            if result:
                for r in result.get("routes", []):
                    policy = r["policy"]
                    print(f"  {policy.get('name', policy['address'])}:{policy['port']}  "
                          f"连接 {r['host']['connected']} 次，发送 {r['host']['sent']} 字节，"
                          f"接收 {r['guest']['received']} 字节，失败 {r['host']['failed']} 次。", flush=True)
                print(f"TCP 转发结束。已连接 {tcp_host['connected']} 次，发送 {tcp_host['sent']} 字节，"
                      f"接收 {result['guest']['received']} 字节。", flush=True)
        except (ValueError, KeyError, TypeError) as error:
            print(f"TCP 转发核对失败。{error}", file=sys.stderr)
            status = "tcp-bridge-failed"
    summary = {"status": status, "kernel_sha256": kernel_sha256, "elapsed_seconds": round(time.monotonic() - started, 3),
               "acceleration": os.environ.get("BNDROID_ART_ACCEL", "tcg"), "mode": mode, "full_android_apps": False, "disk_unchanged": unchanged,
               "art_frontend_verified": mode == "help" and status == "help-passed",
               "managed_java_verified": mode in ("java", "managed") and status == mode + "-passed",
               "managed_runtime_verified": mode == "managed" and status == "managed-passed",
               "apk_dex_jni_verified": mode == "managed" and status == "managed-passed",
               "launch_profiles_verified": mode == "framework-identities" and status == "framework-identities-passed",
               "service_manager_verified": mode in ("framework-services", "framework-bridge", "framework-client", "framework-activitythread", "framework-apk") and status == mode + "-passed",
               "activity_thread_attach_verified": mode in ("framework-activitythread", "framework-apk") and status == mode + "-passed",
               "apk_application_bound_verified": mode == "framework-apk" and status == "framework-apk-passed",
               "activity_started_verified": bool(package and package.get("activity") and status == "framework-apk-passed"),
               "apk_signers_verified": bool(package and package.get("signer_sha256") and status == "framework-apk-passed"),
               "counter_policy_verified": bool(package and package.get("counter_demo") and int(package["version"]) >= 4
                                               and status == "framework-apk-passed"),
               "counter_offline_verified": bool(package and package.get("counter_demo") and int(package["version"]) >= 5
                                                and status == "framework-apk-passed"),
               "notes_network_denied_verified": bool(capture and package.get("notes_demo") and package.get("offline_services")
                                                     and status == "framework-apk-passed"),
               "window_metrics_verified": bool(package and package.get("window_metrics") and status == "framework-apk-passed"),
               "counter_focus_verified": bool(capture and package.get("counter_demo") and int(package["version"]) >= 6
                                              and status == "framework-apk-passed"),
               "input_devices_verified": bool(package and package.get("input_devices") and status == "framework-apk-passed"),
               "window_attachment_verified": bool(package and package.get("screen") and status == "framework-apk-passed"),
               "software_preview_verified": bool(package and package.get("screen") and status == "framework-apk-passed"),
               "activity_finished_verified": bool(package and package.get("screen") and status == "framework-apk-passed"),
               "counter_back_verified": bool(capture and package["counter_demo"] and status == "framework-apk-passed"),
               "counter_results_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 3
                                                and status == "framework-apk-passed"),
               "counter_panel_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 11
                                              and status == "framework-apk-passed"),
               "counter_profile_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 19
                                                 and status == "framework-apk-passed"),
               "counter_pending_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 18
                                                 and status == "framework-apk-passed"),
               "counter_broadcast_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 17
                                                   and status == "framework-apk-passed"),
               "counter_pipe_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 16
                                              and status == "framework-apk-passed"),
               "counter_device_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 15
                                                and status == "framework-apk-passed"),
               "counter_services_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 14
                                                  and status == "framework-apk-passed"),
               "counter_channels_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 13
                                                  and status == "framework-apk-passed"),
               "counter_background_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 12
                                                    and status == "framework-apk-passed"),
               "counter_power_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 10
                                              and status == "framework-apk-passed"),
               "counter_alarm_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 9
                                              and status == "framework-apk-passed"),
               "counter_observers_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 8
                                                  and status == "framework-apk-passed"),
               "counter_stack_verified": bool(capture and package["counter_demo"] and int(package["version"]) >= 7
                                              and status == "framework-apk-passed"),
               "counter_navigation_verified": bool(capture and package["counter_demo"] and status == "framework-apk-passed"),
               "screenshots": screenshots, "capture_error": capture_error,
               "counter_jni_verified": bool(package and package.get("native_demo") and status == "framework-apk-passed"),
               "notes_keyboard_verified": bool(capture and package.get("notes_demo") and status == "framework-apk-passed"),
               "notes_clipboard_verified": bool(capture and package.get("notes_demo") and int(package["version"]) >= 3
                                                and status == "framework-apk-passed"),
               "notes_touch_keys_verified": bool(capture and package.get("notes_demo") and int(package["version"]) >= 8
                                                  and status == "framework-apk-passed"),
               "notes_pinyin_verified": bool(capture and package.get("notes_demo") and int(package["version"]) >= 6
                                              and status == "framework-apk-passed"),
               "notes_toast_verified": bool(capture and package.get("notes_demo") and int(package["version"]) >= 4
                                            and status == "framework-apk-passed"),
               "notes_sqlite_verified": bool(capture and package.get("notes_demo") and status == "framework-apk-passed"),
               "flow_verified": bool(capture and package.get("flow") and status == "framework-apk-passed"),
               "contacts_navigation_verified": bool(capture and package.get("contacts_demo") and status == "framework-apk-passed"),
               "exercise_verified": bool(capture and package.get("exercise") and status == "framework-apk-passed"),
               "clock_navigation_verified": bool(capture and package.get("clock_demo") and status == "framework-apk-passed"),
               "paint_stroke_verified": bool(capture and package.get("paint_demo") and status == "framework-apk-passed"),
               "counter_input_verified": bool(capture and package["counter_demo"] and status == "framework-apk-passed"),
               "counter_application_verified": bool(package and package["counter_demo"] and status == "framework-apk-passed"),
               "counter_provider_query_verified": bool(package and package.get("counter_demo") and status == "framework-apk-passed"),
               "counter_private_files_verified": bool(package and package["counter_demo"] and status == "framework-apk-passed"),
               "package": package,
               "service_bridge_verified": mode in ("framework-bridge", "framework-client") and status == mode + "-passed",
               "framework_service_client_verified": mode == "framework-client" and status == "framework-client-passed",
               "framework_frontend_verified": mode == "framework-help" and status == "framework-help-passed",
               "shared_memfd_verified": mode == "memfd" and status == "memfd-passed",
               "private_memfd_verified": mode == "memfd" and status == "memfd-passed",
               "binder_transport_verified": mode == "binder" and status == "binder-passed",
               "binder": diagnostic_record(text, "LINUX_BINDER_OK"),
               "event_poll_verified": mode == "poll" and status == "poll-passed",
               "poll": diagnostic_record(text, "LINUX_POLL_OK"),
               "boot_properties_verified": mode == "properties" and status == "properties-passed",
               "framework_parcel_looper_verified": mode == "framework" and status == "framework-passed",
               "abort_messages": re.findall(r"^LINUX_ABORT_MESSAGE pid=\d+ message=(.*)$", text, re.MULTILINE),
               "android_errors": re.findall(r"^ANDROID_LOG pid=\d+ buffer=\d+ priority=[67] tag=(.*)\n", text, re.MULTILINE)[-16:],
               "unsupported_syscalls": sorted(set(map(int, re.findall(r"LINUX_SYSCALL_UNSUPPORTED pid=\d+ number=(\d+)", text)))),
               "fault": diagnostic_record(text, "LINUX_USER_FAULT"),
               "application_exit": diagnostic_record(text, "APK_PROCESS_END"),
               "fatal_signal": diagnostic_record(text, "LINUX_SIGNAL_FATAL"),
               "cleanup": diagnostic_record(text, "LINUX_RUNTIME_FAILURE_CLEANUP"),
               "signals": diagnostic_record(text, "LINUX_SIGNALS_OK"),
               "paging": diagnostic_record(text, "LINUX_PAGING_OK"),
               "runtime": diagnostic_record(text, "BIONIC_DYNAMIC_RUNTIME_OK")}
    if tcp_host is not None:
        summary["tcp_host"] = tcp_host
    receipt = artifacts / "summary.json"
    if files and status == "framework-apk-passed":
        # Require the same evidence as a reviewed launch before committing.
        # A pending receipt must never be visible as a successful save.
        try:
            if not checkpoint or capture_error or not unchanged:
                raise ValueError("本次会话没有完整存档。")
            from android_apk_report import inspect
            summary["app_files"] = checkpoint
            row = inspect(artifacts, pending_summary=summary)
            if not row or row.get("blocker") or row.get("app_files") != checkpoint:
                raise ValueError("应用未通过启动和存档复核。")
            if share_directory is not None:
                from android_share import publish
                share = row.get("share")
                if share:
                    output = publish(share_directory, files.shared_bytes(), share)
                    print(f"已导出 {share['bytes']} 字节  {output}", flush=True)
                else:
                    print("本次会话没有确认导出，未保存文件。", flush=True)
            else:
                files.commit()
        except (OSError, ValueError, KeyError, TypeError, AttributeError, IndexError) as error:
            print(f"无法提交应用存档，保留旧版本。{error}", file=sys.stderr)
            summary.pop("app_files", None)
            summary["status"] = status = "checkpoint-failed"
        else:
            if share_directory is None:
                print(f"已保存应用文件，第 {checkpoint['output']['generation']} 次保存。{files.path}", flush=True)
    receipt.write_text(json.dumps(summary, indent=2) + "\n")
    print(f"ART_RUNTIME_RESULT status={status} evidence={artifacts}")
    for image in screenshots:
        print(f"Guest screen saved to {artifacts / image}")
    if status != mode + "-passed" or not unchanged:
        print("\n".join(text.splitlines()[-45:]), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
