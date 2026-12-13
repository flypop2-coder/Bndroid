"""Two resident APK tasks sharing one Bndroid guest and one display."""
import base64
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

from android_boot import digest, record, verify_files
from linux_runtime_evidence import parse_marker

PROPS = "system/etc/bndroid-package.properties"
PERMISSIONS = "system/etc/permissions/platform.xml"
FRAMES = ("primary", "home", "second", "second-home", "restored")
TRANSFER_FRAMES = ("source", "received", "pasted", "undo", "reference")
SEND_FRAMES = ("send-home", "chooser", "shared", "separate", "send-reference")
FILE_FRAMES = ("card-home", "card-sheet", "picture", "replace-home", "replace-sheet", "replacement", "closed")
FAIL = ("kernel panic:", "message=NOTE_IMAGE_FAILED", "panicked at", "boot error:", "fatal exception:", "FATAL EXCEPTION",
        "APK_SESSION_FAILED ", "LINUX_RUNTIME_FAILURE_CLEANUP ", "PREVIEW_EXCEPTION ")


def display_label(badging, locale, package):
    labels = dict(re.findall(r"^application-label(?:-([a-zA-Z-]+))?:'([^'\r\n]{1,96})'$", badging, re.M))
    for key in (locale, locale.split("-")[0], ""):
        label = labels.get(key, "").strip()
        if label and label.isprintable():
            return base64.b64encode(label.encode("utf-8")).decode("ascii")
    return base64.b64encode(package.rsplit(".", 1)[-1].encode("ascii")).decode("ascii")


def install_peer(inputs, package, directories, work, contract, provenance, factory):
    from android_apk_input import include_apk
    from android_aconfig import PROBE, install
    source = os.environ["BNDROID_APK_PAIR"]
    allowed = {"BNDROID_APK", "BNDROID_APK_COMPONENT", "BNDROID_APK_SHA256", "BNDROID_APK_SET_SHA256",
               "BNDROID_APK_NOTES", "BNDROID_APK_ACTIVITY", "BNDROID_APK_SCREEN",
               "BNDROID_APK_PAIR", "BNDROID_APK_PAIR_COMPONENT", "BNDROID_APK_PAIR_HASH",
               "BNDROID_APK_SETTLE_SECONDS"}
    if source != "demo" and package.get("document"):
        allowed |= {"BNDROID_APK_ENTRY", "BNDROID_APK_DOCUMENT", "BNDROID_APK_DOCUMENT_NAME",
                    "BNDROID_APK_DOCUMENT_SHA256", "BNDROID_APK_TEMPORARY_MEDIA"}
        if source == "notes" and package["screen"] == "capture":
            allowed.add("BNDROID_APK_PAIR_ACTION")
            if "BNDROID_APK_PAIR_ACTION" in os.environ:
                from android_share import validate_action
                package["pair_action"] = validate_action(os.environ["BNDROID_APK_PAIR_ACTION"])
    if not package.get("screen") or any(k.startswith("BNDROID_APK") and k not in allowed for k in os.environ):
        raise ValueError("Paired launch needs two temporary offline screen tasks")
    env = {k: v for k, v in os.environ.items() if not k.startswith("BNDROID_APK")}
    env.update(BNDROID_APK_ACTIVITY="1", BNDROID_APK_SCREEN=os.environ["BNDROID_APK_SCREEN"])
    peer_dir = work / "peer"
    peer_dir.mkdir()
    env["BNDROID_ART_PROBE_DIR"] = str(peer_dir)
    if source in ("demo", "notes"):
        if source == "demo":
            if os.environ.get("BNDROID_APK_NOTES") != "1":
                raise ValueError("Pair demo requires Notes")
            env["BNDROID_APK_NATIVE"] = "1"
            package.update(pair_demo=True, pair_clipboard=True, pair_send=True, pair_files=True)
        else:
            env["BNDROID_APK_NOTES"] = "1"
            env["BNDROID_INBOX_CHECK"] = "1" if package.get("pair_action") else "0"
        build = Path(__file__).resolve().parents[1] / "fixtures/art-runtime/build-app.sh"
        subprocess.run(["bash", build], env=env, check=True, timeout=150)
    else:
        env.update(BNDROID_APK=source, BNDROID_APK_COMPONENT=os.environ["BNDROID_APK_PAIR_COMPONENT"],
                   BNDROID_APK_SET_SHA256=os.environ["BNDROID_APK_PAIR_HASH"])
        (peer_dir / "stage/dex").mkdir(parents=True)
        (peer_dir / "stage/dex/classes.dex").write_bytes(inputs["system/p.dex"])
    files = {PERMISSIONS: inputs[PERMISSIONS]}
    peer = include_apk(files, peer_dir, contract, package["timezone"], package["locale"],
                       defaults=factory.defaults, environ=env, uid=10001)
    if peer["package"] == package["package"]:
        raise ValueError("Pair requires distinct package names")
    for app, other, archive in ((package, peer, inputs), (peer, package, files)):
        archive[PROPS] += ("peer=" + other["package"] + "\npeer_title=" + other["pair_title"] + "\n").encode("ascii")
        app["inputs"][PROPS] = digest(archive[PROPS])
    install(files, peer, provenance, factory)
    # The primary installer publishes one copy of this immutable probe.
    check(files.pop(PROBE) == factory.probe, "Different aconfig sample")
    for path, data in files.items():
        if path in (PROPS, "system/preview.apk"):
            path = "system/peer/" + Path(path).name
        elif path in inputs:
            if inputs[path] != data:
                raise ValueError("Unexpected shared APK input " + path)
            continue
        elif not path.startswith("data/app/" + peer["package"] + "/"):
            raise ValueError("Unexpected second package file")
        inputs[path] = data
    directories.append("data/app/" + peer["package"] + "/lib/arm64")
    package["peer"] = peer
    package["pair_recents"] = True
    package["pair_quick"] = True


