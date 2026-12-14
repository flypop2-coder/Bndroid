"""One-command phone demo. No downloads, accounts or shared host folders."""
import json
from pathlib import Path
import subprocess

import android_album
import android_bill
import android_documents
import android_reader
from android_avd import clean_environment
from android_device_apps import ROOT, prepare

CALC_APK = ROOT / ".bndroid/demos/OpenCalc.v3.2.1.apk"
CALC_FLOW = ROOT / "fixtures/art-runtime/opencalc.json"
CALC_CERT = "21050fd6d36798d9758b6ca5202aeb50a5bbbdc756141d94e36f6c8c168c0959"


def samples():
    calculator = json.loads(CALC_FLOW.read_text())
    return (
        (CALC_APK, calculator["package"], calculator["install_sha256"], CALC_CERT),
        (android_documents.APK, "com.maxistar.textpad", android_documents.DIGEST, android_documents.SIGNER),
        (android_album.APK, "org.fossify.gallery", android_album.DIGEST, android_album.SIGNER),
        (android_reader.APK, android_reader.PACKAGE, android_reader.DIGEST, android_reader.SIGNER),
    )


def verify(apps, chosen):
    if len(apps) != len(chosen)+1:
        raise ValueError("演示应用数量不一致。")
    for app, (path, name, digest, signer) in zip(apps, chosen):
        if (app.name != name or app.signers != [signer] or app.install_sha256 != digest
                or len(app.paths) != 1):
            raise ValueError(f"{path.name} 与指定的演示版本或发布签名不符。可移出该文件或使用 --android。")
    bill = apps[-1]
    if (bill.name != android_bill.PACKAGE or str(bill.version) != "2"
            or len(bill.paths) != 4 or bill.signers != [android_bill.CERT]):
        raise ValueError("分账演示的安装文件不匹配。")


def sample_document(apps, root):
    from android_document import load
    for app in apps:
        if app.name == android_reader.PACKAGE:
            data, facts = load(android_reader.SAMPLE)
            android_reader.verify(app.name, app.install_sha256, app.signers, facts)
            path = root / "field-notes.pdf"
            path.write_bytes(data)
            print("示例 PDF 位于下载目录的 Bndroid 文件夹。", flush=True)
            return [(path, "/sdcard/Download/Bndroid/" + path.name, facts)]
    return []


def prepare_phone(root: Path, sdk, locale):
    chosen = []
    for item in samples():
        path = item[0]
        if path.is_symlink():
            raise ValueError(f"演示文件不能是符号链接  {path.name}")
        if path.exists():
            chosen.append(item)
            print("本地演示 APK  " + path.name, flush=True)
    print("正在构建一起算，并准备两张示例照片。", flush=True)
    work = root / "split-demo"
    work.mkdir(mode=0o700)
    env = dict(clean_environment(), BNDROID_ART_PROBE_DIR=str(work), ANDROID_HOME=str(sdk.root),
               ANDROID_SDK_ROOT=str(sdk.root))
    result = subprocess.run(["bash", ROOT / "fixtures/art-runtime/build-app.sh", "--bill"],
                            env=env, capture_output=True, text=True, timeout=165)
    if result.returncode:
        raise ValueError("无法构建分账演示\n" + result.stderr[-1800:])
    apps = prepare([item[0] for item in chosen] + [work / "packages"], root, sdk.tools, locale)
    # Check the bytes already staged for installation, never a later copy of the input.
    verify(apps, chosen)
    return apps, android_album.SAMPLES
