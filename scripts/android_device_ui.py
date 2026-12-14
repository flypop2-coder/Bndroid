"""Display and accessibility checks for the disposable Android emulator.

A launcher Intent that returns successfully is not evidence that the next
Activity survived, or that any particular app feature worked.
"""
from contextlib import contextmanager, suppress
from hashlib import sha256
import re
import struct
import subprocess
import time
import xml.etree.ElementTree as ET
import zlib

from android_device_apps import HOME, HOME_ACTIVITY, NOTES, PACKAGE, component


def foreground(dump):
    # Prefer a focused dialog to the Activity underneath it. Exclude app
    # names or strings in other lines from the evidence for a visible app.
    pattern = rf"(?m)^\s*mCurrentFocus=Window\{{[0-9a-f]+ u0 ({PACKAGE})/(\.?[a-zA-Z0-9_.$]+)\}}"
    for match in re.finditer(pattern, dump):
        return match[1], component(match[2], match[1])
    return None


def current(device):
    return foreground(device.shell("dumpsys", "window", "displays"))


PERMISSION_CONTROLLERS = {"com.google.android.permissioncontroller", "com.android.permissioncontroller"}
NEEDS_PERMISSION = "Android 正在等待权限选择。请去掉 --capture，在模拟器窗口中自行选择。"


@contextmanager
def capture_issues(device, folder, report):
    """Keep a last frame for a failed check, without touching a dialog or
    adding device command lines, exception messages or raw inputs to the report.
    """
    try:
        yield
    except (OSError, ValueError, subprocess.SubprocessError):
        if folder is not None:
            failure = {"after": report["checks"][-1] if report["checks"] else "startup", "kind": "verification"}
            report["failure"] = failure
            with suppress(OSError, ValueError, subprocess.SubprocessError):
                front = current(device)
                if front and front[0] in PERMISSION_CONTROLLERS | {HOME, NOTES, report.get("target")}:
                    failure["focus"] = "/".join(front)
                    if front[0] in PERMISSION_CONTROLLERS:
                        failure.update(kind="permission-dialog", hint=NEEDS_PERMISSION)
                    screen(device, folder, report, "stopped", front[0])
        raise


def wait_focus(device, package, limit=20):
    deadline = time.monotonic() + limit
    previous = None
    while time.monotonic() < deadline:
        found = current(device)
        if found is not None and found == previous:
            if found[0] == package:
                return found
            if found[0] in PERMISSION_CONTROLLERS:
                raise ValueError(NEEDS_PERMISSION)
        previous = found
        time.sleep(.36)
    who = previous[0] if previous else "不可识别的窗口"
    raise ValueError(f"未能确认 {package} 在前台。当前窗口为 {who}。")


def _png_rows(data):
    if len(data) > 8*1024*1024 or data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("无效的 Android 截图。")
    offset = 8
    image = bytearray()
    channels = 0
    while offset + 12 <= len(data):
        size, tag = struct.unpack_from(">I4s", data, offset)
        end = offset + 8 + size
        if end + 4 > len(data) or zlib.crc32(data[offset+4:end]) != struct.unpack_from(">I", data, end)[0]:
            raise ValueError("Android 截图不完整。")
        part = data[offset+8:end]
        if tag == b"IHDR":
            if offset != 8 or size != 13 or part[8] != 8 or part[9] not in (2, 6) or any(part[10:]):
                raise ValueError("临时设备的截图格式不符。")
            width, height = struct.unpack_from(">II", part)
            if (width, height) not in ((720, 1600), (1600, 720)):
                raise ValueError("临时设备的分辨率不符。")
            channels = 4 if part[9] == 6 else 3
        elif tag == b"IDAT":
            image.extend(part)
        elif tag == b"IEND" and not size and end + 4 == len(data) and channels and image:
            decoder = zlib.decompressobj()
            stride = channels*width + 1
            size = stride*height
            try:
                raw = decoder.decompress(image, size+1)
            except zlib.error:
                break
            if decoder.eof and not decoder.unused_data and len(raw) == size and max(raw[::stride]) <= 4:
                return width, height, channels, raw
            break
        offset = end + 4
    raise ValueError("Android 截图无法解码。")


def verify_png(data):
    _png_rows(data)
    return sha256(data).hexdigest()


