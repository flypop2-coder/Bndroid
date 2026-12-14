"""Interactive launcher and serial capture suite for Bndroid's temporary APK guests."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tempfile

from android_properties import SUPPORTED_LOCALES
from android_phone import CALC_APK, CALC_CERT, CALC_FLOW
from android_apk_report import inspect, markdown, progress_text, runtime_progress
from android_inspect import choose, describe, inspect_apk
from android_paths import apk_selection, dropped_path, local_path
from android_framework_inputs import apk_inputs_complete, framework_inputs_complete, service_inputs_complete
from art_runtime_evidence import completion_status

ROOT = Path(__file__).resolve().parents[1]
RUNS = ROOT / ".bndroid/art-runtime"
DEMOS = {
    "paint": ("原版画板", "com.android.egg", {"stroke"}),
    "notes": ("随手记", "org.bndroid.notes", {"keyboard", "SQLite"}),
    "counter": ("计数器", "org.bndroid.counter", {"JNI", "provider", "files", "taps", "navigation", "results", "back"}),
}
# The first three demos keep their original menu positions and can still
# be reviewed together from archived receipts.
ALL_DEMOS = {**DEMOS, "clock": ("原版时钟", "com.google.android.deskclock", {"tabs", "stopwatch"})}
REVIEW_CASES = {
    **ALL_DEMOS,
    "opencalc": ("OpenCalc", "com.darkempire78.opencalculator", {"flow", "text", "taps"}),
    "bill": ("一起算", "org.bndroid.bill", {"flow", "text", "taps", "isolated-modules", "feature-dex"}),
    "address": ("临时名片", "org.bndroid.address", {"flow", "text", "taps", "temporary-contacts"}),
    "contacts": ("原版通讯录", "com.google.android.contacts", {"tabs", "organize", "temporary-contacts", "multipart"}),
}
HINTS = {
    "contact-card": "通过系统 VIEW 请求直接打开虚构联系人 Ada Chen。只能查看，退出后清空。",
    "contacts": "使用临时空白通讯录，点击底部「整理」或「通讯录」切换。无网络和账号同步，退出后清空。",
    "paint": "在画布上按住鼠标拖动绘画。",
    "address": "填写姓名、电话和邮箱，或点「填入示例」。保存后点「详情」可复制电话和邮箱。剪贴板与名片退出后清空。",
    "bill": "输入金额后用加减号调人数。点「暂存」可保存一份账单，修改后点「取回」恢复。退出后账单清除。",
    "opencalc": "点击数字和运算符进行计算，例如 6 × 7 =。点历史按钮可查看计算记录。",
    "clock": "等待表盘载入后可在下方切换标签。仅限前台演示，退出后闹钟不会响铃。",
    "notes": "保存后点「查找版本」，搜索关键词或留空查看全部，选择结果会替换当前草稿。轻点编辑框或按 F3 打开触摸键盘，在顶部选择语言。F2 拼音、F4 日语、F5 韩语。数字或点击选词，Esc 取消拼写。Ctrl+A/C/X/V 全选、复制、剪切、粘贴，Ctrl+Z/Y 撤销、重做。剪贴板仅限本次会话。",
    "counter": "点击「查看详情」和「选择增量」，可切换大小两组增量。选 5 后点「加 5 并返回」。清零时按 Esc 可取消。也可以用方向键选择，回车确认。",
    "relay": "编辑留言后点「发送」，再点「读回」。应用会跳转到第二个本机服务，显示原文、回执和本次流量。",
    "apk": "仅限你信任的签名 APK 和分包。依赖其他系统服务的应用可能无法启动。",
}


def environment():
    env = {k: v for k, v in os.environ.items() if not k.startswith("BNDROID_APK")}
    # Each launcher run owns its temporary disk, even from a debug shell.
    env["BNDROID_KEEP_RUNTIME_IMAGES"] = "0"
    if os.environ.get("BNDROID_APK_STATIC_LAUNCH") == "1":
        env["BNDROID_APK_STATIC_LAUNCH"] = "1"
    accel = env.get("BNDROID_ART_ACCEL")
    if not accel:
        accel = "tcg"
        if platform.system() == "Darwin" and platform.machine() == "arm64":
            try:
                options = subprocess.run(["qemu-system-aarch64", "-accel", "help"], timeout=5,
                                         check=True, capture_output=True, text=True)
                if "hvf" in options.stdout.split():
                    accel = "hvf"
            except (OSError, subprocess.SubprocessError):
                pass
    if accel not in {"tcg", "hvf"}:
        raise ValueError("BNDROID_ART_ACCEL 仅支持 hvf 或 tcg")
    env["BNDROID_ART_ACCEL"] = accel
    return env


def preflight(env, sdk_demo, counter, *, relay=False):
    sdk = Path(env.get("ANDROID_SDK_ROOT") or env.get("ANDROID_HOME") or Path.home() / "Library/Android/sdk")
    ndk = Path(env.get("BNDROID_NDK_ROOT") or sdk / "ndk/27.1.12297006")
    image = Path(env.get("BNDROID_ANDROID_IMAGE") or sdk / "system-images/android-36.1/google_apis_playstore/arm64-v8a")
    runtime = Path(env.get("BNDROID_ART_RUNTIME_DIR") or ROOT / ".bndroid/runtime-inputs/framework")
    toolchain = "darwin-x86_64" if platform.system() == "Darwin" else "linux-x86_64"
    tools = ("cargo", "rustc", "qemu-system-aarch64", "java", "javac")
    missing = [name for name in tools if not shutil.which(name, path=env["PATH"])]
    if "rustc" not in missing:
        target = "aarch64-linux-android"
        libs = subprocess.run(["rustc", "--target", target, "--print", "target-libdir"], env=env,
                              check=False, capture_output=True, text=True)
        if libs.returncode or not list(Path(libs.stdout.strip()).glob("libstd-*.rlib")):
            missing.append("Rust Android 标准库，请运行 rustup target add " + target)
    sdk_tools = [sdk / "build-tools/36.1.0" / tool for tool in ("aapt2", "apksigner", "d8", "zipalign")]
    for api in ((28, 35) if counter else (35,)):
        sdk_tools.append(ndk / "toolchains/llvm/prebuilt" / toolchain / f"bin/aarch64-linux-android{api}-clang")
    required = [sdk / "platforms/android-36/android.jar"]
    receipt = runtime / "art-provenance.json"
    data = json.loads(receipt.read_text()) if receipt.is_file() else {}
    cached = apk_inputs_complete(data, mapped=relay or bool(env.get("BNDROID_APK_TCP")))
    if relay and not shutil.which("openssl", path=env["PATH"]):
        missing.append("openssl")
    if not framework_inputs_complete(data):
        sdk_tools.extend([sdk / "emulator/emulator", sdk / "platform-tools/adb"])
    if sdk_demo or not cached:
        required.append(image / "system.img")
        sdk_tools.append(Path(shutil.which("dump.erofs") or "/opt/homebrew/opt/erofs-utils/bin/dump.erofs"))
    if not service_inputs_complete(data):
        sdk_tools.append(Path(shutil.which("fsck.erofs") or "/opt/homebrew/opt/erofs-utils/bin/fsck.erofs"))
    if not cached:
        sdk_tools.append(Path(shutil.which("debugfs") or "/opt/homebrew/opt/e2fsprogs/sbin/debugfs"))
    missing.extend(str(path) for path in required if not path.is_file())
    missing.extend(str(path) for path in sdk_tools if not path.is_file() or not os.access(path, os.X_OK))
    print(f"加速方式  {env['BNDROID_ART_ACCEL'].upper()}    Android SDK  {sdk}")
    if cached:
        flags = data["apk"]["aconfig"]
        print(f"框架缓存  已有本地清单，构建时校验文件。含 {flags['flags']:,} 项系统开关默认值。")
        if relay or env.get("BNDROID_APK_TCP"):
            print(f"系统证书  已从本地 SDK 提取 {data['apk']['cacerts']['count']} 张，本次启动时校验。")
    elif framework_inputs_complete(data):
        print("框架缓存  下次启动时会从同一 SDK 镜像补齐应用依赖、系统开关和根证书。")
    else:
        print("框架缓存  首次运行时从本地 SDK 提取")
    if missing:
        raise ValueError("缺少以下工具或文件\n  " + "\n  ".join(missing) +
                         "\n安装说明  " + str(ROOT / "docs/milestones/androidbox/APK_BINDING.md"))
    print("已找到所需工具和 SDK 文件。")


def command(name, capture, apk=None, component=None):
    mode = "--capture" if capture else "--window"
    if name in ("contact-card", "contact-query"):
        return [sys.executable, ROOT / "scripts/run-android-sdk-demo.py", "--app", "contacts", "--" + name, mode]
    if name in ("paint", "clock", "contacts"):
        return [sys.executable, ROOT / "scripts/run-android-sdk-demo.py", "--app", name, mode]
    cmd = [ROOT / "scripts/run-android-apk.sh", mode]
    if name in ("apk", "opencalc", "bill", "address", "relay"):
        if component:
            cmd += ["--component", component]
        return cmd + ["--", local_path(apk)]
    return cmd + [{"notes": "--notes", "counter": "--native"}[name]]


def run(name, env, capture=False, apk=None, component=None):
    labels = {"contact-card": "原版联系人详情", "contact-query": "原版通讯录搜索", "relay": "留言板"}
    label = REVIEW_CASES[name][0] if name in REVIEW_CASES else labels.get(name, "本地 APK")
    if "BNDROID_APK_PAIR" in env:
        label = {"demo": "随手记与计数器", "notes": "本地 APK 与随手记"}.get(env["BNDROID_APK_PAIR"], "两个本地 APK")
    print(f"\n正在运行 {label}。每次都使用新的临时磁盘。")
    profile = env.get("BNDROID_APK_PROFILE")
    if env.get("BNDROID_APK_SAVE_TO"):
        print("允许可信应用向指定目录导出一个新文件，最多 6 MiB。原文件不会被覆盖。")
        if env.get("BNDROID_APK_EDIT_COPY"):
            print("在应用里打开并保存副本，按 F12 退出。完成写入并通过校验后会显示导出路径。")
        else:
            print("在新建文档面板点保存，编辑完成后按 F12，等待终端显示导出路径。")
    elif env.get("BNDROID_APK_SHARE_OUT"):
        print("仅对可信应用启用导出。应用和分享面板在同一进程内，可向指定目录写入一个不超过 6 MiB 的新文件。")
        if capture:
            print("正在自动点击分享并确认保存。截图会记录分享内容。")
        else:
            print("在分享面板点「保存到 Mac」后按 F12 正常退出。请等待终端报告导出结果。")
    if profile:
        print(f"应用存档 · {profile}。仅正常退出并通过校验后保存，未加密。")
    if not capture:
        if name == "contact-query":
            print("搜索词已传给原版通讯录。点搜索结果可查看详情，按 Esc 返回。")
        elif name == "contacts" and "BNDROID_APK_VCARD" in env:
            print("可按姓名搜索，点联系人查看电话和邮箱，按 Esc 返回。退出后清空，无网络和账户同步。")
        elif env.get("BNDROID_APK_TEXTPAD") and env.get("BNDROID_APK_EDIT_COPY"):
            print({"zh-CN": "点右上角 ⋮ 和「打开」，选中文件并确认。编辑后按 Ctrl+S 保存副本。",
                   "en-US": "Choose Open from the ⋮ menu, select your file and tap Open. Ctrl+S saves the copy.",
                   "ja-JP": "⋮ メニューから「開く」を選び、ファイルを開きます。Ctrl+S でコピーに保存します。",
                   "ko-KR": "⋮ 메뉴에서 열기를 선택해 파일을 여세요. Ctrl+S로 사본을 저장하세요."}
                  [env.get("BNDROID_ANDROID_LOCALE") or "zh-CN"])
        elif env.get("BNDROID_APK_TEXTPAD") == "1":
            print({"zh-CN": "输入文字后按 Ctrl+S。在文档选择器里点「保存」。再次按 Ctrl+S 可更新原文档。",
                   "en-US": "Type your note, press Ctrl+S and choose Save. Press Ctrl+S again to update the document.",
                   "ja-JP": "入力して Ctrl+S を押し、「保存」を選択します。再度 Ctrl+S で上書きします。",
                   "ko-KR": "입력한 뒤 Ctrl+S를 누르고 저장을 선택하세요. 다시 Ctrl+S를 누르면 문서가 업데이트됩니다."}
                  [env.get("BNDROID_ANDROID_LOCALE") or "zh-CN"])
        else:
            print(HINTS[name])
        print({"zh-CN": "顶部下拉控制中心，侧滑返回。底部短上滑看后台，长上滑回桌面。点应用图标继续。",
               "en-US": "Pull down for controls. Swipe in from an edge to go back. Swipe up briefly for Recents or farther for Home.",
               "ja-JP": "上端から下にスワイプして操作。横から戻る。下端から短く上にスワイプで履歴、長く上にスワイプでホーム。",
               "ko-KR": "위에서 아래로 쓸어 제어 센터 열기. 옆에서 밀어 뒤로 가기. 아래에서 짧게 올리면 최근 앱, 길게 올리면 홈."}
              .get(env.get("BNDROID_ANDROID_LOCALE") or "zh-CN"))
        print("请等待画面出现。Esc 返回，F12 退出，部分键盘需按 Fn + F12。")
        print("请等待终端显示已保存。强行关闭窗口会丢失本次修改。" if profile else "关闭后应用数据会清除。")
    print("首次构建可能需要几分钟。", flush=True)
    cmd = command(name, capture, apk, component)
    results = []
    progress = {
        "Building framework-apk in ": "正在构建临时系统和应用。",
        "Starting framework-apk in QEMU": "虚拟机已开始启动，首次启动需要加载 Android 框架。",
        "ART_RUNTIME_STAGE APK_REGISTERED": "Android 已校验并注册应用，正在启动应用进程。",
        "ART_RUNTIME_STAGE ACTIVITY_THREAD_ATTACHED": "应用主线程已连接，正在初始化应用。",
        "ART_RUNTIME_STAGE APK_BOUND": "应用初始化完成，正在准备首屏。",
        "ART_RUNTIME_STAGE APK_CAPTURING": "首屏已显示，正在记录本次演示。",
        "Application visible.": "画面已显示，按 Esc 返回，按 F12 退出。",
    }
    with subprocess.Popen(cmd, cwd=ROOT, env=env, stdout=subprocess.PIPE, text=True, errors="replace") as proc:
        for line in proc.stdout:
            update = next((value for key, value in progress.items() if line.startswith(key)), None)
            if update:
                print(update, flush=True)
            if not line.startswith("ART_RUNTIME_STAGE "):
                print(line, end="", flush=True)
            match = re.fullmatch(r"ART_RUNTIME_RESULT status=([a-z0-9-]+) evidence=(.+)", line.rstrip("\n"))
            if match:
                results.append((match[1], Path(match[2])))
    if len(results) != 1:
        if profile:
            raise ValueError("未取得存档运行结果。请先查看上方的签名、版本或存档错误。")
        raise ValueError("未取得运行结果。请检查构建输出和本机 SDK。")
    folder = results[0][1].resolve()
    if folder.parent != RUNS.resolve() or not re.fullmatch(r"check\.[a-zA-Z0-9]+", folder.name):
        raise ValueError("运行记录目录异常。")
    if any((folder / file).exists() for file in ("storage.raw", "rootfs.tar")):
        raise ValueError("临时磁盘或文件系统未释放。")
    if "BNDROID_APK_PAIR" in env and not proc.returncode and results[0][0] == "framework-pair-passed":
        from android_pair import review
        review(folder, capture)
        if capture and name == "notes":
            print(f"已核对剪贴板、文字分享和图片替换。查看图片预览  {(folder / 'replacement.png').as_uri()}")
        if capture and "BNDROID_APK_PAIR_ACTION" in env:
            print(f"随手记已收到与原文件一致的图片。查看预览  {(folder / 'second.png').as_uri()}")
        print(f"双应用会话已结束，临时磁盘已释放。记录  {folder}")
        return folder
    if proc.returncode or results[0][0] != "framework-apk-passed":
        failure = results[0][0]
        explanation = {
            "invalid-apk-boot-record": "内核收到的应用身份与安装包不一致。",
            "apk-flag-storage": "Android 系统开关未能通过核对。请检查本机 API 36.1 镜像与框架缓存是否匹配。",
            "apk-service-setup": "系统服务注册失败，请检查应用管理器的服务权限和启动日志。",
            "apk-package-rejected": "Android 未接受此包的签名、组件或安装信息。",
            "apk-runtime-crash": "应用在 Android 中发生异常。",
            "invalid-thread-pool": "线程达到上限或回收记录异常，无法确认运行完整性。",
            "apk-application-exit": "应用进程提前退出。",
            "apk-closed-before-frame": "应用在显示首屏前主动结束，已回收会话资源。",
            "apk-controller-exit": "显示控制器提前退出，未完成显示会话。",
            "apk-manager-exit": "应用管理进程提前退出。",
            "qemu-exited": "虚拟机提前关闭，本次未完成正常退出流程。",
            "timeout": "运行超过了时限。",
            "capture-failed": "未取得完整的画面。",
            "tcp-bridge-failed": "TCP 转发未通过复核，请检查主机目标和应用的网络权限。",
            "checkpoint-failed": "应用存档未通过校验或写入失败。先前的存档已保留。",
            "missing-home-proof": "桌面切换、任务暂停或原页面恢复未通过核对。请确认入口页面处于稳定状态。",
            "missing-flow-proof": "未能核对所有点击、输入和预期文字。请检查控件 ID 和当前画面。",
        }.get(failure, "会话未通过完整性检查。")
        try:
            log = (folder / "serial.log").read_text(errors="replace")
            progress = progress_text(runtime_progress(log))
            if failure == "apk-closed-before-frame" and "tag=Activity message=No requestable permission in the request." in log:
                explanation += " Android 报告此次请求中没有可授予的权限。"
        except (OSError, ValueError):
            progress = ""
        if progress:
            explanation += f"\n{progress}"
        raise ValueError(f"{explanation}  {failure}\n运行日志  {folder / 'serial.log'}")
    if profile:
        from android_checkpoint import identity as profile_identity
        row = inspect(folder)
        state = row.get("app_files") if row else None
        spec = json.loads((folder / "summary.json").read_text())["package"]
        if not state or state["slot"] != profile_identity(spec, profile).hex():
            raise ValueError("无法核对本次存档。")
    if env.get("BNDROID_APK_DOCUMENTS"):
        row = inspect(folder)
        if not row or "documents-ready" not in row["checks"]:
            raise ValueError("未核实临时文档目录。")
        if env.get("BNDROID_APK_TEXTPAD") and capture:
            if "document-rewrite" not in row["checks"] or (env.get("BNDROID_APK_SAVE_TO") and not row.get("share")):
                raise ValueError("未能核对 TextPad 文档和再次保存的内容。")
            if env.get("BNDROID_APK_EDIT_COPY") and "edit-copy" not in row["checks"]:
                raise ValueError("未能核实 TextPad 打开已有文件的副本。")
            print(f"已核实两次写入和读取。查看 TextPad  {(folder / 'rewritten.png').as_uri()}")
    elif "BNDROID_APK_SHARE_OUT" in env:
        row = inspect(folder)
        if not row or not row.get("share_out") or capture and "share-export" not in row["checks"]:
            raise ValueError("无法核实分享导出结果。")
        if capture:
            print(f"查看分享面板  {(folder / 'share.png').as_uri()}")
    if env.get("BNDROID_APK_NOTIFICATIONS"):
        row = inspect(folder)
        if not row or "notifications-ready" not in row["checks"]:
            raise ValueError("未核对客机内的通知权限。")
        if capture and name == "notes":
            if "notification-action" not in row["checks"]:
                raise ValueError("未核对通知点按和清除。")
            print(f"已核实通知更新、点按和横滑清除。查看下拉通知  {(folder / 'updated.png').as_uri()}")
    if capture and env.get("BNDROID_APK_READER_DEMO"):
        row = inspect(folder)
        if not row or "pdf-pages" not in row["checks"]:
            raise ValueError("未核实 MuPDF 打开示例文档、翻页和返回。")
        print(f"已核对 MuPDF 原生渲染、翻页和返回。查看第二页  {(folder / 'cove.png').as_uri()}")
    if "BNDROID_APK_ALBUM" in env:
        row = inspect(folder)
        if not row or "album-ready" not in row["checks"]:
            raise ValueError("未核对临时相册的运行记录。")
        if capture and env.get("BNDROID_APK_ALBUM_DEMO"):
            if "album-viewer" not in row["checks"]:
                raise ValueError("未核实照片内容和返回后的列表。")
            print(f"已核对两张缩略图、海湾大图和侧滑返回。查看大图  {(folder / 'beach.png').as_uri()}")
        elif "album-query" in row["checks"]:
            print("已确认应用从 Android 媒体库查询照片。")
    if "BNDROID_APK_PICKER" in env:
        row = inspect(folder)
        if not row or "picker-ready" not in row["checks"]:
            raise ValueError("未取得文件选择器的运行记录。")
        if capture and env.get("BNDROID_APK_PICKER_DEMO"):
            if "picker-result" not in row["checks"]:
                raise ValueError("未核对文件选择结果。")
            print(f"已核对取消、多选和读取。查看导入结果  {(folder / 'imported.png').as_uri()}")
    if "BNDROID_APK_ENTRY" in env:
        from android_entry import receipt
        expected = receipt(env["BNDROID_APK_ENTRY"])
        row = inspect(folder)
        if (not row or row.get("entry_intent") != expected or "entry-" + expected["kind"] not in row["checks"]):
            raise ValueError("无法核实启动请求是否送达所选页面。")
        print(f"已确认 {expected['kind'].upper()} 请求送达 {row['component']}。")
        if "BNDROID_APK_DOCUMENT" in env:
            facts = row.get("document") or {}
            if (facts.get("sha256") != env["BNDROID_APK_DOCUMENT_SHA256"]
                    or facts.get("name_sha256") != env["BNDROID_APK_DOCUMENT_NAME"]):
                raise ValueError("未核实交给应用的文件。")
            if row.get("blocker") == "照片和视频读取权限" and "BNDROID_APK_TEMPORARY_MEDIA" not in env:
                raise ValueError("图库要求照片和视频读取权限。可用 --temporary-media 仅向应用提供本次文件。")
            if "document-open" not in row["checks"]:
                raise ValueError("请求已送达，但应用没有打开只读文件。请检查画面、文件格式或增加 --settle 等待时间。")
            print("已确认应用通过 Android 内容提供程序打开了只读文件。")
        if capture and name == "contact-card":
            if "contact-card" not in row["checks"]:
                raise ValueError("未能确认联系人详情。")
            print("已确认原版通讯录读取临时名片并显示详情。")
        if capture and name == "notes" and not profile and "BNDROID_APK_SHARE_OUT" not in env:
            from android_entry import notes_plan
            from android_flow import identity
            plan = notes_plan(dict(package=row["package"], launcher=row["component"], sha256=row["sha256"]),
                              env["BNDROID_APK_ENTRY"], env.get("BNDROID_APK_NOTE_TEXT_SHA256"),
                              locale=row["locale"])
            if row.get("flow_sha256") != identity(plan) or "flow" not in row["checks"]:
                raise ValueError("未核实笔记的保存、清空和读回。")
            print(f"已核对保存、清空和读回的原文  {(folder / 'step_03.png').as_uri()}")
    if capture:
        if env.get("BNDROID_APK_GESTURES") or env.get("BNDROID_APK_HOME_CHECK"):
            row = inspect(folder)
            if not row or not {"task-resume", "home-return"} <= set(row["checks"]):
                raise ValueError("未能核实桌面与后台恢复。")
            print(f"已验证底部上滑、进入桌面和恢复应用。查看桌面  {(folder / 'home.png').as_uri()}")
            if "calculator-paste" in row["checks"]:
                print(f"已核对从计算器复制到未保存的草稿。查看结果  {(folder / 'pasted.png').as_uri()}")
        print(f"查看本次截图  {(folder / 'activity.png').as_uri()}")
        if name == "contacts":
            _, row, _ = validate_capture(folder)
            print(f"已核对「整理」和返回后的通讯录。查看整理页  {(folder / 'organize.png').as_uri()}")
            if "contact-search" in row["checks"]:
                print(f"已核对单条搜索结果和清空后的搜索页。查看搜索结果  {(folder / 'filtered.png').as_uri()}")
            if "contact-detail" in row["checks"]:
                print(f"已核对联系人详情和返回后的列表。查看详情  {(folder / 'detail.png').as_uri()}")
        if name in ("apk", "opencalc", "bill", "address", "relay"):
            row = inspect(folder)
            if row and row.get("blocker"):
                raise ValueError(f"首屏要求 {row['blocker']}，应用无法继续。临时磁盘已释放。")
            if "BNDROID_APK_FLOW" in env:
                from android_flow import identity
                plan = json.loads(env["BNDROID_APK_FLOW"])
                if not row or row.get("flow_sha256") != identity(plan) or "flow" not in row["checks"]:
                    raise ValueError("未能核实全部指定的操作。")
                result = folder / f"step_{len(plan['steps']):02d}.png"
                print(f"逐步操作和文字核对已通过，查看最终画面  {result.as_uri()}")
            elif not any(env.get(k) for k in ("BNDROID_APK_SHARE_OUT", "BNDROID_APK_HOME_CHECK", "BNDROID_APK_TEXTPAD",
                                                "BNDROID_APK_ALBUM_DEMO", "BNDROID_APK_READER_DEMO")):
                print("已确认首屏和退出流程，请以截图内容判断是否能使用应用功能。")
    print(f"临时磁盘已释放，运行记录保留在 {folder}")
    return folder


def validate_capture(folder):
    row = inspect(folder)
    if not row or row["status"] != "framework-apk-passed" or row["mode"] != "capture":
        raise ValueError(f"{folder.name} 缺少通过的截图记录")
    name = next((key for key, (_, package, _) in REVIEW_CASES.items() if row["package"] == package), None)
    if not name or not (REVIEW_CASES[name][2] | {"bind", "start", "frame", "attached", "finish"}) <= set(row["checks"]):
        raise ValueError(f"{folder.name} 缺少指定演示的操作记录")
    summary = json.loads((folder / "summary.json").read_text())
    if name == "opencalc":
        from android_flow import identity, load_flow
        if (row["flow_sha256"] != identity(load_flow(CALC_FLOW))
                or summary["package"].get("signer_sha256") != CALC_CERT):
            raise ValueError("OpenCalc 版本、签名或操作记录不匹配。")
    text = (folder / "serial.log").read_text(errors="replace")
    if name == "address":
        from android_address import verify
        verify(row, summary, text)
    if name == "bill":
        from android_bill import verify
        verify(row, summary, text)
    if (summary.get("capture_error") or summary.get("full_android_apps") is not False
            or completion_status(text, "framework-apk", summary["package"]) != "framework-apk-passed"):
        raise ValueError(f"{folder.name} 运行日志与结果不符合验收要求")
    return name, row, summary["screenshots"]


def report(folders):
    captures = {}
    for path in folders:
        folder = path.resolve()
        if folder.parent != RUNS.resolve() or not re.fullmatch(r"check\.[a-zA-Z0-9]+", folder.name):
            raise ValueError("请使用本项目 .bndroid/art-runtime/check.* 目录。")
        name, row, shots = validate_capture(folder)
        if name in captures:
            raise ValueError("演示记录重复，不能替代缺失的应用。")
        captures[name] = (row, shots)
    if not DEMOS.keys() <= captures.keys() <= REVIEW_CASES.keys():
        raise ValueError("需要画板、随手记和计数器各一次完整的运行记录。")
    rows = [captures[name][0] for name in REVIEW_CASES if name in captures]
    if len({(r["framework_sha256"], r["build"]) for r in rows}) != 1:
        raise ValueError("运行记录使用了不同的 Android 框架。")
    from android_gallery import flag_note, gallery, kernel_note
    print(kernel_note(captures))
    if flags := flag_note(captures):
        print(flags)
    page = gallery(captures)
    output = Path(tempfile.mkdtemp(prefix="suite.", dir=RUNS))
    (output / "report.json").write_text(json.dumps({"schema": 1, "runs": rows}, indent=2) + "\n")
    (output / "report.md").write_text("\n".join(markdown(rows)) + "\n")
    preview = output / "index.html"
    preview.write_text(page, encoding="utf-8")
    print(f"\n{len(rows)} 项演示均通过。查看本地截图和报告\n{preview.as_uri()}\n{output / 'report.md'}")
    return preview


def calculator(env, capture):
    from android_flow import check_identity, load_flow
    if not CALC_APK.is_file() or CALC_APK.is_symlink():
        raise ValueError("需要本机原版 OpenCalc 3.2.1。请将官方 APK 放到 " + str(CALC_APK)
                         + "\nhttps://github.com/clementwzk/OpenCalc/releases/tag/v3.2.1")
    info = inspect_apk(CALC_APK, env)
    plan = load_flow(CALC_FLOW)
    check_identity(plan, info["package"], info["default"], info["install_sha256"])
    if info["issues"] or info["signers"] != [CALC_CERT] or info["configuration_splits"] or info.get("split_apks"):
        raise ValueError("OpenCalc 的签名或安装信息不匹配。")
    env = dict(env, BNDROID_APK_SHA256=info["apk_sha256"], BNDROID_APK_SET_SHA256=info["install_sha256"])
    env.setdefault("BNDROID_ANDROID_LOCALE", "zh-CN")
    if capture:
        env["BNDROID_APK_FLOW"] = json.dumps(plan, separators=(",", ":"))
    return run("opencalc", env, capture, CALC_APK, choose(info))


def launch(name, apk=None, component=None, capture=False, interactive=False, settle=None,
           with_clock=False, flow=None, with_opencalc=False, with_bill=False, locale=None,
           temporary_contacts=False, with_address=False, with_contacts=False, vcard=None, profile=None, tcp=None,
           view=None, share_text=None, search=None, mime_type=None, open_file=None, temporary_media=False,
           share_out=None, share_action=None, check_home=False, pair_with=None, pair_notes=False,
           send_to_notes=None, picker_files=None, notifications=False, documents=False, save_to=None,
           photos=None, edit_copy=None):
    if name == "edit":
        if edit_copy is not None:
            raise ValueError("指定自己的文件请用 --demo textpad --edit-copy PATH。")
        from android_documents import SAMPLE
        name, edit_copy = "textpad", SAMPLE
    if edit_copy is not None:
        if picker_files is not None or name not in ("apk", "textpad"):
            raise ValueError("--edit-copy 需要独立的本地 APK 或 TextPad。")
        from android_share import MAX_BYTES
        from android_document import load
        from android_documents import verify_seed
        data, facts = load(Path(edit_copy).expanduser().absolute())
        if len(data) > MAX_BYTES:
            raise ValueError("可编辑文档副本最大 6 MiB。")
        if name == "textpad" and capture:
            verify_seed([facts])
        picker_files = [edit_copy]
        documents = True
    reader = name == "reader"
    if reader:
        from android_reader import inputs
        if (any(v is not None for v in (apk, component, open_file, photos, flow, profile, tcp, view, search,
                mime_type, share_text, share_out, save_to, vcard, pair_with, picker_files, send_to_notes))
                or any((notifications, check_home, documents, temporary_media, temporary_contacts, pair_notes))):
            raise ValueError("阅读演示使用内置的 PDF。自选文档请用 --apk 和 --open-file。")
        apk, open_file = inputs()
        name = "apk"
        print("点右侧翻到第二页，点左侧返回。点页面中央显示阅读工具。", flush=True)
    album_demo = name == "album"
    if album_demo:
        from android_album import APK, SAMPLES
        if photos is not None or component is not None:
            raise ValueError("请使用 --apk 与 --photo 打开自己的图片。")
        if not APK.is_file():
            raise ValueError("请将官方 Fossify Gallery 1.14.3 arm64-v8a 安装包保存为 " + str(APK))
        name, apk, photos = "apk", APK, SAMPLES
        if capture and settle is None:
            settle = 24
    if photos is not None and (name != "apk" or pair_notes or documents or temporary_contacts or temporary_media
            or any(a is not None for a in (view, share_text, search, mime_type, open_file, share_out, save_to,
                    share_action, tcp, vcard, profile, pair_with, picker_files))):
        raise ValueError("--photo 需要独立的本地 APK，会话仅使用临时相册。")
    textpad = name == "textpad"
    if textpad:
        from android_documents import APK
        name, apk, documents = "apk", APK, True
        if not apk.is_file():
            raise ValueError("请将 TextPad 1.31.4 官方 APK 保存为 " + str(apk))
    if save_to is not None:
        from android_share import directory
        save_to = directory(save_to)
        documents = True
    if documents and (name != "apk" or pair_notes or pair_with is not None or temporary_contacts or temporary_media
            or check_home or any(v is not None for v in (profile, tcp, flow, vcard, view, open_file, search,
                                                        share_text, share_action, share_out, mime_type))
            or (textpad and (component is not None or (picker_files is not None and edit_copy is None)))
            or (picker_files is not None and len(picker_files) >= 8)
            or (save_to is not None and capture and not textpad)):
        raise ValueError("新建文档需要独立的临时 APK 会话，最多可附带 7 个只读文件。自动导出只适用于 --demo textpad。")
    if name == "notifications":
        name, notifications = "notes", True
    if notifications and (name not in ("notes", "apk") or pair_notes or pair_with is not None
            or (name == "notes" and any(v is not None for v in
                (view, share_text, search, open_file, profile, picker_files, share_out, flow)))):
        raise ValueError("通知需要单应用会话。通知演示请使用 --demo notifications。")
    picker_demo = name == "picker"
    if picker_demo or picker_files is not None:
        from android_picker import SAMPLES, prepare
        if (name not in ("picker", "notes", "apk") or picker_demo and picker_files is not None
                or pair_notes or temporary_contacts or temporary_media or check_home
                or any(v is not None for v in (view, share_text, search, mime_type, open_file, share_out,
                                               share_action, flow, tcp, vcard, profile, pair_with))):
            raise ValueError("文件选择器需要独立的临时随手记或本地 APK 会话。")
        candidates = prepare(SAMPLES if picker_demo else picker_files)
        if picker_demo:
            name = "notes"
    paired = name == "pair" or pair_with is not None or pair_notes
    if pair_notes and (name != "apk" or pair_with is not None):
        raise ValueError("--pair-notes 需要一个本地 APK，不能与 --pair-with 同时使用。")
    if send_to_notes is not None:
        from android_share import validate_action
        if not (pair_notes and capture and open_file is not None):
            raise ValueError("--send-to-notes 需要 --pair-notes、--open-file 和 --capture。")
        validate_action(send_to_notes)
    if paired and ((pair_with is not None and name != "apk") or temporary_contacts
                   or check_home or any(v is not None for v in (flow, tcp, profile, view, search, vcard,
                       share_text, share_out, share_action))):
        raise ValueError("双应用会话使用临时磁盘，不能与存档、联网、导出、通讯录或自定义流程同时使用。")
    if check_home and (not capture or name != "apk" or flow is not None or share_out is not None
                       or temporary_contacts or vcard is not None or profile is not None or tcp is not None):
        raise ValueError("--check-home 只用于本地 APK 的独立临时截图会话，请同时指定 --apk 和 --capture。")
    if share_out is not None or share_action is not None:
        from android_share import directory, validate_action
        if (name not in ("apk", "notes") or share_out is None or profile is not None or tcp is not None
                or temporary_contacts or vcard is not None or flow is not None):
            raise ValueError("--share-out 需要独立的临时 APK 或随手记会话，不能同时使用存档、联网、通讯录或操作脚本。")
        if capture != (share_action is not None):
            raise ValueError("自动导出需要同时指定 --capture 和 --share-action 控件名。")
        if share_action is not None:
            validate_action(share_action)
            if name == "notes" and (share_action != "share" or share_text is None):
                raise ValueError("随手记自动导出需要 --share-action share 和 --share-text。")
        share_out = directory(share_out)
    if temporary_media and (name != "apk" or open_file is None):
        raise ValueError("--temporary-media 需要本地 APK 和 --open-file。")
    if tcp is not None:
        if name != "apk" or temporary_contacts or vcard is not None:
            raise ValueError("--tcp 只供本地 APK 使用，不能同时启用临时通讯录。")
    if vcard is not None and name not in ("contacts", "apk"):
        raise ValueError("--vcard 仅适用于原版通讯录或本地 APK。")
    if locale is not None and locale not in SUPPORTED_LOCALES:
        raise ValueError("Unsupported language: " + str(locale))
    if capture and name in ("contacts", "directory", "contact-card") and locale not in (None, "zh-CN"):
        raise ValueError("Contacts automation requires zh-CN. Omit --capture to use other languages.")
    if name == "directory":
        from android_vcard import SAMPLE
        name, vcard = "contacts", None if capture and search is None else SAMPLE
    if temporary_contacts and name != "apk":
        raise ValueError("--temporary-contacts 仅适用于 --apk。")
    if flow is not None and (name != "apk" or not capture):
        raise ValueError("--flow 需要 --apk 和 --capture")
    if name in ("desktop", "gestures") and profile:
        raise ValueError("桌面和手势演示只使用临时磁盘。")
    if name == "desktop":
        print("向上滑动解锁。顶部下拉控制中心，左侧滑动返回，底部短上滑查看最近使用，长上滑回桌面。", flush=True)
        args = [str(ROOT / "scripts/run-mobile-ui.sh")]
        if locale:
            args.extend(["--locale", locale])
        return subprocess.run(args + (["--headless"] if capture else []), check=True)
    if name == "history":
        from android_history import report as history
        return history(RUNS)
    env = environment()
    if documents:
        env.pop("BNDROID_APK_STATIC_LAUNCH", None)
        env["BNDROID_APK_DOCUMENTS"] = "1"
        if edit_copy is not None:
            env["BNDROID_APK_EDIT_COPY"] = "1"
        if textpad:
            env["BNDROID_APK_TEXTPAD"] = "1"
        if save_to is not None:
            env["BNDROID_APK_SHARE_OUT"] = str(save_to)
            env["BNDROID_APK_SAVE_TO"] = "1"
        else:
            print("文档保存在临时磁盘，退出后清空。加 --save-to 已有目录可导出一个新文件。")
    if notifications:
        env.pop("BNDROID_APK_STATIC_LAUNCH", None)
        env["BNDROID_APK_NOTIFICATIONS"] = "1"
        print("本次允许应用在虚拟机内显示通知，下拉查看，横滑清除。退出后清空。")
        if name == "notes":
            print("保存一份草稿后，从顶部下拉查看版本。点通知返回笔记。")
    if picker_demo or picker_files is not None:
        env.pop("BNDROID_APK_STATIC_LAUNCH", None)
        env["BNDROID_APK_PICKER"] = candidates
        if picker_demo:
            env["BNDROID_APK_PICKER_DEMO"] = "1"
        if edit_copy is not None:
            print("已准备可编辑副本。原文件保持只读。请只使用可信应用，截图和运行记录可能保留文件名和内容。")
        else:
            print("已准备只读候选文件。请选择可信应用，它有能力读取全部候选内容，文件名和内容可能出现在截图中。")
        if name == "notes":
            print("点随手记顶部的文件夹，选择文件后点打开。文字追加到草稿，图片仅供预览。")
    if paired:
        env.pop("BNDROID_APK_STATIC_LAUNCH", None)
        env["BNDROID_APK_PAIR"] = "demo" if name == "pair" else "notes" if pair_notes else str(local_path(pair_with))
        if send_to_notes is not None:
            env["BNDROID_APK_PAIR_ACTION"] = send_to_notes
            print("将自动点击指定分享按钮，把图片发送给随手记，并校验接收内容。请只用公开测试图片。")
        print("两个应用共用一次启动，前台应用可以读写本次会话的纯文本剪贴板。请只使用相互信任的应用。")
        print("底部长上滑回桌面，轻点切换卡片进入另一个应用。F12 结束两项任务。")
        if name == "pair":
            print("可在随手记输入 41，按 Ctrl+A、Ctrl+C，切换到计数器后点粘贴数值、加一、复制数值，再回随手记按 Ctrl+V。")
            print("点「分享」可将数值追加到随手记。点「分享图片卡片」可发送一张只读图片，轻点预览即可关闭。")
    if check_home:
        env["BNDROID_APK_HOME_CHECK"] = "1"
    if share_out is not None:
        env.pop("BNDROID_APK_STATIC_LAUNCH", None)
        env["BNDROID_APK_SHARE_OUT"] = str(share_out)
        if share_action:
            env["BNDROID_APK_SHARE_ACTION"] = share_action
    if locale is not None:
        env["BNDROID_ANDROID_LOCALE"] = locale
    requests = [(kind, value) for kind, value in (("view", view), ("send", share_text), ("search", search))
                if value is not None]
    if open_file is not None:
        if requests or name not in ("apk", "notes") or tcp is not None:
            raise ValueError("--open-file 适用于本地 APK 或随手记，不能与其他启动请求或 TCP 转发同时使用。")
        from android_document import prepare
        facts = prepare(env, open_file, mime_type, notes=name == "notes")
        if send_to_notes is not None and (facts["mime"] not in ("image/png", "image/jpeg", "image/webp")
                                          or facts["size"] > 6 * 1024 * 1024):
            raise ValueError("自动分享需要 6 MiB 以内的 PNG、JPEG 或 WebP 图片。")
        print(f"只读文件  {facts['mime']} · {facts['size']:,} 字节。应用可读取文件名和全部内容。")
        print("仅向信任的应用提供文件。应用存档、日志和截图可能保留内容。")
    elif mime_type is not None and view is None:
        raise ValueError("--mime-type 需要 --view 或 --open-file。")
    if requests:
        from android_entry import encode
        if len(requests) != 1 or not (name == "apk" or name == "notes" and share_text is not None
                                      or name == "contacts" and search is not None):
            raise ValueError("启动请求适用于本地 APK、随手记分享和通讯录搜索。")
        if name == "notes" and len(share_text.encode("utf-16-le")) > 4000:
            raise ValueError("随手记最多接收 2000 个 UTF-16 单元。")
        env["BNDROID_APK_ENTRY"] = encode(*requests[0], mime_type)
        print("请求将交给所选应用。命令历史、应用日志或截图可能保留内容，请勿输入敏感信息。")
    if profile is not None:
        from android_checkpoint import validate_name
        if name not in ("apk", "notes", "opencalc", "paint", "clock") or temporary_contacts or vcard is not None:
            raise ValueError("存档适用于本地 APK、随手记、OpenCalc、画板和时钟，不能同时使用临时通讯录。")
        env.pop("BNDROID_APK_STATIC_LAUNCH", None)
        env["BNDROID_APK_PROFILE"] = validate_name(profile)
    if vcard is not None:
        from android_vcard import load
        path = Path(vcard).expanduser().absolute()
        _, facts = load(path)
        env["BNDROID_APK_VCARD"] = str(path)
        env["BNDROID_APK_VCARD_SHA256"] = facts["sha256"]
        temporary_contacts = name == "apk"
        print(f"使用 {facts['count']} 张临时名片。仅传入姓名、电话和邮箱。应用可以读取这些信息，日志或截图可能留存。")
    if settle is not None:
        from android_preview import settle_seconds
        if name != "apk" or not capture:
            raise ValueError("--settle 需要 --apk 或 --demo album 并指定 --capture")
        env["BNDROID_APK_SETTLE_SECONDS"] = str(settle_seconds(settle))
    if name in ("apk", "inspect"):
        apk = local_path(apk)
        info = inspect_apk(apk, env)
        if info.get("expansions"):
            from android_expansion import pin
            if "BNDROID_APK_PAIR" in env or profile:
                raise ValueError("自研内核的 OBB 只支持单应用临时会话。")
            env.pop("BNDROID_APK_STATIC_LAUNCH", None)
            env["BNDROID_APK_OBB_SHA256"] = pin(info["expansions"])
        if reader:
            from android_reader import verify
            verify(info["package"], info["install_sha256"], info["signers"], facts)
            env["BNDROID_APK_READER_DEMO"] = "1"
        if photos is not None:
            from android_album import request, verify
            if album_demo:
                verify(info["package"], info["apk_sha256"], info["signers"])
                env["BNDROID_APK_ALBUM_DEMO"] = "1"
            env.pop("BNDROID_APK_STATIC_LAUNCH", None)
            env["BNDROID_APK_ALBUM"], env["BNDROID_APK_TEMPORARY_MEDIA"] = request(
                photos, info["permissions"], info["target"])
            print(f"本次只读相册有 {len(photos)} 张图片。仅使用选中的照片，应用可读取图片及其元数据，截图和日志可能保留内容。")
        if textpad:
            from android_documents import verify
            verify(info["package"], info["apk_sha256"], info["signers"])
        if pair_notes and info["package"] == "org.bndroid.notes":
            raise ValueError("请选择与随手记不同的 APK。")
        if pair_with is not None:
            peer = inspect_apk(Path(env["BNDROID_APK_PAIR"]), env)
            if peer.get("expansions"):
                raise ValueError("自研内核的 OBB 只支持单应用临时会话。")
            if peer["package"] == info["package"]:
                raise ValueError("请选择两个包名不同的 APK。")
            describe(peer)
            env["BNDROID_APK_PAIR_COMPONENT"] = choose(peer, None, interactive) or peer["default"]
            env["BNDROID_APK_PAIR_HASH"] = peer["install_sha256"]
        describe(info)
        if name == "inspect":
            if info["issues"] or not (info["entries"] or info.get("intent_filters")):
                raise ValueError("未找到可直接启动的入口。")
            return
        if "BNDROID_APK_ENTRY" in env:
            from android_entry import select
            if info["issues"]:
                raise ValueError("安装检查未通过。")
            component = select(info["intent_filters"], env["BNDROID_APK_ENTRY"], component, interactive=interactive)
            print("接收请求的页面  " + component)
            if temporary_media:
                from android_document import media_grants
                grants = media_grants(info["permissions"], info["target"], facts["mime"])
                env["BNDROID_APK_TEMPORARY_MEDIA"] = str(grants)
                print("已启用临时媒体库，仅读取本次导入的媒体，不连接本机照片库。")
        else:
            component = choose(info, component, interactive)
        if tcp is not None:
            if "android.permission.INTERNET" not in info["permissions"]:
                raise ValueError("应用没有声明 INTERNET，无法启用 TCP 转发。")
            env.pop("BNDROID_APK_STATIC_LAUNCH", None)
            from android_tcp import mappings, routes, specification
            policy = mappings([tcp] if isinstance(tcp, str) else tcp, resolve=True)
            env["BNDROID_APK_TCP"] = specification(policy)
            print("本次应用可读写以下 TCP 服务，连接记录会保留在本机。")
            for route in routes(policy):
                print(f"  {route.get('name', route['address'])}:{route['port']} → {route['target']}")
        if temporary_contacts:
            if "android.permission.READ_CONTACTS" not in info["permissions"]:
                raise ValueError("应用没有声明读取联系人权限，无法启用临时通讯录。")
            env["BNDROID_APK_TEMPORARY_CONTACTS"] = "1"
            if vcard is None:
                print("已选择空白临时通讯录。按清单允许读写临时联系人并查询空账户列表。退出后清空，无法访问本机通讯录。")
        env["BNDROID_APK_SHA256"] = info["apk_sha256"]
        env["BNDROID_APK_SET_SHA256"] = info["install_sha256"]
        if flow is not None:
            from android_flow import check_identity, load_flow
            keyboard = []
            plan = load_flow(flow, keyboard=keyboard)
            if keyboard:
                env["BNDROID_APK_KEYS"] = json.dumps(keyboard)
            check_identity(plan, info["package"], component or info["default"], info["install_sha256"])
            env["BNDROID_APK_FLOW"] = json.dumps(plan, separators=(",", ":"))
            print(f"已核对安装包与操作脚本，共 {len(plan['steps'])} 步操作。")
    preflight(env, name in ("paint", "clock", "contacts", "contact-card", "suite", "check"),
              name in ("counter", "suite", "check"), relay=name == "relay")
    if name == "check":
        return
    RUNS.mkdir(exist_ok=True, parents=True)
    with (RUNS / ".demo.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as error:
            raise ValueError("另一场演示正在使用构建目录。请先结束该会话。") from error
        if name == "suite":
            folders, failed = [], []
            cases = list(ALL_DEMOS if with_clock else DEMOS)
            if with_opencalc:
                cases.append("opencalc")
            if with_bill:
                cases.append("bill")
            if with_address:
                cases.append("address")
            if with_contacts:
                cases.append("contacts")
            for case in cases:
                try:
                    folder = run_demo(case, env, True)
                    folders.append(folder)
                except (OSError, ValueError, subprocess.SubprocessError) as error:
                    failed.append(REVIEW_CASES[case][0] + "  " + str(error))
            if failed:
                raise ValueError("以下演示未通过\n" + "\n".join(failed))
            report(folders)
        elif name == "apk":
            return run(name, env, capture, apk, component)
        else:
            run_demo(name, env, capture)


def run_demo(name, env, capture):
    if name == "pair":
        return run("notes", env, capture)
    if name == "gestures":
        return run("notes", dict(env, BNDROID_APK_GESTURES="1"), capture)
    if name == "contact-card":
        from android_contacts import card_wire
        env = dict(env, BNDROID_APK_ENTRY=card_wire())
    if name == "contacts" and "BNDROID_APK_ENTRY" in env:
        return run("contact-query", env, capture=capture)
    if name == "contacts" and capture and "BNDROID_APK_VCARD" not in env:
        # The deterministic SDK capture uses only the published fictional cards.
        from android_vcard import SAMPLE, load
        _, facts = load(SAMPLE)
        env = dict(env, BNDROID_APK_VCARD=str(SAMPLE), BNDROID_APK_VCARD_SHA256=facts["sha256"],
                   BNDROID_APK_CONTACT_SEARCH="1")
    if name == "relay":
        from android_relay import launch as relay
        return relay(ROOT, env, capture, run)
    if name == "opencalc":
        return calculator(env, capture)
    if name == "address":
        import android_address
        folder = android_address.launch(ROOT, env, capture, run)
        if capture:
            validate_capture(folder)
        return folder
    if name == "bill":
        import android_bill
        folder = android_bill.launch(ROOT, env, capture, run)
        if capture:
            validate_capture(folder)
        return folder
    return run(name, env, capture=capture)


ERRORS = (OSError, ValueError, KeyError, TypeError, AttributeError, subprocess.SubprocessError)


def guide():
    print("""