def check(condition, message):
    if not condition:
        raise ValueError(message)


def proof(text, package, capture):
    """Require both manager attestations and lifecycle chains in a single boot."""
    check(not any(marker in text for marker in FAIL), "Guest failure")
    lines = text.splitlines(keepends=True)

    def rows(marker):
        return [parse_marker(line, marker) for line in lines if line.startswith(marker + " ")]

    identities = rows("LINUX_APK_IDENTITY")
    registered = rows("APK_REGISTERED")
    check(len(registered) == len(identities) == 2 and len(rows("LINUX_ROOTFS_OK")) == 1, "APK count")
    pids, brokers = set(), set()
    apps = [package, package["peer"]]
    check(apps[0]["package"] != apps[1]["package"], "Duplicate package")
    for lane, app in enumerate(apps):
        uid, name = str(10000 + lane), app["package"]
        check(identities[lane] == dict(package=name, sha256=app["sha256"], manager=str(1 + lane * 5),
                                       profile=str(2 + lane * 5))
              and digest(record(app)) == app["boot_identity_sha256"] and str(app["uid"]) == uid,
              "APK boot identity mismatch")
        matches = [r for r in registered if r["package"] == name]
        check(len(matches) == 1 and all(matches[0][k] == str(app[k]) for k in
                                        ("launcher", "target", "version", "uid", "sha256")), "APK registration")
        pid = matches[0]["pid"]
        pids.add(pid)
        prefix = (f"PACKAGE_STAGE_OK pid={pid} uid=1003 package={name} "
                  f"sha256={app['sha256']} signers={app['signer_sha256']} ")
        region = f" timezone={app['timezone']} locale={app['locale']}\n"
        parsed = [line for line in lines if line.startswith("ANDROID_LOG pid=")
                  and " tag=bndroid-package message=" + prefix in line and line.endswith(region)]
        check(len(parsed) == 1, "Package signature or locale mismatch")
        if lane == 0 and package.get("document"):
            from android_document import proof as document_proof
            receipt = parse_marker(parsed[0].split("message=", 1)[1], "PACKAGE_STAGE_OK")
            ready = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-preview "
                               r"message=PREVIEW_DOCUMENT_READY ", text, re.M)
            check(len(ready) == 1 and int(ready[0]) % (1 << 32) == int(pid), "Unexpected document owner")
            # Scope lifecycle delimiters to the uploader, independent of boot order.
            scoped = "".join(s for s in lines if not s.startswith(("APK_BIND_SENT ", "APK_BOUND ",
                             "APK_SCREEN_CLOSED ")) or (f" app_pid={pid} " if s.startswith("APK_SCREEN_CLOSED ")
                             else f" pid={pid} ") in s)
            check(document_proof(app, receipt, scoped, ready[0]), "Invalid primary document")
            wire = app["entry_intent"]["sha256"]
            check(receipt.get("entry_intent") == wire and
                  f"pid={ready[0]} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_INTENT "
                  f"kind=view component={app['launcher']} sha256={wire}\n" in text, "Missing VIEW delivery")
            if capture and package.get("pair_action"):
                external_proof(text, package, ready[0])
        cursor = -1
        for stage in ("ACTIVITY_THREAD_ATTACHED", "APK_BOUND", "APK_ACTIVITY_STARTED", "APK_SCREEN_CLOSED",
                      "APK_LIFECYCLE_COMPLETE", "ACTIVITY_THREAD_DEAD"):
            key = "app_pid" if stage in ("APK_SCREEN_CLOSED", "APK_LIFECYCLE_COMPLETE") else "pid"
            evidence = [(i, parse_marker(line, stage)) for i, line in enumerate(lines)
                        if line.startswith(stage + " ")]
            matches = [(i, r) for i, r in evidence if r[key] == pid]
            check(len(evidence) == 2 and len(matches) == 1 and matches[0][0] > cursor, stage)
            cursor, row = matches[0]
            if key == "pid":
                check(row["uid"] == uid and row["seq"] == "1", stage + " UID")
            if stage == "APK_BOUND":
                check(row["package"] == name, "Unexpected bound package")
            if stage == "APK_ACTIVITY_STARTED":
                check(row["launcher"] == app["launcher"], "Unexpected launcher")
            if stage == "APK_SCREEN_CLOSED":
                broker = row["pid"]
                brokers.add(broker)
                check(int(row["frames"]) > 0, "No presented frames")
            if stage == "APK_LIFECYCLE_COMPLETE":
                check(row["pid"] == broker and row["seq"] == "1", "Wrong controller")
    check(len(pids | brokers) == 4 and all(int(v) > 0 for v in pids | brokers), "Duplicate tasks")
    if capture:
        rounds = 4 if package.get("pair_files") else 2 if package.get("pair_send") else 1
        if package.get("pair_quick"):
            rounds += 1
            check(text.count("message=PREVIEW_QUICK_SWITCH\n") == 2, "Missing direct task switch")
        check(rows("APK_PAIR_SWITCH") == [{"from": "0", "to": "1"}, {"from": "1", "to": "0"}] * rounds,
              "Unexpected task switches")
        check([r["lane"] for r in rows("APK_PAIR_PARKED")] == ["1"] + ["0", "1"] * rounds, "Task parking order")
        check(len(rows("APK_OVERVIEW_RESUMED")) >= 2*rounds and len(rows("APK_OVERVIEW_STOPPED")) == 2*rounds + 1,
              "Missing pause/resume")
        if package.get("pair_recents"):
            cards = rows("APK_PAIR_CARD")
            check([r["lane"] for r in cards] == ["1"] + ["0", "1"] * rounds
                  and all(r["visible"] in ("0", "1") for r in cards), "Missing task card")
            if package.get("pair_demo"):
                check(all(r["visible"] == "1" for r in cards), "Missing task preview")
            page = r"message=PREVIEW_RECENT_PAGE peer=1\n.*?message=PREVIEW_OVERVIEW_FRAME seq=\d+\n"
            check(text.count("message=PREVIEW_RECENT_PAGE peer=") == 1
                  and re.search(r"APK_PAIR_SWITCH from=0 to=1\n.*?APK_PAIR_PARKED lane=1\n.*?"
                                r"message=PREVIEW_OVERVIEW_FRAME seq=\d+\n.*?" + page +
                                r".*?APK_PAIR_SWITCH from=1 to=0\n", text, re.S), "Missing carousel switch")
        if package.get("pair_clipboard"):
            transfer_proof(text, package.get("pair_send", False))
            if package.get("pair_send"):
                send_proof(text)
                if package.get("pair_files"):
                    file_proof(text)
        elif package.get("pair_demo"):
            check("message=Displayed count=1\n" in text and " events=6\n" in text, "Missing app interaction")
    binder = parse_marker(text, "LINUX_BINDER_OK")
    check(binder and binder["opened"] == binder["closed"] and int(binder["opened"]) > 0
          and all(binder[k] == "0" for k in ("connections", "transactions", "buffers", "nodes",
                                             "references", "call_frames", "pending_fds")), "Live Binder state")
    threads = parse_marker(text, "LINUX_THREADS_OK")
    check(threads and threads["live"] == threads["waiting"] == "0"
          and int(threads["created"]) > 0 and threads["created"] == threads["reaped"], "Live threads")
    result = parse_marker(text, "BIONIC_DYNAMIC_RUNTIME_OK")
    expected = dict(native_processes=10, native_reaped=10, native_killed=4, native_exits=6, remaining_processes=1,
                    native_handles=0, live_anonymous_pages=0, live_anonymous_tables=0, live_file_descriptions=0)
    check(result and all(result[k] == str(v) for k, v in expected.items()), "Guest teardown failed")
    return len(rows("APK_PAIR_SWITCH"))


