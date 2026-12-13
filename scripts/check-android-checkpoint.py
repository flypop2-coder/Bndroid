#!/usr/bin/env python3
"""Use two normal APK captures to prove typed SQLite history survives a fresh VM."""
import hashlib
import json
from pathlib import Path
import re
import secrets
import subprocess
import tempfile

import android_checkpoint as files
import android_demo as demo
from android_apk_report import inspect
from android_notes import database_proof
from linux_runtime_evidence import parse_marker


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def main():
    profile = "check-" + secrets.token_hex(10)
    folder = files.BASE / profile
    files.BASE.mkdir(mode=0o700, parents=True, exist_ok=True)
    folder.mkdir(mode=0o700, exist_ok=False)
    try:
        with tempfile.TemporaryDirectory() as temporary:
            work = Path(temporary)
            env = demo.environment()
            subprocess.run(["bash", demo.ROOT / "fixtures/art-runtime/build-app.sh"], check=True,
                           env=dict(env, BNDROID_APK_NOTES="1", BNDROID_APK_PROFILE=profile,
                                    BNDROID_ART_PROBE_DIR=temporary))
            apk = work / "notes.apk"
            digest = hashlib.sha256(apk.read_bytes()).hexdigest()
            first, second = "Bndroid 42", "Bndroid 42 demo"
            actions = [
                [dict(type="body", text=first, expect=dict(id="body", text=first)),
                 dict(tap="save", expect=dict(id="version", text="第 1 / 1 版")),
                 dict(type="body", text=" demo", expect=dict(id="body", text=second)),
                 dict(tap="save", expect=dict(id="version", text="第 2 / 2 版"))],
                [dict(tap="previous", expect=dict(id="body", text=first)),
                 dict(tap="next", expect=dict(id="body", text=second))]]
            prior = None
            for index, steps in enumerate(actions):
                flow = work / "input.json"
                flow.write_text(json.dumps(dict(package="org.bndroid.notes", component="org.bndroid.notes.NoteActivity",
                                                install_sha256=digest, steps=steps)))
                command = [demo.ROOT / "Bndroid.command", "--apk", apk, "--capture", "--profile", profile,
                           "--flow", flow, "--settle", "2"]
                with subprocess.Popen(command, env=env, cwd=demo.ROOT, stdout=subprocess.PIPE, text=True) as job:
                    output = []
                    for line in job.stdout:
                        print(line, end="", flush=True)
                        output.append(line)
                    require(job.wait() == 0, "APK launch failed")
                marker, = re.findall(r"^ART_RUNTIME_RESULT status=framework-apk-passed evidence=(.+)$",
                                     "".join(output), re.M)
                run = Path(marker)
                row = inspect(run)
                log = (run / "serial.log").read_text()
                state = row["app_files"]
                pid = parse_marker(log, "APK_PROCESS_END")["pid"]
                require(row["sha256"] == digest and "flow" in row["checks"] and database_proof(log, pid)
                        and ("typed-input" in row["checks"]) == (index == 0)
                        and not (run / "storage.raw").exists() and not (run / "rootfs.tar").exists(),
                        "Missing verified SQLite, input or temporary disk evidence")
                require(state["input"]["generation"] == index and state["output"]["generation"] == index + 1
                        and (not index or prior == state["input"]), "Discontinuous checkpoint")
                prior = state["output"]
            print("APK_FILES_ROUND_TRIP_OK boots=2 versions=2 keys=15 taps=4")
    finally:
        # This command exclusively created a random test slot. Keep normal
        # session evidence and screenshots, but discard this test's app data.
        for extension in ("bnfiles", "lock"):
            (folder / ("org.bndroid.notes." + extension)).unlink(missing_ok=True)
        folder.rmdir()


if __name__ == "__main__":
    main()
