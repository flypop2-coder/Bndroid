"""Optional disposable Android SDK device. Never used as a custom kernel fallback."""
from contextlib import contextmanager
from datetime import datetime, timezone
from html import escape
import json
import math
from pathlib import Path
import re
import signal
import subprocess
import tempfile
import time

from android_avd import SDK, clean_environment, temporary_device
from android_device_apps import HOME, ROOT, build_builtin, component, install, prepare, resolve
from android_device_ui import back_home, capture_issues, notes_check, play, screen, select_home, start, wait_focus
from android_properties import SUPPORTED_LOCALES

RUNS = ROOT / ".bndroid/android-sdk"
OPTIONS = {"android", "apk", "install", "demo", "locale", "settle", "component", "capture", "flow",
           "online", "photo", "picker_file", "bndroid_keyboard", "check_home", "open_file", "mime_type",
           "view", "search", "share_text", "share_out", "landscape", "camera", "camera_poster"}


def validate_options(args):
    if args.demo in ("camera", "video"):
        allowed = {"demo", "android", "locale", "capture", "bndroid_keyboard"}
        if args.demo == "camera":
            allowed |= {"camera", "camera_poster", "share_out"}
            if getattr(args, "share_out", None) is not None and args.capture:
                raise ValueError("分享照片需要手动确认，请省略 --capture。")
        if any(k not in allowed and v is not None and v is not False for k, v in vars(args).items()):
            raise ValueError("相机和视频演示仅使用各自的本地输入与离线设置。")
        return True
    if args.demo == "reader" and args.android:
        allowed = {"android", "demo", "locale", "capture", "bndroid_keyboard"}
        if any(k not in allowed and v is not None and v is not False for k, v in vars(args).items()):
            raise ValueError("--demo reader 使用固定的本地 APK 和 PDF。自选文档请用 --android --apk 和 --open-file。")
        return True
    if args.demo == "phone":
        allowed = {"android", "locale", "demo", "capture", "check_home", "bndroid_keyboard"}
        if any(k not in allowed and v is not None and v is not False for k, v in vars(args).items()):
            raise ValueError("--demo phone 使用固定的本地应用、照片和离线设置。自选 APK 请用 --android。")
        if args.check_home and not args.capture:
            raise ValueError("--check-home 需要 --capture。")
        return True
    if not args.android and args.demo != "android":
        if getattr(args, "camera", False) or getattr(args, "camera_poster", None) is not None:
            raise ValueError("--camera 和 --camera-poster 需要 --android 或 --demo camera。")
        if args.install or args.online or args.bndroid_keyboard or getattr(args, "landscape", False):
            raise ValueError("--install、--online、--landscape 和 --bndroid-keyboard 需要 --android。")
        return False
    for key, value in vars(args).items():
        if key not in OPTIONS and value is not None and value is not False:
            raise ValueError("--android 不支持 --" + key.replace("_", "-"))
    if args.demo not in (None, "android"):
        raise ValueError("--android 与自研内核演示分开运行。")
    if args.check_home and (args.apk or not args.capture):
        raise ValueError("桌面验收需要 --android --check-home --capture。若要同时安装应用，请用 --install。")
    if args.check_home and getattr(args, "landscape", False):
        raise ValueError("--check-home 使用竖屏。横屏应用验收请省略 --check-home。")
    if args.component and not args.apk:
        raise ValueError("指定应用入口时需要同时使用 --apk。")
    if args.settle is not None and (not args.capture or not math.isfinite(args.settle) or not 0 <= args.settle <= 60):
        raise ValueError("--settle 需要 --capture，等待时间为 0 到 60 秒。")
    if args.flow and (not args.apk or not args.capture):
        raise ValueError("--flow 需要 --apk 和 --capture。")
    content = [k for k in ("open_file", "view", "share_text", "search") if getattr(args, k, None) is not None]
    if len(content) > 1 or (content and (args.check_home or args.flow)):
        raise ValueError("指定打开内容的启动方式不能与其他请求、--flow 或 --check-home 同时使用。")
    if getattr(args, "mime_type", None) and content not in (["open_file"], ["view"]):
        raise ValueError("--mime-type 需要 --view 或 --open-file。")
    if content in (["view"], ["search"]) and not args.apk:
        raise ValueError("--view 和 --search 需要指定 --apk。")
    if getattr(args, "share_out", None) is not None and args.capture:
        raise ValueError("--share-out 需要在 Android 分享面板中手动确认，请省略 --capture。")
    if args.photo and args.picker_file:
        raise ValueError("请分别使用 --photo 或 --picker-file，文件会复制到本次 Android 临时共享存储。")
    return True