def send_proof(text):
    markers = ("message=Displayed count=43", "message=PREVIEW_SHARE_TARGET_AVAILABLE",
               "message=PREVIEW_SHARE_FRAME state=ready", "APK_PAIR_SEND from=1 to=0",
               "APK_OVERVIEW_PAUSED", "APK_OVERVIEW_STOPPED", "APK_PAIR_SWITCH from=1 to=0",
               "APK_PAIR_DELIVER target=org.bndroid.notes", "message=NOTE_SEND_RECEIVED",
               "APK_OVERVIEW_RESUMED", "message=PREVIEW_PARENT_FRAME")
    start = 0
    for marker in markers:
        index = text.find(marker, start)
        check(index >= 0, "Missing Android SEND step " + marker)
        start = index + len(marker)
    for marker in ("APK_PAIR_SEND ", "APK_PAIR_DELIVER ", "message=NOTE_SEND_RECEIVED"):
        check(text.count(marker) == 1, "Repeated Android SEND")


def external_proof(text, package, pid):
    from android_share import control, prefix
    owner, _ = control(text.partition("APK_PAIR_SWITCH ")[0], package["pair_action"])
    facts = package["document"]
    kind = {"image/png": 2, "image/jpeg": 4, "image/webp": 8}[facts["mime"]]
    size = facts["size"]
    check(owner == pid and package["peer"]["package"] == "org.bndroid.notes", "Unexpected sharing apps")
    start = 0
    for marker in (prefix(pid).replace("SHARE_", "DOCUMENT_") + "OPEN mode=r sha256=" + facts["sha256"],
                   prefix(pid) + f"FILE_READY kind={kind}", prefix(pid) + "FRAME state=ready ",
                   f"APK_PAIR_FILE from=0 to=1 kind={kind} bytes={size}\n", "APK_OVERVIEW_PAUSED ",
                   "APK_OVERVIEW_STOPPED ", "APK_PAIR_SWITCH from=0 to=1\n",
                   f"APK_PAIR_INBOX target=org.bndroid.notes kind={kind} generation=1\n",
                   "message=NOTE_INBOX_DIGEST sha256=" + facts["sha256"] + "\n",
                   f"message=NOTE_INBOX_CHECK size={size} previous=0\n", "message=NOTE_IMAGE_RECEIVED ",
                   "APK_PAIR_SWITCH from=1 to=0\n"):
        at = text.find(marker, start)
        check(at >= 0, "Missing external image delivery step " + marker.split(" sha256=")[0])
        start = at + len(marker)
    check(text.count("APK_PAIR_INBOX ") == text.count("APK_PAIR_FILE ") == 1, "Repeated delivery")


