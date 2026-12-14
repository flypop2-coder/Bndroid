"""Build a complete, offline XAPK including two original picture expansions."""
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import zipfile

from android_album import SAMPLES, SAMPLE_HASHES
from android_bill import CERT
from android_expansion import BASE
from android_inspect import inspect_apk

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = "org.bndroid.expansion"
ENTRY = PACKAGE + ".Postcards"
FILES = [f"{role}.{version}.{PACKAGE}.obb" for role, version in (("main", 2), ("patch", 3))]


def build(folder, locale, env):
    target = ROOT / "fixtures/art-runtime"
    subprocess.run(["bash", target/"build-app.sh", "--expansion"], check=True, timeout=180,
                   env=dict(env, BNDROID_ART_PROBE_DIR=str(folder)))
    archive = folder / "Postcards.xapk"
    records = []
    with zipfile.ZipFile(archive, "x") as outer:
        outer.writestr("base.apk", (folder / "expansion.apk").read_bytes())
        for source, name, digest in zip(SAMPLES, FILES, SAMPLE_HASHES):
            data = source.read_bytes()
            if sha256(data).hexdigest() != digest:
                raise ValueError("示例壁纸的摘要与明信片应用不符。")
            outer.writestr(BASE + PACKAGE + "/" + name, data)
            records.append(dict(name=name, size=len(data), sha256=digest))
    info = inspect_apk(archive, env)
    if (info["default"] != ENTRY or info["signers"] != [CERT] or info.get("expansions") != records
            or info["package"] != PACKAGE or info["version"] != 3):
        raise ValueError("明信片示例签名、入口或扩展文件不符。")
    language = {"en-US":"", "zh-CN":"-zh", "ja-JP":"-ja", "ko-KR":"-ko"}[locale]
    source = target / "expansion/res" / ("values" + language) / "strings.xml"
    strings = {child.attrib["name"]:child.text for child in ET.parse(source).getroot()}
    plan = dict(package=PACKAGE, component=ENTRY, install_sha256=info["install_sha256"],
                steps=[dict(tap=button, expect=dict(id="title", text=strings[title])) for button, title in
                       [("coast_button","coast_title"), ("lake_button","alpine_title")]])
    flow = folder / "postcards.json"
    flow.write_text(json.dumps(plan), encoding="utf-8")
    return archive, flow, records


def compare(folder, sdk):
    from android_device_ui import screenshot_rgb
    names = ("activity", "step-01", "step-02") if sdk else ("activity", "step_01", "step_02")
    images = [screenshot_rgb((folder / (name + ".png")).read_bytes()) for name in names]
    if any(len(frame) != 720*1600*3 for frame in images):
        raise ValueError("明信片画面尺寸不符。")
    # Ignore buttons, status, titles and date. The same artwork must return.
    changed = restored = 0
    for y in range(280, 1040, 20):
        for x in range(50, 670, 20):
            j = (y*720+x)*3
            first, coast, lake = [frame[j:j+3] for frame in images]
            changed += max(abs(a-b) for a, b in zip(first, coast)) > 32
            restored += max(abs(a-b) for a, b in zip(first, lake)) <= 5
    if changed < 500 or restored < 1100:
        raise ValueError("未核实明信片的切换与恢复。")


def launch(locale, sdk, capture):
    import android_demo
    from android_device import run
    locale = locale or "zh-CN"
    print("正在本机生成明信片 XAPK。点击图片或下方选项可以切换风景。", flush=True)
    with tempfile.TemporaryDirectory(prefix="bndroid-postcards-") as work:
        package, plan, records = build(Path(work), locale, android_demo.environment())
        options = dict(locale=locale, capture=capture, flow=plan if capture else None)
        if sdk:
            folder = run(package, keyboard=True, **options)
        else:
            folder = android_demo.launch("apk", apk=package, **options)
        if not capture:
            return
        if sdk:
            result = json.loads((folder/"session.json").read_text())
            app = next((a for a in result["apps"] if a["package"] == PACKAGE), {})
            if result["status"] != "ok" or app.get("expansions") != records or result.get("steps") != 2:
                raise ValueError("SDK 明信片校验不完整。")
        else:
            result = android_demo.inspect(folder)
            text = (folder / "serial.log").read_text(errors="replace")
            if (result.get("expansions") != records or not {"flow", "expansions"} <= set(result["checks"])
                    or "tag=Postcards message=POSTCARDS_READ count=2 readonly=1" not in text):
                raise ValueError("自研内核明信片校验不完整。")
        compare(folder, sdk)
        print(f"POSTCARDS_OK runtime={'sdk' if sdk else 'androidbox'} expansions=2 frames=3 evidence={folder}")
