"""Factory Android trust anchors from the same Conscrypt payload as the boot jar."""
import hashlib
import re
import subprocess

MODULE = "com.android.conscrypt"
PREFIX = "/apex/" + MODULE + "/cacerts/"
BASENAME = r"[a-f0-9]{8}\.[0-9]{1,2}"
HEX = r"[a-f0-9]{64}"
LIMIT = 256


def require(ok):
    if not ok:
        raise ValueError("Android 系统证书目录与已验证的 Conscrypt 镜像不一致。")


def files_in_image(debugfs, payload):
    entries = subprocess.run([debugfs, "-R", "ls -p /cacerts", payload], check=True,
                             text=True, capture_output=True, timeout=30).stdout.splitlines()
    names = set()
    for line in entries:
        if not line.strip():
            continue
        fields = line.split("/")
        require(len(fields) >= 7 and fields[0] == "")
        name = fields[5]
        if name in (".", ".."):
            continue
        require(fields[2].startswith("10") and re.fullmatch(BASENAME, name)
                and name not in names and fields[6].isdigit() and 0 < int(fields[6]) <= 32768)
        names.add(name)
    require(0 < len(names) <= LIMIT)
    return [PREFIX + name for name in sorted(names)]


def facts(receipt):
    image = receipt["services"]["source_image_sha256"]
    payload = receipt["activitythread"]["apex_payloads"][MODULE]
    require(re.fullmatch(HEX, image) and re.fullmatch(HEX, payload)
            and receipt["activitythread"]["source_image_sha256"] == image
            and receipt["apk"]["source_image_sha256"] == image
            and receipt["apk"]["apex_payloads"].get(MODULE) == payload)
    files = receipt["files"]
    paths = sorted(path for path in files if path.startswith(PREFIX))
    require(0 < len(paths) <= LIMIT)
    index = hashlib.sha256()
    for path in paths:
        file = files[path]
        require(re.fullmatch(BASENAME, path[len(PREFIX):]) and file["source_path"] == path
                and file["source_image_sha256"] == image and re.fullmatch(HEX, file["sha256"])
                and type(file["size"]) is int and 0 < file["size"] <= 32768)
        index.update(f"{path} {file['size']} {file['sha256']}\n".encode("ascii"))
    return dict(count=len(paths), files_sha256=index.hexdigest(), payload_sha256=payload)


def complete(receipt):
    try:
        return facts(receipt) == receipt["apk"].get("cacerts")
    except (AttributeError, ValueError, KeyError, TypeError):
        return False


def check_source(receipt, package):
    # Older runs do not have a factory CA index. Do not retroactively
    # attribute system roots to a numeric HTTP run.
    current = receipt.get("apk", {}).get("cacerts")
    if "tcp" not in package:
        require("cacerts" not in package)
    elif current is None and "cacerts" not in package and not {"name", "routes"}.intersection(package["tcp"]):
        require(not any(k.startswith(PREFIX) for k in receipt["files"]))
    else:
        require(complete(receipt) and package.get("cacerts") == current)