Bndroid  ·  Android 应用快速上手

首次运行
  选 31，一键打开 Android SDK 多应用演示，使用临时盘、四语键盘、两张照片和本地已校验样例。
  选 30，独立使用本机 Android SDK 兼容模式。可直接回车打开桌面，或拖入本地 APK。
  ./Bndroid.command --android --apk 主应用.apk --install 第二个.apk --locale zh-CN
  仅此模式使用完整的临时 Android 16 模拟器，单独记录。默认关闭无线连接，--online 才开启网络。
  该模式关闭窗口即可结束，--photo 和 --picker-file 会把文件复制到临时 Android 共享存储。
  启动后，可把可信 APK 拖入本终端按回车追加安装。输入 apps 列出应用，open 1 打开第一个，open 0 返回随手记。
  输入 home 回到桌面，wide 横屏，tall 竖屏。桌面中央上下滑动可打开应用库或搜索，顶部下拉是状态栏。
  下方自研内核的访问范围、退出按键和单文件只读授权不适用于本模式。
  选 35，打开明信片，体验带主扩展包和补丁包的本地应用。另可用 --android --demo postcards 进入临时 SDK 设备。
  选 33，用系统相机切换前后虚拟镜头、拍照和回看。不会访问 Mac 的摄像头或麦克风。
  选 34，用 Just Player 播放离线短片。需要带 drawtext 和 libx264 的 ffmpeg 以及 .bndroid/demos/com.brouken.player_2174.apk。
  选 32，用 MuPDF mini 阅读两页示例 PDF。请先将 F-Droid 的 com.artifex.mupdf.mini.app_270.apk 放到 .bndroid/demos/。
  选 29，使用原版 Fossify Gallery 1.14.3 查看示例相册。请先将 gallery-52-foss-arm64-v8a-release.apk 放到 .bndroid/demos/。
  也可用 --apk 图库.apk --photo 照片1.jpg --photo 照片2.png，仅读取明确选择的图片，保留图片元数据。
  选 28，使用原版 TextPad 1.31.4 编辑并按 Ctrl+S 保存。请先将 TextPad-v1.31.4.apk 放到 .bndroid/demos/。
  用 --demo edit 可把示例文本打开为可编辑副本。用 --apk 编辑器.apk --edit-copy 文件路径可打开指定副本。
  也可用 --apk 编辑器.apk --documents。默认临时保存，指定 --save-to 现有目录后，按 F12 退出可导出一个新文件。
  选 27，随手记保存版本后，从顶部下拉查看通知，点按返回应用或横滑清除。
  本地 APK 可用 --notifications 接收虚拟机内的通知，需要在清单中声明通知权限。
  选 26，在随手记里点文件夹，可多选导入示例文字和图片。
  命令行使用 --demo notes 或 --apk 应用.apk，加 --picker-file 文件路径，每个文件指定一次。
  选 25 在同一台虚拟机中打开随手记和计数器。沿底栏横滑直接切换，短上滑浏览后台，长上滑回桌面。
  顶部下拉可调亮度、切换壁纸或系统语言。点桌面日期看日历，点时间用秒表。F12 关闭两项任务。
  命令行可用 --demo pair，也可用 --apk 主应用.apk --pair-with 第二个.apk。仅使用可信的不同包名。
  选 6 检查环境。需要仓库指定的 Rust、Python 3.10+、JDK、QEMU 和本机 Android SDK。
  SDK 使用平台 36、构建工具 36.1.0、NDK 27.1.12297006 及 API 36.1 的
  Google Play arm64-v8a 系统镜像。首次会读取 SDK、构建系统，请等待画面显示。
  旧版缓存会自动补齐系统开关，需要 dump.erofs 和 debugfs，并临时占用数 GB 磁盘。
  在 Apple Silicon 上优先使用 HVF，软件模拟会更慢。一次只启动一个会话。

