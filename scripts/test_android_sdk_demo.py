"""Exercise the real Rust SDK command and cross-check the Python receipts."""
from pathlib import Path
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

import android_clock
import android_contacts
import android_demo
import android_paint
from android_entry import encode
from android_rust import tool
from test_android_sdk_image import fixture


class SdkTests(unittest.TestCase):
    def test_request_kinds_have_separate_commands(self):
        for name in ("contact-card", "contact-query"):
            command = android_demo.command(name, True)
            self.assertEqual(command[-5:], ["sdk-demo", "--app", "contacts", "--" + name, "--capture"])
        for name in ("clock", "contacts", "paint"):
            command = android_demo.command(name, False)
            self.assertEqual(command[-4:], ["sdk-demo", "--app", name, "--window"])

    def test_contact_query_and_navigation_never_mix(self):
        with tempfile.TemporaryDirectory() as empty:
            for args, wire in [
                (["--app", "contacts", "--contact-query"], encode("send", "text")),
                (["--app", "clock", "--contact-card"], ""),
                (["--app", "contacts", "--contact-query", "--contact-card"], encode("search", "Ada")),
                (["--capture", "--window"], ""),
            ]:
                with self.subTest(args=args):
                    process = subprocess.run([tool("sdk-demo"), *args], capture_output=True, text=True, timeout=10,
                                             env=dict(os.environ, BNDROID_APK_ENTRY=wire, BNDROID_ANDROID_IMAGE=empty))
                    self.assertNotEqual(process.returncode, 0)
                    self.assertNotIn("missing local Android 16", process.stderr)
                    self.assertFalse(process.stdout)

    def test_missing_partitions_and_unverified_apks_cannot_start(self):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            image = folder / "system.img"
            image.write_bytes(fixture())
            # The temporary fixture contains only system. Exercise selection
            # and the external-tool boundary through the normal argv path.
            dump = folder / "dump.erofs"
            dump.write_text("""#!/bin/sh
test "$1" = "--offset=65536" && test "$2" = "--path=/system/app/EasterEgg/EasterEgg.apk" || exit 2
if [ "$3" = "--cat" ]; then printf 'apk'; else echo 'regular file Size: 3'; fi
""")
            dump.chmod(0o700)
            for app, reason in [("clock", "contiguous"), ("contacts", "contiguous"), ("paint", "differs")]:
                with self.subTest(app=app), tempfile.TemporaryDirectory() as tmp:
                    env = dict(os.environ, PATH=str(folder), BNDROID_ANDROID_IMAGE=work, TMPDIR=tmp)
                    process = subprocess.run([tool("sdk-demo"), "--app", app, "--inspect"],
                                             env=env, capture_output=True, text=True, timeout=10)
                    self.assertNotEqual(process.returncode, 0)
                    self.assertIn(reason, process.stderr)
                    self.assertFalse(process.stdout)
                    self.assertFalse(list(Path(tmp).iterdir()))
                    self.assertEqual(image.read_bytes(), fixture())

    def test_sdk_metadata_matches_original_capture_validators_when_present(self):
        sdk = Path(os.environ.get("ANDROID_SDK_ROOT") or os.environ.get("ANDROID_HOME")
                   or Path.home() / "Library/Android/sdk")
        image = Path(os.environ.get("BNDROID_ANDROID_IMAGE")
                     or sdk / "system-images/android-36.1/google_apis_playstore/arm64-v8a") / "system.img"
        if not image.is_file() or not (shutil.which("dump.erofs") or
                                      Path("/opt/homebrew/opt/erofs-utils/bin/dump.erofs").is_file()):
            self.skipTest("no matching local Android 16 SDK tools")
        wrapper = Path(__file__).with_name("run-android-sdk-demo.py")
        for name, app in (("paint", android_paint), ("clock", android_clock), ("contacts", android_contacts)):
            with self.subTest(name=name), tempfile.TemporaryDirectory() as tmp:
                command = [sys.executable, str(wrapper)] if name == "paint" else [tool("sdk-demo")]
                result = subprocess.run([*command, "--app", name, "--inspect"], env=dict(os.environ, TMPDIR=tmp),
                                        capture_output=True, text=True, check=True, timeout=240)
                self.assertIn(f"{app.COMPONENT} SHA-256 {app.EXPECTED}", result.stdout)
                self.assertFalse(list(Path(tmp).glob("bndroid-android-sdk-demo-*")))
