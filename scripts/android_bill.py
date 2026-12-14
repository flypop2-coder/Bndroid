"""Build and verify one original four-APK application with isolated feature loaders."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

from android_flow import identity, validate
from android_inspect import inspect_apk

PACKAGE = "org.bndroid.bill"
ENTRY = PACKAGE + ".BillActivity"
CERT = "e7412e1cc0ffbd21000ece5176d00837ce276e42e6b52bed99cb5e62857b77bf"
MODULES = [("amount", "code", ""), ("bill", "code", "amount"), ("bill.config.zh", "config", "bill")]


def plan(digest, version=2, *, locale="zh-CN"):
    unequal, saved, count, equal = {
        "zh-CN": ("1 人付 ¥33.34，2 人付 ¥33.33", "已暂存", "2 人", "3 人平分，合计 ¥100.02"),
        "en-US": ("1 × ¥33.34 + 2 × ¥33.33", "Saved", "2", "3 ways · Total ¥100.02"),
        "ja-JP": ("1 人が ¥33.34、2 人が ¥33.33", "保存済", "2 人", "3 人で均等 · 合計 ¥100.02"),
        "ko-KR": ("1명 ¥33.34, 2명 ¥33.33", "저장됨", "2명", "3명 균등 · 합계 ¥100.02"),
    }[locale]
    steps = [
        ("digit1", "amount", "¥1"),
        ("digit0", "amount", "¥10"),
        ("digit0", "result", "¥50.00"),
        ("more", "shares", unequal),
        ("dot", "amount", "¥100."),
        ("digit0", "amount", "¥100.0"),
        ("digit2", "result", "¥33.34"),
    ]
    if version == 2:
        steps.extend([
            ("save", "save", saved),
            ("clear", "amount", "¥0"),
            ("less", "count", count),
            ("restore", "shares", equal),
        ])
    elif version != 1:
        raise ValueError("未知的分账演示版本。")
    data = dict(package=PACKAGE, component=ENTRY, install_sha256=digest,
                steps=[dict(tap=tap, expect=dict(id=field, sha256=hashlib.sha256(value.encode()).hexdigest()))
                       for tap, field, value in steps])
    validate(data)
    return data


def expected_modules(info):
    return (info.get("package") == PACKAGE and info.get("isolated_splits") is True
            and [(s["name"], s["kind"], s["parent"]) for s in info.get("split_apks", [])] == MODULES)


def draft_proof(text, pid):
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-bill message=BILL_"
    app = [prefix + event for event in (
        "PROVIDER_OK split=amount", "MODULES_OK loaders=3 isolated=1 asset=1",
        "SERVICE_OK split=bill", "RECEIVER_OK split=amount", "SAVED_OK notified=1",
        "RESTORED_OK amount=1 people=1")]
    service = ["APK_SERVICE_CREATE slot=0 name=org.bndroid.bill.DraftService",
               "APK_SERVICE_START slot=0 id=1", "APK_SERVICE_DONE slot=0 kind=0 id=0 result=0",
               "APK_SERVICE_STOP slot=0 id=1", "APK_SERVICE_DONE slot=0 kind=1 id=1 result=2",
               "APK_SERVICE_DONE slot=0 kind=2 id=0 result=0"]
    updates = ["APK_CONTENT_REGISTER descendants=0", "APK_MANIFEST_RECEIVER scheduled=1",
               "APK_BROADCAST_SEND scoped=0 delivered=1", "APK_CONTENT_NOTIFY uris=1 delivered=1",
               "APK_CONTENT_UNREGISTER removed=1"]
    lines = text.splitlines()
    # Service teardown and the asynchronous receiver have independent callbacks.
    # Check each stream separately, then require causal ordering at the UI.
    if ([line for line in lines if "tag=bndroid-bill message=BILL_" in line] != app
            or [line for line in lines if line.startswith(("APK_SERVICE_", "APK_BINDING_"))] != service
            or [line for line in lines if line.startswith(("APK_CONTENT_", "APK_MANIFEST_", "APK_BROADCAST_"))] != updates):
        return False
    provider = f"APK_PROVIDERS_READY pid={int(pid) & 0xffffffff} uid=10000 seq=1 count=1"
    flow = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_FLOW step="
    events = ["APK_BIND_SENT ", app[0], provider, "APK_BOUND ", "APK_ACTIVITY_SENT ", app[1], updates[0],
              "APK_FRAME seq=1 ", flow + "7 ", service[0], app[2], updates[1], app[3], updates[3], app[4],
              flow + "10 ", app[5], flow + "11 ", "APK_ACTIVITY_PAUSED ", updates[-1], "APK_SCREEN_CLOSED "]
    positions = [text.find(event) for event in events]
    return (all(0 <= a < b for a, b in zip(positions, positions[1:]))
            and text.find(service[-1]) < text.find("APK_ACTIVITY_PAUSED "))


def verify(row, summary, text):
    entry = r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime message=Calling main entry android\.app\.ActivityThread *$"
    pids = re.findall(entry, text, re.MULTILINE)
    marker = " buffer=0 priority=4 tag=bndroid-bill message=BILL_MODULES_OK loaders=3 isolated=1 asset=1"
    lines = [line for line in text.splitlines() if "tag=bndroid-bill message=BILL_MODULES_OK" in line]
    if (not expected_modules(row) or row["component"] != ENTRY or summary["package"]["signer_sha256"] != CERT
            or row["flow_sha256"] != identity(plan(row["install_sha256"], row["version"],
                                                       locale=row.get("locale") or "zh-CN")) or len(pids) != 1
            or lines != ["ANDROID_LOG pid=" + pids[0] + marker]
            or not 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(lines[0]) < text.find("APK_FRAME seq=1 ")):
        raise ValueError("分账演示的签名、模块加载、资源或分账结果不匹配。")
    if row["version"] == 2:
        if not draft_proof(text, pids[0]):
            raise ValueError("分账暂存与取回缺少完整的服务、广播或内容提供程序记录。")
        row["checks"].extend(["feature-service", "feature-receiver", "feature-provider", "draft-restore"])


def launch(root, env, capture, run, *, expanded=False):
    with tempfile.TemporaryDirectory(prefix="bndroid-bill-") as work:
        build = root / "fixtures/art-runtime/build-app.sh"
        subprocess.run(["bash", build, "--bill-expanded" if expanded else "--bill"], check=True, timeout=180,
                       env=dict(env, BNDROID_ART_PROBE_DIR=work))
        folder = Path(work) / "packages"
        # Exercise the same single-device container path exposed by the launcher.
        package_set = Path(work) / "bill.apks"
        method = zipfile.ZIP_STORED if expanded else zipfile.ZIP_DEFLATED
        with zipfile.ZipFile(package_set, "w", method) as archive:
            for path in sorted(folder.glob("*.apk")):
                name = "base-master.apk" if path.name == "base.apk" else path.name
                archive.write(path, "splits/" + name)
        env = dict(env, BNDROID_ANDROID_LOCALE=env.get("BNDROID_ANDROID_LOCALE", "zh-CN"))
        info = inspect_apk(package_set, env)
        if (not expected_modules(info) or info["version"] != 2 or info["issues"] or info["signers"] != [CERT]
                or info["default"] != ENTRY or info["dex"] != 3):
            raise ValueError("分账演示缺少入口、计算模块或界面资源。")
        env = dict(env, BNDROID_APK_SHA256=info["apk_sha256"], BNDROID_APK_SET_SHA256=info["install_sha256"])
        if capture:
            env["BNDROID_APK_FLOW"] = json.dumps(plan(info["install_sha256"], locale=env["BNDROID_ANDROID_LOCALE"]), separators=(",", ":"))
        return run("bill", env, capture, package_set, ENTRY)
