"""Read-only Android APK diagnostics and launcher selection for local guests."""
import hashlib
import io
from pathlib import Path
import re
import subprocess
import zipfile

from android_apk_input import (MAX_APK_BYTES, MAX_INSTALLED, MAX_UNPACKED, MIB, component_name,
                               installation_sizes, package_metadata, verified_package)
from android_splits import ANDROID, DEX, manifest_root, split_metadata, tree

MAIN = "android.intent.action.MAIN"
LAUNCHER = "android.intent.category.LAUNCHER"
ERRORS = {
    "APK exceeds the temporary rootfs budget": f"APK 合计超出当前的 {MAX_APK_BYTES // MIB} MiB 上限。",
    "APK and extracted libraries exceed the session budget": f"安装包和提取的 arm64 库合计超出 {MAX_INSTALLED // MIB} MiB。",
    "Uncompressed APK exceeds the session budget": f"APK 解压后合计超出 {MAX_UNPACKED // MIB} MiB。",
    "Missing required split types": "缺少应用清单要求的配置包。请提供含全部必要分包的 APKS 或分包目录。",
    "Invalid APK device index": "APKS 设备索引损坏、缺少文件或有重复条目。请提供完整的 APKS。",
    "Unsupported APK device targeting": "该 APKS 包含暂不支持的设备条件。请先导出适用于本机的单组分包。",
    "No APK variant for this device": "没有适用于 API 36、arm64-v8a、320 dpi 的完整安装包组合。",
    "APK device index mismatch": "APKS 索引与已签名的包名或分包标识不一致，已停止安装。",
    "Invalid APK container": "分包压缩文件损坏、加密、含非常规路径或超出容量。请使用可信来源的未加密单版本安装包。",
    "Unsupported APK container payload": "压缩文件含有不支持的内容。仅 XAPK 可包含放在 Android/obb/包名/ 下的扩展文件。",
    "Invalid Android expansion file": "OBB 与 APK 包名、版本或文件路径不符。每个 XAPK 最多一个 main 和一个 patch 扩展文件。",
    "APK and expansion files exceed the session budget": f"APK 加上 OBB 最多 {MAX_APK_BYTES // MIB} MiB，提取原生库后最多 {MAX_INSTALLED // MIB} MiB。",
    "Multiple APK variants": "请先选好一组适用于 arm64-v8a 的 APK，确保只有一个基础包，所有分包都在同一层目录。",
    "Unreadable APK archive": "文件损坏、已加密或使用了不支持的压缩格式。",
    "Split APK requires the full application": "这是分包。请提供包含 base.apk 和配套分包的文件夹。",
    "Invalid APK member": "请选择普通 APK 文件。每组最多 16 个分包，目录中的 APK 不能是符号链接。",
    "Missing base APK": "文件夹中缺少 base.apk。",
    "Mismatched split identity": "分包与基础包的包名或版本号不同。",
    "Mismatched split signers": "分包与基础包的签名证书不同。",
    "Duplicate split or native library": "分包名称或 arm64 原生库重复。",
    "Invalid split manifest": "分包清单不受支持。请使用完整的安装时功能模块和匹配的配置包。",
    "Invalid split dependency": "分包依赖缺失、类型不匹配或存在循环。请放入整组模块后重试。",
    "Invalid feature DEX": "功能模块中缺少有效的 classes.dex，或后续 DEX 编号不连续。",
    "Executable split APK": "配置包或无代码模块中包含额外代码或组件。",
    "Missing DEX/manifest, duplicate entries or oversized APK": "APK 缺少主 DEX 或清单，含重复条目，或解压后过大。",
    "Noncanonical APK entry": "APK 内含不规范路径。",
    "Corrupt APK or missing standard DEX": "APK 校验失败或主 DEX 格式不正确。",
    "Unsupported native library path": "原生库的文件名或目录不受支持。",
    "Expected little-endian AArch64 shared library": "arm64-v8a 目录中含有不兼容的原生库。",
    "APK does not include arm64-v8a libraries": "此应用含原生库，但没有 arm64-v8a 版本。",
    "APK signature verification failed": "签名验证失败，请使用原始签名 APK。",
    "Missing, oversized or ambiguous signer set": "无法确认签名证书集合。",
    "Expected one package, numeric SDK and exported launcher in the APK": "无法读取唯一的包名、版本或 Android API 级别。",
    "APK requires an unsupported package name, component, SDK, version or split": "包名、版本或 API 级别不受支持。最低 API 需在 1 至 36 之间，目标 API 支持 1 至 37。",
}


