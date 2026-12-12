"""Read-only Android APK diagnostics and launcher selection for local guests."""
import hashlib
import io
from pathlib import Path
import re
import subprocess
import zipfile

from android_apk_input import component_name, package_metadata, verified_apk

ANDROID = "http://schemas.android.com/apk/res/android:"
MAIN = "android.intent.action.MAIN"
LAUNCHER = "android.intent.category.LAUNCHER"
ERRORS = {
    "APK exceeds the temporary rootfs budget": "APK 超出当前的 24 MiB 上限。",
    "Unreadable APK archive": "文件损坏、已加密或使用了不支持的压缩格式。",
    "Split APK requires the full application": "检测到拆分 APK。请使用包含完整资源和代码的单文件版本。",
    "Missing DEX/manifest, duplicate entries or oversized APK": "APK 缺少主 DEX 或清单，含重复条目，或解压后过大。",
    "Noncanonical APK entry": "APK 内含不规范路径。",
    "Corrupt APK or missing standard DEX": "APK 校验失败或主 DEX 格式不正确。",
    "Unsupported native library path": "原生库的文件名或目录不受支持。",
    "Expected little-endian AArch64 shared library": "arm64-v8a 目录中含有不兼容的原生库。",
    "APK does not include arm64-v8a libraries": "此应用含原生库，但没有 arm64-v8a 版本。",
    "APK signature verification failed": "签名验证失败，请使用原始签名 APK。",
    "Missing, oversized or ambiguous signer set": "无法确认签名证书集合。",
    "Expected one package, numeric SDK and exported launcher in the APK": "无法读取唯一的包名、版本或 Android API 级别。",
    "APK requires an unsupported package name, component, SDK, version or split": "包名、版本或 API 级别不受支持。当前支持 API 1 至 36 的单文件 APK。",
}


def tree(dump):
    """Read the element structure from the pinned aapt2 xmltree format.

    This is an advisory index. Only the guest PackageParser admits launches.
    Ignore raw display labels and resolve no resource references on the host.
    """
    stack, roots = [], []
    for line in dump.splitlines():
        entry = re.fullmatch(r"( *)E: ([\w.-]+)(?: \(line=\d+\))?", line)
        if entry:
            level = len(entry[1])
            while stack and stack[-1][0] >= level:
                stack.pop()
            node = (level, entry[2], {}, [])
            if stack:
                stack[-1][3].append(node)
            else:
                roots.append(node)
            stack.append(node)
        elif stack and line.lstrip().startswith("A: " + ANDROID):
            name, sep, raw = line.lstrip()[3 + len(ANDROID):].partition("=")
            if not sep:
                continue
            key = name.partition("(")[0]
            string = re.fullmatch(r'"([^"]*)"(?: \(Raw: .*\))?', raw)
            stack[-1][2][key] = string[1] if string else raw
    return roots


def components(xml, package):
    """List public, permission-free MAIN components in the default process."""
    roots = tree(xml)
    if len(roots) != 1 or roots[0][1] != "manifest":
        raise ValueError("无法读取 AndroidManifest.xml 中的组件。")
    apps = [x for x in roots[0][3] if x[1] == "application"]
    if len(apps) != 1:
        raise ValueError("需要唯一的 application 声明。")
    _, _, app, children = apps[0]
    if app.get("enabled") == "false" or app.get("hasCode") == "false":
        raise ValueError("清单中的应用已停用或未包含可执行代码。")
    if app.get("process", package) != package:
        raise ValueError("此 APK 改写了默认应用进程。当前仅支持默认进程。")
    entries = {}
    reasons = []
    for _, kind, attrs, nested in children:
        if kind == "provider" and attrs.get("enabled") != "false":
            if (attrs.get("exported") == "true" or attrs.get("multiprocess") == "true"
                    or attrs.get("process", package) != package):
                reasons.append("包含公开或独立进程的内容提供程序，当前会话无法安装。")
        if kind not in ("activity", "activity-alias"):
            continue
        if (attrs.get("enabled") == "false" or attrs.get("exported") == "false"
                or attrs.get("permission", app.get("permission", "")) not in ("", "@null")
                or attrs.get("process", package) != package):
            continue
        name = attrs.get("name", "")
        if name.startswith("."):
            name = package + name
        elif "." not in name:
            name = package + "." + name
        if not component_name(name):
            continue
        for _, tag, _, items in nested:
            if tag != "intent-filter":
                continue
            actions = {info.get("name") for _, t, info, _ in items if t == "action"}
            categories = {info.get("name") for _, t, info, _ in items if t == "category"}
            if MAIN in actions:
                entries[name] = entries.get(name, False) or LAUNCHER in categories
    return entries, list(dict.fromkeys(reasons))


