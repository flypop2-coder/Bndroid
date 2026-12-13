"""SDK demos must use a fixed product or system file and verified bytes."""
import hashlib
import importlib.util
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("sdk_demo", Path(__file__).with_name("run-android-sdk-demo.py"))
sdk = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sdk)


class SdkTests(unittest.TestCase):
    @patch.object(sdk, "read_demo", return_value=b"demo")
    @patch.object(sdk.subprocess, "run", return_value=subprocess.CompletedProcess([], 0))
    def test_original_contact_request_and_navigation_are_separate(self, run, read):
        from android_entry import encode
        import android_contacts as contacts
        search = encode("search", "ada")
        for option, target, wire in (("--contact-query", contacts.COMPONENT, search),
                                     ("--contact-card", contacts.CARD_COMPONENT, contacts.card_wire())):
            with patch("sys.argv", ["tool", "--app", "contacts", option, "--capture"]), \
                    patch.dict("os.environ", BNDROID_APK_ENTRY=search, BNDROID_APK_SDK_CONTACTS="1",
                               BNDROID_APK_CONTACT_SEARCH="1", BNDROID_APK_VCARD="file.vcf"):
                self.assertEqual(sdk.main(), 0)
            env = run.call_args.kwargs["env"]
            self.assertNotIn("BNDROID_APK_SDK_CONTACTS", env)
            self.assertNotIn("BNDROID_APK_CONTACT_SEARCH", env)
            self.assertEqual(env["BNDROID_APK_ENTRY"], wire)
            self.assertEqual(run.call_args.args[0][-2], target)
            if option == "--contact-card":
                self.assertEqual(env["BNDROID_APK_VCARD_SHA256"], contacts.EXAMPLE["sha256"])
            else:
                self.assertEqual(env["BNDROID_APK_VCARD"], "file.vcf")

    @patch.object(sdk, "read_demo", return_value=b"demo")
    @patch.object(sdk.subprocess, "run", return_value=subprocess.CompletedProcess([], 0))
    def test_contacts_requests_an_isolated_profile_only_for_its_own_guest(self, run, read):
        for mode in ("--window", "--capture"):
            with patch("sys.argv", ["tool", "--app", "contacts", mode]), \
                    patch.dict("os.environ", BNDROID_APK_SDK_CLOCK="1", BNDROID_APK_FLOW="old"):
                self.assertEqual(sdk.main(), 0)
            env = run.call_args.kwargs["env"]
            self.assertEqual(env["BNDROID_APK_SHA256"], sdk.android_contacts.EXPECTED)
            self.assertNotIn("BNDROID_APK_FLOW", env)
            self.assertNotIn("BNDROID_APK_SDK_CLOCK", env)
            self.assertEqual(env["BNDROID_APK_TEMPORARY_CONTACTS"], "1")
            self.assertEqual(env["BNDROID_ANDROID_LOCALE"], "zh-CN")
            self.assertEqual("BNDROID_APK_SDK_CONTACTS" in env, mode == "--capture")
            self.assertEqual(read.call_args.args[-1], "contacts")
            self.assertFalse(run.call_args.args[0][-1].exists())

    @patch.object(sdk, "Image")
    @patch.object(sdk.subprocess, "run")
    def test_clock_requires_its_own_contiguous_partition_and_digest(self, run, image):
        partitions = {"system": [(12, 80)], "product": [(100, 40)]}
        image.return_value.__enter__.return_value.partitions = partitions
        metadata = subprocess.CompletedProcess([], 0, "regular file Size: 3")
        blob = subprocess.CompletedProcess([], 0, b"apk")
        run.side_effect = [metadata, blob] * 2
        with self.assertRaisesRegex(ValueError, "differs"):
            sdk.read_demo("system.img", "dump.erofs", "clock")
        with patch.object(sdk.android_clock, "EXPECTED", hashlib.sha256(b"apk").hexdigest()):
            self.assertEqual(sdk.read_demo("system.img", "dump.erofs", "clock"), b"apk")
        for call in run.call_args_list:
            self.assertIn("--offset=100", call.args[0])
            self.assertIn("--path=/app/PrebuiltDeskClockGoogle/PrebuiltDeskClockGoogle.apk", call.args[0])
        partitions["product"].append((180, 20))
        with self.assertRaisesRegex(ValueError, "contiguous"):
            sdk.read_demo("system.img", "dump.erofs", "clock")
        self.assertEqual(run.call_count, 4)

    @patch.object(sdk, "read_demo", return_value=b"demo")
    @patch.object(sdk.subprocess, "run", return_value=subprocess.CompletedProcess([], 0))
    def test_clock_uses_separate_digest_and_removes_temporary_apk(self, run, read):
        with patch("sys.argv", ["tool", "--app", "clock", "--capture"]), \
                patch.dict("os.environ", BNDROID_APK_SDK_PAINT="1", BNDROID_APK_NATIVE="1"):
            self.assertEqual(sdk.main(), 0)
        self.assertEqual(read.call_args.args[-1], "clock")
        env = run.call_args.kwargs["env"]
        self.assertEqual(env["BNDROID_APK_SHA256"], sdk.android_clock.EXPECTED)
        self.assertNotIn("BNDROID_APK_SDK_PAINT", env)
        self.assertEqual(env["BNDROID_APK_SDK_CLOCK"], "1")
        self.assertNotIn("BNDROID_APK_NATIVE", env)
        cmd = run.call_args.args[0]
        self.assertEqual(cmd[1:-1], ["--capture", "--component", sdk.android_clock.COMPONENT])
        self.assertFalse(cmd[-1].exists())
