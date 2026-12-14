"""Version, control and page evidence for the local PDF workflow."""
import argparse
import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import android_reader as reader
from android_device import validate_options
from android_device_apps import Application
from android_device_ui import screenshot_rgb
from android_document import load
from android_phone import sample_document
from android_preview import png


class Reader(unittest.TestCase):
    def setUp(self):
        self.pdf, self.facts = load(reader.SAMPLE)
        self.info = dict(package=reader.PACKAGE, sha256=reader.DIGEST, signer_sha256=reader.SIGNER, native="true",
                         launcher=reader.ACTIVITY, document=self.facts, entry_intent={"kind": "view"},
                         screen="capture", reader_demo=True)

    def test_staged_identity_and_document_both_matter(self):
        reader.verify_session(self.info)
        self.assertEqual(hashlib.sha256(self.pdf).hexdigest(), reader.PDF)
        for change in (dict(sha256="0"*64), dict(signer_sha256="0"*64), dict(package="other.app"),
                       dict(launcher="unknown"), dict(native="false"), dict(entry_intent=None),
                       dict(document=None), dict(document=dict(self.facts, sha256="1"*64)), dict(reader_demo=1),
                       dict(screen="window"), dict(peer={}), dict(share_out=True), dict(flow={})):
            with self.subTest(change=change), self.assertRaises(ValueError):
                reader.verify_session({**self.info, **change})

    def test_only_the_optional_reader_imports_a_pdf_in_the_phone_demo(self):
        app = Application(reader.PACKAGE, "270", reader.DIGEST, [reader.SIGNER], (reader.APK,))
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            self.assertEqual(sample_document([], root), [])
            with patch("builtins.print"):
                source, dest, facts = sample_document([app], root)[0]
            self.assertEqual((source.parent, dest), (root, "/sdcard/Download/Bndroid/field-notes.pdf"))
            self.assertEqual((source.read_bytes(), facts), (self.pdf, self.facts))

    def test_sdk_does_not_mix_reader_with_another_request(self):
        args = dict(demo="reader", android=True, capture=True)
        self.assertTrue(validate_options(argparse.Namespace(**args)))
        for change in (dict(online=True), dict(install=["x.apk"]), dict(landscape=True),
                       dict(component="x.y"), dict(open_file="x"), dict(settle=0), dict(check_home=True)):
            with self.assertRaises(ValueError):
                validate_options(argparse.Namespace(**args, **change))

    def test_capture_needs_two_distinct_illustrated_pages_and_text(self):
        blank = b"\xff" * (720*1600*3)
        self.assertFalse(reader.matches(blank, 1))
        for page in (1, 2):
            frame = bytearray(blank)
            for x, y, color in reader.PATCHES[page]:
                for row in range(y-8, y+8):
                    offset = (row*720+x-8)*3
                    frame[offset:offset+48] = bytes(color)*16
            self.assertFalse(reader.matches(frame, page))
            for top in (290, 1130):
                frame[2160*top:2160*(top+10)] = bytes(21600)
            self.assertTrue(reader.matches(frame, page))
            self.assertFalse(reader.matches(frame, 3-page))
            self.assertEqual(screenshot_rgb(png(frame)), frame)

    def test_reread_recordings_requires_both_turns_and_a_native_load(self):
        log = (f"tag=nativeloader message=Load /data/app/{reader.PACKAGE}/lib/arm64/libmupdf_java.so ok: ok\n"
               f"message=PREVIEW_DOCUMENT_OPEN mode=r sha256={reader.PDF}\n"
               "APK_FRAME seq=1 touches=0\n"
               "APK_POINTER action=0 x=636 y=814\nAPK_POINTER action=1 x=636 y=814\n"
               "APK_FRAME seq=4 touches=1\n"
               "APK_POINTER action=0 x=84 y=814\nAPK_POINTER action=1 x=84 y=814\n"
               "APK_FRAME seq=6 touches=2\nAPK_SCREEN_CLOSED pid=5 app_pid=4 frames=8 touches=2\n")
        with patch("android_preview.capture_pixels", side_effect=lambda p: p.stem), \
                patch("android_reader.matches", side_effect=lambda name, page: (name == "cove") == (page == 2)):
            self.assertEqual(reader.review(Path("."), log, self.info), {"lake.png", "cove.png"})
            for value in (": ok", reader.PDF, "x=636", "x=84", "seq=4 touches=1", "frames=8 touches=2"):
                with self.assertRaises(ValueError):
                    reader.review(Path("."), log.replace(value, "x"), self.info)


if __name__ == "__main__":
    unittest.main()
