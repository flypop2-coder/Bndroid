#!/usr/bin/env python3
"""Summarize APK evidence and API gaps without running a guest or copying app logs."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import sys


def gaps(text):
    result = set()
    for name, code in re.findall(r"^APK_([A-Z_]+)_UNSUPPORTED code=(\d+)$", text, re.MULTILINE):
        result.add(f"Binder {name} #{int(code)}")
    for code in re.findall(r"^LINUX_SYSCALL_UNSUPPORTED pid=\d+ number=(\d+)$", text, re.MULTILINE):
        result.add(f"arm64 syscall #{int(code)}")
    for name in re.findall(r"^ANDROID_LOG pid=\d+ buffer=\d+ priority=\d+ tag=[^ ]+ message="
                           r"Failed to registerForNotifications in waitForService for ([a-zA-Z0-9_./-]+):",
                           text, re.MULTILINE):
        result.add(f"Unavailable service {name}")
    for name in re.findall(r"^ANDROID_LOG pid=\d+ buffer=4 priority=[67] tag=AndroidRuntime "
                           r"message=FATAL EXCEPTION: .*? PID: \d+ ([a-zA-Z0-9_.$]+)", text, re.MULTILINE):
        result.add(f"Java {name}")
    if re.search(r"^ANDROID_LOG pid=\d+ buffer=\d+ priority=7 tag=GraphicBufferMapper ", text, re.MULTILINE):
        result.add("Graphics allocator failure")
    for number in re.findall(r"^(?:LINUX_SIGNAL_FATAL pid=\d+ tid=\d+ signal=|"
                             r"ANDROID_LOG pid=\d+ buffer=4 priority=7 tag=libc message=Fatal signal )(\d+)",
                             text, re.MULTILINE):
        result.add(f"Signal {int(number)}")
    return sorted(result)


def inspect(folder):
    summary = json.loads((folder / "summary.json").read_text())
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
    entry = package["launcher"]
    if not re.fullmatch(r"[A-Za-z_$][A-Za-z0-9_$]*(?:\.[A-Za-z_$][A-Za-z0-9_$]*)+", entry):
        raise ValueError("invalid activity identity")
    text = (folder / "serial.log").read_text(errors="replace")
    mode = package.get("screen") or ("activity" if package.get("activity") else "application")
    status = summary["status"]
    if mode not in ("application", "activity", "window", "capture") or not re.fullmatch(r"[a-z0-9-]+", status):
        raise ValueError("invalid mode or result")
    if package["native"] not in ("true", "false") or not isinstance(package["counter_demo"], bool):
        raise ValueError("invalid package flags")
    checks = []
    if status == "framework-apk-passed":
        if summary["disk_unchanged"] is not True or summary["apk_application_bound_verified"] is not True:
            raise ValueError("a pass lacks binding or disk proof")
        checks.append("bind")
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
        if "finish" in checks and mode not in ("window", "capture"):
            raise ValueError("only a foreground Activity can verify finish")
        if "navigation" in checks and ("back" not in checks or int(package["version"]) < 2):
            raise ValueError("invalid task navigation receipt")
        if "results" in checks and ("navigation" not in checks or int(package["version"]) < 3):
            raise ValueError("invalid Activity result receipt")
        if "back" in checks and (mode != "capture" or not package["counter_demo"] or "finish" not in checks):
            raise ValueError("invalid back navigation proof")
        if "SQLite" in checks and (mode != "capture" or not package.get("notes_demo") or int(package["version"]) != 2):
            raise ValueError("invalid notebook database proof")
        if mode == "capture":
            shots = summary["screenshots"]
            required = {"activity.png"}
            if package["counter_demo"]:
                if "taps" not in checks or ("finish" in checks and "back" not in checks):
                    raise ValueError("a Counter capture lacks input proof")
                required.update(("increment.png", "reset.png"))
                if int(package["version"]) >= 2:
                    from android_task import navigation_proof
                    from linux_runtime_evidence import parse_marker
                    end = parse_marker(text, "APK_PROCESS_END")
                    closed = parse_marker(text, "APK_SCREEN_CLOSED")
                    attached = parse_marker(text, "ACTIVITY_THREAD_ATTACHED")
                    version = int(package["version"])
                    if ("navigation" not in checks or name != "org.bndroid.counter"
                            or not end or not closed or not attached or closed["touches"] != ("5" if version >= 3 else "3")
                            or shots.get("details.png") == shots.get("returned.png")
                            or not navigation_proof(text, end["pid"], attached["seq"], int(closed["frames"]), version)):
                        raise ValueError("missing Counter task navigation")
                    required.update(("details.png", "returned.png"))
                    if version >= 3:
                        if "results" not in checks or shots.get("updated.png") in {shots.get(s) for s in required}:
                            raise ValueError("missing Activity result capture")
                        required.add("updated.png")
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
            if package.get("paint_demo"):
                from android_paint import COMPONENT, EXPECTED
                if ("stroke" not in checks or digest != EXPECTED or entry != COMPONENT
                        or shots.get("stroke.png") == shots.get("activity.png")):
                    raise ValueError("missing or inconsistent SDK stroke evidence")
                required.add("stroke.png")
            if set(shots) != required or any(hashlib.sha256((folder / shot).read_bytes()).hexdigest()
                                             != shots[shot] for shot in required):
                raise ValueError("missing or mismatched capture")
    contract = root["activitythread_contract"]["sha256"]
    if (not re.fullmatch("[0-9a-f]{64}", contract)
            or contract != root["source"]["files"]["/system/framework/framework.jar"]["sha256"]):
        raise ValueError("different Framework receipts")
    runtime = summary.get("runtime") or {}
    return dict(run=folder.name, package=name, component=entry, explicit_main=bool(package.get("explicit_main")),
                version=int(package["version"]), sha256=digest,
                minimum=int(package["minimum"]), target=int(package["target"]),
                abi="arm64-v8a" if package["native"] == "true" else "DEX", mode=mode,
                framework_sha256=contract, build=root["source"]["source"]["build_fingerprint"],
                acceleration=summary.get("acceleration"), status=status, checks=checks,
                disk_unchanged=summary.get("disk_unchanged") is True,
                linux_calls=int(runtime["linux_calls"]) if "linux_calls" in runtime else None,
                elapsed_seconds=summary.get("elapsed_seconds"), gaps=gaps(text))


def markdown(rows):
    yield "# Bndroid APK observations"
    yield ""
    yield "Each row describes one guest run. Empty checks indicate no verified pass."
    yield "Diagnostics include optional API calls. These observations do not establish general compatibility."
    yield ""
    yield "| Run | Package | Activity | SHA-256 prefix | Min / target | Payload | Mode | Result | Verified | Diagnostics |"
    yield "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"
    for row in rows:
        activity = row["component"].removeprefix(row["package"] + ".") if row["mode"] != "application" else ""
        fields = [row["run"], row["package"], activity, row["sha256"][:12], f"{row['minimum']} / {row['target']}",
                  row["abi"], row["mode"], row["status"], ", ".join(row["checks"]), ", ".join(row["gaps"])]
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