def file_proof(text):
    """Both read-only deliveries must follow the actual sender's stop."""
    cursor = text.find("message=NOTE_SEND_RECEIVED")
    check(cursor >= 0, "Missing text handoff")
    for number in (1, 2):
        marker = (rf"message=Displayed count={43 + number}\n.*?"
                  r"message=PREVIEW_SHARE_OPEN chooser=1 kind=stream\n.*?"
                  r"message=PREVIEW_SHARE_FILE_READY kind=2\n.*?message=PREVIEW_SHARE_FRAME state=ready .*?"
                  r"^APK_PAIR_FILE from=1 to=0 kind=2 bytes=(\d+)\n.*?"
                  r"^APK_OVERVIEW_PAUSED .*?^APK_OVERVIEW_STOPPED .*?^APK_PAIR_SWITCH from=1 to=0\n.*?"
                  rf"^APK_PAIR_INBOX target=org\.bndroid\.notes kind=2 generation={number}\n.*?"
                  rf"message=NOTE_INBOX_CHECK size=(\d+) previous={number - 1}\n.*?"
                  r"message=NOTE_IMAGE_RECEIVED width=1200 height=540\n")
        match = re.search(marker, text[cursor:], re.S | re.M)
        check(match and 0 < int(match[1]) <= 6 * 1024 * 1024 and match[1] == match[2],
              "Missing or mismatched read-only attachment")
        cursor += match.end()
    for marker in ("APK_PAIR_FILE ", "APK_PAIR_INBOX ", "message=NOTE_INBOX_CHECK ", "message=NOTE_IMAGE_RECEIVED "):
        check(text.count(marker) == 2, "Unexpected attachment count")
    check("message=NOTE_IMAGE_CLOSED\n" in text[cursor:], "Missing attachment dismissal")


