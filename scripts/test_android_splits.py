"""Admission and receipt checks for directories of signed configuration APKs."""
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from android_apk_input import include_apk, verified_package
from android_splits import ANDROID, Split, install_digest, split_manifest, split_records
from android_catalog import split_proof
from android_demo import local_path
from android_inspect import inspect_apk

SIGNER = "e" * 64
BASE = """package: name='org.demo' versionCode='8'
sdkVersion:'28'
targetSdkVersion:'35'
launchable-activity: name='org.demo.Main'
"""
CONFIG = f"""  E: manifest (line=2)
    A: {ANDROID}versionCode(0x0101021b)=8
    A: package="org.demo" (Raw: "org.demo")
    A: split="config.en" (Raw: "config.en")
      E: application (line=5)
        A: {ANDROID}hasCode(0x0101000c)=false
"""


class ConfigTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name) / "配置 包"
        self.folder.mkdir()
        self.write("base.apk", b"base", True)
        self.write("01.apk", b"xhdpi")
        self.write("other.apk", b"en")
        self.signers = {}

    def write(self, file, marker, code=False):
        with zipfile.ZipFile(self.folder / file, "w") as archive:
            archive.writestr("AndroidManifest.xml", marker)
            if code:
                archive.writestr("classes.dex", b"dex\n039\0")

    def sdk(self, command, **kwargs):
        with zipfile.ZipFile(command[-1]) as apk:
            kind = apk.read("AndroidManifest.xml").decode()
        if command[0].name == "apksigner":
            out = "Signer #1 certificate SHA-256 digest: " + self.signers.get(kind, SIGNER)
            if kind != "base":
                self.assertIn("--min-sdk-version", command)
        elif "badging" in command:
            out = BASE
        elif kind != "base":
            out = CONFIG.replace("config.en", "config." + kind)
        else:
            out = "  E: manifest (line=2)\n      E: application (line=4)\n"
        return subprocess.CompletedProcess(command, 0, out, "")

    def test_set_identity_covers_all_files_and_survives_renames(self):
        self.assertEqual(local_path("'" + str(self.folder) + "' "), self.folder.resolve())
        with patch("android_apk_input.subprocess.run", side_effect=self.sdk):
            receipt = inspect_apk(self.folder, {})
            self.assertEqual([r["name"] for r in receipt["configuration_splits"]], ["config.en", "config.xhdpi"])
            self.assertNotEqual(receipt["install_sha256"], receipt["apk_sha256"])
            (self.folder / "01.apk").rename(self.folder / "z.apk")
            self.assertEqual(inspect_apk(self.folder, {}), receipt)
            (self.folder / "z.apk").unlink()
            with patch.dict(os.environ, {"BNDROID_APK": str(self.folder),
                            "BNDROID_APK_SET_SHA256": receipt["install_sha256"]}, clear=True):
                with self.assertRaisesRegex(ValueError, "changed after inspection"):
                    include_apk({}, self.folder, {})

    def test_split_manifest_policy(self):
        base = dict(package="org.demo", version=8)
        self.assertEqual(split_manifest(CONFIG, base), ("config.en", "config", ""))
        for old, new in [("org.demo", "org.other"), ("=8", "=9"), ("config.en", "../name"),
                         ("config.en", "feature"), ("=false", "=true"), ("hasCode", "unused"),
                         ("  E: manifest", "  E: permission")]:
            with self.assertRaises(ValueError):
                split_manifest(CONFIG.replace(old, new), base)

    def test_duplicate_signer_executable_and_unbounded_input_rejected(self):
        with patch("android_apk_input.subprocess.run", side_effect=self.sdk):
            self.signers["en"] = "a" * 64
            with self.assertRaisesRegex(ValueError, "signers"):
                verified_package(self.folder, self.folder)
            self.signers.clear()
            with patch("android_apk_input.MAX_APK_BYTES", (self.folder / "base.apk").stat().st_size + 5):
                with self.assertRaisesRegex(ValueError, "budget"):
                    verified_package(self.folder, self.folder)
            self.write("third.apk", b"en")
            with self.assertRaisesRegex(ValueError, "Duplicate"):
                verified_package(self.folder, self.folder)
            self.write("third.apk", b"fr", True)
            with self.assertRaisesRegex(ValueError, "Executable"):
                verified_package(self.folder, self.folder)

    def test_unreadable_directories_and_links_are_rejected_before_sdk(self):
        (self.folder / "base.apk").unlink()
        with patch("android_apk_input.subprocess.run") as sdk:
            with self.assertRaisesRegex(ValueError, "Missing base"):
                verified_package(self.folder, self.folder)
            (self.folder / "base.apk").symlink_to(self.folder / "01.apk")
            with self.assertRaisesRegex(ValueError, "Invalid APK member"):
                verified_package(self.folder, self.folder)
            sdk.assert_not_called()

    def test_offline_verification_rejects_extra_missing_or_changed_splits(self):
        digest = hashlib.sha256(b"base").hexdigest()
        configs = split_records([Split("config.en", b"a"), Split("config.xhdpi", b"b")])
        install = install_digest(digest, configs)
        inputs = {"data/app/org.demo/base.apk": digest}
        for i, cfg in enumerate(configs):
            inputs[f"data/app/org.demo/split_{i}.apk"] = cfg["sha256"]
        pkg = dict(package="org.demo", sha256=digest, configuration_splits=configs, inputs=inputs,
                   install_sha256=install, split_count=2)
        stage = dict(install=install, splits="2")
        self.assertTrue(split_proof(stage, pkg))
        self.assertFalse(split_proof(dict(stage, splits="1"), pkg))
        self.assertFalse(split_proof(dict(stage, install=digest), pkg))
        self.assertFalse(split_proof(stage, dict(pkg, configuration_splits=configs[::-1])))
        self.assertFalse(split_proof(stage, dict(pkg, inputs={**inputs, "data/app/org.demo/other.apk": digest})))
        inputs.pop("data/app/org.demo/split_0.apk")
        self.assertFalse(split_proof(stage, pkg))


if __name__ == "__main__":
    unittest.main()
