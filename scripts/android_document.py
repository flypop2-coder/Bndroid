"""One explicit, read-only document in the temporary Android session."""
import base64
import hashlib
import os
from pathlib import Path
import re
import stat

from android_entry import MIME, encode, receipt

GUEST = "system/etc/bndroid-document.bin"
LIMIT = 8 * 1024 * 1024
AUTHORITY = "org.bndroid.session.files"
TYPES = {
    "txt": "text/plain", "log": "text/plain", "md": "text/markdown",
    "json": "application/json", "csv": "text/csv", "xml": "application/xml",
    "pdf": "application/pdf", "html": "text/html", "htm": "text/html",
    "jpg": "image/jpeg", "jpeg": "image/jpeg", "png": "image/png",
    "bmp": "image/bmp", "gif": "image/gif", "webp": "image/webp",
    "avif": "image/avif", "heic": "image/heic", "svg": "image/svg+xml",
    "mp3": "audio/mpeg", "wav": "audio/wav", "ogg": "audio/ogg",
    "mp4": "video/mp4", "webm": "video/webm", "vcf": "text/x-vcard",
    "zip": "application/zip", "epub": "application/epub+zip",
}
HASH = re.compile("[0-9a-f]{64}")


def valid(facts):
    return (isinstance(facts, dict) and facts.keys() == {"size", "sha256", "name_sha256", "mime"}
            and type(facts["size"]) is int and 0 < facts["size"] <= LIMIT
            and all(isinstance(facts[k], str) and HASH.fullmatch(facts[k]) for k in ("sha256", "name_sha256"))
            and isinstance(facts["mime"], str) and bool(re.fullmatch(MIME, facts["mime"])))


def wire(facts):
    if not valid(facts):
        raise ValueError("无效的只读文件信息。")
    extension = next((k for k, v in TYPES.items() if v == facts["mime"]), "bin")
    uri = f"content://{AUTHORITY}/inbox/{facts['sha256']}/item.{extension}"
    return encode("view", uri, facts["mime"])


def identify(path, mime=None):
    """Validate a local display name and MIME without opening the payload."""
    path = Path(path).expanduser()
    if path.is_symlink() or not path.is_file():
        raise ValueError("请选择普通文件，不支持目录或符号链接。")
    name = path.name.encode("utf-8")
    if not 1 <= len(name) <= 255 or not path.name.isprintable() or "\\" in path.name:
        raise ValueError("请使用不含控制字符和反斜线的文件名。")
    if mime is None:
        mime = TYPES.get(path.suffix.lower().lstrip("."))
    if not mime or not re.fullmatch(MIME, mime):
        raise ValueError("请用 --mime-type 指定具体的小写 MIME 类型。")
    return dict(name_sha256=hashlib.sha256(name).hexdigest(), mime=mime)


def load(path, mime=None):
    path = Path(path).expanduser()
    details = identify(path, mime)
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as f:
        info = os.fstat(f.fileno())
        if not stat.S_ISREG(info.st_mode) or not 0 < info.st_size <= LIMIT:
            raise ValueError("只支持非空且不超过 8 MiB 的普通文件。")
        data = f.read(LIMIT + 1)
        if len(data) != info.st_size or os.fstat(f.fileno()).st_mtime_ns != info.st_mtime_ns:
            raise ValueError("读取时文件发生变化。")
    facts = dict(size=len(data), sha256=hashlib.sha256(data).hexdigest(), **details)
    return data, facts


def prepare(env, path, mime, notes=False):
    path = Path(path).expanduser().absolute()
    data, facts = load(path, mime)
    if notes:
        env["BNDROID_APK_NOTE_TEXT_SHA256"] = hashlib.sha256(note_text(data, facts).encode()).hexdigest()
    env.update(BNDROID_APK_DOCUMENT=str(path), BNDROID_APK_DOCUMENT_SHA256=facts["sha256"],
               BNDROID_APK_DOCUMENT_NAME=facts["name_sha256"], BNDROID_APK_ENTRY=wire(facts))
    return facts


def note_text(data, facts):
    if facts["mime"] != "text/plain" or len(data) > 8192:
        raise ValueError("随手记只支持 UTF-8 纯文本，最多 2000 个 UTF-16 单元。")
    try:
        value = data.decode("utf-8-sig")
    except UnicodeDecodeError as error:
        raise ValueError("请将笔记保存为 UTF-8 编码。") from error
    if not value.strip() or "\0" in value or len(value.encode("utf-16-le")) > 4000:
        raise ValueError("随手记需要非空纯文本，最多 2000 个 UTF-16 单元。")
    return value


def snapshot(env):
    from android_entry import decode
    path = Path(env["BNDROID_APK_DOCUMENT"])
    request = env["BNDROID_APK_ENTRY"]
    _, mime, _ = decode(request)
    data, facts = load(path, mime)
    if (env.get("BNDROID_APK_DOCUMENT_SHA256") != facts["sha256"]
            or env.get("BNDROID_APK_DOCUMENT_NAME") != facts["name_sha256"] or request != wire(facts)):
        raise ValueError("文件名、内容或启动请求发生变化，已取消。")
    name = base64.b64encode(path.name.encode()).decode("ascii")
    props = (f"document_name={name}\ndocument_name_sha256={facts['name_sha256']}\n"
             f"document_size={len(data)}\ndocument_sha256={facts['sha256']}\n")
    return data, facts, props


def media_grants(permissions, target, mime):
    grants = sum(1 << i for i, name in enumerate(("READ_MEDIA_IMAGES", "READ_MEDIA_VIDEO"))
                 if "android.permission." + name in permissions)
    if int(target) < 33 or not ((mime.startswith("image/") and grants & 1)
                                or (mime.startswith("video/") and grants & 2)):
        raise ValueError("临时媒体库需要目标 API 33 以上且声明相应图片或视频读取权限的 APK。")
    return grants


def proof(package, stage, text, pid):
    facts = package.get("document")
    inputs = package.get("inputs", {})
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_DOCUMENT_"
    rows = [line for line in text.splitlines() if "tag=bndroid-preview message=PREVIEW_DOCUMENT_" in line]
    media = package.get("media_grants")
    if "album" in package:
        return (not rows and facts is None and "document" not in stage and GUEST not in inputs
                and type(media) is int and media in (1, 3, 5, 7) and stage.get("media_grants") == str(media))
    if "media_grants" in package:
        if (not valid(facts) or type(media) is not int or media not in (1, 2, 3)
                or stage.get("media_grants") != str(media) or int(package["target"]) < 33
                or not ((facts["mime"].startswith("image/") and media & 1)
                        or (facts["mime"].startswith("video/") and media & 2))):
            return False
    elif "media_grants" in stage:
        return False
    if "document" not in package:
        return not rows and "document" not in stage and GUEST not in inputs
    if (not valid(facts) or package.get("entry_intent") != receipt(wire(facts))
            or inputs.get(GUEST) != facts["sha256"] or package.get("tcp")
            or stage.get("document") != facts["sha256"]):
        return False
    ready = (prefix + f"READY bytes={facts['size']} sha256={facts['sha256']} "
             f"name_sha256={facts['name_sha256']} mime={facts['mime']}")
    if media:
        ready += f" media={media}"
    opened = prefix + f"OPEN mode=r sha256={facts['sha256']}"
    return (rows in ([ready], [ready, opened])
            and 0 <= text.find("APK_BIND_SENT ") < text.find(ready) < text.find("APK_BOUND ")
            and (opened not in rows or text.find(ready) < text.find(opened) < text.find("APK_SCREEN_CLOSED ")))