def file_screens(images):
    def region(name, left, top, width, height):
        return b"".join(images[name][y*2160+left*3:y*2160+(left+width)*3] for y in range(top, top+height))

    for name in ("picture", "replacement", "closed"):
        check(region(name, 78, 330, 155, 46) == region("send-reference", 78, 330, 155, 46)
              and region(name, 77, 401, 89, 43) == region("send-reference", 77, 401, 89, 43),
              "Image delivery changed draft text")
    # The illustrated sky must remain unchanged, the number must change.
    sky = region("picture", 408, 960, 222, 195)
    digits = region("picture", 106, 1010, 174, 110)
    check(len(set(sky)) > 75 and sky == region("replacement", 408, 960, 222, 195)
          and digits != region("replacement", 106, 1010, 174, 110)
          and sky != region("closed", 408, 960, 222, 195) == region("send-reference", 408, 960, 222, 195),
          "Missing, stale or undismissed image preview")


def transfer_proof(text, shared=False):
    # Both callback delivery and visible changes must follow the handoff.
    markers = ("APK_KEY_FRAME", "APK_PAIR_SWITCH from=0 to=1", "message=COUNTER_CLIP_CHANGED",
               "message=Displayed count=41", "message=COUNTER_CLIP_PASTED",
               "message=Displayed count=42", "message=COUNTER_CLIP_COPIED",
               "APK_PAIR_SWITCH from=1 to=0", "message=PREVIEW_PARENT_FRAME")
    offset = 0
    for marker in markers:
        at = text.find(marker, offset)
        check(at >= 0, "Missing clipboard step " + marker)
        offset = at + len(marker)
    check("APK_CLIP_REFRESH_FAILED" not in text and text.count("message=COUNTER_CLIP_CHANGED\n") == 2,
          "Clipboard listener did not receive both changes")
    check([int(n) for n in re.findall(r"^APK_KEY_FRAME seq=\d+ events=(\d+)$", text, re.M)]
          == list(range(1, 20 if shared else 16)), "Unexpected editor keystrokes")


def transfer_screens(images):
    # Exclude caret positions. A separately typed reference must yield the same digits.
    def body(name, left, right):
        return b"".join(images[name][y*2160+left*3:y*2160+right*3] for y in range(330, 377))
    draft = body("primary", 84, 153)
    digits = body("pasted", 191, 229)
    check(all(body(n, 84, 153) == draft for n in ("restored", "pasted", "undo", "reference"))
          and body("source", 84, 153) != draft
          and digits == body("reference", 191, 229) != body("restored", 191, 229) == body("undo", 191, 229),
          "Cross-app paste did not match the reference editor")
    check(images["received"][2160*300:2160*700] != images["second"][2160*300:2160*700],
          "Counter did not change after paste")


def send_screens(images):
    # The first caret occupies x=230..233. The second moves from x=123
    # to x=167 after the paste. Compare only the separate glyph runs.
    def line(name, y, left, right):
        return b"".join(images[name][r*2160+left*3:r*2160+right*3] for r in range(y, y + 39))
    draft = line("pasted", 337, 77, 230)
    check(all(line(n, 337, 77, 230) == draft for n in ("shared", "separate", "send-reference")),
          "Sharing changed the original line")
    received = line("shared", 404, 76, 122)
    check(received != line("reference", 404, 76, 122)
          and received == line("separate", 404, 76, 122) == line("send-reference", 404, 76, 122),
          "Missing or changed second line")
    check(line("shared", 404, 127, 166) != line("separate", 404, 127, 166)
          == line("send-reference", 404, 127, 166), "Sharing overwrote the clipboard")


