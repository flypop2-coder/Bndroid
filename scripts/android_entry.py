"""Launch one installed app with a manifest-matched Android Intent."""
import base64
import hashlib
import re
from urllib.parse import urlsplit

ACTIONS = {"view": "android.intent.action.VIEW", "send": "android.intent.action.SEND",
           "search": "android.intent.action.SEARCH"}
DEFAULT = "android.intent.category.DEFAULT"
MIME = r"[a-z0-9][a-z0-9!#$&^_.+-]{0,126}/[a-z0-9][a-z0-9!#$&^_.+-]{0,126}"
MAX_BYTES = 8192


def encode(kind, value, mime=None):
    """The property is a single canonical ASCII token. Keep values out of the run receipt."""
    if kind not in ACTIONS or not isinstance(value, str) or not value.strip() or "\0" in value:
        raise ValueError("启动内容不能为空或包含空字符。")
    if mime is not None and (kind != "view" or not re.fullmatch(MIME, mime)):
        raise ValueError("--mime-type 仅适用于 --view，请使用具体的小写 MIME 类型。")
    if kind == "view":
        if (not re.match(r"^[a-z][a-z0-9+.-]*:", value) or "\\" in value
                or re.search(r"[\s\x00-\x1f\x7f]|%(?![0-9a-fA-F]{2})", value)):
            raise ValueError("请使用完整的应用链接，网址中的空格应编码为 %20。")
        parts = urlsplit(value)
        if (not value.partition(":")[2] or parts.scheme in ("file", "intent", "javascript", "data", "android.resource")
                or parts.scheme in ("http", "https", "content") and not parts.hostname
                or parts.netloc and (not parts.hostname or parts.username is not None or parts.port == 0)):
            raise ValueError("不支持此链接格式。请使用应用链接或虚拟机内的 content 地址。")
    data = (kind + "\0" + (mime or "") + "\0" + value).encode("utf-8")
    if len(data) > MAX_BYTES:
        raise ValueError("启动内容过长，含类型在内最多 8192 个 UTF-8 字节。")
    return base64.b64encode(data).decode("ascii")


def decode(wire):
    if not isinstance(wire, str) or len(wire) > 11000:
        raise ValueError("无效的启动请求。")
    raw = base64.b64decode(wire, validate=True)
    kind, mime, value = raw.decode("utf-8").split("\0")
    if encode(kind, value, mime or None) != wire:
        raise ValueError("启动请求格式不正确。")
    return kind, mime, value


def receipt(wire):
    kind, _, _ = decode(wire)
    return dict(kind=kind, sha256=hashlib.sha256(base64.b64decode(wire)).hexdigest())


def declarations(items):
    """Keep data, action and category in the same intent-filter."""
    if not any(tag == "category" and info.get("name") == DEFAULT for _, tag, info, _ in items):
        return []
    data = [attrs for _, tag, attrs, _ in items if tag == "data"]
    return [(kind, data) for kind, action in ACTIONS.items()
            if any(tag == "action" and info.get("name") == action for _, tag, info, _ in items)]


def matches(data, kind, mime, value):
    # Android merges <data> declarations within a single filter. This
    # preselection never grants access. PackageParser checks the full filter,
    # including authorities, paths, patterns and resource references.
    types = {d["mimeType"] for d in data if "mimeType" in d}
    schemes = {d["scheme"] for d in data if "scheme" in d}
    if kind == "send":
        mime = "text/plain"
    if mime:
        if not types.intersection({mime, mime.split("/")[0] + "/*", "*/*"}) and not any(t.startswith("@") for t in types):
            return False
    elif types:
        return False
    if kind != "view":
        return not schemes
    scheme = value.partition(":")[0]
    if not schemes:
        return bool(types) and scheme == "content"
    if scheme not in schemes and not any(s.startswith("@") for s in schemes):
        return False
    parts = urlsplit(value)
    authorities = [d for d in data if "host" in d]

    def host_matches(d):
        host = d["host"].lower()
        actual = parts.hostname or ""
        if host.startswith("@"):
            return True
        if "port" in d and d["port"] != str(parts.port):
            return False
        return actual.endswith(host[1:]) if host.startswith("*") else actual == host

    return not authorities or any(host_matches(d) for d in authorities)


def select(filters, wire, component=None, *, interactive=False):
    kind, mime, value = decode(wire)
    candidates = sorted(name for name, declarations in filters.items()
                        if any(k == kind and matches(data, kind, mime, value) for k, data in declarations))
    if component is not None:
        if component not in candidates:
            raise ValueError("指定页面未声明匹配此请求的公开入口。")
        return component
    if not candidates:
        raise ValueError("未找到匹配的公开入口。打开 content 地址时请同时指定 --mime-type。")
    if len(candidates) != 1:
        if interactive:
            for index, name in enumerate(candidates, 1):
                print(f"  {index}  {name}")
            choice = input("请选择打开文件的页面编号  ").strip()
            if choice in {str(i) for i in range(1, len(candidates) + 1)}:
                return candidates[int(choice) - 1]
            raise ValueError("未选择可用页面，已取消。")
        raise ValueError("多个页面可能匹配。请用 --component 指定一个页面。\n  " + "\n  ".join(candidates))
    return candidates[0]


def valid_receipt(info):
    return (isinstance(info, dict) and set(info) == {"kind", "sha256"}
            and isinstance(info["kind"], str) and info["kind"] in ACTIONS
            and isinstance(info["sha256"], str) and bool(re.fullmatch("[0-9a-f]{64}", info["sha256"])))


def notes_plan(info, wire, document_text_sha256=None, *, locale="zh-CN"):
    saved = {"zh-CN": "已保存", "en-US": "Saved", "ja-JP": "保存済み", "ko-KR": "저장됨"}[locale]
    kind, _, value = decode(wire)
    if document_text_sha256 is None:
        if kind != "send" or len(value.encode("utf-16-le")) > 4000:
            raise ValueError("无效的分享文字。")
        digest = hashlib.sha256(value.encode()).hexdigest()
    else:
        if kind != "view" or not re.fullmatch("[a-f0-9]{64}", document_text_sha256):
            raise ValueError("无效的笔记文件信息。")
        digest = document_text_sha256
    if info["package"] != "org.bndroid.notes":
        raise ValueError("笔记分享需要 1 至 2000 个 UTF-16 字符。")

    def step(button, field, expected):
        return dict(tap=button, expect=dict(id=field, sha256=expected))

    return dict(package=info["package"], component=info["launcher"], install_sha256=info["sha256"],
                steps=[step("save", "state", hashlib.sha256(saved.encode()).hexdigest()),
                       step("clear", "body", hashlib.sha256(b"").hexdigest()), step("restore", "body", digest)])


def profile(package, stage, text, pid, before_frame=False):
    """Verify independent package parsing and first Activity delivery."""
    info = package.get("entry_intent")
    markers = [line for line in text.splitlines() if "tag=bndroid-preview message=PREVIEW_INTENT " in line]
    if "entry_intent" not in package:
        return not markers and "entry_intent" not in stage
    if (not valid_receipt(info)
            or package.get("screen") not in ("window", "capture") or "explicit_main" in package
            or any(package.get(name + "_demo") for name in ("counter", "notes", "contacts", "clock", "paint"))
            or stage.get("entry_intent") != info["sha256"]):
        return False
    marker = (f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_INTENT "
              f"kind={info['kind']} component={package['launcher']} sha256={info['sha256']}")
    return (markers == [marker] and 0 <= text.find("APK_ACTIVITY_SENT ") < text.index(marker)
            and (before_frame or text.index(marker) < text.find("APK_FRAME ")))
