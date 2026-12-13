#!/usr/bin/env python3
"""Run independent temporary guests and check APK input, JNI and failure isolation."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

from linux_runtime_evidence import parse_marker

ROOT = Path(__file__).resolve().parents[1]


def run(*arguments, crash=False):
    env = os.environ.copy()
    for name in ("BNDROID_APK_DOCUMENTS", "BNDROID_APK_EDIT_COPY", "BNDROID_APK_SAVE_TO", "BNDROID_APK_TEXTPAD",
                 "BNDROID_APK_ALBUM", "BNDROID_APK_ALBUM_DEMO",
                 "BNDROID_APK_NOTIFICATIONS", "BNDROID_APK_PICKER", "BNDROID_APK_PICKER_DEMO",
                 "BNDROID_APK_PAIR", "BNDROID_APK_PAIR_ACTION", "BNDROID_APK_DOCUMENT", "BNDROID_APK_DOCUMENT_NAME", "BNDROID_APK_DOCUMENT_SHA256",
                 "BNDROID_APK_NOTE_TEXT_SHA256", "BNDROID_APK_TEMPORARY_MEDIA", "BNDROID_APK_VCARD", "BNDROID_APK_VCARD_SHA256", "BNDROID_APK_CONTACT_SEARCH",
                 "BNDROID_APK_SDK_CONTACTS", "BNDROID_APK_TEMPORARY_CONTACTS",
                 "BNDROID_APK_HOME_CHECK", "BNDROID_APK_GESTURES", "BNDROID_APK_ENTRY", "BNDROID_APK_FLOW", "BNDROID_APK_SDK_CLOCK", "BNDROID_APK", "BNDROID_APK_ACTIVITY",
                 "BNDROID_APK_SHARE_OUT", "BNDROID_APK_SHARE_ACTION", "BNDROID_APK_PROFILE",
                 "BNDROID_APK_SCREEN", "BNDROID_APK_COMPONENT",
                 "BNDROID_APK_SETTLE_SECONDS", "BNDROID_APK_NATIVE", "BNDROID_APK_NOTES", "BNDROID_APK_CRASH_PROBE", "BNDROID_APK_SDK_PAINT"):
        env.pop(name, None)
    if crash:
        env["BNDROID_APK_CRASH_PROBE"] = "1"
    child = subprocess.run([ROOT / "scripts/run-android-apk.sh", *arguments],
                           env=env, cwd=ROOT, stdout=subprocess.PIPE, text=True)
    print(child.stdout, end="", flush=True)
    found = re.findall(r"^ART_RUNTIME_RESULT status=(\S+) evidence=(.+)$", child.stdout, re.MULTILINE)
    expected = "apk-application-exit" if crash else "framework-apk-passed"
    if child.returncode != int(crash) or len(found) != 1 or found[0][0] != expected:
        raise SystemExit(f"Unexpected result from {arguments}")
    artifacts = Path(found[0][1])
    result = json.loads((artifacts / "summary.json").read_text())
    if result["status"] != expected or not result["disk_unchanged"]:
        raise SystemExit("Incorrect result or modified disk")
    text = (artifacts / "serial.log").read_text(errors="replace")
    if "kernel panic:" in text or "panicked at" in text:
        raise SystemExit("Kernel panic during APK run")
    if crash:
        if not isolated(text):
            raise SystemExit("Missing JNI failure or cleanup evidence")
        return
    if not result["apk_signers_verified"] or not result["counter_policy_verified"] or not result["counter_offline_verified"]:
        raise SystemExit("Missing certificate or package policy proof")
    if not result["counter_jni_verified"]:
        raise SystemExit("Missing app-process JNI proof")
    if "--capture" in arguments:
        shots = result["screenshots"]
        if (not result["counter_input_verified"] or not result["activity_finished_verified"]
                or not result["counter_back_verified"] or not result["counter_navigation_verified"]
                or not result["counter_results_verified"] or not result["counter_stack_verified"]
                or not result["counter_power_verified"] or not result["counter_panel_verified"]
                or not result["counter_background_verified"] or not result["counter_channels_verified"]
                or not result["counter_pipe_verified"]
                or not result["counter_services_verified"] or not result["counter_device_verified"]
                or not result["counter_observers_verified"] or not result["counter_alarm_verified"]
                or set(shots) != {"activity.png", "increment.png", "details.png", "returned.png", "steps.png",
                                  "large.png", "small.png", "chosen.png", "kept.png", "updated.png", "confirm.png", "retained.png", "reset.png"}
                or any(hashlib.sha256((artifacts / name).read_bytes()).hexdigest() != digest
                       for name, digest in shots.items())):
            raise SystemExit("Missing or mismatched guest capture")
    address = re.findall(r"message=COUNTER_JNI_OK .* base=([0-9a-f]+) wx=1 relro=1$", text, re.MULTILINE)
    if len(address) != 1:
        raise SystemExit("Missing native library address")
    return result["package"]["sha256"], address[0]


def isolated(text):
    fault = parse_marker(text, "LINUX_USER_FAULT")
    signal = parse_marker(text, "LINUX_SIGNAL_FATAL")
    app = parse_marker(text, "APK_PROCESS_END")
    cleanup = parse_marker(text, "LINUX_RUNTIME_FAILURE_CLEANUP")
    threads = parse_marker(text, "LINUX_THREADS_FAILURE_CLEANUP")
    binder = parse_marker(text, "LINUX_BINDER_OK")
    return (all((fault, signal, app, cleanup, threads, binder))
            and text.splitlines().count("COUNTER_NATIVE_STOP_ARMED") == 1
            and re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime "
                           r"message=Calling main entry android\.app\.ActivityThread *$", text, re.MULTILINE)
            == [app["pid"]]
            and app["uid"] == "10000" and app["profile"] == "2" and app["reason"] == "2"
            and signal["pid"] == app["pid"] == fault["pid"] and signal["signal"] == "9"
            and cleanup["faulted"] == "1" and cleanup["reaped"] == "5" and cleanup["live_processes"] == "1"
            and threads["created"] == threads["reaped"] and threads["live"] == threads["waiting"] == "0"
            and all(cleanup[key] == "0" for key in ("live_pages", "live_tables", "live_files"))
            and all(binder[key] == "0" for key in ("connections", "transactions", "buffers", "nodes",
                                                   "references", "call_frames", "pending_fds")))


if __name__ == "__main__":
    before = run("--native")
    run("--native", crash=True)
    after = run("--native", "--capture")
    if before[0] != after[0] or before[1] == after[1]:
        raise SystemExit("Expected identical signed APK bytes and distinct library base addresses")
    print("APK_JNI_CHECK_OK same_apk=1 randomized_library=1 isolated_failure=1 input=1")