def screenshot_rgb(data):
    """Unfilter an already bounded 8-bit RGB(A) Android screencap for visual checks."""
    width, height, channels, raw = _png_rows(data)
    stride = width * channels
    previous = bytearray(stride)
    result = bytearray()
    for start in range(0, len(raw), stride + 1):
        kind = raw[start]
        row = bytearray(raw[start+1:start+stride+1])
        if kind == 2:
            row = bytearray((a+b) & 255 for a, b in zip(row, previous))
        elif kind:
            for i in range(stride):
                left = row[i-channels] if i >= channels else 0
                up = previous[i]
                if kind == 1:
                    pred = left
                elif kind == 3:
                    pred = (left + up) // 2
                else:
                    # PNG filter 4, with the specified tie order left, up, diagonal.
                    diag = previous[i-channels] if i >= channels else 0
                    a, b, c = abs(up-diag), abs(left-diag), abs(left+up-2*diag)
                    pred = left if a <= b and a <= c else up if b <= c else diag
                row[i] = (row[i] + pred) & 255
        previous = row
        if channels == 4:
            row = row.copy()
            del row[3::4]
        result.extend(row)
    return bytes(result)


def screen(device, folder, report, name, owner=None):
    # App install, rotation and system wallpaper changes may briefly clear
    # focus. Only accept a PNG bracketed by the same focused component.
    for attempt in range(3):
        before = current(device) if owner else None
        if owner and (not before or before[0] != owner):
            if name == "stopped":
                raise ValueError("窗口已变化。")
            before = wait_focus(device, owner, limit=7)
        data = device.call("exec-out", "screencap", "-p", binary=True, timeout=20)
        digest = verify_png(data)
        if not before or before == current(device):
            break
        if name == "stopped" or attempt == 2:
            raise ValueError("截图时前台活动已变化。")
        time.sleep(.32)
    (folder / (name + ".png")).write_bytes(data)
    width, height = struct.unpack_from(">II", data, 16)
    report["screens"][name] = dict(sha256=digest, focus="/".join(before) if before else None,
                                   width=width, height=height)


def tree(device):
    for attempt in range(3):
        # UiAutomation can still be attached to the previous window after
        # adb times out. A late write must never become the next snapshot.
        path = f"/data/local/tmp/bndroid-window-{time.monotonic_ns()}.xml"
        try:
            device.shell("rm", "-f", path)
            result = device.shell("uiautomator", "dump", path, timeout=22)
            if path in result:
                break
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            if attempt == 2:
                raise ValueError("系统未能及时生成窗口结构，请稍后再试。") from None
        time.sleep(.6 + .5 * attempt)
    else:
        raise ValueError("无法从 Android 读取当前窗口的无障碍控件。")
    try:
        data = device.call("exec-out", "cat", path, binary=True)
    finally:
        device.shell("rm", "-f", path)
    if len(data) > 3*1024**2 or b"<!DOCTYPE" in data:
        raise ValueError("Android 窗口结构过大或格式错误。")
    try:
        root = ET.fromstring(data)
    except ET.ParseError as exc:
        raise ValueError("Android 窗口结构不完整。") from exc
    rotation = root.get("rotation", "0")
    if rotation not in ("0", "1", "2", "3"):
        raise ValueError("无法确认 Android 屏幕方向。")
    return [dict(node.attrib, rotation=rotation) for node in root.iter("node")]


def center(node):
    match = re.fullmatch(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]", node.get("bounds", ""))
    if match:
        left, top, right, bottom = map(int, match.groups())
        width, height = (1600, 720) if node.get("rotation") in ("1", "3") else (720, 1600)
        if 0 <= left < right <= width and 0 <= top < bottom <= height:
            return (left+right)//2, (top+bottom)//2
    raise ValueError("目标控件不可见。")


def locate(nodes, package, *, resource=None, description=None, active=False):
    matches = [n for n in nodes if n.get("package") == package
               and (resource is None or n.get("resource-id") == package + ":id/" + resource)
               and (description is None or n.get("content-desc") == description)
               and (not active or n.get("enabled") == "true")]
    if len(matches) != 1:
        raise ValueError(f"未找到唯一的目标控件  {package} · {resource or description}，匹配了 {len(matches)} 项。")
    return matches[0]


def focus_tap(device, package, **kwargs):
    node = locate(tree(device), package, active=True, **kwargs)
    if (current(device) or (None,))[0] != package:
        raise ValueError("控件所属应用已离开前台，取消输入。")
    device.shell("input", "tap", *center(node))


def start(device, package, activity, *, verify=True):
    reply = device.shell("am", "start", "-W", "--user", "0", "-a", "android.intent.action.MAIN",
                         "-c", "android.intent.category.LAUNCHER", "-f", "0x10200000",
                         "-n", package + "/" + activity, timeout=55)
    if not re.search(r"^Status: ok\s*$", reply, re.M) or re.search(r"^Error", reply, re.M):
        raise ValueError(f"Android 未能启动 {package} 的指定 Activity。")
    # In a visible session some apps immediately open Settings or hand
    # off to a permission controller. Keep the device available there.
    if verify:
        wait_focus(device, package)


