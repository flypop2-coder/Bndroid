"""Disposable, opt-in Android contacts demo and checks for its standard ContentResolver operations."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile

from android_flow import identity, validate
from android_inspect import inspect_apk

PACKAGE = "org.bndroid.address"
ENTRY = PACKAGE + ".CardActivity"
CERT = "e7412e1cc0ffbd21000ece5176d00837ce276e42e6b52bed99cb5e62857b77bf"
STEPS = (
    ("rename", "editor", "林夏"), ("add", "person", "林夏"),
    ("rename", "editor", "林小夏"), ("add", "person", "林小夏"),
    ("star", "status", "已收藏"), ("find", "status", "已读回名片"),
    ("remove", "status", "要删除这张名片吗？"), ("cancel", "status", "已保留名片"),
    ("remove", "status", "要删除这张名片吗？"), ("remove", "status", "已删除"),
)


def plan(digest):
    data = dict(package=PACKAGE, component=ENTRY, install_sha256=digest,
                steps=[dict(tap=tap, expect=dict(id=field, sha256=hashlib.sha256(value.encode()).hexdigest()))
                       for tap, field, value in STEPS])
    validate(data)
    return data


def proof(text, pid):
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-address message=ADDRESS_"
    preview = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
    flow = preview + "FLOW step="
    ready = preview + "CONTACTS_READY grants=7 initial=0"
    events = [prefix + "READY empty=1 rollback=1 permissions=1 accounts=0",
              prefix + "COMMIT event=insert", prefix + "COMMIT event=update", prefix + "COMMIT event=star",
              prefix + "SEARCH match=1 fields=3", prefix + "COMMIT event=delete"]
    notify = "APK_CONTENT_NOTIFY uris=1 delivered=1"
    lines = text.splitlines()
    if ([line for line in lines if "tag=bndroid-address message=ADDRESS_" in line] != events
            or [line for line in lines if line.startswith("APK_CONTENT_NOTIFY ")] != [notify] * 4
            or "APK_CONTENT_UNSUPPORTED " in text):
        return False
    # Cursor observers may additionally register and close for each query.
    order = ["APK_BIND_SENT ", ready, "APK_BOUND ", "APK_ACTIVITY_SENT ", events[0],
             "APK_CONTENT_REGISTER descendants=1", "APK_FRAME seq=1 ", flow + "1 ", notify, events[1],
             flow + "2 ", flow + "3 ", notify, events[2], flow + "4 ", notify, events[3],
             flow + "5 ", events[4], flow + "6 ", flow + "9 ", notify, events[5], flow + "10 ",
             "APK_ACTIVITY_PAUSED ", "APK_CONTENT_UNREGISTER removed=1", "APK_SCREEN_CLOSED "]
    at = -1
    for marker in order:
        at = text.find(marker, at + 1)
        if at < 0:
            return False
    return True


def verify(row, summary, text):
    pids = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime "
                      r"message=Calling main entry android\.app\.ActivityThread *$", text, re.M)
    if (row["component"] != ENTRY or row["version"] != 1 or summary["package"]["signer_sha256"] != CERT
            or row["flow_sha256"] != identity(plan(row["install_sha256"])) or len(pids) != 1
            or not proof(text, pids[0])):
        raise ValueError("缺少临时名片的签名、操作、读写或回滚记录。")
    row["checks"].extend(["batch-rollback", "contacts-edit", "contacts-search", "contacts-delete"])


def launch(root, env, capture, run):
    with tempfile.TemporaryDirectory(prefix="bndroid-address-") as work:
        build = root / "fixtures/art-runtime/build-app.sh"
        subprocess.run(["bash", build, "--address"], check=True, timeout=120,
                       env=dict(env, BNDROID_ART_PROBE_DIR=work))
        source = Path(work) / "address.apk"
        env = dict(env, BNDROID_ANDROID_LOCALE="zh-CN", BNDROID_APK_TEMPORARY_CONTACTS="1")
        info = inspect_apk(source, env)
        if (info["package"] != PACKAGE or info["version"] != 1 or info["issues"]
                or info["default"] != ENTRY or info["signers"] != [CERT]):
            raise ValueError("临时名片安装包不符合要求。")
        env.update(BNDROID_APK_SHA256=info["apk_sha256"], BNDROID_APK_SET_SHA256=info["install_sha256"])
        if capture:
            env["BNDROID_APK_FLOW"] = json.dumps(plan(info["install_sha256"]), separators=(",", ":"))
        return run("address", env, capture, source, ENTRY)