@contextmanager
def interruptible():
    def finish(sig, stack):
        raise KeyboardInterrupt
    previous = {}
    try:
        for sig in (signal.SIGTERM, signal.SIGHUP):
            previous[sig] = signal.signal(sig, finish)
        yield
    finally:
        for sig, handler in previous.items():
            signal.signal(sig, handler)


def import_files(root, photos, files):
    from android_album import TYPES, image_header
    from android_picker import prepare as encode, stage, PREFIX
    from android_document import TYPES as suffixes
    slots = {}
    if not photos and not files:
        return []
    items, _ = stage(encode(photos or files), slots)
    output = []
    for index, item in enumerate(items):
        data = slots[PREFIX + str(index) + ".bin"]
        mime = item["mime"]
        if photos:
            if mime not in TYPES or not image_header(data, mime):
                raise ValueError("--photo 需要 PNG、JPEG、GIF 或 WebP 图片。")
            path = root / f"Photo_{index+1:02}.{TYPES[mime]}"
            dest = "/sdcard/Pictures/Bndroid/" + path.name
        else:
            ext = next(k for k, v in suffixes.items() if v == mime)
            path = root / f"Item_{index+1:02}.{ext}"
            dest = "/sdcard/Download/Bndroid/" + path.name
        path.write_bytes(data)
        output.append((path, dest, dict(mime=mime, size=len(data), sha256=item["sha256"])))
    return output


def push_files(device, items):
    for source, dest, facts in items:
        device.shell("mkdir", "-p", dest.rsplit("/", 1)[0])
        device.call("push", source, dest, timeout=45)
        if device.shell("sha256sum", dest).split()[:1] != [facts["sha256"]]:
            raise ValueError("临时设备中的文件校验失败。")
        device.shell("am", "broadcast", "--user", "0", "-a", "android.intent.action.MEDIA_SCANNER_SCAN_FILE",
                     "-d", "file://" + dest, timeout=30)


