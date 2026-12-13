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


def plan(digest):
    steps = [
        ("digit1", "amount", "¥1"),
        ("digit0", "amount", "¥10"),
        ("digit0", "result", "¥50.00"),
        ("more", "shares", "1 人付 ¥33.34，2 人付 ¥33.33"),
        ("dot", "amount", "¥100."),
        ("digit0", "amount", "¥100.0"),
        ("digit2", "result", "¥33.34"),
    ]
    data = dict(package=PACKAGE, component=ENTRY, install_sha256=digest,
                steps=[dict(tap=tap, expect=dict(id=field, sha256=hashlib.sha256(value.encode()).hexdigest()))
                       for tap, field, value in steps])
    validate(data)
    return data


def expected_modules(info):
    return (info.get("package") == PACKAGE and info.get("isolated_splits") is True
            and [(s["name"], s["kind"], s["parent"]) for s in info.get("split_apks", [])] == MODULES)


def verify(row, summary, text):
    entry = r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime message=Calling main entry android\.app\.ActivityThread *$"
    pids = re.findall(entry, text, re.MULTILINE)
    marker = " buffer=0 priority=4 tag=bndroid-bill message=BILL_MODULES_OK loaders=3 isolated=1 asset=1"
    lines = [line for line in text.splitlines() if "tag=bndroid-bill message=BILL_MODULES_OK" in line]
    if (not expected_modules(row) or row["component"] != ENTRY or summary["package"]["signer_sha256"] != CERT
            or row["flow_sha256"] != identity(plan(row["install_sha256"])) or len(pids) != 1
            or lines != ["ANDROID_LOG pid=" + pids[0] + marker]
            or not 0 <= text.find("APK_ACTIVITY_SENT ") < text.find(lines[0]) < text.find("APK_FRAME seq=1 ")):
        raise ValueError("分账演示的签名、模块加载、资源或分账结果不匹配。")


def launch(root, env, capture, run):
    with tempfile.TemporaryDirectory(prefix="bndroid-bill-") as work:
        build = root / "fixtures/art-runtime/build-app.sh"
        subprocess.run(["bash", build, "--bill"], check=True, timeout=180,
                       env=dict(env, BNDROID_ART_PROBE_DIR=work))
        folder = Path(work) / "packages"
        # Exercise the same single-device container path exposed by the launcher.
        package_set = Path(work) / "bill.apks"
        with zipfile.ZipFile(package_set, "w", zipfile.ZIP_DEFLATED) as archive:
            for path in sorted(folder.glob("*.apk")):
                name = "base-master.apk" if path.name == "base.apk" else path.name
                archive.write(path, "splits/" + name)
        info = inspect_apk(package_set, env)
        if (not expected_modules(info) or info["issues"] or info["signers"] != [CERT]
                or info["default"] != ENTRY or info["dex"] != 3):
            raise ValueError("分账演示缺少入口、计算模块或界面资源。")
        env = dict(env, BNDROID_APK_SHA256=info["apk_sha256"], BNDROID_APK_SET_SHA256=info["install_sha256"],
                   BNDROID_ANDROID_LOCALE="zh-CN")
        if capture:
            env["BNDROID_APK_FLOW"] = json.dumps(plan(info["install_sha256"]), separators=(",", ":"))
        return run("bill", env, capture, package_set, ENTRY)
