"""Verify staged split identities without needing an installed SDK or an emulator."""
import hashlib
import io
from pathlib import Path
import tempfile
import unittest
from unittest import mock
import zipfile

from android_sdk_set import stage_set, from_folder, from_archive
from android_splits import install_digest
from android_device_apps import ONE_APK

LISTING = "package: name='org.sample.test' versionCode='8' versionName='1.0'\nsdkVersion:'28'\n"
BASE = """E: manifest (line=1)
  A: package="org.sample.test"
  A: http://schemas.android.com/apk/res/android:versionCode(0x0101021b)=8
    E: application (line=2)
"""
PART = BASE.replace("    E: application", """  A: split="config.en"
    E: application""") + "      A: http://schemas.android.com/apk/res/android:hasCode(0x0101000c)=false\n"


def apk(payload, code=False):
    target = io.BytesIO()
    with zipfile.ZipFile(target, "w") as f:
        f.writestr("AndroidManifest.xml", payload)
        if code:
            f.writestr("classes.dex", b"dex\n035\0")
    return target.getvalue()


class SDKSet(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.src = self.root / "input"
        self.src.mkdir()
        self.source = apk(BASE, True)
        self.split = apk(PART)
        (self.src/"base.apk").write_bytes(self.source)
        (self.src/"en.apk").write_bytes(self.split)

    def folder(self):
        return Path(tempfile.mkdtemp(dir=self.root))

    def stage(self, source, *, second="cert", split=PART):
        responses = [(["cert"], LISTING), ([second], None)]
        with mock.patch("android_sdk_set.signed", side_effect=responses) as signed, \
                mock.patch("android_sdk_set.manifest", side_effect=[BASE, split]):
            result = stage_set(source, self.folder(), Path("sdk"), "en-US", ONE_APK)
        self.assertEqual(signed.call_args_list[-1].kwargs["minimum"], 28)
        return result

    def archive(self, path="splits/base.apk", ext=".apks"):
        file = self.root / ("sample" + ext)
        with zipfile.ZipFile(file, "w", compression=zipfile.ZIP_DEFLATED) as f:
            f.writestr("splits/en.apk", self.split)
            f.writestr(path, self.source)
        return file

    def test_folder_and_archive_share_install_identity_and_cannot_replace_staged_bytes(self):
        digest = install_digest(hashlib.sha256(self.source).hexdigest(),
                                [dict(name="config.en", sha256=hashlib.sha256(self.split).hexdigest())])
        for group in (self.src, self.archive(), self.archive(ext=".xapk"), self.archive(ext=".apkm")):
            with self.subTest(path=group):
                identity, certs, _, files = self.stage(group)
                self.assertEqual(certs, ["cert"])
                self.assertEqual(digest, identity)
                self.assertEqual([p.read_bytes() for p in files], [self.source, self.split])
                for p in files:
                    self.assertRegex(p.name, r"^member_\d\d\.apk$")
                if group.is_file():
                    group.write_bytes(b"mutated")
                    self.assertEqual(files[0].read_bytes(), self.source)

    def test_consistency_checks(self):
        with self.assertRaisesRegex(ValueError, "signers"):
            self.stage(self.src, second="other")
        with self.assertRaisesRegex(ValueError, "identity"):
            self.stage(self.src, split=PART.replace("org.sample", "org.unrelated"))
        with self.assertRaisesRegex(ValueError, "identity"):
            self.stage(self.src, split=PART.replace(")=8", ")=9"))
        (self.src/"en.apk").write_bytes(apk(PART, True))
        with self.assertRaisesRegex(ValueError, "Executable"):
            self.stage(self.src)

    def test_archive_and_folder_consume_the_remaining_session_budget(self):
        size = len(self.source) + len(self.split)
        with self.assertRaises(ValueError):
            from_archive(self.archive(), self.folder(), "en-US", size-1)
        with self.assertRaises(ValueError):
            from_folder(self.src, self.folder(), size-1)
        entries, selection = from_folder(self.src, self.folder(), size)
        self.assertEqual(len(entries), 2)
        self.assertIsNone(selection)

    def test_link_or_noncanonical_path_cannot_escape_staging(self):
        link = self.src / "part.apk"
        link.symlink_to("base.apk")
        with self.assertRaises(ValueError):
            from_folder(self.src, self.folder(), ONE_APK)
        for filename in ("../base.apk", "splits/../../base.apk", "/base.apk", "splits/BASE.APK/../x.apk"):
            with self.subTest(path=filename), self.assertRaises(ValueError):
                from_archive(self.archive(filename), self.folder(), "zh-CN", ONE_APK)
        self.assertFalse((self.root / "base.apk").exists())

    def test_archive_rejects_corrupt_and_excessive_inputs_before_sdk_tools(self):
        (self.src/"en.apk").write_bytes(b"not an apk")
        with mock.patch("android_sdk_set.signed") as signed, self.assertRaises(ValueError):
            self.stage_without_signing()
        signed.assert_not_called()

    def stage_without_signing(self):
        stage_set(self.src, self.folder(), Path("sdk"), "en-US", ONE_APK)