def write_report(folder, report):
    (folder / "session.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    result = "已完成" if report["status"] == "ok" else "未通过"
    target = report.get("target", HOME)
    issue = report.get("failure", {})
    hint = ("<p>" + escape(issue.get("hint", "验收未完成。请查看最后成功的步骤和画面。")) + "</p>") if issue else ""
    checks = " · ".join(escape(c) for c in report["checks"])
    apps = "".join("<li>" + escape(a["package"]) + " · " + escape(a["version"]) +
                   "<br><code>" + a["install_sha256"] + "</code></li>" for a in report["apps"])
    shots = "".join(('<figure class="wide">' if info.get("width") == 1600 else "<figure>") +
                    '<a href="' + key + '.png"><img src="' + key + '.png" alt="' + key +
                    '"></a><figcaption>' + key + '</figcaption></figure>' for key, info in report["screens"].items())
    page = f"""<!doctype html><html lang="zh-CN"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Bndroid · Android SDK</title>
<style>
body{{font:16px/1.55 system-ui,sans-serif;margin:auto;max-width:1060px;padding:24px;background:#10172c;color:#f6f8ff}}
section{{display:grid;grid-template-columns:repeat(auto-fit,minmax(182px,1fr));gap:20px}}
img{{width:100%;border-radius:24px}}figure{{margin:0;max-width:300px}}figcaption{{text-align:center}}
figure.wide{{max-width:none}}@media(min-width:670px){{figure.wide{{grid-column:span 3}}}}
a,code{{color:#a5dafa}}h1{{line-height:1.2}}code,li{{overflow-wrap:anywhere}}code{{font-size:12px}}
</style><body><header>Android SDK · API 36 · {report["locale"]} · {result}</header>
<h1>{escape(target)}</h1><p>本机 Android 模拟器，使用一次性设备。此记录单独保留，不计入自研内核应用通过率。</p>
<p>{checks}</p>{hint}<section>{shots}</section><h2>本次安装</h2><ul>{apps}</ul>
<a href="session.json">查看完整记录</a></body></html>"""
    (folder / "index.html").write_text(page)


def linked_flow(flow, app, selected):
    if not flow:
        return None, []
    from android_flow import check_identity, load_flow
    keyboard = []
    plan = load_flow(flow, keyboard=keyboard)
    if any(not isinstance(value, str) for value in keyboard):
        raise ValueError("SDK 兼容模式的 --flow 目前支持英文、数字和空格输入。")
    # Feature APKs may own the main Activity. In that case aapt2 sees
    # no launcher in the base. Android resolves it after the complete
    # package set is installed. Check all fields again before dispatch.
    check_identity(plan, app.name, selected or plan["component"], app.install_sha256)
    return plan, keyboard


def run(apk=None, *, installs=None, locale=None, capture=False, entry=None, settle=None, online=False,
        flow=None, photos=None, files=None, keyboard=False, tour=False, phone=False, wide=False, reader=False,
        open_file=None, view=None, search=None, share_text=None, mime=None, share_out=None,
        camera=False, poster=None, camera_demo=False, video=False):
    from android_device_transfer import destination, dispatch, enable_export, prepare_request
    from android_device_console import wait_for_close
    from android_device_apps import NOTES
    if camera_demo and (phone or reader or video or online or tour or wide or any(v is not None for v in
            (apk, installs, entry, flow, settle, photos, files, open_file, view, search, share_text, mime))):
        raise ValueError("相机演示仅使用临时设备。")
    camera = camera or poster is not None or camera_demo
    if video:
        from android_video import APK, generate, verify_player
        if (any((phone, tour, wide, online, camera, reader)) or any(v is not None for v in (open_file, view, search,
                share_text, apk, flow, photos, files, installs, settle, entry, mime, share_out))):
            raise ValueError("视频演示只使用固定的本地输入。")
        if not APK.is_file():
            raise ValueError("请将 F-Droid 的 Just Player 0.217（2174）保存为 " + str(APK))
        apk = APK
    if reader:
        from android_reader import inputs, verify
        if (any((phone, tour, wide, online)) or any(v is not None for v in (open_file, view, search, share_text,
                apk, flow, photos, files, installs, settle, entry, mime, share_out))):
            raise ValueError("阅读演示只使用固定的本地输入。")
        apk, open_file = inputs()
        print("点右侧翻到第二页，点左侧返回。点页面中央显示阅读工具。", flush=True)
    content = any(v is not None for v in (open_file, view, search, share_text))
    if (capture and share_out is not None) or (content and (tour or flow)):
        raise ValueError("不能在自动验收中授权文件导出或混用多种启动请求。")
    if wide and (tour or phone):
        raise ValueError("一键体验和 --check-home 使用竖屏。")
    if phone:
        if any((apk, installs, entry, online, flow, photos, files, content, share_out, camera)) or settle is not None:
            raise ValueError("一键体验仅使用固定的本地输入。")
        keyboard = True
        camera = True
    locale = locale or "zh-CN"
    if locale not in SUPPORTED_LOCALES:
        raise ValueError("Unsupported device language")
    sdk = SDK.discover(clean_environment())
    print(f"Bndroid  ·  Android SDK 兼容模式  ·  Android 16  ·  {locale}", flush=True)
    print("将使用独立的临时模拟器。关闭窗口即清除应用和数据。"
          + (" 已指定 --online，应用可以使用模拟器网络。" if online else " 安装前将关闭 Wi-Fi 和移动网络。"), flush=True)
    if capture:
        print("截图和运行记录会保留在本机，请仅使用可信应用和可公开的示例数据。", flush=True)
    if photos or files:
        print("你选择的文件将复制到临时 Android 共享存储。应用可以按系统权限读取、修改或删除副本及元数据。")
    paths = ([apk] if apk else []) + list(installs or [])
    if content or video:
        print("将向指定应用发送启动内容。请使用可信应用，应用、截图或日志可能保留副本。", flush=True)
    if share_out:
        print("允许保存一个不超过 6 MiB 的文件。保存需要在临时设备中确认。", flush=True)
    with interruptible(), destination(share_out) as target, tempfile.TemporaryDirectory(prefix="bndroid-apks-") as work:
        root = Path(work)
        staged = None
        if camera:
            print("使用虚拟场景后置镜头和模拟前置镜头。不会采集 Mac 摄像头或麦克风。", flush=True)
        if poster is not None:
            from android_camera import stage_poster
            staged = stage_poster(root, Path(poster).expanduser())
            print("指定海报会进入模拟器的虚拟相机画面，获相机权限的应用可见。", flush=True)
        if phone:
            from android_phone import prepare_phone, sample_document
            external, photos = prepare_phone(root, sdk, locale)
        else:
            external = prepare(paths, root, sdk.tools, locale)
        if video:
            verify_player(external[0])
            print("正在本地生成一分钟的 H.264 短片。播放时单击画面显示控件，左右拖动调整进度。", flush=True)
            open_file = generate(root)
        items = import_files(root, photos, files)
        if phone:
            items += sample_document(external, root)
        selected = component(entry, external[0].name) if entry else None
        destination_app = external[0].name if apk else NOTES
        request = prepare_request(destination_app, activity=selected, open_file=open_file, view=view,
                                  search=search, share_text=share_text, mime=mime, work=root)
        if reader:
            app = external[0]
            verify(app.name, app.install_sha256, app.signers, request.facts)
        if flow and (not apk or not capture):
            raise ValueError("操作脚本需要 --apk 和 --capture。")
        plan, keys = linked_flow(flow, external[0], selected or external[0].launch) if flow else (None, [])
        print("正在构建 Bndroid 桌面和随手记。", flush=True)
        builtins = build_builtin(root, sdk, external, transfer=not capture or bool(request or target))
        apps = builtins + external
        report = dict(runtime="android-sdk", sdk=36, abi="arm64-v8a", hardware="emulator", temporary=True,
                      locale=locale, online=online, started=datetime.now(timezone.utc).isoformat(),
                      apps=[a.receipt() for a in apps], imports=[info for _, _, info in items],
                      checks=["verified-apks"], screens={}, status="failed")
        if phone:
            report["checks"].append("local-phone-demo")
        if apk:
            report["target"] = external[0].name
        folder = None
        if capture:
            RUNS.mkdir(parents=True, exist_ok=True)
            folder = Path(tempfile.mkdtemp(prefix="run.", dir=RUNS))
            print(f"本次 SDK 截图记录  {folder}", flush=True)
        print("正在启动一次性 Android 设备。", flush=True)
        try:
            with temporary_device(sdk, locale, capture, online, camera=camera, poster=staged) as device, \
                    capture_issues(device, folder, report):
                report["checks"] += ["temporary-avd", "api36", "locale", "gesture-navigation"]
                if not online:
                    report["checks"].append("radios-off")
                if camera:
                    from android_camera import verify_lenses
                    verify_lenses(device, report)
                install(device, apps)
                report["checks"].append("installed")
                if any(a.expansions for a in apps):
                    report["checks"].append("verified-expansions")
                push_files(device, items)
                if items:
                    report["checks"].append("file-copies")
                if keyboard:
                    from android_device_ui import enable_keyboard
                    enable_keyboard(device)
                    report["checks"].append("bndroid-keyboard")
                select_home(device)
                report["checks"].append("bndroid-home")
                if capture:
                    time.sleep(settle if settle is not None and not apk and not request else 1.5)
                    wait_focus(device, HOME)
                    screen(device, folder, report, "home", HOME)
                if capture and (apk or request):
                    # Suppress only Android's first-use full-screen navigation tutorial
                    # in this headless disposable session. Leave permissions untouched.
                    device.shell("settings", "put", "secure", "immersive_mode_confirmations", "confirmed")
                if wide:
                    from android_device_ui import landscape
                    landscape(device)
                    report["checks"].append("landscape-preference")
                if target:
                    enable_export(device)
                if camera_demo:
                    from android_camera import launch
                    launch(device, folder, report)
                    if capture:
                        back_home(device, folder, report)
                elif request:
                    print(f"正在传递内容  {destination_app}", flush=True)
                    dispatch(device, request, destination_app, capture, settle, folder, report)
                    if video and capture:
                        from android_video import playback
                        playback(device, folder, report)
                        print("已核对第三方播放器的进度、画面、暂停与继续播放。", flush=True)
                    if reader and capture:
                        from android_reader import sdk_play
                        sdk_play(device, folder, report)
                        print("已核实 MuPDF 打开 PDF、翻到第二页和返回第一页。", flush=True)
                    if capture:
                        back_home(device, folder, report)
                elif apk:
                    app = external[0]
                    try:
                        activity = resolve(device, app, selected)
                        if plan:
                            from android_flow import check_identity
                            check_identity(plan, app.name, activity, app.install_sha256)
                        report["component"] = activity
                        print(f"正在打开  {app.name}/{activity}", flush=True)
                        start(device, app.name, activity, verify=capture)
                    except (ValueError, subprocess.CalledProcessError) as failure:
                        if capture or selected:
                            raise
                        print("未能自动打开入口。设备会继续运行，仍可从应用库启动可用的应用。", flush=True)
                        if isinstance(failure, ValueError):
                            print(failure, flush=True)
                    if capture:
                        time.sleep(3 if settle is None else settle)
                        wait_focus(device, app.name)
                        screen(device, folder, report, "activity", app.name)
                        report["checks"].append("app-foreground")
                        if plan:
                            play(device, folder, report, app.name, plan, keys)
                        back_home(device, folder, report)
                elif capture:
                    notes_check(device, folder, report, locale, keyboard)
                    if tour:
                        from android_device_ui import gestures
                        gestures(device, folder, report, locale)
                        if phone:
                            from android_device_ui import phone_check
                            phone_check(device, folder, report, locale, external[-1], len(external) > 4)
                if not capture:
                    print("已启动。顶部下拉打开通知，边缘内滑返回，底部上滑回桌面，上滑停住看后台。"
                          "关掉本次模拟器窗口或按 Ctrl+C 结束。", flush=True)
                    wait_for_close(device, sdk, locale, external, target, initial=request)
                report["status"] = "ok"
        except subprocess.CalledProcessError as exc:
            message = (exc.stderr or exc.stdout or b"")
            if isinstance(message, bytes):
                message = message.decode("utf-8", "replace")
            raise ValueError("临时设备命令失败  " + re.sub(r"[\x00-\x1f]", " ", message[:500])) from exc
        finally:
            if capture:
                report["finished"] = datetime.now(timezone.utc).isoformat()
                write_report(folder, report)
                print("本机记录  " + (folder / "index.html").as_uri(), flush=True)
    if capture:
        if tour:
            print("已核对下滑搜索、跨语言查找、壁纸、侧滑返回、上滑后台、版本搜索与通知点按。")
        if phone and tour:
            print("已核对应用快捷操作、草稿恢复、桌面图标移除与添加，以及分包应用计算和恢复账单。")
        horizontal = [key for key, info in report["screens"].items() if info["width"] == 1600]
        if wide and not horizontal:
            print("已请求横屏，目标应用仍采用竖屏布局。")
        if horizontal:
            print(f"本次有 {len(horizontal)} 张横屏画面。")
        if camera_demo:
            print("已核对前后虚拟镜头、后置拍摄、媒体库 JPEG 和照片预览。")
        elif request:
            print("已核实随手记的输入内容和返回桌面。" if request.expected else "已核实目标应用前台画面和返回桌面。")
        elif apk and not plan:
            print("已确认目标应用前台画面和返回桌面。应用功能需通过实际操作验证。")
        elif plan:
            print(f"已核对 {len(plan['steps'])} 步操作、预期文字和返回桌面。")
        else:
            print("已核对桌面启动、随手记输入、草稿恢复和系统通知栏。")
    print("Android SDK 临时设备已清理。", flush=True)
    return folder