def landscape(device, wide=True):
    # Request the user's preferred orientation only. Fixed-orientation
    # Activities (including Home) retain their own Android manifest policy.
    # A lock gets reset to the current orientation by SystemUI or a
    # UIAutomator dump in the portrait launcher. Simulate turning the
    # phone so each application makes its own orientation decision.
    axis = "9.8:0:0" if wide else "0:9.8:0"
    result = device.call("emu", "sensor", "set", "acceleration", axis)
    if result.splitlines()[-1:] != ["OK"]:
        raise ValueError("临时设备无法模拟旋转手机。")
    device.shell("wm", "user-rotation", "free")
    for _ in range(20):
        if device.shell("wm", "user-rotation") == "free":
            reading = device.call("emu", "sensor", "get", "acceleration")
            values = re.search(r"(?m)^acceleration = ([0-9.]+):([0-9.]+):([0-9.]+)\s*$", reading)
            if values and all(abs(float(x)-float(y)) < .01 for x, y in zip(values.groups(), axis.split(":"))):
                return
        time.sleep(.15)
    raise ValueError("临时设备未接受屏幕方向偏好。")


def select_home(device):
    entry = HOME + "/" + HOME_ACTIVITY
    response = device.shell("cmd", "package", "set-home-activity", "--user", "0", entry)
    if "Success" not in response:
        raise ValueError("临时设备未接受 Bndroid 桌面。")
    actual = device.shell("cmd", "package", "resolve-activity", "--brief", "--user", "0",
                          "-a", "android.intent.action.MAIN", "-c", "android.intent.category.HOME")
    if actual.splitlines()[-1:] != [entry]:
        raise ValueError("默认桌面与本次构建结果不符。")
    device.shell("input", "keyevent", "KEYCODE_HOME")
    wait_focus(device, HOME, limit=30)
    time.sleep(1.4)


def play(device, folder, report, package, plan, typed):
    from android_flow import identity
    values = iter(typed)
    for index, step in enumerate(plan["steps"], 1):
        action = step.get("tap") or step.get("type")
        focus_tap(device, package, resource=action)
        if "type" in step:
            time.sleep(.42)
            if (current(device) or ("",))[0] != package:
                raise ValueError("输入前应用已离开前台。")
            device.shell("input", "text", next(values).replace(" ", "%s"))
        time.sleep(.45)
        if "expect" in step:
            expected = step["expect"]
            node = locate(tree(device), package, resource=expected["id"])
            if sha256(node.get("text", "").encode()).hexdigest() != expected["sha256"]:
                raise ValueError(f"第 {index} 步文字与预期不符。")
        screen(device, folder, report, f"step-{index:02}", package)
        print(f"已核对第 {index} / {len(plan['steps'])} 步  {action}", flush=True)
    report.update(flow_sha256=identity(plan), steps=len(plan["steps"]))
    report["checks"].append("flow")


def back_home(device, folder, report):
    device.shell("input", "keyevent", "KEYCODE_HOME")
    wait_focus(device, HOME)
    time.sleep(.8)
    screen(device, folder, report, "returned", HOME)
    report["checks"].append("returned-home")


def enable_keyboard(device):
    key = HOME + "/org.bndroid.preview.BndroidInput"
    device.shell("ime", "enable", key)
    device.shell("ime", "set", key)
    if device.shell("settings", "get", "secure", "default_input_method") != key:
        raise ValueError("Android 未能启用 Bndroid 输入法。")
    device.shell("settings", "put", "secure", "show_ime_with_hard_keyboard", "1")


def key_position(x, y, wide):
    # The IME paints from the navigation inset up. Coordinates stay
    # relative to its bottom when the candidate strip changes height.
    if wide:
        return round(800 + (x - 360)*1600/840), round(672 + (y - 1600)*.6)
    return x, y - 48


def multilingual(device, folder, report):
    from android_touch_keys import LANGUAGE_STEPS
    # The Android navigation inset reduces the keyboard's bottom by 48px.
    # Reuse all four layouts from the custom display check.
    focus_tap(device, NOTES, resource="body")
    time.sleep(.9)
    screen(device, folder, report, "keyboard", NOTES)
    wide = report["screens"]["keyboard"]["width"] == 1600
    for x, y, name in LANGUAGE_STEPS[1:]:
        if (current(device) or ("",))[0] != NOTES:
            raise ValueError("已离开随手记，停止输入。")
        device.shell("input", "tap", *key_position(x, y, wide))
        time.sleep(.18)
        if name in ("candidates", "kana", "korean"):
            screen(device, folder, report, name, NOTES)
    time.sleep(.55)
    screen(device, folder, report, "multilingual", NOTES)
    value = locate(tree(device), NOTES, resource="body").get("text")
    if value != "Bndroid 16 B1你好日本語한글":
        raise ValueError("四语键盘输入与预期不符。")
    print("已核对英文、拼音、假名选词和韩文组合输入。", flush=True)
    report["checks"].append("multilingual-edit")
    return value


