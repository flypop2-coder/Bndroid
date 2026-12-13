"""Read one explicit local vCard file into a minimal, bounded guest payload."""
import hashlib
import os
from pathlib import Path
import re
import stat
import struct

SAMPLE = Path(__file__).resolve().parents[1] / "fixtures/art-runtime/contacts.vcf"
GUEST = "system/etc/bndroid-contacts.bin"
SOURCE_LIMIT = 512 * 1024
PAYLOAD_LIMIT = 96 * 1024


def valid_facts(facts):
    return (isinstance(facts, dict) and set(facts) == {"count", "rows", "sha256"}
            and type(facts["count"]) is int and type(facts["rows"]) is int
            and 1 <= facts["count"] <= 256 and facts["count"] <= facts["rows"] <= min(2048, facts["count"] * 17)
            and isinstance(facts["sha256"], str) and re.fullmatch(r"[0-9a-f]{64}", facts["sha256"]) is not None)


def _text(raw):
    if len(raw) > 2048 or not re.fullmatch(r"(?:[^\\]|\\[\\,;:])*", raw):
        raise ValueError("名片字段含不支持的转义或换行。")
    value = re.sub(r"\\([\\,;:])", r"\1", raw).strip()
    if not value or len(value.encode()) > 1024 or re.search(r"[\x00-\x1f\x7f-\x9f]", value):
        raise ValueError("名片字段为空、过长或含控制字符。")
    return value


def _fields(line):
    # Quoted parameter values can contain both separators. Never follow a
    # URI, decode attachments or interpret a file reference from the card.
    quoted = False
    header, start = [], 0
    for index, char in enumerate(line):
        if char == '"':
            quoted = not quoted
        elif not quoted and char in ";:":
            header.append(line[start:index])
            start = index + 1
            if char == ":":
                if not re.fullmatch(r"(?:[a-zA-Z0-9-]+\.)?[a-zA-Z0-9-]+", header[0]):
                    break
                return header[0].upper().split(".")[-1], [s.upper() for s in header[1:]], line[start:]
    raise ValueError("名片属性格式错误。")


def parse(raw):
    if not 0 < len(raw) <= SOURCE_LIMIT or b"\x00" in raw:
        raise ValueError("请选择不超过 512 KiB 的 UTF-8 名片文件。")
    try:
        text = raw.decode("utf-8-sig", "strict")
    except UnicodeDecodeError:
        raise ValueError("名片需要 UTF-8 编码。") from None
    lines = re.sub(r"\n[ \t]", "", text.replace("\r\n", "\n").replace("\r", "\n")).split("\n")
    cards, current = [], None
    for line in lines:
        if not line:
            continue
        if line.upper() == "BEGIN:VCARD":
            if current is not None or len(cards) >= 256:
                raise ValueError("最多可选 256 张名片，不能嵌套。")
            current = {}
            continue
        if current is None:
            raise ValueError("缺少 BEGIN:VCARD。")
        if line.upper() == "END:VCARD":
            if not current.get("FN") or current.get("VERSION") not in ("3.0", "4.0"):
                raise ValueError("每张名片需要 VERSION 3.0 或 4.0 和姓名 FN。")
            cards.append(current)
            current = None
            continue
        key, params, value = _fields(line)
        if key in ("BEGIN", "END"):
            raise ValueError("名片边界错误。")
        if key not in ("VERSION", "FN", "TEL", "EMAIL"):
            continue
        if any(p.startswith("ENCODING=") or p.startswith("CHARSET=") and p != "CHARSET=UTF-8"
               for p in params):
            raise ValueError("仅支持 UTF-8 纯文本名片字段。")
        if key in ("VERSION", "FN"):
            if key in current:
                raise ValueError("姓名和版本号只能各出现一次。")
            current[key] = _text(value)
            continue
        if not value.strip():
            continue
        value = _text(value)
        if key == "TEL":
            value = re.sub(r"(?i)^tel:", "", value)
            if not re.fullmatch(r"\+?[0-9 ().-]{1,64}", value) or not re.search("[0-9]", value):
                raise ValueError("电话号码需要数字，可含加号、空格、括号、短横线和点号。")
        elif not re.fullmatch(r"[^@\s:]+@[^@\s:]+", value):
            raise ValueError("邮件地址格式不支持。")
        kinds = {label.strip('"') for p in params if p.startswith("TYPE=")
                 for label in p[5:].strip('"').split(",")}
        # ContactsContract types: HOME, WORK and MOBILE use different IDs
        # for Phone and Email. OTHER is the fallback for unknown labels.
        types = {"HOME": 1, "CELL": 2, "WORK": 3} if key == "TEL" else {"HOME": 1, "CELL": 4, "WORK": 2}
        kind = next((n for label, n in types.items() if label in kinds), 7 if key == "TEL" else 3)
        entries = current.setdefault(key, [])
        if len(entries) >= 8:
            raise ValueError("每张名片最多 8 个电话和 8 个邮箱。")
        entries.append((kind, value))
    if current is not None or not cards:
        raise ValueError("没有完整名片，检查 END:VCARD。")
    return cards


def pack(raw):
    cards = parse(raw)
    blob = bytearray(b"BNVC\x01" + struct.pack(">H", len(cards)))
    count = 0

    def put(field):
        data = field.encode("utf-8")
        blob.extend(struct.pack(">H", len(data)))
        blob.extend(data)

    for card in cards:
        put(card["FN"])
        count += 1
        for key in ("TEL", "EMAIL"):
            entries = card.get(key, [])
            blob.append(len(entries))
            for kind, value in entries:
                blob.append(kind)
                put(value)
                count += 1
        if len(blob) > PAYLOAD_LIMIT or count > 2048:
            raise ValueError("名片数据超过 96 KiB 或 2048 项。")
    return bytes(blob), dict(count=len(cards), rows=count, sha256=hashlib.sha256(blob).hexdigest())


def load(path):
    path = Path(path).expanduser()
    if path.suffix.lower() != ".vcf" or not path.is_file() or path.is_symlink():
        raise ValueError("请选择一个本地 .vcf 文件，不能使用符号链接。")
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as f:
        if not stat.S_ISREG(os.fstat(f.fileno()).st_mode):
            raise ValueError("请选择普通名片文件。")
        return pack(f.read(SOURCE_LIMIT + 1))