def recents_screens(images, demo):
    def crop(name, left, top, width, height):
        return b"".join(images[name][y*2160+left*3:y*2160+(left+width)*3] for y in range(top, top+height))

    # The same card travels exactly 502 px. Verify clipped and centred
    # graphics in both directions, independent of wallpaper and locale.
    check(crop("overview", 630, 360, 90, 914) == crop("other-card", 128, 360, 90, 914)
          and crop("overview", 502, 360, 90, 914) == crop("other-card", 0, 360, 90, 914)
          and crop("overview", 136, 209, 450, 70) != crop("other-card", 136, 209, 450, 70),
          "Card or icon did not travel with the gesture")
    if not demo:
        return
    # Compare a sparse sample away from the insertion point. The software
    # filter averages neighbouring colours, so compare flat runs only.
    for screen, preview in (("primary", "other-card"), ("second", "overview")):
        colors = set()
        hits = total = 0
        for y in range(64, 940, 7):
            for x in range(38, 430, 5):
                left, top = int((x + .5) / .65), int((y + .5) / .65)
                area = crop(screen, left-1, top-1, 3, 3)
                if area != area[:3] * 9:
                    continue
                colors.add(area[:3])
                total += 1
                hits += area[:3] == crop(preview, 126+x, 301+y, 1, 1)
        check(total > 1500 and len(colors) > 3 and hits >= total * .97,
              "Stale or hidden preview of " + screen)


def review(folder, capture):
    from android_preview import capture_pixels
    summary = json.loads((folder / "summary.json").read_text())
    package = json.loads((folder / "rootfs.json").read_text())["package"]
    verify_files(folder, package)
    check(summary["disk_unchanged"] and summary["status"] == "framework-pair-passed"
          and capture == (package["screen"] == "capture"), "Unexpected pair summary")
    switches = proof((folder / "serial.log").read_text(errors="replace"), package, capture)
    check(switches == summary["switches"], "Switch count")
    if capture:
        images = {}
        names = tuple(n for n in FRAMES if n != "home" or not package.get("pair_action"))
        if package.get("pair_clipboard"):
            names += TRANSFER_FRAMES
        if package.get("pair_action"):
            names += ("file-chooser",)
        if package.get("pair_recents"):
            names += ("overview", "other-card")
        if package.get("pair_quick"):
            names += ("quick-other", "quick-back")
        if package.get("pair_send"):
            names += SEND_FRAMES
        if package.get("pair_files"):
            names += FILE_FRAMES
        for name in names:
            path = folder / (name + ".png")
            check(digest(path.read_bytes()) == summary["screenshots"][path.name], "Screenshot digest")
            images[name] = capture_pixels(path)
        overlay = images["file-chooser" if package.get("pair_action") else "home"]
        check(images["primary"] != images["second"] and images["primary"] != overlay
              and images["second"] != images["second-home"], "Missing app screens")
        if package.get("pair_recents"):
            recents_screens(images, package.get("pair_demo"))
        if package.get("pair_demo"):
            # Ignore status, clock and a blinking caret. Compare the editor body.
            original, restored = (images[k][2160*180:2160*880] for k in ("primary", "restored"))
            check(sum(x != y for x, y in zip(original, restored)) < 1200, "Editor contents changed")
        if package.get("pair_clipboard"):
            transfer_screens(images)
            if package.get("pair_quick"):
                check(sum(a != b for a, b in zip(images["quick-back"][2160*250:2160*610],
                                                 images["restored"][2160*250:2160*610])) < 1200,
                      "Quick switch lost the draft")
                check(images["quick-other"][2160*305:2160*655] == images["second"][2160*305:2160*655],
                      "Quick switch lost the count")
        if package.get("pair_send"):
            send_screens(images)
        if package.get("pair_files"):
            file_screens(images)
    return switches