def notes_check(device, folder, report, locale, keyboard=False):
    # Only run against the built-in Notes demo on a fresh disk. No
    # third-party permission dialog is accepted by the input driver.
    title = {"zh-CN": "随手记", "en-US": "Notes", "ja-JP": "メモ", "ko-KR": "메모"}[locale]
    focus_tap(device, HOME, description=title)
    wait_focus(device, NOTES)
    time.sleep(.7)
    nodes = tree(device)
    node = locate(nodes, NOTES, resource="body", active=True)
    if node.get("focused") != "true":
        focus_tap(device, NOTES, resource="body")
    device.shell("input", "text", "Bndroid%s16")
    time.sleep(.55)
    node = locate(tree(device), NOTES, resource="body")
    if node.get("text") != "Bndroid 16":
        raise ValueError("未能读回 Android 文本框中的草稿。")
    screen(device, folder, report, "draft", NOTES)
    report["checks"] += ["launcher-tap", "typed"]
    if "landscape-preference" in report["checks"]:
        if report["screens"]["draft"]["width"] != 1600:
            raise ValueError("随手记未切换到横屏。")
        report["checks"].append("landscape-editor")
    expected = multilingual(device, folder, report) if keyboard else "Bndroid 16"
    back_home(device, folder, report)
    focus_tap(device, HOME, description=title)
    wait_focus(device, NOTES)
    node = locate(tree(device), NOTES, resource="body")
    if node.get("text") != expected:
        raise ValueError("从系统任务中恢复的草稿不一致。")
    screen(device, folder, report, "resumed", NOTES)
    report["checks"].append("draft-restored")
    wide = report["screens"]["resumed"]["width"] == 1600
    device.shell("input", "swipe", 370, 2, 370, 650 if wide else 1320, 480)
    time.sleep(1.25)
    screen(device, folder, report, "shade")
    if not any(n.get("package") == "com.android.systemui" for n in tree(device)):
        raise ValueError("未能确认下拉系统面板。")
    report["checks"].append("system-shade")
    device.shell("cmd", "statusbar", "collapse")
    wait_focus(device, NOTES)
    device.shell("input", "keyevent", "KEYCODE_HOME")
    wait_focus(device, HOME)


def notification_prompt(nodes, owner, title):
    # Google's PermissionController keeps the platform resource namespace.
    def find(resource):
        valid = {"com.android.permissioncontroller:id/" + resource, owner + ":id/" + resource}
        matches = [n for n in nodes if n.get("package") == owner and n.get("resource-id") in valid]
        if len(matches) != 1:
            ids = sorted({n.get("resource-id", "") for n in nodes if n.get("package") == owner})
            raise ValueError("无法核对临时系统的通知权限窗口  " + " ".join(ids)[:360])
        return matches[0]
    if owner not in PERMISSION_CONTROLLERS:
        raise ValueError("未识别的系统权限控制器。")
    dialog = find("permission_message")
    accept = find("permission_allow_button")
    if title not in dialog.get("text", "") or accept.get("enabled") != "true":
        raise ValueError("未能确认权限请求来自内置随手记。")
    return center(accept)


def save_and_find(device, folder, report, locale, expected):
    print("正在核对随手记的本地通知和历史记录。", flush=True)
    focus_tap(device, NOTES, resource="save")
    controller = "com.google.android.permissioncontroller"
    owner, activity = wait_focus(device, controller)
    if not activity.endswith(".GrantPermissionsActivity"):
        raise ValueError("遇到未识别的 Android 权限界面。")
    # The only runtime permission of the freshly built editor is
    # POST_NOTIFICATIONS. Never take this path for an external application.
    names = {"zh-CN": "随手记", "en-US": "Notes", "ja-JP": "メモ", "ko-KR": "메모"}
    prompt = tree(device)
    accept = notification_prompt(prompt, owner, names[locale])
    if current(device) != (owner, activity):
        raise ValueError("权限窗口已改变。")
    device.shell("input", "tap", *accept)
    wait_focus(device, NOTES)
    focus_tap(device, NOTES, resource="find_versions")
    time.sleep(.9)
    if current(device) != (NOTES, NOTES+".VersionSearchActivity"):
        raise ValueError("未进入版本搜索页。")
    fields = [node for node in tree(device) if node.get("package") == NOTES
              and node.get("class") == "android.widget.EditText" and node.get("focused") == "true"]
    if len(fields) != 1:
        raise ValueError("未识别到版本搜索框。")
    device.shell("input", "text", "bnd")
    focus_tap(device, NOTES, resource="search_versions")
    time.sleep(.9)
    matches = [node for node in tree(device) if node.get("package") == NOTES and node.get("text") == expected
               and node.get("class") == "android.widget.TextView"]
    if len(matches) != 1 or current(device) != (NOTES, NOTES+".VersionSearchActivity"):
        raise ValueError("未能从搜索结果核对保存的文本。")
    screen(device, folder, report, "history", NOTES)
    device.shell("input", "tap", *center(matches[0]))
    wait_focus(device, NOTES)
    if locate(tree(device), NOTES, resource="body").get("text") != expected:
        raise ValueError("历史版本读回失败。")
    report["checks"].append("revision-search")
    device.shell("input", "swipe", 366, 3, 366, 1374, 420)
    time.sleep(1.2)
    messages = {"zh-CN": "第 1 版已保存", "en-US": "Version 1 saved",
                "ja-JP": "バージョン 1 を保存しました", "ko-KR": "버전 1 저장됨"}
    notices = [n for n in tree(device) if n.get("package") == "com.android.systemui"
               and n.get("resource-id") == "android:id/text" and n.get("text") == messages[locale]]
    if len(notices) != 1:
        raise ValueError("未能核对系统通知中心的版本提示。")
    screen(device, folder, report, "notification")
    device.shell("input", "tap", *center(notices[0]))
    wait_focus(device, NOTES)
    if locate(tree(device), NOTES, resource="body").get("text") != expected:
        raise ValueError("点击通知后未能恢复已保存的版本。")
    report["checks"] += ["save-notification", "notification-open"]