体验应用
  选 1 用鼠标按住并拖动绘画。选 2 点编辑框或按 F3 打开触摸键盘。
  触摸键盘上方可选 ABC、拼音、日本語、한국어。右下角的向下箭头可收起键盘。
  F2 拼音输入 nihao 选 1 得到你好，F4 日语输入 nihongo 选 3 得到日本語。
  F5 韩语输入 gksrmf 得到 한글。再次按当前模式的快捷键回到英文。
  选 2 保存两版后可点「查找版本」。输入前缀或留空搜索，选中一项会替换当前草稿。
  选 8 打开时钟，切到秒表后可开始、暂停或清零。退出后不会触发闹钟。
  选 10 打开本机原版 OpenCalc 3.2.1。按 6 × 7 = 可看到 42。
  选 11 打开「一起算」，输入 100，选 3 人，再输入 .02。点「暂存」，清空金额、
  改回 2 人，再点「取回」。仅保留本次会话中最后暂存的一份账单。
  选 12 试用临时名片，可自行编辑或填入示例。保存后点「详情」，可复制电话和邮箱。
  选 13 打开原版空白通讯录。选 14 查看三张虚构名片，点击搜索框，输入 ada。
  退出搜索，点 Ada Chen 查看电话和邮箱，按 Esc 返回列表。当前无法拨号或发送消息。
  也可以用 ./Bndroid.command --demo directory --search ada 直接打开搜索结果。
  选 18 通过链接直达 Ada Chen 的详情。随手记接收文字可运行
  ./Bndroid.command --demo notes --share-text '周六去图书馆'。
  选 19 拖入 UTF-8 文本，也可直接回车使用示例。选 20 先拖入 APK，再拖入一个文件。
  用 ./Bndroid.command --demo notes --open-file 路径.txt 打开文本，点保存写入笔记。
  选 21 启动手机桌面。上滑解锁，点击图标，顶部下拉，左侧向右滑返回，底部短上滑看最近使用。
  选 22 在 Android 随手记中体验手势。顶部下拉可调亮度，边缘向内滑返回，底部上滑暂停当前页面。
  点击后台卡片恢复，上滑卡片关闭。两项均使用临时磁盘，桌面与 Android 应用分开启动。
  本地 APK 可用 --open-file 传入一个只读文件，自研内核上限 8 MiB，SDK 第三方应用上限 1 GiB，只应交给信任的应用。
  若图库要求照片权限，可追加 --temporary-media，仅允许读取导入的照片或视频。
  本地 APK 可选 --share-text 文字、--search 搜索词或 --view 链接 [--mime-type 类型]。
  使用自己的名片时运行 ./Bndroid.command --demo contacts --vcard 路径.vcf。
  --apk 也可搭配 --vcard，只向信任的应用提供数据。默认不导入名片，不读取本机通讯录。
  退出后清空，截图和应用日志可能包含联系人信息。
  点击窗口使键盘生效。Esc 返回，F12 正常退出，部分键盘需同时按 Fn。
  Esc 依次取消拼写、收起触摸键盘、返回。交互窗口最长运行约十分钟。

