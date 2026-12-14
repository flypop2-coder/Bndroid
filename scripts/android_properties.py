"""File adapter for the Rust boot-property and time-zone compiler."""
import json
import os
from pathlib import Path

from android_rust import boot, boot_bytes

# Reports and mobile UI captures import this tuple without starting Cargo.
# The integration test compares it to the Rust CLI and image builder.
SUPPORTED_LOCALES = ("en-US", "zh-CN", "ja-JP", "ko-KR")


def local_zone(localtime=Path("/etc/localtime")):
    try:
        return str(localtime.resolve(strict=True)).partition("/zoneinfo/")[2] or None
    except (OSError, RuntimeError):
        return None


def compile_area(source, profile, tzdata=b""):
    session = dict(source=source["package_properties"], profile=profile, activity=False, screen=False)
    if profile == "apk":
        session.update(zone=os.environ.get("BNDROID_ANDROID_TIMEZONE"), local=local_zone(),
                       locale=os.environ.get("BNDROID_ANDROID_LOCALE"),
                       activity=os.environ.get("BNDROID_APK_ACTIVITY") == "1",
                       screen=bool(os.environ.get("BNDROID_APK_SCREEN")))
    header, separator, payload = boot_bytes("properties", session=session, data=tzdata).partition(b"\n")
    if not separator or len(payload) != 128 * 1024:
        raise ValueError("Incomplete Android boot properties")
    return json.loads(header), payload


def session_timezone(data, override=None, localtime=Path("/etc/localtime")):
    return boot("zone", data=data, zone=override, local=local_zone(localtime))


def session_locale():
    tag = os.environ.get("BNDROID_ANDROID_LOCALE", "en-US")
    if tag not in SUPPORTED_LOCALES:
        raise ValueError("BNDROID_ANDROID_LOCALE must be one of " + ", ".join(SUPPORTED_LOCALES))
    return tag


def runtime_properties(source):
    return boot("runtime", source=source["package_properties"])


def encode_properties(properties, mutable=()):
    return boot_bytes("encode", values=properties, mutable=sorted(mutable))