def swipe_and_hold(device):
    # The gesture classifier requires a deceleration and pause. A single
    # constant-speed "input swipe" can settle back into the current app.
    instructions = ["input motionevent DOWN 360 1592"]
    instructions.extend("input motionevent MOVE 360 " + str(y) for y in (1480, 1280, 1090, 950, 889, 882, 881))
    instructions.extend(["sleep 0.75", "input motionevent MOVE 360 880", "input motionevent UP 360 880"])
    device.call("shell", " && ".join(instructions), timeout=12)


def check_appearance(device, folder, report, locale):
    """Drive the actual launcher, including gesture and accessibility names in all locales."""
    words = {
        "en-US": ("Home brightness", "Customize", "Clear", "Light", "Close", "Dark icons", "Control Center"),
        "zh-CN": ("桌面亮度", "自定", "透明", "浅色", "关闭", "深色图标", "控制中心"),
        "ja-JP": ("ホームの明るさ", "カスタマイズ", "クリア", "ライト", "閉じる", "ダークアイコン", "コントロールセンター"),
        "ko-KR": ("홈 밝기", "사용자화", "투명", "라이트", "닫기", "다크 아이콘", "제어 센터"),
    }
    brightness, edit, clear, light, close, dark, center_name = words[locale]
    print("正在核对右上角下拉、亮度、图标模式和自定面板。", flush=True)

    def tap(title):
        focus_tap(device, HOME, description=title)
        time.sleep(.55)

    def gesture(*xy):
        if (current(device) or ("",))[0] != HOME:
            raise ValueError("无法在桌面外操作控制中心。")
        device.shell("input", "swipe", *xy, 391)
        time.sleep(.65)

    def control(name):
        return locate(tree(device), HOME, active=True, description=name)

    # Follow the actual handle so density and status bar changes are harmless.
    x, y = center(control(center_name))
    gesture(x, y, x-24, 928)
    bar = control(brightness)
    x, y = center(bar)
    screen(device, folder, report, "control-center", HOME)
    gesture(x, y+14, x, y+38)
    screen(device, folder, report, "dimmed", HOME)
    gesture(x, y, x, y-196)
    if report["screens"]["dimmed"]["sha256"] == report["screens"]["control-center"]["sha256"]:
        raise ValueError("改变桌面亮度后未观察到显示变化。")
    tap(dark)
    if control(dark).get("selected") != "true":
        raise ValueError("深色外观未启用。")
    gesture(367, 1415, 345, 601)
    control(center_name)
    screen(device, folder, report, "dark-icons", HOME)
    tap(center_name)
    tap(edit)
    tap(clear)
    if control(clear).get("selected") != "true":
        raise ValueError("未选中透明图标。")
    screen(device, folder, report, "customize", HOME)
    tap(close)
    control(center_name)
    screen(device, folder, report, "clear-icons", HOME)
    # Restore normal icons and ensure controls remain available after recreation.
    tap(center_name)
    tap(edit)
    tap(light)
    if control(light).get("selected") != "true":
        raise ValueError("浅色图标未恢复。")
    tap(close)
    control(center_name)
    report["checks"] += ["home-control-pull", "home-dimming", "icon-appearance"]
    timer, begin, pause, resume, cancel, world, convert = {
        "en-US": ("Timer", "Start", "Pause", "Resume", "Cancel", "World Clock", "Convert"),
        "zh-CN": ("计时器", "开始", "暂停", "继续", "取消", "世界时钟", "换算"),
        "ja-JP": ("タイマー", "開始", "一時停止", "再開", "キャンセル", "世界時計", "単位換算"),
        "ko-KR": ("타이머", "시작", "일시 정지", "계속", "취소", "세계 시계", "단위 변환"),
    }[locale]
    print("正在核对桌面倒计时、世界时钟与换算结果。", flush=True)
    tap(center_name)
    tap(timer)
    control(begin)
    screen(device, folder, report, "timer", HOME)
    tap(begin)
    tap(pause)
    control(resume)
    screen(device, folder, report, "timer-paused", HOME)
    tap(cancel)
    control(begin)
    tap(world)
    if control(world).get("selected") != "true":
        raise ValueError("未切换到世界时钟。")
    screen(device, folder, report, "world", HOME)
    tap(convert)
    tap("7")
    if not any(n.get("package") == HOME and n.get("content-desc", "").endswith("  4.349598346 mi")
               for n in tree(device)):
        raise ValueError("7 公里未按预期换算为英里。")
    screen(device, folder, report, "convert", HOME)
    tap(close)
    control(center_name)
    report["checks"] += ["home-countdown", "home-world", "home-convert"]