def components(xml, package, splits=(), *, filters=None):
    """List public, permission-free components in the default process."""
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
    # A base can have no launcher. A feature may supply the public MAIN
    # entry and inherits the base application's process and permission.
    for member in splits:
        if member.kind != "config":
            _, nodes = manifest_root(member.manifest)
            children.extend(next(n[3] for n in nodes if n[1] == "application"))
    entries = {}
    reasons = []
    for _, kind, attrs, nested in children:
        if kind == "provider" and attrs.get("enabled") != "false":
            process = attrs.get("process", package)
            # aapt2 prints a resource ID here for a string-valued process.
            # The guest validates the resolved process, owner and authorities
            # before it attaches or defers the provider.
            private = process.startswith(":") and len(process) > 1 and ":" not in process[1:]
            reference = re.fullmatch(r"@0x[0-9a-fA-F]{8}", process) and process != "@0x00000000"
            if process != package and not ((private or reference) and attrs.get("authorities")):
                reasons.append("内容提供程序的独立进程或授权名称无效，无法在本地启动。")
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
            if filters is not None:
                from android_entry import declarations
                if offered := declarations(items):
                    filters.setdefault(name, []).extend(offered)
            if MAIN in actions:
                entries[name] = entries.get(name, False) or LAUNCHER in categories
    return entries, list(dict.fromkeys(reasons))


def inspect_apk(path, env):
    sdk = Path(env.get("ANDROID_SDK_ROOT") or env.get("ANDROID_HOME") or Path.home() / "Library/Android/sdk")
    tools = sdk / "build-tools/36.1.0"
    try:
        selected = {}
        data, libs, signers, badging, xml, splits = verified_package(
            path, tools, locale=env.get("BNDROID_ANDROID_LOCALE", "en-US"), selection_info=selected)
        meta = package_metadata(badging)
        sizes = installation_sizes(data, libs, splits)
        digest = hashlib.sha256(data).hexdigest()
        members = split_metadata(digest, xml, splits)
    except ValueError as error:
        raise ValueError(ERRORS.get(str(error), "无法解析 APK 的签名、版本或清单。")) from error
    except FileNotFoundError as error:
        raise ValueError("请检查 APK 路径和本机 Android SDK Build-Tools 36.1.0。") from error
    except subprocess.CalledProcessError as error:
        raise ValueError("Android SDK 无法读取此包的清单，请检查 APK 是否完整。") from error
    except subprocess.SubprocessError as error:
        raise ValueError("Android SDK 未能在限定时间内完成签名或清单检查。") from error
    filters = {}
    entries, issues = components(xml, meta["package"], splits, filters=filters)
    icons = re.findall(r"^launchable-activity: name='([^']+)'", badging, re.MULTILINE)
    # aapt2 badging can omit a launcher in a resource-qualified app.
    # Select only a unique, public MAIN+LAUNCHER filter from the verified
    # manifest. Pass its full name to assembly when badging has no icon.
    candidates = [name for name, icon in entries.items() if icon]
    default = icons[0] if len(icons) == 1 and entries.get(icons[0]) else None
    fallback = not icons and len(candidates) == 1
    if fallback:
        default = candidates[0]
    if meta["package"] == "org.bndroid.preview":
        issues.append("包名与预览组件冲突。")
    if any(len(f"data/app/{meta['package']}/lib/arm64/{lib}") > 100 for lib in libs):
        issues.append("原生库的安装路径超出当前文件系统的长度限制。")
    permissions = sorted(set(re.findall(r"^uses-permission: name='([A-Za-z0-9_.]{1,255})'", badging, re.M)))
    dex = 0
    for blob in [data] + [s.data for s in splits if s.kind == "code"]:
        with zipfile.ZipFile(io.BytesIO(blob)) as archive:
            dex += sum(bool(re.fullmatch(DEX, name)) for name in archive.namelist())
    members.setdefault("configuration_splits", [])
    members.setdefault("install_sha256", digest)
    return dict(**meta, **sizes, **selected, dex=dex, native=len(libs), apk_sha256=digest, **members,
                signers=sorted(signers), entries=entries, default=default, manifest_default=fallback,
                permissions=permissions, issues=issues, intent_filters=filters)


