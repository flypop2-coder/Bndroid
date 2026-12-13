"""An explicit, immutable Android photo album. Never scan a host directory."""
from pathlib import Path
import re

from android_document import media_grants, valid
from android_picker import MAX_FILES, MAX_TOTAL, PREFIX, prepare, stage

DIRECTORY = "storage/emulated/0/Pictures/Bndroid"
TYPES = {"image/png": "png", "image/jpeg": "jpg", "image/webp": "webp", "image/gif": "gif"}
ROOT = Path(__file__).resolve().parents[1]
SAMPLES = tuple(ROOT / "user/app-manager/preview/assets" / (name + ".webp") for name in ("alpine", "coast"))
APK = ROOT / ".bndroid/demos/gallery-52-foss-arm64-v8a-release.apk"
DIGEST = "9fd3e3ba6843825728872cc9e7ca236450fb207c69fe7423b7aeb83dca42da67"
SIGNER = "affdb124d3f4720c2f98dbca9eacba0514fba4306e20a2786c861c3c0d6ff292"

SAMPLE_HASHES = ["90893c43770cb345afa6262c95ca98cd0666cc7330cbdb6cedc41b3ccc79e15a",
                 "7645a9487ede31ac0fd7383bebb11407a86fa4344498d965ae82ad0fcc169975"]


def verify(package, digest, signers):
    if package != "org.fossify.gallery" or digest != DIGEST or list(signers) != [SIGNER]:
        raise ValueError("相册演示需要 Fossify Gallery 1.14.3 版本 52 的 arm64-v8a 正式发布包。")


def path(index, mime):
    return f"{DIRECTORY}/Photo_{index+1:02d}.{TYPES[mime]}"


def image_header(data, mime):
    if mime == "image/png":
        return data.startswith(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR")
    if mime == "image/jpeg":
        return data.startswith(b"\xff\xd8\xff")
    if mime == "image/gif":
        return data.startswith((b"GIF87a", b"GIF89a"))
    return mime == "image/webp" and data.startswith(b"RIFF") and data[8:12] == b"WEBP"


def photos(encoded, files):
    slots = {}
    items, _ = stage(encoded, slots)
    album, props = {}, [f"album_count={len(items)}"]
    for i, item in enumerate(items):
        data = slots[f"{PREFIX}{i}.bin"]
        mime = item["mime"]
        if not image_header(data, mime):
            raise ValueError("相册仅支持文件头与格式相符的 PNG、JPEG、WebP 和 GIF 图片。")
        album[path(i, mime)] = data
        for key in ("size", "sha256", "mime"):
            props.append(f"photo_{i}_{key}={item[key]}")
    if files.keys() & album.keys():
        raise ValueError("Duplicate album file")
    files.update(album)
    return items, "\n".join(props) + "\n"


def permissions_for_album(permissions, target):
    # Each selected byte-for-byte snapshot can include location metadata.
    # This does not grant device location, other files, or general storage.
    mask = media_grants(permissions, target, "image/png")
    return mask | (4 if "android.permission.ACCESS_MEDIA_LOCATION" in permissions else 0)


def request(paths, permissions, target):
    grants = permissions_for_album(permissions, target)
    encoded = prepare(paths)
    photos(encoded, {})
    return encoded, str(grants)


def proof(package, parsed, text, pid):
    stored = {name: digest for name, digest in package.get("inputs", {}).items()
              if name.startswith("storage/")}
    rows = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-preview "
                      r"message=PREVIEW_ALBUM_READY count=(\d+) grants=(\d+)$", text, re.M)
    if "album_tour" in package and (package.get("album_demo") is not True or package["album_tour"] not in (1, 2)
            or type(package["album_tour"]) is not int or package.get("screen") != "capture"):
        return False
    if "album" not in package:
        return not stored and not rows and "album" not in parsed and "album_demo" not in package
    items = package["album"]
    media = package.get("media_grants")
    if not (isinstance(items, list) and 1 <= len(items) <= MAX_FILES
            and all(valid(v) and v["mime"] in TYPES for v in items)
            and sum(v["size"] for v in items) <= MAX_TOTAL
            and type(media) is int and media in (1, 3, 5, 7) and int(package["target"]) >= 33
            and parsed.get("media_grants") == str(media)
            and package.get("screen") in ("capture", "window")
            and parsed.get("album") == str(len(items))
            and rows == [(str(pid), str(len(items)), str(media))]
            and not any(k in package for k in ("entry_intent", "document", "share_out", "peer", "picker",
                                               "tcp", "temporary_contacts", "create_document", "app_files"))):
        return False
    if "album_demo" in package and (package["album_demo"] is not True or package["sha256"] != DIGEST
            or package["signer_sha256"] != SIGNER or package["package"] != "org.fossify.gallery"
            or [v["mime"] for v in items] != ["image/webp"] * 2
            or [v["sha256"] for v in items] != SAMPLE_HASHES):
        return False
    return stored == {path(i, v["mime"]): v["sha256"] for i, v in enumerate(items)}


