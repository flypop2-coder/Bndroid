#!/usr/bin/env python3
"""Run an original signed application from the local read-only Android 16 SDK image."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

import android_paint
import android_clock
import android_contacts
from android_sdk_image import Image, require

ROOT = Path(__file__).resolve().parents[1]
APPS = {
    "contacts": ("product", "/app/GoogleContacts/GoogleContacts.apk", android_contacts),
    "paint": ("system", "/system/app/EasterEgg/EasterEgg.apk", android_paint),
    "clock": ("product", "/app/PrebuiltDeskClockGoogle/PrebuiltDeskClockGoogle.apk", android_clock),
}


def read_demo(source, dump, name="paint"):
    partition, path, app = APPS[name]
    with Image(source) as image:
        spans = image.partitions.get(partition, [])
        require(len(spans) == 1, f"expected a single contiguous SDK {partition} partition")
        offset, length = spans[0]
        command = [dump, f"--offset={offset}", f"--path={path}"]
        info = subprocess.run([*command, source], capture_output=True, text=True,
                              check=True, timeout=30).stdout
        match = re.search(r"\bSize:\s+(\d+)", info)
        limit = (32 if name == "contacts" else 24) * 1024**2
        require(match and "regular file" in info and 0 < int(match[1]) <= min(length, limit),
                "missing or oversized SDK application")
        data = subprocess.run([*command, "--cat", source], check=True,
                              capture_output=True, timeout=30).stdout
        require(len(data) == int(match[1]) and hashlib.sha256(data).hexdigest() == app.EXPECTED,
                "the APK differs from the frozen Android 16 SDK demo")
        return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", choices=APPS, default="paint")
    entry = parser.add_mutually_exclusive_group()
    entry.add_argument("--contact-card", action="store_true", help="open a fictional contact using ACTION_VIEW")
    entry.add_argument("--contact-query", action="store_true", help="use the launcher's ACTION_SEARCH payload")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--capture", action="store_true", help="capture the guest display and run the selected demo")
    mode.add_argument("--window", action="store_true", help="open an interactive QEMU window (default)")
    args = parser.parse_args()
    if (args.contact_card or args.contact_query) and args.app != "contacts":
        parser.error("contact requests require --app contacts")
    if args.contact_query:
        from android_entry import decode
        query = os.environ.get("BNDROID_APK_ENTRY")
        try:
            if decode(query)[0] != "search":
                parser.error("expected a search request")
        except ValueError:
            parser.error("missing or invalid contact query")
    sdk = Path(os.environ.get("ANDROID_SDK_ROOT") or os.environ.get("ANDROID_HOME")
               or Path.home() / "Library/Android/sdk")
    directory = Path(os.environ.get("BNDROID_ANDROID_IMAGE")
                     or sdk / "system-images/android-36.1/google_apis_playstore/arm64-v8a")
    dump = shutil.which("dump.erofs") or "/opt/homebrew/opt/erofs-utils/bin/dump.erofs"
    try:
        data = read_demo(directory / "system.img", dump, args.app)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.error(f"Cannot read local demo ({error})")
    with tempfile.TemporaryDirectory(prefix="bndroid-android-sdk-demo-") as folder:
        _, source, app = APPS[args.app]
        path = Path(folder) / Path(source).name
        path.write_bytes(data)
        component = app.CARD_COMPONENT if args.contact_card else app.COMPONENT
        print(f"Local SDK demo {component} SHA-256 {app.EXPECTED}", flush=True)
        env = {key: value for key, value in os.environ.items() if not key.startswith("BNDROID_APK")}
        if os.environ.get("BNDROID_APK_STATIC_LAUNCH") == "1":
            env["BNDROID_APK_STATIC_LAUNCH"] = "1"
        if "BNDROID_APK_PROFILE" in os.environ:
            env["BNDROID_APK_PROFILE"] = os.environ["BNDROID_APK_PROFILE"]
        env["BNDROID_APK_SHA256"] = app.EXPECTED
        if args.capture and args.app == "paint":
            env["BNDROID_APK_SDK_PAINT"] = "1"
        if args.app == "contacts":
            env.setdefault("BNDROID_ANDROID_LOCALE", "zh-CN")
            env["BNDROID_APK_TEMPORARY_CONTACTS"] = "1"
            if args.contact_card:
                from android_vcard import SAMPLE, load
                _, facts = load(SAMPLE)
                require(facts == app.EXAMPLE, "the example contacts have changed")
                env.update(BNDROID_APK_ENTRY=app.card_wire(), BNDROID_APK_VCARD=str(SAMPLE),
                           BNDROID_APK_VCARD_SHA256=facts["sha256"])
            elif "BNDROID_APK_VCARD" in os.environ:
                for key in ("BNDROID_APK_VCARD", "BNDROID_APK_VCARD_SHA256", "BNDROID_APK_CONTACT_SEARCH"):
                    if key in os.environ:
                        env[key] = os.environ[key]
            if args.contact_query:
                env["BNDROID_APK_ENTRY"] = query
                env.pop("BNDROID_APK_CONTACT_SEARCH", None)
            if args.capture:
                env["BNDROID_APK_SETTLE_SECONDS"] = "24"
                if not (args.contact_card or args.contact_query):
                    env["BNDROID_APK_SDK_CONTACTS"] = "1"
        if args.app == "clock":
            env.setdefault("BNDROID_ANDROID_LOCALE", "zh-CN")
        if args.capture and args.app == "clock":
            env["BNDROID_APK_SETTLE_SECONDS"] = "12"
            env["BNDROID_APK_SDK_CLOCK"] = "1"
        command = [ROOT / "scripts/run-android-apk.sh", "--capture" if args.capture else "--window",
                   "--component", component, path]
        return subprocess.run(command, env=env, cwd=ROOT).returncode


if __name__ == "__main__":
    raise SystemExit(main())