def describe(info):
    print(f"\n{info['package']}  ·  版本号 {info['version']}  ·  {info['size'] / 1048576:.2f} MiB")
    print(f"最低 API {info['minimum']}，目标 API {info['target']}，{info['dex']} 个 DEX，"
          f"{info['native']} 个 arm64 原生库")
    print(f"解压后共 {info['unpacked_bytes'] / MIB:.2f} MiB。提取的原生库占 {info['native_bytes'] / MIB:.2f} MiB，"
          f"加上安装包共 {info['installed_bytes'] / MIB:.2f} MiB。")
    if info.get("expansions"):
        print("OBB 扩展文件只读挂载。APK 签名不覆盖扩展数据，请仅使用可信来源。")
        for item in info["expansions"]:
            print(f"  {item['name']} · {item['size']} B · SHA-256 {item['sha256']}")
    if device := info.get("device_set"):
        print(f"设备匹配      API 36 · arm64-v8a · 320 dpi · {device['locale']}")
        print(f"已选择版本 {device['variant']}，安装 {device['selected']} 个 APK，跳过 {device['skipped']} 个。")
    print("APK SHA-256   " + info["apk_sha256"])
    splits = info.get("split_apks") or info.get("configuration_splits")
    if splits:
        print(f"分包          {len(splits)} 个，与基础包同版本、同签名")
        if "isolated_splits" in info:
            print("类加载        " + ("模块隔离" if info["isolated_splits"] else "共享"))
        kinds = {"config": "配置", "code": "代码", "resources": "资源"}
        for item in splits:
            label = kinds[item.get("kind", "config")]
            print(f"  {label}  {item['name']} → {item.get('parent') or 'base'}  {item['sha256']}")
        print("整组 SHA-256  " + info["install_sha256"])
    for signer in info["signers"]:
        print("证书 SHA-256  " + signer)
    permissions = info["permissions"]
    print(f"清单权限      {len(permissions)} 项")
    for name in permissions[:10]:
        print("  " + name)
    if len(permissions) > 10:
        print(f"  另有 {len(permissions) - 10} 项")
    print("默认使用临时磁盘，不开放外网和相机。")
    for component, filters in info.get("intent_filters", {}).items():
        choices = {"view": "--view", "send": "--share-text", "search": "--search"}
        options = sorted({choices[kind] for kind, _ in filters})
        print(f"  接收请求    {component}    {' '.join(options)}")
    for index, (name, icon) in enumerate(info["entries"].items(), 1):
        role = "默认图标" if name == info["default"] else "桌面图标" if icon else "公开 MAIN"
        print(f"  {index}  {role}    {name}")
    if info["issues"]:
        for issue in info["issues"]:
            print("无法启动  " + issue)
    elif not info["entries"]:
        print("请选择上方列出的请求入口，最终由 Android 核验。" if info.get("intent_filters") else "未识别出可用的公开入口。")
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
    automatic = default if info.get("manifest_default") else None
    if not names:
        raise ValueError("未识别出可用的 MAIN 入口，不能自动启动。")
    if interactive and (len(names) > 1 or not default):
        prompt = "选择入口编号，回车使用默认图标，0 返回  " if default else "选择入口编号，0 返回  "
        while True:
            value = input(prompt).strip()
            if value == "0":
                raise InterruptedError("已返回菜单。")
            if not value and default:
                return automatic
            if re.fullmatch(r"[1-9][0-9]{0,4}", value) and int(value) <= len(names):
                selected = names[int(value) - 1]
                return automatic if selected == default else selected
            print("请输入列表中的编号。")
    if not default:
        raise ValueError("没有唯一的默认入口，请用 --component 指定上面列出的完整类名。")
    return automatic