def supervise(folder, command, package, kernel, timeout, original_hash, temp):
    from android_home import HOME
    from android_preview import png, ppm_pixels
    from mobile_ui_qmp import Qmp, drag, key_press, screenshot, tap

    peer = package["peer"]
    check(kernel and digest(record(peer)) == peer["boot_identity_sha256"], "Invalid peer identity")
    identity, entropy, socket = temp / "peer", temp / "entropy", temp / "qmp.sock"
    identity.write_bytes(record(peer))
    entropy.write_bytes(os.urandom(65536))
    command += ["-fw_cfg", f"name=opt/bndroid/peer-identity,file={identity}",
                "-fw_cfg", f"name=opt/bndroid/entropy,file={entropy}"]
    capture = package["screen"] == "capture"
    if capture:
        command += ["-qmp", f"unix:{socket},server=on,wait=off"]
    log = folder / "serial.log"
    qmp = None
    started = time.monotonic()
    deadline = started + timeout
    summary = dict(status="framework-pair-failed", kernel_sha256=kernel, mode="framework-pair",
                   full_android_apps=False, screenshots={}, disk_unchanged=False, switches=0)

    shown = set()

    def read():
        text = log.read_text(errors="replace") if log.exists() else ""
        for i, app in enumerate((package, peer), 1):
            for marker, message in (("APK_REGISTERED", "已注册"), ("APK_BOUND", "已绑定"),
                                    ("APK_ACTIVITY_STARTED", "已启动")):
                if (i, marker) not in shown and re.search(
                        rf"^{marker} pid=\d+ [^\n]*\buid={app['uid']} [^\n]*\n", text, re.M):
                    shown.add((i, marker))
                    print(f"应用 {i} · {app['package']} · {message}", flush=True)
        return text

    def wait(pattern, start=0, limit=480):
        until = min(deadline, time.monotonic() + limit)
        while time.monotonic() < until:
            text = read()
            check(process.poll() is None and not any(m in text for m in FAIL), "Guest stopped during " + pattern)
            match = re.search(pattern, text[start:], re.M | re.S)
            if match:
                return match
            if "BIONIC_DYNAMIC_RUNTIME_OK " in text:
                break
            time.sleep(0.1)
        raise ValueError("Missing guest acknowledgement for " + pattern)

    def grab(name):
        path = temp / "display.ppm"
        screenshot(qmp, str(path))
        pixels = ppm_pixels(path)
        path.unlink()
        check(pixels != pixels[:3] * (720 * 1600), "Blank display")
        data = png(pixels)
        filename = name + ".png"
        (folder / filename).write_bytes(data)
        summary["screenshots"][filename] = digest(data)
        print("APK_PAIR_CAPTURE " + name, flush=True)

    key_count = 0

    def editor(*keys):
        nonlocal key_count
        for key in keys:
            start = len(read())
            key_press(qmp, key)
            key_count += 1
            wait(rf"^APK_KEY_FRAME seq=\d+ events={key_count}\n", start, 20)

    def button(name, marker):
        hit = wait(rf"message=PREVIEW_CONTROL id={name} x=(\d+) y=(\d+)\n", limit=10)
        start = len(read())
        tap(qmp, *map(int, hit.groups()))
        wait(r"message=" + re.escape(marker) + r"\n", start, 20)
        time.sleep(0.6)

    def switch(lane, frame=None):
        start = len(read())
        drag(qmp, *HOME)
        wait(rf"^APK_PAIR_PARKED lane={lane}\n", start, 35)
        time.sleep(0.45)
        grab(frame or ("second-home" if lane else "home"))
        carousel = lane == 1 and package.get("pair_recents")
        if carousel:
            start = len(read())
            tap(qmp, 440, 1418)
            wait(r"message=PREVIEW_OVERVIEW_FRAME seq=\d+\n", start, 18)
            time.sleep(.4)
            grab("overview")
            start = len(read())
            drag(qmp, 540, 875, 145, 875)
            wait(r"message=PREVIEW_RECENT_PAGE peer=1\n.*?message=PREVIEW_OVERVIEW_FRAME seq=\d+\n",
                 start, 18)
            grab("other-card")
        start = len(read())
        tap(qmp, 360, 775 if carousel else 1070)
        wait(rf"^APK_PAIR_SWITCH from={lane} to={1-lane}\n.*?^APK_OVERVIEW_RESUMED .*?message=PREVIEW_PARENT_FRAME seq=\d+\n",
             start, 35)
        time.sleep(0.6)

    with (folder / "qemu.log").open("wb") as output:
        process = subprocess.Popen(command, stdout=output, stderr=subprocess.STDOUT)
    try:
        if capture:
            wait(r"^APK_PAIR_PARKED lane=1\n")
            wait(r"^APK_FRAME seq=1 touches=0\n.*?^APK_FRAME seq=1 touches=0\n")
            qmp = Qmp(str(socket), timeout=10)
            time.sleep(package.get("settle_seconds", 1))
            if package.get("pair_clipboard"):
                editor("4", "1")
                grab("source")
                editor("ctrl+a", "ctrl+c", "ctrl+a", *"alpine")
            grab("primary")
            if package.get("pair_action"):
                from android_share import control, SAVE
                _, location = control(read(), package["pair_action"])
                start = len(read())
                tap(qmp, *location)
                wait(r"PREVIEW_SHARE_FILE_READY kind=\d+.*?PREVIEW_SHARE_FRAME state=ready", start, 35)
                grab("file-chooser")
                start = len(read())
                tap(qmp, *SAVE["stream"])
                wait(r"APK_PAIR_SWITCH from=0 to=1.*?NOTE_IMAGE_RECEIVED", start, 45)
                time.sleep(1)
            else:
                switch(0)
            if package.get("pair_clipboard"):
                button("paste_count", "COUNTER_CLIP_PASTED")
                grab("received")
                button("increment", "Displayed count=42")
                button("copy_count", "COUNTER_CLIP_COPIED")
            grab("second")
            switch(1)
            grab("restored")
            if package.get("pair_quick"):
                for lane, name, x, end in ((0, "quick-other", 467, 178), (1, "quick-back", 175, 545)):
                    start = len(read())
                    drag(qmp, x, 1578, end, 1572)
                    wait(rf"^APK_PAIR_PARKED lane={lane}\n.*?^APK_PAIR_SWITCH from={lane} to={1-lane}\n"
                         r".*?^APK_OVERVIEW_RESUMED .*?message=PREVIEW_PARENT_FRAME seq=\d+\n", start, 35)
                    time.sleep(.5)
                    grab(name)
            if package.get("pair_clipboard"):
                editor("ctrl+v")
                grab("pasted")
                editor("ctrl+z")
                grab("undo")
                editor("4", "2")
                grab("reference")
            if package.get("pair_send"):
                switch(0, "send-home")
                button("increment", "Displayed count=43")
                start = len(read())
                point = wait(r"message=PREVIEW_CONTROL id=share_count x=(\d+) y=(\d+)\n", limit=10)
                tap(qmp, *map(int, point.groups()))
                wait(r"PREVIEW_SHARE_TARGET_AVAILABLE.*?PREVIEW_SHARE_FRAME state=ready", start, 20)
                grab("chooser")
                start = len(read())
                tap(qmp, 350, 1326)
                wait(r"APK_PAIR_SWITCH from=1 to=0.*?NOTE_SEND_RECEIVED.*?PREVIEW_PARENT_FRAME", start, 35)
                time.sleep(0.65)
                grab("shared")
                editor("ctrl+v")
                grab("separate")
                editor("ctrl+z", "4", "2")
                grab("send-reference")
            if package.get("pair_files"):
                for index, (home, sheet, result) in enumerate((FILE_FRAMES[:3], FILE_FRAMES[3:6])):
                    switch(0, home)
                    button("increment", f"Displayed count={44+index}")
                    point = wait(r"message=PREVIEW_CONTROL id=share_card x=(\d+) y=(\d+)\n", limit=10)
                    start = len(read())
                    tap(qmp, *map(int, point.groups()))
                    wait(r"PREVIEW_SHARE_FILE_READY kind=2.*?PREVIEW_SHARE_FRAME state=ready", start, 35)
                    grab(sheet)
                    start = len(read())
                    tap(qmp, 350, 1274)
                    wait(r"APK_PAIR_SWITCH from=1 to=0.*?NOTE_IMAGE_RECEIVED", start, 40)
                    time.sleep(1)
                    grab(result)
                start = len(read())
                tap(qmp, 360, 1060)
                wait(r"message=NOTE_IMAGE_CLOSED\n", start, 12)
                time.sleep(0.6)
                grab("closed")
            key_press(qmp, "f12")
        else:
            print("等待应用加载。沿底栏横滑可直接切换，短上滑后横滑浏览后台卡片，长上滑回桌面。F12 关闭两个应用。", flush=True)
        wait(r"^BIONIC_DYNAMIC_RUNTIME_OK [^\n]+\n", limit=timeout)
        summary["switches"] = proof(read(), package, capture)
        summary["disk_unchanged"] = original_hash == digest((folder / "storage.raw").read_bytes())
        check(summary["disk_unchanged"], "Temporary disk changed")
        summary["status"] = "framework-pair-passed"
    except (KeyError, RuntimeError, ValueError, OSError, SystemExit) as error:
        print(f"Paired session failed: {error}", file=sys.stderr)
    finally:
        if qmp:
            qmp.close()
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
    summary["elapsed_seconds"] = round(time.monotonic() - started, 3)
    dest = folder / "summary.json"
    dest.write_text(json.dumps(summary, indent=2) + "\n")
    if summary["status"] == "framework-pair-passed":
        try:
            review(folder, capture)
        except (KeyError, ValueError, OSError) as error:
            print(f"Paired verification failed: {error}", file=sys.stderr)
            summary["status"] = "framework-pair-failed"
            dest.write_text(json.dumps(summary, indent=2) + "\n")
    print(f"ART_RUNTIME_RESULT status={summary['status']} evidence={folder}")
    return int(summary["status"] != "framework-pair-passed")