运行自己的 APK
  只使用可信签名应用。选 7 查看签名、大小、权限和入口，选 4 运行。
  将单个 APK 或含 base.apk 和配套分包的文件夹拖到终端，再按回车。
  带 toc.pb 的 APKS 可自动匹配 API 36、arm64-v8a、320 dpi 和当前语言。
  --demo、--inspect、--apk 支持 --locale en-US、zh-CN、ja-JP、ko-KR。
  无索引 APKS、XAPK 和未加密 APKM 请先选好一组分包。
  XAPK 可包含 Android/obb/包名/ 下的 main 和 patch 扩展文件。请使用可信来源，APK 签名不覆盖 OBB。
  --apk 可选 --temporary-contacts，按清单允许读写临时通讯录并查询空账户列表。
  该通讯录初始为空，退出后清除。应用日志和截图可能包含你输入的文字。
  默认离线。选 17 可体验本地留言板，两个临时 HTTPS 服务随演示退出而停止。
  给自己的应用加 --tcp 10.0.2.2:8080=127.0.0.1:8080 可访问本机指定服务。
  域名可用 --tcp api.example.com:443，启动前固定一个公网 IPv4。内网服务请用域名:端口=IP:端口。
  可重复使用 --tcp 指定至多 16 个服务，跨域跳转也要指定目标。
  应用需声明 INTERNET。声明 ACCESS_NETWORK_STATE 的应用可以查询虚拟网络并接收回调。
  仅连接可信服务。虚拟网络只通往指定服务，不提供通用联网、相机、GPU 或 Google Play 服务。
  看到首屏只表示能显示画面，需继续检查实际功能。权限不足可能导致应用主动退出。