def gestures(device, folder, report, locale):
    """Run only after the fresh-device Notes check. Every input stays in this temporary guest."""
    words = {
        "zh-CN": ("随手记", "应用库", "壁纸", "海湾", "语言", "搜索应用"),
        "en-US": ("Notes", "App Library", "Wallpaper", "Cove", "Language", "Search apps"),
        "ja-JP": ("メモ", "アプリ一覧", "壁紙", "入り江", "言語", "アプリを検索"),
        "ko-KR": ("메모", "앱 보관함", "배경화면", "해변", "언어", "앱 검색"),
    }
    notes, library, wall, coast, language, search = words[locale]

    def tap_text(value):
        rows = [node for node in tree(device) if node.get("package") == HOME and node.get("text") == value]
        if len(rows) != 1 or (current(device) or ("",))[0] != HOME:
            raise ValueError("无法确认桌面文字控件 " + value)
        device.shell("input", "tap", *center(rows[0]))
        time.sleep(.5)

    def back():
        device.shell("input", "swipe", 1, 766, 446, 785, 350)
        time.sleep(.85)

    check_appearance(device, folder, report, locale)
    print("正在核对桌面搜索与侧滑返回。", flush=True)
    focus_tap(device, HOME, description=library)
    time.sleep(.6)
    screen(device, folder, report, "library", HOME)
    tap_text(search)
    device.shell("input", "text", "bndroid")
    time.sleep(.6)
    screen(device, folder, report, "search", HOME)
    nodes = tree(device)
    locate(nodes, HOME, description=notes)
    if not any(node.get("text") == "bndroid" and node.get("focused") == "true"
               and node.get("package") == HOME for node in nodes):
        raise ValueError("未能核对搜索内容。")
    focus_tap(device, HOME, description=notes)
    wait_focus(device, NOTES)
    if not locate(tree(device), NOTES, resource="body").get("text", "").startswith("Bndroid 16"):
        raise ValueError("从搜索打开的任务未保留草稿。")
    report["checks"].append("library-search")
    # BACK can hide the IME first. Return using the actual screen edge.
    back()
    if (current(device) or ("",))[0] == NOTES:
        back()
    wait_focus(device, HOME)
    report["checks"].append("edge-back")
    device.shell("input", "swipe", 375, 577, 351, 1080, 350)
    time.sleep(.75)
    wait_focus(device, HOME)
    device.shell("input", "text", "suishouji")
    time.sleep(.45)
    nodes = tree(device)
    field = [n for n in nodes if n.get("package") == HOME and n.get("text") == "suishouji"
             and n.get("focused") == "true"]
    if len(field) != 1:
        raise ValueError("未能从桌面下滑进入搜索。")
    locate(nodes, HOME, description=notes)
    screen(device, folder, report, "quick-search", HOME)
    clear = {"zh-CN": "清除搜索", "en-US": "Clear search", "ja-JP": "検索をクリア", "ko-KR": "검색어 지우기"}
    focus_tap(device, HOME, description=clear[locale])
    if not any(n.get("package") == HOME and n.get("text") == search for n in tree(device)):
        raise ValueError("搜索框未清空。")
    device.shell("input", "keyevent", "KEYCODE_HOME")
    wait_focus(device, HOME)
    time.sleep(.7)
    report["checks"].append("swipe-search-clear")
    print("正在核对语言切换和壁纸。", flush=True)
    focus_tap(device, HOME, description=language)
    time.sleep(.5)
    screen(device, folder, report, "languages", HOME)
    other = "ko-KR" if locale != "ko-KR" else "ja-JP"
    labels = dict(zip(("en-US", "zh-CN", "ja-JP", "ko-KR"), ("English", "简体中文", "日本語", "한국어")))
    tap_text(labels[other])
    focus_tap(device, HOME, description=words[other][4])
    tap_text(labels[locale])
    focus_tap(device, HOME, description=wall)
    time.sleep(.55)
    screen(device, folder, report, "wallpapers", HOME)
    focus_tap(device, HOME, description=coast)
    time.sleep(1.75)
    screen(device, folder, report, "coast", HOME)
    focus_tap(device, HOME, description=wall)
    choices = tree(device)
    if locate(choices, HOME, description=coast).get("selected") != "true":
        raise ValueError("未能核对选中的壁纸。")
    back()
    focus_tap(device, HOME, description=notes)
    wait_focus(device, NOTES)
    report["checks"] += ["home-language", "wallpaper"]
    print("正在核对底部上滑和最近任务。", flush=True)
    swipe_and_hold(device)
    time.sleep(1.35)
    front = current(device)
    launcher = {"com.google.android.apps.nexuslauncher", "com.android.launcher3", "com.android.systemui"}
    if not front or front[0] not in launcher or "Recents" not in front[1]:
        raise ValueError("未能确认底部上滑已进入 Android 最近任务。")
    overview = tree(device)
    cards = [n for n in overview if n.get("package") == front[0] and
             n.get("resource-id", "").split("/")[-1] in ("snapshot", "task_thumbnail")
             and n.get("content-desc") == notes]
    if len(cards) != 1:
        raise ValueError("未能确认随手记任务卡片。")
    screen(device, folder, report, "overview", front[0])
    device.shell("input", "tap", *center(cards[0]))
    wait_focus(device, NOTES)
    expected = "Bndroid 16 B1你好日本語한글" if "multilingual-edit" in report["checks"] else "Bndroid 16"
    if locate(tree(device), NOTES, resource="body").get("text") != expected:
        raise ValueError("从最近任务恢复时草稿内容不符。")
    screen(device, folder, report, "overview-restored", NOTES)
    report["checks"] += ["gesture-overview", "resumed-from-overview"]
    save_and_find(device, folder, report, locale, expected)
    device.shell("input", "swipe", 360, 1594, 363, 482, 170)
    wait_focus(device, HOME)
    screen(device, folder, report, "gesture-home", HOME)
    report["checks"].append("gesture-home")


