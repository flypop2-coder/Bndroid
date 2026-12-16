"""Local inspection must never launch a VM or authorize a manifest component."""
import hashlib
import io
import os
from pathlib import Path
from test_support_sdk import fixture_sdk
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from android_apk_input import include_apk
import android_demo as demo
from android_inspect import ANDROID, choose, components, inspect_apk


def view(name, flags="", alias=False, category="LAUNCHER"):
    return f"""          E: {'activity-alias' if alias else 'activity'} (line=10)
            A: {ANDROID}name(0x01010003)="{name}" (Raw: "{name}")
{flags}
              E: intent-filter (line=12)
                  E: action (line=13)
                    A: {ANDROID}name(0x01010003)="android.intent.action.MAIN"
                  E: category (line=14)
                    A: {ANDROID}name(0x01010003)="android.intent.category.{category}"
"""


BASE = """  E: manifest (line=2)
      E: application (line=4)
"""
ICON = view(".Main", f"            A: {ANDROID}exported(0x01010010)=true")
OTHER = view("extra.Public", category="DEFAULT")
BADGING = """package: name='org.example' versionCode='11'
sdkVersion:'28'
targetSdkVersion:'35'
uses-permission: name='android.permission.CAMERA'
launchable-activity: name='org.example.Main' label='' icon=''
"""
SIGNER = "e" * 64


class InspectionTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.path = self.root / "应用 example.apk"
        with zipfile.ZipFile(self.path, "w") as apk:
            apk.writestr("AndroidManifest.xml", b"mock")
            apk.writestr("classes.dex", b"dex\n039\0")
            apk.writestr("classes2.dex", b"dex\n039\0")

    def test_public_main_only_and_category_never_crosses_filters(self):
        xml = BASE + ICON + OTHER + view("Alias", alias=True)
        for field, value in (("enabled", "false"), ("exported", "false"), ("process", '":other"'),
                             ("permission", '"restricted"')):
            xml += view(".Hidden" + field, f"            A: {ANDROID}{field}(0x01010000)={value}")
        xml += view("Bad;Shell") + view(".Separated", category="DEFAULT") + f"""
              E: intent-filter (line=15)
                  E: category (line=16)
                    A: {ANDROID}name(0x01010003)="android.intent.category.LAUNCHER"
"""
        entries, issues = components(xml, "org.example")
        self.assertFalse(issues)
        self.assertEqual(entries, {"org.example.Main": True, "extra.Public": False, "org.example.Alias": True,
                                   "org.example.Separated": False})

    def test_provider_diagnostics_and_invalid_tree(self):
        xml = BASE + ICON + f"""          E: provider (line=15)
            A: {ANDROID}exported(0x01010010)=true
"""
        self.assertFalse(components(xml, "org.example")[1])
        local = xml + f"            A: {ANDROID}multiprocess(0x01010013)=true\n"
        self.assertFalse(components(local, "org.example")[1])
        for provider in (xml, local):
            remote = provider + f'            A: {ANDROID}process(0x01010011)=":other"\n'
            self.assertTrue(components(remote, "org.example")[1])
            self.assertFalse(components(remote + f"            A: {ANDROID}enabled(0x0101000e)=false", "org.example")[1])
        reference = xml + f'            A: {ANDROID}process(0x01010011)=@0x7f122e30\n'
        self.assertTrue(components(reference, "org.example")[1])
        resolved = reference + f'            A: {ANDROID}authorities(0x01010018)="org.example.data"\n'
        self.assertFalse(components(resolved, "org.example")[1])
        for bad in ("@0x00000000", "@0x7f00000z", "other.owner"):
            self.assertTrue(components(resolved.replace("@0x7f122e30", bad), "org.example")[1])
        for wrong in ("", " E: activity", BASE + BASE,
                      BASE + f"        A: {ANDROID}hasCode(0x0101000c)=false"):
            with self.assertRaises(ValueError):
                components(wrong, "org.example")

    def test_select_an_entry_without_a_default_icon(self):
        info = dict(entries={"example.A": False, "example.B": False}, issues=[], default=None)
        with self.assertRaisesRegex(ValueError, "component"):
            choose(info)
        with patch("builtins.input", side_effect=["", "9", "2"]), patch("sys.stdout", new=io.StringIO()):
            self.assertEqual(choose(info, interactive=True), "example.B")
        with patch("builtins.input", return_value="0"), self.assertRaises(InterruptedError):
            choose(info, interactive=True)
        self.assertEqual(choose(info, "example.C"), "example.C")
        with self.assertRaises(ValueError):
            choose(info, "bad/path")
        self.assertIsNone(choose(dict(info, default="example.B")))

    def test_unique_manifest_launcher_without_badging_icon(self):
        badging = BADGING.split("launchable-activity:")[0]
        for xml, expected in ((BASE + ICON + OTHER, "org.example.Main"),
                              (BASE + ICON + view("extra.Launcher"), None), (BASE + OTHER, None)):
            verified = (self.path.read_bytes(), {}, [SIGNER], badging, xml, [])
            with patch("android_inspect.verified_package", return_value=verified):
                info = inspect_apk(self.path, {})
            self.assertEqual(info["default"], expected)
            if expected:
                self.assertEqual(choose(info), expected)
                with patch("builtins.input", return_value=""):
                    self.assertEqual(choose(info, interactive=True), expected)
            else:
                with self.assertRaises(ValueError):
                    choose(info)

    def test_inspection_uses_verified_snapshot_and_never_launches(self):
        data = self.path.read_bytes()
        with fixture_sdk(BADGING, fallback=BASE + ICON + OTHER, replace=self.path) as calls:
            info = inspect_apk(self.path, {})
            stages = {row[-1] for row in calls()}
            self.assertEqual(len(stages), 1)
            self.assertNotIn(str(self.path), stages)
            self.assertEqual(self.path.read_bytes(), b"changed")
        self.path.write_bytes(data)
        self.assertEqual(info["apk_sha256"], hashlib.sha256(data).hexdigest())
        self.assertEqual(info["installed_bytes"], len(data))
        self.assertEqual(info["native_bytes"], 0)
        self.assertGreater(info["unpacked_bytes"], 0)
        self.assertEqual((info["default"], info["dex"], info["signers"]), ("org.example.Main", 2, [SIGNER]))
        self.assertEqual(info["permissions"], ["android.permission.CAMERA"])
        with patch.object(demo, "environment", return_value={}), patch.object(demo, "inspect_apk", return_value=info), \
                patch.object(demo, "preflight") as checks, patch.object(demo, "run") as run, \
                patch("sys.stdout", new=io.StringIO()) as text:
            demo.launch("inspect", self.path)
            checks.assert_not_called()
            run.assert_not_called()
            self.assertIn("extra.Public", text.getvalue())
            self.assertIn(SIGNER, text.getvalue())
            with patch.object(demo, "RUNS", self.root):
                demo.launch("apk", self.path)
            self.assertEqual(run.call_args.args[1]["BNDROID_APK_SHA256"], info["apk_sha256"])
            with patch.object(demo, "RUNS", self.root):
                demo.launch("apk", self.path, capture=True, settle=12, locale="zh-CN")
            self.assertEqual(run.call_args.args[1]["BNDROID_ANDROID_LOCALE"], "zh-CN")
            self.assertEqual(run.call_args.args[1]["BNDROID_APK_SETTLE_SECONDS"], "12.0")
            with self.assertRaises(ValueError):
                demo.launch("apk", self.path, capture=True, settle=float("nan"))
            with self.assertRaises(ValueError):
                demo.launch("apk", self.path, settle=1)

    def test_build_rejects_replaced_apk_even_after_verification(self):
        with patch.dict(os.environ, {"BNDROID_APK": str(self.path), "BNDROID_APK_SHA256": "0" * 64}, clear=True), \
                patch("android_apk_input.verified_package", return_value=(b"other", {}, [SIGNER], BADGING, "", [])), \
                self.assertRaisesRegex(ValueError, "changed after inspection"):
            include_apk({}, self.root, {})

    def test_rejections_do_not_run_sdk_on_invalid_zip_or_echo_untrusted_output(self):
        self.path.write_bytes(b"invalid")
        with fixture_sdk(BADGING) as calls:
            with self.assertRaisesRegex(ValueError, "损坏"):
                inspect_apk(self.path, {})
            self.assertFalse(calls())
        with patch("android_inspect.verified_package", side_effect=ValueError("untrusted payload")), \
                self.assertRaisesRegex(ValueError, "无法解析"):
            inspect_apk(self.path, {})
        for suffix in ("apks", "apkm", "xapk"):
            with self.assertRaisesRegex(ValueError, "单文件"):
                demo.local_path(self.root / ("app." + suffix))
        with self.assertRaisesRegex(ValueError, "AAB"):
            demo.local_path(self.root / "app.aab")


if __name__ == "__main__":
    unittest.main()
