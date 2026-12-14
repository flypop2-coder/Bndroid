"""Run a version-pinned native PDF viewer on a two-page local document."""
from pathlib import Path
import re
import time

ROOT = Path(__file__).resolve().parents[1]
SAMPLE = ROOT / "output/pdf/field-notes.pdf"
APK = ROOT / ".bndroid/demos/com.artifex.mupdf.mini.app_270.apk"
PACKAGE = "com.artifex.mupdf.mini.app"
ACTIVITY = "com.artifex.mupdf.mini.DocumentActivity"
DIGEST = "1a8a97cc9c8e8647b60d8c0f22eb3693d2d494a8982cc881e6fbef5b45830d6a"
SIGNER = "a886f9238d09334766adb32d161fe7ad42ae5786a34b8de6a48ea28ffa973b6e"
PDF = "e687ceae30324b279a36224936f07c8e238d130c8daa6801bab82435e21e548d"
STEPS = (("cove", 636, 2), ("lake", 84, 1))


def inputs():
    if not APK.is_file():
        raise ValueError("请将 F-Droid 的 MuPDF mini 1.28.5a（270）保存为 " + str(APK))
    if not SAMPLE.is_file():
        raise ValueError("缺少两页示例文档 " + str(SAMPLE))
    return APK, SAMPLE


def verify(name, digest, signers, document):
    if name != PACKAGE or digest != DIGEST or list(signers) != [SIGNER]:
        raise ValueError("阅读演示需要 F-Droid 签名的 MuPDF mini 1.28.5a（270）。")
    if (not isinstance(document, dict) or document.get("sha256") != PDF
            or document.get("mime") != "application/pdf"):
        raise ValueError("阅读演示仅支持仓库内的两页示例 PDF。")


def verify_session(package):
    verify(package.get("package"), package.get("sha256"), [package.get("signer_sha256")], package.get("document"))
    if (package.get("launcher") != ACTIVITY or package.get("reader_demo") is not True
            or not isinstance(package.get("entry_intent"), dict) or package["entry_intent"].get("kind") != "view"
            or package.get("native") != "true" or package.get("screen") != "capture"
            or any(k in package for k in ("split_apks", "peer", "tcp", "app_files", "flow", "picker",
                                          "temporary_contacts", "media_grants", "share_out", "home_check"))):
        raise ValueError("Unexpected reader Activity or input")


# Device renders the 360 x 650 pt page at 2 px/pt. Inspect flat regions of
# sky, sun/moon, water and paper, then require distinct title and body ink.
PATCHES = {
    1: [(98, 440, (40, 63, 124)), (232, 558, (254, 241, 202)),
        (516, 906, (102, 138, 193)), (520, 1268, (242, 245, 252))],
    2: [(98, 440, (255, 204, 163)), (476, 572, (248, 97, 64)),
        (164, 772, (17, 136, 153)), (520, 1268, (255, 245, 230))],
}


def matches(data, page):
    from android_album import colors_match
    if len(data) != 720*1600*3 or not colors_match(data, PATCHES[page]):
        return False
    for top, bottom, threshold in ((265, 364, 3800), (1110, 1260, 2200)):
        if sum(v < 95 for v in data[top*2160:bottom*2160:3]) < threshold:
            return False
    return True


def play(qmp, read, grab, first, deadline):
    from mobile_ui_qmp import tap

    def wait_page(name, page, count, start, data=None):
        until = min(deadline, time.monotonic() + 24)
        while time.monotonic() < until:
            segment = read()[start:]
            if re.search(r"PREVIEW_EXCEPTION|FATAL EXCEPTION|APK_SESSION_FAILED|kernel panic:", segment):
                break
            if re.search(rf"^APK_FRAME seq=\d+ touches={count}$", segment, re.M):
                if data is None:
                    data = grab(name)
                if matches(data, page):
                    time.sleep(.4)
                    if matches(grab(name), page):
                        return
                data = None
            time.sleep(.4)
        grab("reader-interrupted")
        raise RuntimeError(f"MuPDF did not display page {page}")

    wait_page("activity", 1, 0, 0, first)
    for count, (name, x, page) in enumerate(STEPS, 1):
        start = len(read())
        tap(qmp, x, 814)
        wait_page(name, page, count, start)


def review(folder, text, package):
    from android_preview import capture_pixels
    verify_session(package)
    load = re.escape(f"Load /data/app/{PACKAGE}/lib/arm64/libmupdf_java.so ")
    if not re.search(r"tag=nativeloader message=" + load + r"[^\n]*: ok$", text, re.M):
        raise ValueError("Missing native PDF renderer")
    if "message=PREVIEW_DOCUMENT_OPEN mode=r sha256=" + PDF + "\n" not in text:
        raise ValueError("Missing PDF open")
    events = [r"^APK_FRAME seq=\d+ touches=0$"]
    for count, (_, x, _) in enumerate(STEPS, 1):
        events.extend((rf"^APK_POINTER action=0 x={x} y=814$", rf"^APK_POINTER action=1 x={x} y=814$",
                       rf"^APK_FRAME seq=\d+ touches={count}$"))
    events.append(r"^APK_SCREEN_CLOSED pid=\d+ app_pid=\d+ frames=\d+ touches=2$")
    start = 0
    for pattern in events:
        event = re.compile(pattern, re.M).search(text, start)
        if not event:
            raise ValueError("Missing PDF navigation event " + pattern)
        start = event.end()
    for name, _, page in (("activity", 0, 1), *STEPS):
        if not matches(capture_pixels(folder / (name + ".png")), page):
            raise ValueError("Unexpected page in " + name)
    return {name + ".png" for name, _, _ in STEPS}


def sdk_play(device, folder, report):
    """Use the same page checks on SDK framebuffer captures and QEMU scanout."""
    from android_device_ui import current, screen, screenshot_rgb

    def check(name, page):
        shot = report["screens"][name]
        if (shot["focus"] != PACKAGE + "/" + ACTIVITY or shot["width"] != 720
                or not matches(screenshot_rgb((folder / (name + ".png")).read_bytes()), page)):
            raise ValueError(f"未在 MuPDF mini 看到第 {page} 页完整图文。")

    check("opened", 1)
    for name, x, page in STEPS:
        if current(device) != (PACKAGE, ACTIVITY):
            raise ValueError("MuPDF 已离开前台，取消翻页。")
        device.shell("input", "tap", x, 814)
        time.sleep(1.3)
        screen(device, folder, report, name, PACKAGE)
        check(name, page)
    report["checks"] += ["pdf-render", "pdf-pages"]
