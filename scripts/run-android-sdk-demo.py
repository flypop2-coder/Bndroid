#!/usr/bin/env python3
"""Run the original Android 16 Paint Activity from the local, read-only SDK image."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

from android_paint import COMPONENT, EXPECTED
from android_sdk_image import Image, require

ROOT = Path(__file__).resolve().parents[1]
APK = "/system/app/EasterEgg/EasterEgg.apk"


def read_demo(source, dump):
    with Image(source) as image:
        spans = image.partitions.get("system", [])
        require(len(spans) == 1, "expected a single contiguous SDK system partition")
        offset, length = spans[0]
        command = [dump, f"--offset={offset}", f"--path={APK}"]
        info = subprocess.run([*command, source], capture_output=True, text=True,
                              check=True, timeout=30).stdout
        match = re.search(r"\bSize:\s+(\d+)", info)
        require(match and "regular file" in info and 0 < int(match[1]) <= min(length, 24 * 1024**2),
                "missing or oversized SDK application")
        data = subprocess.run([*command, "--cat", source], check=True,
                              capture_output=True, timeout=30).stdout
        require(len(data) == int(match[1]) and hashlib.sha256(data).hexdigest() == EXPECTED,
                "the APK differs from the frozen Android 16 SDK demo")
        return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--capture", action="store_true", help="capture the guest display before and after a tablet stroke")
    mode.add_argument("--window", action="store_true", help="open an interactive QEMU window (default)")
    args = parser.parse_args()
    sdk = Path(os.environ.get("ANDROID_SDK_ROOT") or os.environ.get("ANDROID_HOME")
               or Path.home() / "Library/Android/sdk")
    directory = Path(os.environ.get("BNDROID_ANDROID_IMAGE")
                     or sdk / "system-images/android-36.1/google_apis_playstore/arm64-v8a")
    dump = shutil.which("dump.erofs") or "/opt/homebrew/opt/erofs-utils/bin/dump.erofs"
    try:
        data = read_demo(directory / "system.img", dump)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.error(f"Cannot read local demo ({error})")
    with tempfile.TemporaryDirectory(prefix="bndroid-android-sdk-demo-") as folder:
        path = Path(folder) / "EasterEgg.apk"
        path.write_bytes(data)
        print(f"Local SDK demo {COMPONENT} SHA-256 {EXPECTED}", flush=True)
        env = {key: value for key, value in os.environ.items() if not key.startswith("BNDROID_APK")}
        if args.capture:
            env["BNDROID_APK_SDK_PAINT"] = "1"
        command = [ROOT / "scripts/run-android-apk.sh", "--capture" if args.capture else "--window",
                   "--component", COMPONENT, path]
        return subprocess.run(command, env=env, cwd=ROOT).returncode


if __name__ == "__main__":
    raise SystemExit(main())