def check_shortcuts(device, folder, report, locale):
    """Long-press the stock editor and check the real history and document tasks."""
    label, history, files = {
        "zh-CN": ("随手记", "查找版本", "导入文件"), "en-US": ("Notes", "History", "Import files"),
        "ja-JP": ("メモ", "履歴検索", "ファイルを読み込む"), "ko-KR": ("메모", "기록 검색", "파일 가져오기")
    }[locale]
    original = "Bndroid 16 B1你好日本語한글" if "multilingual-edit" in report["checks"] else "Bndroid 16"

    def launch_action(name):
        wait_focus(device, HOME)
        node = locate(tree(device), HOME, description=label, active=True)
        x, y = center(node)
        if node.get("long-clickable") != "true" or current(device) != (HOME, HOME_ACTIVITY):
            raise ValueError("随手记的快捷菜单不可用。")
        device.shell("input", "swipe", x, y, x, y, 760)
        time.sleep(.85)
        nodes = tree(device)
        if not any(n.get("package") == HOME and n.get("text") == NOTES for n in nodes):
            raise ValueError("长按后未找到随手记菜单。")
        for title in (history, files):
            locate(nodes, HOME, description=title, active=True)
        if name == history:
            screen(device, folder, report, "shortcuts", HOME)
        focus_tap(device, HOME, description=name)

    def back_editor():
        for _ in range(3):
            front = current(device) or ("", "")
            if front == (NOTES, NOTES+".NoteActivity"):
                break
            if front[0] not in (NOTES, "com.google.android.documentsui", "com.android.documentsui"):
                raise ValueError("操作窗口已变化，不能返回随手记。")
            device.shell("input", "keyevent", "KEYCODE_BACK")
            time.sleep(.8)
        if (current(device) != (NOTES, NOTES+".NoteActivity")
                or locate(tree(device), NOTES, resource="body").get("text") != original+"9"):
            raise ValueError("快捷操作后随手记的草稿不符。")
        device.shell("input", "keyevent", "KEYCODE_HOME")
        wait_focus(device, HOME)

    print("正在核对应用快捷操作和未保存的草稿。", flush=True)
    focus_tap(device, HOME, description=label)
    wait_focus(device, NOTES)
    if locate(tree(device), NOTES, resource="body").get("text") != original:
        raise ValueError("快捷操作前的草稿不符。")
    device.shell("input", "keyevent", "KEYCODE_MOVE_END")
    device.shell("input", "text", "9")
    if locate(tree(device), NOTES, resource="body").get("text") != original+"9":
        raise ValueError("未能向已保存版本追加临时文字。")
    device.shell("input", "keyevent", "KEYCODE_HOME")
    launch_action(history)
    wait_focus(device, NOTES)
    time.sleep(.8)
    locate(tree(device), NOTES, resource="search_query")
    if current(device) != (NOTES, NOTES+".VersionSearchActivity"):
        raise ValueError("快捷操作未启动版本搜索。")
    screen(device, folder, report, "shortcut-history", NOTES)
    back_editor()
    launch_action(files)
    time.sleep(1.4)
    chooser = current(device) or ("", "")
    if chooser[0] not in ("com.google.android.documentsui", "com.android.documentsui"):
        raise ValueError("快捷操作未启动系统文件选择器。")
    screen(device, folder, report, "shortcut-files", chooser[0])
    back_editor()
    report["checks"] += ["shortcut-history", "shortcut-files", "shortcut-draft-restored"]


