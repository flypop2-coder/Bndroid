"""Host scenario runner. The public launcher and menu are tools/bndroid/src/bin/launch."""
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
from android_apk_report import inspect, markdown, progress_text, runtime_progress
from android_inspect import choose, describe, inspect_apk
from android_paths import local_path
from android_framework_inputs import apk_inputs_complete, framework_inputs_complete, service_inputs_complete
from art_runtime_evidence import completion_status

ROOT = Path(__file__).resolve().parents[1]
RUNS = ROOT / ".bndroid/art-runtime"
CALC_APK = ROOT / ".bndroid/demos/OpenCalc.v3.2.1.apk"
CALC_FLOW = ROOT / "fixtures/art-runtime/opencalc.json"
CALC_CERT = "21050fd6d36798d9758b6ca5202aeb50a5bbbdc756141d94e36f6c8c168c0959"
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
    gic = env.get("BNDROID_GIC_VERSION", "2")
    if gic not in {"2", "3"}:
        raise ValueError("BNDROID_GIC_VERSION 仅支持 2 或 3")
    accel = env.get("BNDROID_ART_ACCEL")
    # The Apple HVF CPU can boot a v3 DTB without exposing ICC_* at EL1.
    # Select the CPU model with the matching system registers by default.
    if gic == "3" and not accel:
        accel = "tcg"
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
        return ["bash", ROOT / "tools/bndroid/host.sh", "sdk-demo", "--app", "contacts", "--" + name, mode]
    if name in ("paint", "clock", "contacts"):
        return ["bash", ROOT / "tools/bndroid/host.sh", "sdk-demo", "--app", name, mode]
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
            "apk-closed-after-permission": "应用收到权限结果后主动退出，未进入操作界面。",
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
    if env.get("BNDROID_APK_FILES"):
        row = inspect(folder)
        if not row or "app-file-copies" not in row["checks"]:
            raise ValueError("未能核实应用离线数据。")
        print("已核对导入到临时应用目录的文件数量和大小。")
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
            if row and row.get("blocker") == "SurfaceView 图形合成支持":
                raise ValueError("应用已启动，但软件窗口缺少 SurfaceView 绘图层。请使用 --android 在临时 Android 模拟器中运行。")
            if row and row.get("blocker"):
                raise ValueError(f"首屏要求 {row['blocker']}，应用无法继续。临时磁盘已释放。")
            if "BNDROID_APK_EXERCISE" in env:
                if not row or "app-interaction" not in row["checks"]:
                    raise ValueError("未能核实应用操作。")
                print(f"已核对输入事件、界面变化和退出流程。逐步截图  {folder.as_uri()}")
            elif "BNDROID_APK_FLOW" in env:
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
           photos=None, edit_copy=None, exercise=False, app_file=None):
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
    if app_file is not None:
        if name != "apk" or profile or pair_notes or pair_with or tcp or share_out or save_to:
            raise ValueError("应用数据仅可导入单应用离线会话。")
        env.pop("BNDROID_APK_STATIC_LAUNCH", None)
        env["BNDROID_APK_FILES"] = json.dumps(app_file)
        print("文件仅复制到此应用的临时 files 目录，退出时清空。")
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
        if exercise:
            from android_exercise import plan_for
            if not capture or locale != "en-US" or info["install_sha256"] != info["apk_sha256"]:
                raise ValueError("--exercise 仅支持指定版本的独立 APK 和 en-US 截图模式。")
            task = plan_for(info["package"], info["install_sha256"], component or info["default"])
            if bool(notifications) != (task["app"] == "Stopwatch"):
                raise ValueError("只有指定版本的秒表操作需要同时指定 --notifications，仅在临时系统内有效。")
            if task["app"] == "MapDownload":
                env["BNDROID_APK_SETTLE_SECONDS"] = str(max(18, settle or 0))
            if task["app"] == "Markor":
                env["BNDROID_APK_SETTLE_SECONDS"] = str(max(14, settle or 0))
            env["BNDROID_APK_EXERCISE"] = "1"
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


def scenario(plan):
    """Bridge a Rust launch plan into a custom guest scenario, preserving stdin."""
    route, args = plan["route"], plan["args"]
    if route == "review":
        return report([Path(s) for s in args["review"]])
    if route == "postcards":
        from android_postcards import launch as postcards
        return postcards(args.get("locale"), args.get("capture", False))
    for field in ("apk", "open_file", "pair_with", "flow", "edit_copy", "save_to", "vcard", "poster"):
        if field in args:
            args[field] = Path(args[field])
    for field in ("photos", "picker_files"):
        if field in args:
            args[field] = [Path(s) for s in args[field]]
    if route == "guest":
        return launch(**args)
    raise ValueError("无效的场景类型。")


def main():
    if len(sys.argv) != 3 or sys.argv[1] != "--scenario-fd":
        return subprocess.call([ROOT / "Bndroid.command", *sys.argv[1:]])
    try:
        with os.fdopen(int(sys.argv[2]), "rb") as request:
            plan = json.loads(request.read(1024 * 1024))
        scenario(plan)
    except ERRORS as error:
        print(error, file=sys.stderr)
        return 1
    except EOFError:
        return 0
    except KeyboardInterrupt:
        print("\n演示已中断，请检查本次清理结果。", file=sys.stderr)
        return 130
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