def inspect_apk(path, env):
    sdk = Path(env.get("ANDROID_SDK_ROOT") or env.get("ANDROID_HOME") or Path.home() / "Library/Android/sdk")
    tools = sdk / "build-tools/36.1.0"
    try:
        data, libs, signers, badging, xml = verified_apk(path, tools, discover=True)
        meta = package_metadata(badging)
    except ValueError as error:
        raise ValueError(ERRORS.get(str(error), "无法解析 APK 的签名、版本或清单。")) from error
    except FileNotFoundError as error:
        raise ValueError("请检查 APK 路径和本机 Android SDK Build-Tools 36.1.0。") from error
    except subprocess.CalledProcessError as error:
        raise ValueError("Android SDK 无法读取此包的清单，请检查 APK 是否完整。") from error
    except subprocess.SubprocessError as error:
        raise ValueError("Android SDK 未能在限定时间内完成签名或清单检查。") from error
    entries, issues = components(xml, meta["package"])
    icons = re.findall(r"^launchable-activity: name='([^']+)'", badging, re.MULTILINE)
    # Keep the existing CLI default when aapt2 identifies a single icon.
    default = icons[0] if len(icons) == 1 and entries.get(icons[0]) else None
    if meta["package"] == "org.bndroid.preview":
        issues.append("包名与预览组件冲突。")
    if any(len(f"data/app/{meta['package']}/lib/arm64/{lib}") > 100 for lib in libs):
        issues.append("原生库的安装路径超出当前文件系统的长度限制。")
    permissions = sorted(set(re.findall(r"^uses-permission: name='([A-Za-z0-9_.]{1,255})'", badging, re.M)))
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        dex = sum(bool(re.fullmatch(r"classes(?:[2-9]|[1-9]\d+)?\.dex", name)) for name in archive.namelist())
    return dict(**meta, size=len(data), dex=dex, native=len(libs), apk_sha256=hashlib.sha256(data).hexdigest(),
                signers=sorted(signers), entries=entries, default=default, permissions=permissions, issues=issues)


def describe(info):
    print(f"\n{info['package']}  ·  版本号 {info['version']}  ·  {info['size'] / 1048576:.2f} MiB")
    print(f"最低 API {info['minimum']}，目标 API {info['target']}，{info['dex']} 个 DEX，"
          f"{info['native']} 个 arm64 原生库")
    print("APK SHA-256   " + info["apk_sha256"])
    for signer in info["signers"]:
        print("证书 SHA-256  " + signer)
    permissions = info["permissions"]
    print(f"清单权限      {len(permissions)} 项")
    for name in permissions[:10]:
        print("  " + name)
    if len(permissions) > 10:
        print(f"  另有 {len(permissions) - 10} 项")
    print("临时会话没有外网、相机和持久化应用数据。")
    for index, (name, icon) in enumerate(info["entries"].items(), 1):
        role = "默认图标" if name == info["default"] else "桌面图标" if icon else "公开 MAIN"
        print(f"  {index}  {role}    {name}")
    if info["issues"]:
        for issue in info["issues"]:
            print("无法启动  " + issue)
    elif not info["entries"]:
        print("未识别出公开 MAIN 入口。可用 --component 指定完整类名，由虚拟机核验。")
    else:
        print("已通过本机检查，实际兼容性以虚拟机运行结果为准。")


def choose(info, component=None, interactive=False):
    if info["issues"]:
        raise ValueError("请根据上面的检查结果选择兼容的 APK。")
    if component is not None:
        if not component_name(component):
            raise ValueError("请输入完整的 Activity 类名。")
        # The guest still decides whether an explicit selection is admissible.
        return component
    names = list(info["entries"])
    default = info["default"]
    if not names:
        raise ValueError("未识别出可用的 MAIN 入口，不能自动启动。")
    if interactive and (len(names) > 1 or not default):
        prompt = "选择入口编号，回车使用默认图标，0 返回  " if default else "选择入口编号，0 返回  "
        while True:
            value = input(prompt).strip()
            if value == "0":
                raise InterruptedError("已返回菜单。")
            if not value and default:
                return None
            if re.fullmatch(r"[1-9][0-9]{0,4}", value) and int(value) <= len(names):
                selected = names[int(value) - 1]
                return None if selected == default else selected
            print("请输入列表中的编号。")
    if not default:
        raise ValueError("没有唯一的默认入口，请用 --component 指定上面列出的完整类名。")
    return None
