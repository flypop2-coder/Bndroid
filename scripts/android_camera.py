"""Software-only cameras on the explicitly selected Android SDK device."""
from hashlib import sha256
from pathlib import Path
import re
import struct
import time
import zlib

from android_device_apps import component
from android_device_ui import center, current, locate, screen, tree, wait_focus
from android_document import load


def poster_size(data, mime):
    """Check the envelope and dimensions before passing a trusted local image to the emulator."""
    if mime == "image/png" and data.startswith(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"):
        pos = 8
        has_pixels = False
        while pos + 12 <= len(data):
            size, tag = struct.unpack_from(">I4s", data, pos)
            end = pos + 8 + size
            if (end + 4 > len(data) or (pos > 8 and tag == b"IHDR")
                    or zlib.crc32(data[pos+4:end]) != struct.unpack_from(">I", data, end)[0]):
                break
            if tag == b"IEND":
                if size == 0 and end + 4 == len(data) and has_pixels:
                    return struct.unpack_from(">II", data, 16)
                break
            has_pixels |= tag == b"IDAT" and size > 0
            pos = end + 4
    if mime == "image/jpeg" and data[:2] == b"\xff\xd8" and data[-2:] == b"\xff\xd9":
        pos = 2
        shape = None
        while pos + 4 <= len(data) and data[pos] == 255:
            pos += 1
            if data[pos] == 255:
                continue
            marker = data[pos]
            size = int.from_bytes(data[pos+1:pos+3], "big")
            if size < 2 or pos + 1 + size > len(data)-2 or marker == 0xd9:
                break
            if marker in (0xc0, 0xc1, 0xc2):
                if shape is not None or size < 11 or size != 8 + 3 * data[pos+8]:
                    break
                height, width = struct.unpack_from(">HH", data, pos+4)
                shape = width, height
            if marker == 0xda and shape and size >= 8 and pos + 1 + size < len(data)-2:
                return shape
            pos += 1 + size
    raise ValueError("请使用完整的 PNG 或 JPEG 相机海报。")


def stage_poster(root: Path, path: Path):
    data, facts = load(path)
    width, height = poster_size(data, facts["mime"])
    if not (0 < width <= 4096 and 0 < height <= 4096 and width * height <= 12_000_000):
        raise ValueError("海报最长边为 4096 像素，面积不超过 1200 万像素。")
    staged = root / ("poster.png" if facts["mime"] == "image/png" else "poster.jpg")
    with staged.open("xb") as output:
        output.write(data)
    return staged


CAMERA = "com.android.camera2"
ACTIVITY = "com.android.camera.CameraActivity"
IMAGES = "content://media/external/images/media"
FIELDS = "_id:_size:mime_type:width:height:owner_package_name:is_pending"


def lenses(status):
    devices = {}
    camera = None
    for line in status.splitlines():
        header = re.fullmatch(r"== Camera HAL device [^ ]+/(\d+) \(v[0-9.]+\) static information: ==", line)
        if line.startswith("=="):
            camera = header[1] if header else None
        facing = re.fullmatch(r"\s*Facing: (Front|Back)", line)
        if camera is not None and facing:
            devices[camera] = facing[1]
            camera = None
    return devices


def active_lens(status):
    ids = re.findall(r"^\(Camera ID: (\d+), [^\n]*Client Package Name: " + re.escape(CAMERA) + ",", status, re.M)
    return lenses(status).get(ids[0]) if len(ids) == 1 else None


def camera_state(device):
    return device.shell("dumpsys", "media.camera", timeout=20)


def verify_lenses(device, report):
    for _ in range(8):
        status = camera_state(device)
        if set(lenses(status).values()) == {"Front", "Back"}:
            report["checks"].append("virtual-cameras")
            return
        time.sleep(.45)
    raise ValueError("Android 没有识别两枚虚拟镜头。")


def ensure_camera(device):
    if current(device) != (CAMERA, ACTIVITY):
        raise ValueError("当前窗口不属于系统相机，停止相机操作。")


def press(device, node):
    if (node.get("package") != CAMERA or node.get("clickable") != "true" or node.get("enabled") != "true"
            or node.get("rotation") != "0"):
        raise ValueError("系统相机界面与预期不符。")
    ensure_camera(device)
    device.shell("input", "tap", *center(node))
    time.sleep(.55)


def setup(device):
    """Decline location tagging only on the stock app's known introduction."""
    nodes = tree(device)
    if any(n.get("resource-id") == CAMERA + ":id/check_box" for n in nodes):
        check = locate(nodes, CAMERA, resource="check_box", active=True)
        locate(nodes, CAMERA, resource="confirm_button", active=True)
        if check.get("class") != "android.widget.CheckBox" or check.get("checkable") != "true":
            raise ValueError("相机位置标记控件与预期不符。")
        if check.get("checked") == "true":
            press(device, check)
            nodes = tree(device)
        if locate(nodes, CAMERA, resource="check_box").get("checked") != "false":
            raise ValueError("无法关闭相机的位置标记。")
        press(device, locate(nodes, CAMERA, resource="confirm_button", active=True))
        time.sleep(1)
        nodes = tree(device)
    locate(nodes, CAMERA, resource="shutter_button", active=True)
    return nodes


def photo_rows(result):
    found = {}
    for line in result.splitlines():
        match = re.fullmatch(r"Row: \d+ _id=(\d+), _size=(\d+), mime_type=image/jpeg, width=(\d+), height=(\d+), "
                             r"owner_package_name=com\.android\.camera2, is_pending=0", line)
        if match:
            key, size, width, height = map(int, match.groups())
            if 0 < size <= 8*1024**2 and min(width, height) >= 320:
                found[key] = (size, width, height)
    return found


def images(device):
    return photo_rows(device.shell("content", "query", "--user", "0", "--uri", IMAGES, "--projection", FIELDS))


def wait_lens(device, expected=None):
    for _ in range(15):
        lens = active_lens(camera_state(device))
        if lens and (not expected or lens == expected):
            return lens
        time.sleep(.4)
    raise ValueError("系统相机没有打开指定镜头。")


def switch(device, nodes, target):
    if not any(n.get("resource-id") == CAMERA + ":id/camera_toggle_button" for n in nodes):
        press(device, locate(nodes, CAMERA, resource="mode_options_toggle", active=True))
        nodes = tree(device)
    press(device, locate(nodes, CAMERA, resource="camera_toggle_button", active=True))
    wait_lens(device, target)
    time.sleep(1)


def capture_demo(device, folder, report):
    ensure_camera(device)
    info = device.shell("dumpsys", "package", CAMERA)
    if not re.search(r"(?m)^\s*versionCode=20002000 ", info):
        raise ValueError("当前系统相机未经过操作验收，请去掉 --capture 手动体验。")
    nodes = setup(device)
    first = wait_lens(device)
    if first != "Front":
        switch(device, nodes, "Front")
    screen(device, folder, report, "front", CAMERA)
    switch(device, tree(device), "Back")
    screen(device, folder, report, "rear", CAMERA)
    report["checks"].append("camera-switch")
    previous = images(device)
    shutter = locate(tree(device), CAMERA, resource="shutter_button", active=True)
    if wait_lens(device) != "Back":
        raise ValueError("当前镜头已变化。")
    press(device, shutter)
    for _ in range(20):
        photos = images(device)
        added = photos.keys() - previous.keys()
        if added:
            break
        time.sleep(.45)
    if len(added) != 1:
        raise ValueError("拍摄后未在媒体库找到唯一的新照片。")
    key = added.pop()
    size, width, height = photos[key]
    content = device.call("shell", "-T", "content", "read", "--user", "0", "--uri", IMAGES + "/" + str(key),
                          timeout=20, binary=True)
    if (len(content) != size or not content.endswith(b"\xff\xd9")
            or sorted(poster_size(content, "image/jpeg")) != sorted((width, height))):
        raise ValueError("相机输出的 JPEG 与媒体记录不符。")
    report["photo"] = dict(bytes=size, width=width, height=height, sha256=sha256(content).hexdigest())
    report["checks"].append("camera-media-jpeg")
    ensure_camera(device)
    device.shell("input", "swipe", 602, 950, 99, 950, 398)
    time.sleep(.95)
    locate(tree(device), CAMERA, resource="filmstrip_bottom_control_share", active=True)
    screen(device, folder, report, "photograph", CAMERA)
    report["checks"].append("camera-review")


def launch(device, folder, report):
    action = "android.media.action.STILL_IMAGE_CAMERA"
    info = device.shell("cmd", "package", "resolve-activity", "--brief", "-a", action).splitlines()
    target = info[-1].split("/") if info else []
    if len(target) != 2 or target[0] not in (CAMERA, "com.google.android.GoogleCamera", "com.android.camera"):
        raise ValueError("该系统映像没有匹配的相机应用。")
    package, entry = target
    report.update(target=package, component=component(entry, package))
    reply = device.shell("am", "start", "-W", "--user", "0", "-a", action, "-n", info[-1], timeout=45)
    if not re.search(r"^Status: ok\s*$", reply, re.M):
        raise ValueError("相机未能启动。")
    if folder is not None:
        wait_focus(device, package)
        time.sleep(2)
        capture_demo(device, folder, report)
    else:
        print("首次进入可取消位置记录。点右下角的更多选项可以切换镜头，拍照后向左滑查看。", flush=True)