def control(text, name):
    matches = set(re.findall(r"message=PREVIEW_CONTROL id=" + re.escape(name) + r" x=(\d+) y=(\d+)$", text, re.M))
    if len(matches) != 1:
        raise ValueError("Missing or ambiguous photo control " + name)
    x, y = map(int, matches.pop())
    if not (0 < x < 720 and 0 < y < 1600):
        raise ValueError("Photo control outside the screen")
    return x, y


def play(qmp, read, grab, deadline):
    import time
    from mobile_ui_qmp import tap

    def step(n, name, pos, delay):
        from mobile_ui_qmp import drag
        start = len(read())
        (tap if len(pos) == 2 else drag)(qmp, *pos)
        until = min(deadline, time.monotonic()+30)
        while time.monotonic() < until:
            segment = read()[start:]
            if re.search(rf"^APK_FRAME seq=\d+ touches={n}$", segment, re.M):
                time.sleep(delay)
                return grab(name)
            if re.search(r"APK_TASK_REJECTED|PREVIEW_EXCEPTION|FATAL EXCEPTION|APK_SESSION_FAILED|kernel panic:", segment):
                break
            time.sleep(.1)
        grab("album-interrupted")
        raise RuntimeError("Gallery did not reach " + name)

    # This release offers a media-only button on the left and an all-files
    # shortcut on the right. Never automate the latter or an unknown prompt.
    initial = read()
    pos = control(initial, "button3")
    if (not 70 <= pos[0] < 347 or not 715 <= pos[1] < 1450 or control(initial, "button1")[0] < 385
            or "message=PREVIEW_PANEL type=2 " not in initial):
        raise RuntimeError("Unknown Gallery dialog")
    # Dismiss the optional all-files prompt by tapping outside the
    # dialog. Neither management permission is needed for read access.
    step(1, "folders", (360, 216), 6)
    step(2, "photos", control(initial, "show_all"), 14)
    step(3, "beach", (361, 407), 17)
    step(4, "returned", (4, 831, 433, 831), 8)


def colors_match(pixels, samples):
    # Mean RGB of 16px patches from the known wallpapers. Allow for
    # small differences between decoders and sampling filters.
    for x, y, rgb in samples:
        for channel, expected in enumerate(rgb):
            mean = sum(sum(pixels[base+channel:base+48:3])
                       for base in ((row*720+x-8)*3 for row in range(y-8, y+8))) // 256
            if abs(mean - expected) > 22:
                return False
    return True


GRID = [(34, 321, (80, 64, 157)), (129, 380, (136, 97, 148)), (90, 489, (93, 76, 144)),
        (270, 316, (1, 77, 96)), (289, 412, (95, 141, 126)), (432, 481, (238, 164, 137))]
VIEW = [(345, 226, (2, 53, 89)), (232, 529, (2, 101, 112)), (147, 882, (152, 149, 123)),
        (565, 873, (216, 153, 132)), (315, 1084, (227, 153, 142)), (297, 1217, (233, 138, 105))]


def review(folder, text, package):
    from android_preview import capture_pixels
    source = capture_pixels(folder / "activity.png")
    folder_view = capture_pixels(folder / "folders.png")
    grid = capture_pixels(folder / "photos.png")
    required = {"folders.png", "photos.png"}
    if (len({source, folder_view, grid}) != 3
            or not colors_match(grid, GRID)
            or "tag=bndroid-preview message=PREVIEW_ALBUM_QUERY " not in text):
        raise ValueError("Missing album navigation or photos")
    if package["album_tour"] >= 2:
        events = (r"^APK_TASK_REPLACED seq=1 depth=0$", r"message=PREVIEW_ROOT_REPLACED$",
                  r"^APK_FRAME seq=\d+ touches=2$", r"^APK_TASK_OPEN seq=1 visit=2$",
                  r"message=PREVIEW_CHILD_ATTACHED$", r"^APK_FRAME seq=\d+ touches=3$",
                  r"message=PREVIEW_EDGE_BACK$", r"^APK_TASK_BACK seq=1 visit=2$",
                  r"^APK_TASK_STEP seq=1 visit=2 step=9$", r"^APK_FRAME seq=\d+ touches=4$")
        start = 0
        for pattern in events:
            match = re.compile(pattern, re.M).search(text, start)
            if not match:
                raise ValueError("Incomplete Gallery Activity transition: " + pattern)
            start = match.end()
        large = capture_pixels(folder / "beach.png")
        returned = capture_pixels(folder / "returned.png")
        if grid[300*2160:530*2160] != returned[300*2160:530*2160] or not colors_match(large, VIEW):
            raise ValueError("Missing photo or restored thumbnails")
        required |= {"beach.png", "returned.png"}
    return required