临时数据和复核
  默认退出后清空。每个应用有 8 MiB 文件空间。选 15 继续上次保存的笔记，选 16 保存本地 APK 数据。
  命令行加 --profile work 可重复使用同名存档。存档位于 .bndroid/app-files/，不加密。
  仅相同签名和安装包可以读回，版本变化请使用新存档。通过 F12 正常退出后等待终端确认。
  选 2 和 4 仍然使用临时数据。临时通讯录无法与存档同时启用。
  使用 --apk 应用.apk --pair-notes 可把应用中的图片或纯文本分享给随手记。可加 --open-file 指定主应用打开的文件。
  选 25，在计数器点「分享图片卡片」，再点「发送给随手记」。图片只供预览，保存笔记只会写入文字。
  选 24，拖入已有文件夹，在随手记输入文字后点顶部的分享图标，再点「保存到 Mac」。
  本地可信 APK 可加 --share-out 文件夹，单次最多导出一个 6 MiB 文件。按 F12 退出后查看结果。
  按 F12 退出会清理临时磁盘。截图和日志保留在 .bndroid/art-runtime/，请避免输入敏感内容。
  选 9 查看本机历史和未通过的原因。选 5 统一验收前三项，会依次启动三次虚拟机。
  要连同时钟、计算器、分账应用、临时名片和原版通讯录一起验收，在项目目录运行以下命令。
    ./Bndroid.command --suite --with-clock --with-opencalc --with-bill --with-address --with-contacts

  交互窗口底部长上滑回桌面，短上滑看后台。桌面计算器可复制结果，点应用图标继续并按 Ctrl+V 粘贴。
  命令行给 --apk 和 --capture 加 --check-home 可核对真实应用的桌面往返。

  本地 APK 截图可指定 --settle 12 等待内容加载，或 --flow 文件名.json 逐步操作。
  只查看本说明不会启动虚拟机。""")
    print("  详细环境要求  " + str(ROOT / "docs/milestones/androidbox/APK_BINDING.md"))
    print("  计算器路径    " + str(CALC_APK))
    print("  脚本示例      " + str(CALC_FLOW))


MENU_LABELS = {
    "en-US": (
        "Paint", "Notes", "Counter", "Open APK", "Run capture suite", "Check environment",
        "Inspect APK", "Clock", "Compatibility history", "OpenCalc", "Split a bill", "Contact card",
        "Contacts", "Search contacts", "Saved notes · F12 to save", "Saved APK · Local unencrypted data",
        "Local message board", "Contact details", "Open text in Notes", "Open file in APK",
        "Phone desktop", "Android gestures",
    ),
    "ja-JP": (
        "ペイント", "メモ", "カウンター", "APK を開く", "一括検証", "環境の確認", "APK を調べる",
        "時計", "互換性の履歴", "OpenCalc", "割り勘", "連絡先カード", "連絡先", "連絡先の検索",
        "保存メモ · F12 で保存", "APK の保存データ · 暗号化なし", "ローカル伝言板", "連絡先の詳細",
        "メモでテキストを開く", "APK でファイルを開く", "ホーム画面", "Android ジェスチャー",
    ),
    "ko-KR": (
        "그림판", "메모", "카운터", "APK 열기", "일괄 검증", "환경 확인", "APK 검사", "시계",
        "호환성 기록", "OpenCalc", "정산", "연락처 카드", "연락처", "연락처 검색", "저장된 메모 · F12로 저장",
        "APK 저장 데이터 · 암호화 안 됨", "로컬 게시판", "연락처 상세", "메모에서 텍스트 열기",
        "APK로 파일 열기", "홈 화면", "Android 제스처",
    ),
}


def menu():
    locale = None
    options = [*DEMOS, "apk", "suite", "check", "inspect", "clock", "history", "opencalc", "bill", "address",
               "contacts", "directory", "saved-notes", "saved-apk", "relay", "contact-card", "file-notes", "file-apk", "desktop", "gestures"]
    while True:
        language = locale or "zh-CN"
        if language == "zh-CN":
            print("\nBndroid  ·  Android 16 应用\n")
            print("  1  原版画板        鼠标绘画")
            print("  2  随手记          拼音输入、查找和读回历史版本")
            print("  3  计数器          原生库、页面跳转和结果回传")
            print("  4  本地 APK        打开 APK、分包文件夹或 APKS / XAPK / APKM")
            print("  5  统一验收        顺序运行前三项，保存截图和报告")
            print("  6  检查运行环境    不启动虚拟机")
            print("  7  检查本地 APK    查看签名、权限和启动入口，不运行应用")
            print("  8  原版时钟        本机 SDK 的时钟应用，限前台演示")
            print("  9  兼容性记录      离线复核运行结果和接口诊断")
            print(" 10  OpenCalc        第三方离线计算器" + ("" if CALC_APK.is_file() else "（需要本地 APK）"))
            print(" 11  一起算          输入账单金额和人数，按分平摊")
            print(" 12  临时名片        编辑联系人、查看详情、复制电话和邮箱")
            print(" 13  原版通讯录      本机 SDK 的通讯录，使用独立临时数据")
            print(" 14  通讯录搜索      用原版通讯录浏览和搜索三张虚构名片")
            print(" 15  随手记存档      读回上次保存的笔记，F12 退出后保存在本机")
            print(" 16  本地 APK 存档   同一安装包可继续上次进度，文件未加密")
            print(" 17  本地留言板      向临时 HTTPS 服务发送留言并读回")
            print(" 18  联系人详情      用链接直接打开原版通讯录中的 Ada Chen")
            print(" 19  读入文本        用随手记打开 UTF-8 文件，原文件只读")
            print(" 20  用 APK 打开文件  选择本机应用与文件，使用只读副本")
            print(" 21  手机桌面        雪山壁纸、控制中心、应用列表与最近使用")
            print(" 22  Android 手势    随手记中下拉、侧滑、上滑后台和回桌面")
        else:
            print("\nBndroid  ·  Android 16  ·  " + language + "\n")
            for i, title in enumerate(MENU_LABELS[language], 1):
                print(f" {i:2}  {title}")
        print(" 23  Language  ·  简体中文  ·  日本語  ·  한국어")
        print(" 24  " + {"zh-CN": "分享随手记      选择 Mac 导出目录，在应用内点分享",
                        "en-US": "Share a note · Choose an export folder on Mac",
                        "ja-JP": "メモを共有 · Mac の保存先を選択",
                        "ko-KR": "메모 공유 · Mac에 저장할 폴더 선택"}[language])
        print(" 25  " + {"zh-CN": "双应用切换      随手记与计数器同时运行",
                        "en-US": "Two apps · Notes and Counter",
                        "ja-JP": "アプリの切り替え · メモとカウンター",
                        "ko-KR": "앱 전환 · 메모와 카운터"}[language])
        print(" 26  " + {"zh-CN": "文件选择器      在随手记中选择文字和图片",
                        "en-US": "Files · Choose text and images in Notes",
                        "ja-JP": "ファイル · メモにテキストと画像を読み込む",
                        "ko-KR": "파일 · 메모에서 텍스트와 이미지 선택"}[language])
        print(" 27  " + {"zh-CN": "通知中心        保存笔记后下拉查看和点按",
                        "en-US": "Notifications · Save a note and pull down",
                        "ja-JP": "通知 · メモを保存して下にスワイプ",
                        "ko-KR": "알림 · 메모 저장 후 아래로 밀기"}[language])
        print(" 28  " + {"zh-CN": "TextPad         原版编辑器，新建临时文档",
                        "en-US": "TextPad · Edit a temporary document",
                        "ja-JP": "TextPad · 一時ファイルの編集",
                        "ko-KR": "TextPad · 임시 문서 편집"}[language])
        print(" 29  " + {"zh-CN": "相册            用原版 Gallery 浏览雪山与海湾",
                        "en-US": "Gallery · Browse two local photos",
                        "ja-JP": "ギャラリー · 2 枚の写真を表示",
                        "ko-KR": "갤러리 · 로컬 사진 두 장 보기"}[language])
        print(" 30  " + {"zh-CN": "Android SDK     临时系统桌面和本地 APK",
                        "en-US": "Android SDK · Temporary device and local APK",
                        "ja-JP": "Android SDK · 一時デバイスとローカル APK",
                        "ko-KR": "Android SDK · 임시 기기와 로컬 APK"}[language])
        print(" 31  " + {"zh-CN": "一键体验        Android SDK、四语键盘和本地演示应用",
                        "en-US": "Try the phone · Android SDK, keyboard and demo apps",
                        "ja-JP": "スマホ体験 · Android SDK、キーボードとデモアプリ",
                        "ko-KR": "휴대전화 체험 · Android SDK, 키보드와 데모 앱"}[language])
        print(" 32  " + {"zh-CN": "PDF 阅读        用 MuPDF mini 打开两页图文",
                        "en-US": "Read a PDF · Two illustrated pages in MuPDF mini",
                        "ja-JP": "PDF 閲覧 · MuPDF mini で 2 ページの冊子を読む",
                        "ko-KR": "PDF 읽기 · MuPDF mini로 삽화가 있는 두 페이지 보기"}[language])
        print(" 33  " + {"zh-CN": "系统相机        切换虚拟镜头、拍照和回看",
                        "en-US": "Camera · Switch virtual lenses, shoot and review",
                        "ja-JP": "カメラ · 仮想レンズの切り替え、撮影と確認",
                        "ko-KR": "카메라 · 가상 렌즈 전환, 촬영 및 사진 확인"}[language])
        print(" 34  " + {"zh-CN": "视频播放        用 Just Player 播放一分钟短片",
                        "en-US": "Video · A one-minute film in Just Player",
                        "ja-JP": "動画 · Just Player で 1 分間の映像を再生",
                        "ko-KR": "동영상 · Just Player에서 1분 영상 재생"}[language])
        print(" 35  " + {"zh-CN": "明信片          用本地 XAPK 打开两幅风景",
                        "en-US": "Postcards · Two landscapes in a local XAPK",
                        "ja-JP": "絵はがき · ローカル XAPK で 2 枚の風景を開く",
                        "ko-KR": "엽서 · 로컬 XAPK로 풍경 두 장 감상하기"}[language])
        print("  ?  使用说明 (中文)     0  Exit / 退出 / 終了 / 종료\n")
        choice = input("› ").strip()
        if choice == "35":
            from android_postcards import launch as postcards
            try:
                postcards(language, False, False)
            except ERRORS as error:
                print(error, file=sys.stderr)
            continue
        if choice in ("30", "31", "33", "34"):
            try:
                from android_device import run
                if choice in ("33", "34"):
                    run(locale=language, keyboard=True, camera_demo=choice == "33", video=choice == "34")
                    continue
                if choice == "31":
                    run(locale=language, phone=True)
                    continue
                raw = input({"zh-CN": "可拖入多个 APK，打开第一个。直接回车进入桌面",
                             "en-US": "Drop one or more APKs to launch the first, or press Enter for Home",
                             "ja-JP": "複数の APK を追加して先頭を開く、または Enter でホームへ",
                             "ko-KR": "APK를 여러 개 놓으면 첫 번째 앱이 열립니다. Enter로 홈 열기"}[language] + "  › ")
                paths = apk_selection(raw)
                run(paths[0] if paths else None, installs=paths[1:], locale=language)
            except ERRORS as error:
                print(error, file=sys.stderr)
            except KeyboardInterrupt:
                print("\n已中断本次 SDK 会话。", file=sys.stderr)
            continue
        if choice in ("25", "26", "27", "28", "29", "32"):
            try:
                launch({"25": "pair", "26": "picker", "27": "notifications", "28": "textpad",
                        "29": "album", "32": "reader"}[choice],
                       interactive=True, locale=locale)
            except ERRORS as error:
                print(error, file=sys.stderr)
            continue
        if choice == "23":
            print("  1  English    2  简体中文    3  日本語    4  한국어")
            selected = input("› ").strip()
            if selected in ("1", "2", "3", "4"):
                locale = SUPPORTED_LOCALES[int(selected) - 1]
            continue
        if choice in ("?", "？"):
            guide()
            continue
        if choice in ("0", "q", "Q"):
            return
        if choice == "24":
            try:
                folder = input({"zh-CN": "拖入已有导出目录，直接回车取消",
                                "en-US": "Drop an existing folder or press Enter to cancel",
                                "ja-JP": "保存先フォルダをドロップ、空欄で中止",
                                "ko-KR": "저장할 폴더를 드래그하거나 Enter로 취소"}[language] + " › ").strip()
                if folder:
                    launch("notes", interactive=True, locale=locale, share_out=dropped_path(folder))
            except ERRORS as error:
                print(error, file=sys.stderr)
            continue
        if choice not in {str(i) for i in range(1, len(options) + 1)}:
            print("0 – 26")
            continue
        try:
            name = options[int(choice) - 1]
            profile = "default" if name.startswith("saved-") else None
            with_file = name.startswith("file-")
            name = name.removeprefix("saved-").removeprefix("file-")
            apk = local_path(input("APK / APKS / XAPK / APKM › ")) if name in ("apk", "inspect") else None
            document = None
            if with_file:
                path = input({"zh-CN": "拖入文件，直接回车使用示例或取消", "en-US": "File, Enter for sample or cancel",
                              "ja-JP": "ファイル、空欄で例を開くか中止", "ko-KR": "파일, 빈칸으로 예시 열기 또는 취소"}[language] + " › ").strip()
                if not path and name == "apk":
                    continue
                document = dropped_path(path) if path else ROOT / "fixtures/art-runtime/notes/example.txt"
            launch(name, apk, interactive=True, profile=profile, open_file=document,
                   locale=None if name in ("suite", "history", "check") else locale)
        except ERRORS as error:
            print(f"\n{error}", file=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--guide", action="store_true", help="查看中文操作说明，不启动虚拟机")
    group.add_argument("--demo", choices=[*REVIEW_CASES, "directory", "relay", "contact-card", "desktop", "gestures", "pair", "picker", "notifications", "textpad", "album", "android", "phone", "edit", "reader", "camera", "video", "postcards"], help="运行本地演示")
    group.add_argument("--apk", type=Path, help="运行 APK、分包目录、APKS 或单版本 XAPK / APKM")
    group.add_argument("--inspect", type=Path, metavar="APK", help="查看本地 APK 签名和入口，不启动虚拟机")
    group.add_argument("--check", action="store_true", help="检查运行环境")
    group.add_argument("--suite", action="store_true", help="顺序验收画板、随手记、计数器，可加入时钟、计算器、分账、临时名片和原版通讯录")
    group.add_argument("--history", action="store_true", help="从已有记录生成本机兼容性报告，不启动虚拟机")
    group.add_argument("--review", type=Path, nargs="+", metavar="RUN", help="复核三至八份现有记录，不启动虚拟机")
    parser.add_argument("--android", action="store_true", help="使用单独的本机 Android 16 SDK 模拟器和临时磁盘")
    parser.add_argument("--install", action="append", type=Path, metavar="APK", help="在 --android 临时系统中另装应用，可重复")
    parser.add_argument("--camera", action="store_true", help="使用 SDK 虚拟后置场景与模拟前置镜头")
    parser.add_argument("--camera-poster", type=Path, metavar="IMAGE", help="将 PNG 或 JPEG 放到 SDK 虚拟相机的墙上")
    parser.add_argument("--landscape", action="store_true", help="在 --android 上让支持旋转的应用优先使用横屏")
    parser.add_argument("--bndroid-keyboard", action="store_true", help="在 --android 临时设备启用 Bndroid 四语输入法")
    parser.add_argument("--online", action="store_true", help="允许 --android 临时系统联网")
    parser.add_argument("--with-opencalc", action="store_true", help="统一验收时加入原版 OpenCalc 3.2.1")
    parser.add_argument("--with-contacts", action="store_true", help="统一验收时加入 SDK 原版通讯录")
    parser.add_argument("--with-address", action="store_true", help="统一验收时加入临时名片")
    parser.add_argument("--with-bill", action="store_true", help="统一验收时加入分包分账应用")
    parser.add_argument("--with-clock", action="store_true", help="统一验收时加入原版时钟")
    parser.add_argument("--tcp", action="append", metavar="HOST:PORT[=IP:PORT]",
                        help="为本地 APK 添加一个指定 TCP 服务，可重复使用，最多 16 个")
    parser.add_argument("--share-out", metavar="DIR", help="允许可信应用通过分享面板导出一个文件到已有目录")
    parser.add_argument("--share-action", metavar="ID", help="截图时自动点击指定分享控件并确认导出")
    parser.add_argument("--profile", metavar="NAME", help="正常退出时保存应用文件，下次用同名存档继续")
    parser.add_argument("--capture", action="store_true", help="后台运行并截图")
    peer = parser.add_mutually_exclusive_group()
    peer.add_argument("--pair-with", type=Path, help="配合 --apk 在同一台临时虚拟机中启动第二个 APK")
    peer.add_argument("--pair-notes", action="store_true", help="在本地 APK 旁启动随手记，接收图片和文本")
    parser.add_argument("--send-to-notes", metavar="ID", help="截图时点指定分享控件，将 --open-file 图片发送给随手记")
    parser.add_argument("--check-home", action="store_true", help="使用 --apk --capture 核对应用恢复，或用 --android --capture 核对系统手势")
    parser.add_argument("--flow", type=Path, help="用 JSON 脚本输入文字、点击控件、核对结果并逐步截图")
    parser.add_argument("--settle", type=float, metavar="SECONDS", help="本地 APK 首帧后等待再截图，默认 5 秒，最多 60 秒")
    parser.add_argument("--locale", choices=SUPPORTED_LOCALES, help="选择桌面、Android 应用和分包语言")
    parser.add_argument("--component", help="指定 APK 中匹配启动请求的公开 Activity 全名")
    entry = parser.add_mutually_exclusive_group()
    entry.add_argument("--open-file", type=Path, metavar="PATH", help="打开一个只读文件，自研内核最多 8 MiB，SDK 第三方应用最多 1 GiB")
    entry.add_argument("--view", metavar="URI", help="将链接传给声明 VIEW 的页面")
    entry.add_argument("--share-text", metavar="TEXT", help="向应用或随手记分享纯文本")
    entry.add_argument("--search", metavar="QUERY", help="通过系统 SEARCH 操作传入搜索词")
    parser.add_argument("--documents", action="store_true", help="允许 APK 在临时磁盘中新建并编辑文档")
    parser.add_argument("--save-to", type=Path, metavar="DIR", help="退出时将新建或编辑的一个文档导出到已有目录")
    parser.add_argument("--edit-copy", type=Path, metavar="PATH", help="打开一个可编辑副本，最多 6 MiB，保留原件")
    parser.add_argument("--notifications", action="store_true", help="允许在客机通知中心显示当前应用的通知")
    parser.add_argument("--photo", action="append", type=Path, metavar="PATH",
                        help="将照片加入独立的 Android 只读相册，最多 8 张，合计 16 MiB")
    parser.add_argument("--picker-file", action="append", type=Path, metavar="PATH",
                        help="为应用内文件选择器添加一个只读文件，最多 8 个，合计 16 MiB")
    parser.add_argument("--mime-type", metavar="TYPE", help="为 --view 或 --open-file 指定 MIME 类型")
    parser.add_argument("--vcard", type=Path, metavar="FILE.vcf", help="向本次原版通讯录或受信 APK 导入临时名片")
    parser.add_argument("--temporary-media", action="store_true", help="让本地 APK 查询仅含本次图片或视频的临时媒体库")
    parser.add_argument("--temporary-contacts", action="store_true", help="为本地 APK 启用一次性空白通讯录和空账户列表")
    args = parser.parse_args()
    if args.demo == "postcards":
        from android_postcards import launch as postcards
        allowed = {"android", "demo", "capture", "locale"}
        if args.android:
            allowed.add("bndroid_keyboard")
        if any(k not in allowed and v is not None and v is not False for k, v in vars(args).items()):
            parser.error("明信片演示只使用固定的本地样例，可选 --android、--capture 和 --locale。")
        try:
            postcards(args.locale, args.android, args.capture)
        except ERRORS as error:
            print(error, file=sys.stderr)
            return 1
        except KeyboardInterrupt:
            print("已中断明信片演示。", file=sys.stderr)
            return 130
        return 0
    if (args.android or args.demo in ("android", "phone", "camera", "video") or args.install or args.online
            or args.bndroid_keyboard or args.landscape or args.camera or args.camera_poster is not None):
        from android_device import validate_options, run
        try:
            validate_options(args)
        except ValueError as error:
            parser.error(str(error))
        try:
            run(args.apk, installs=args.install, locale=args.locale, capture=args.capture, entry=args.component,
                settle=args.settle, online=args.online, flow=args.flow, photos=args.photo, files=args.picker_file,
                keyboard=args.bndroid_keyboard, tour=args.check_home, phone=args.demo == "phone",
                open_file=args.open_file, view=args.view, search=args.search, share_text=args.share_text,
                mime=args.mime_type, share_out=args.share_out, wide=args.landscape, reader=args.demo == "reader",
                camera=args.camera, poster=args.camera_poster, camera_demo=args.demo == "camera",
                video=args.demo == "video")
        except ERRORS as error:
            print(error, file=sys.stderr)
            return 1
        except KeyboardInterrupt:
            print("\n已中断本次 SDK 会话。", file=sys.stderr)
            return 130
        return 0
    if (args.documents or args.save_to or args.edit_copy) and not (args.apk or args.demo in ("textpad", "edit")):
        parser.error("--documents、--edit-copy 和 --save-to 需要 --apk、--demo textpad 或 --demo edit")
    if args.notifications and not (args.apk or args.demo in ("notes", "notifications")):
        parser.error("--notifications 需要 --apk 或 --demo notes")
    if args.photo and not args.apk:
        parser.error("--photo 需要 --apk")
    if args.picker_file and not (args.apk or args.demo == "notes"):
        parser.error("--picker-file 需要 --apk 或 --demo notes")
    if args.pair_notes and not args.apk:
        parser.error("--pair-notes 需要 --apk")
    if args.send_to_notes is not None and not (args.pair_notes and args.capture and args.open_file):
        parser.error("--send-to-notes 需要 --pair-notes、--open-file 和 --capture")
    if args.pair_with is not None and not args.apk:
        parser.error("--pair-with 需要 --apk")
    if (args.capture and not (args.apk or args.demo)) or (args.component and not args.apk):
        parser.error("--capture 需要 --apk 或 --demo，--component 需要 --apk")
    if args.view is not None and not args.apk:
        parser.error("--view 需要 --apk")
    if args.search is not None and not (args.apk or args.demo in ("directory", "contacts")):
        parser.error("--search 需要 --apk、--demo directory 或 --demo contacts")
    if args.share_text is not None and not (args.apk or args.demo == "notes"):
        parser.error("--share-text 需要 --apk 或 --demo notes")
    if args.temporary_media and not (args.apk and args.open_file):
        parser.error("--temporary-media 需要 --apk 和 --open-file")
    if args.open_file is not None and not (args.apk or args.demo == "notes"):
        parser.error("--open-file 需要 --apk 或 --demo notes")
    if args.mime_type is not None and args.view is None and args.open_file is None:
        parser.error("--mime-type 需要 --view 或 --open-file")
    if args.vcard is not None and not (args.apk or args.demo == "contacts"):
        parser.error("--vcard 需要 --apk 或 --demo contacts")
    if args.tcp is not None and not args.apk:
        parser.error("--tcp 需要 --apk")
    if (args.share_out is not None or args.share_action is not None) and not (args.apk or args.demo == "notes"):
        parser.error("--share-out 需要 --apk 或 --demo notes")
    if args.check_home and not (args.apk and args.capture):
        parser.error("--check-home 需要 --apk 和 --capture")
    if args.profile is not None and not (args.apk or args.demo):
        parser.error("--profile 需要 --apk 或 --demo")
    if args.temporary_contacts and not args.apk:
        parser.error("--temporary-contacts 需要 --apk")
    if args.locale and not (args.apk or args.inspect or args.demo):
        parser.error("--locale 需要 --demo、--inspect 或 --apk")
    if args.flow is not None and not (args.apk and args.capture):
        parser.error("--flow 需要 --apk 和 --capture")
    if args.with_contacts and not args.suite:
        parser.error("--with-contacts 需要 --suite")
    if args.with_address and not args.suite:
        parser.error("--with-address 需要 --suite")
    if args.with_bill and not args.suite:
        parser.error("--with-bill 需要 --suite")
    if args.with_opencalc and not args.suite:
        parser.error("--with-opencalc 需要 --suite")
    if args.with_clock and not args.suite:
        parser.error("--with-clock 需要 --suite")
    if args.settle is not None and not ((args.apk or args.demo == "album") and args.capture):
        parser.error("--settle 需要 --apk 或 --demo album 并指定 --capture")
    try:
        if args.guide:
            guide()
        elif args.history:
            launch("history")
        elif args.inspect:
            launch("inspect", args.inspect, locale=args.locale)
        elif args.review:
            report(args.review)
        elif args.check or args.suite or args.demo or args.apk:
            name = "check" if args.check else "suite" if args.suite else "apk" if args.apk else args.demo
            launch(name, args.apk, args.component, args.capture, settle=args.settle, with_clock=args.with_clock,
                   flow=args.flow, with_opencalc=args.with_opencalc, with_bill=args.with_bill, locale=args.locale,
                   temporary_contacts=args.temporary_contacts, with_address=args.with_address,
                   with_contacts=args.with_contacts, vcard=args.vcard, profile=args.profile, tcp=args.tcp,
                   view=args.view, search=args.search, share_text=args.share_text, mime_type=args.mime_type,
                   open_file=args.open_file, temporary_media=args.temporary_media,
                   share_out=args.share_out, share_action=args.share_action, check_home=args.check_home,
                   pair_with=args.pair_with, pair_notes=args.pair_notes, send_to_notes=args.send_to_notes,
                   picker_files=args.picker_file, notifications=args.notifications, documents=args.documents,
                   save_to=args.save_to, photos=args.photo, edit_copy=args.edit_copy)
        else:
            menu()
    except ERRORS as error:
        print(error, file=sys.stderr)
        return 1
    except EOFError:
        return 0
    except KeyboardInterrupt:
        print("\n演示已中断，未确认本次清理结果。", file=sys.stderr)
        return 130
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