def phone_check(device, folder, report, locale, bill, multipage=False):
    """Remove and restore a real split app, then open it from the new tile."""
    from android_bill import plan, PACKAGE
    from android_properties import SUPPORTED_LOCALES
    titles = {
        "zh-CN": ("一起算", "从桌面移除", "添加到桌面", "搜索应用"),
        "en-US": ("Split", "Remove from Home", "Add to Home", "Search apps"),
        "ja-JP": ("割り勘", "ホームから削除", "ホームに追加", "アプリを検索"),
        "ko-KR": ("정산", "홈에서 삭제", "홈에 추가", "앱 검색"),
    }
    if locale not in SUPPORTED_LOCALES or bill.name != PACKAGE:
        raise ValueError("缺少本机演示应用。")
    title, remove, add, search = titles[locale]

    def action(node, hold=False):
        if (current(device) or ("",))[0] != HOME:
            raise ValueError("操作前桌面已离开前台。")
        x, y = center(node)
        if hold:
            device.shell("input", "swipe", x, y, x, y, 780)
        else:
            device.shell("input", "tap", x, y)
        time.sleep(.7)

    def long_press():
        action(locate(tree(device), HOME, description=title, active=True), True)
        nodes = tree(device)
        if not any(n.get("text") == PACKAGE and n.get("package") == HOME for n in nodes):
            raise ValueError("长按菜单中的包名不匹配。")
        return nodes

    check_shortcuts(device, folder, report, locale)
    print("正在核对桌面长按、移除、上滑搜索和重新添加。", flush=True)
    wait_focus(device, HOME)
    if multipage:
        def page(forward, name):
            if (current(device) or ("",))[0] != HOME:
                raise ValueError("滑动前桌面已离开前台。")
            start, end = (604, 105) if forward else (105, 604)
            device.shell("input", "swipe", start, 877, end, 877, 380)
            time.sleep(.6)
            visible = any(n.get("package") == HOME and n.get("content-desc") == title for n in tree(device))
            if visible != forward:
                raise ValueError("桌面分页未显示预期的快捷方式。")
            if name:
                screen(device, folder, report, name, HOME)

        page(True, "second-page")
        page(False, "first-page")
        page(True, None)
        report["checks"].append("home-pages")
    nodes = long_press()
    screen(device, folder, report, "actions", HOME)
    action(locate(nodes, HOME, description=remove, active=True))
    if any(n.get("package") == HOME and n.get("content-desc") == title for n in tree(device)):
        raise ValueError("移除的应用仍在桌面上。")
    device.shell("input", "swipe", 365, 886, 360, 520, 310)
    time.sleep(.75)
    inputs = [n for n in tree(device) if n.get("package") == HOME and n.get("text") == search]
    if len(inputs) != 1:
        raise ValueError("未能从壁纸上滑打开应用库。")
    action(inputs[0])
    device.shell("input", "text", PACKAGE)
    time.sleep(.65)
    nodes = long_press()
    screen(device, folder, report, "add-app", HOME)
    action(locate(nodes, HOME, description=add, active=True))
    nodes = tree(device)
    target = locate(nodes, HOME, description=title, active=True)
    icons = [n for n in nodes if n.get("package") == HOME and n.get("class") == "android.widget.Button"
             and n.get("content-desc") and center(n)[1] == center(target)[1]]
    if not icons or min(center(n)[0] for n in icons) != center(target)[0]:
        raise ValueError("重新添加的应用未在首位。")
    screen(device, folder, report, "pinned", HOME)
    report["checks"] += ["long-press", "remove-shortcut", "swipe-library", "pin-first"]
    action(target)
    wait_focus(device, PACKAGE)
    screen(device, folder, report, "split-app", PACKAGE)
    play(device, folder, report, PACKAGE, plan(bill.install_sha256, locale=locale), [])
    report["checks"].append("split-bill-restored")
    device.shell("input", "keyevent", "KEYCODE_HOME")
    wait_focus(device, HOME)
    screen(device, folder, report, "phone-home", HOME)
