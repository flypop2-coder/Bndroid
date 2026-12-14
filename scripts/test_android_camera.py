import argparse
from pathlib import Path
import struct
import tempfile
import unittest
from unittest import mock
import zlib

from android_avd import SDK, avd_config, emulator_command
from android_camera import active_lens, lenses, photo_rows, poster_size, setup, stage_poster
from android_device import validate_options
import android_video


def png(width=1, height=1):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr)
            + chunk(b"IDAT", zlib.compress(b"\0\xff\0\0")) + chunk(b"IEND", b""))


class VirtualCameraTests(unittest.TestCase):
    def test_only_virtual_modes_and_fixed_targets(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sdk = SDK(root, root / "image")
            name = "Bndroid0123456789abcdef"
            avd_config(root, name, sdk.image, camera=True)
            config = (root / (name+".avd/config.ini")).read_text()
            self.assertIn("hw.camera.back=virtualscene", config)
            self.assertIn("hw.camera.front=emulated", config)
            self.assertIn("hw.audioInput=no", config)
            def command(**kwargs):
                return emulator_command(sdk, name, 5574, "ja-JP", True, False, **kwargs)
            self.assertEqual(command()[command().index("-camera-front")+1], "none")
            staged = root / "poster.jpg"
            self.assertIn("wall="+str(staged), command(camera=True, poster=staged))
            for bad in (dict(camera="webcam0"), dict(poster=staged), dict(camera=True, poster=Path("poster.png")),
                        dict(camera=True, poster=root/"private.png")):
                with self.assertRaises(ValueError):
                    command(**bad)

    def test_trusted_poster_is_a_bounded_copy_with_checked_structure(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            photo = root / "red.png"
            for bad in (png(4097, 3), png(4000, 4000), png(0, 7), png()[:-1], png()+b"\0", b"\xff\xd8",
                        png().replace(b"IDAT", b"IdaT"), b"<img>", png()[:33]):
                photo.write_bytes(bad)
                with self.assertRaises(ValueError):
                    stage_poster(root, photo)
            photo.write_bytes(png())
            saved = stage_poster(root, photo)
            photo.write_bytes(b"changed")
            self.assertEqual(saved.read_bytes(), png())
            self.assertEqual(saved, root / "poster.png")
        for data in [b"\xff\xd8\xff\xc0\x00\x0b\x08\x00\x01\x00\x01\x01\x00\x00\x00\xff\xd9",
                     b"\xff\xd8\xff\xdb\xff\xff\xff\xd9", png()]:
            with self.assertRaises(ValueError):
                poster_size(data, "image/jpeg")

    def test_matches_client_and_camera_instead_of_assuming_numeric_ids(self):
        dump = ("== Camera HAL device device@1.0/internal/10 (v3.6) static information: ==\n"
                "  Facing: Back\n  Facing: Front\n"
                "== Camera HAL device device@1.0/internal/1 (v3.6) static information: ==\n"
                "  Facing: Front\n== Camera service ==\n")
        client = "(Camera ID: 10, PID: 1110, Client Package Name: com.android.camera2, user=0)\n"
        self.assertEqual(lenses(dump), {"10":"Back", "1":"Front"})
        self.assertEqual(active_lens(client+dump), "Back")
        for wrong in (client.replace("10,", "4,"), client.replace("camera2", "camera3"), client*2, ""):
            self.assertIsNone(active_lens(wrong+dump))

    def test_declining_location_requires_known_checkbox_and_confirmation(self):
        node = {"package":"com.android.camera2", "resource-id":"com.android.camera2:id/check_box",
                "enabled":"true", "class":"android.widget.CheckBox", "checkable":"true", "checked":"true"}
        confirm = dict(node, **{"resource-id":"com.android.camera2:id/confirm_button"})
        with mock.patch("android_camera.tree", return_value=[node, confirm]), mock.patch("android_camera.press") as tap:
            with self.assertRaises(ValueError):
                setup(mock.Mock())
            self.assertEqual(tap.call_count, 1)
            self.assertIs(tap.call_args.args[1], node)

    def test_only_completed_jpegs_from_the_real_camera(self):
        row = ("Row: 0 _id=291, _size=95003, mime_type=image/jpeg, width=960, height=1280, "
               "owner_package_name=com.android.camera2, is_pending=0")
        self.assertEqual(photo_rows(row), {291:(95003, 960, 1280)})
        for old, new in (("jpeg","png"), ("camera2","app1"), ("95003","9500300"), ("960","0"), ("pending=0","pending=1")):
            self.assertFalse(photo_rows(row.replace(old, new)))

    def test_mixed_demo_modes_are_rejected(self):
        def validate(**kwargs):
            return validate_options(argparse.Namespace(**{"demo":"camera", "capture":False, **kwargs}))
        self.assertTrue(validate(share_out="/chosen", camera_poster="/poster.jpg"))
        self.assertTrue(validate(demo="video", capture=True))
        for wrong in (dict(share_out="/target", capture=True), dict(online=True), dict(install=["a.apk"]),
                      dict(demo="video", open_file="test.avi"), dict(demo="video", camera=True)):
            with self.assertRaises(ValueError):
                validate(**wrong)


class VideoTests(unittest.TestCase):
    def test_session_must_belong_to_exactly_one_active_player(self):
        dump = ("  package=com.brouken.player\n"
                "  state=PlaybackState {state=PLAYING(3), position=2142, buffered position=52176, error=null}\n")
        state = android_video.state
        self.assertEqual(state(dump), ("PLAYING", 2142))
        self.assertEqual(state(dump.replace("PLAYING(3)", "PAUSED(2)")), ("PAUSED", 2142))
        for bad in (dump*2, dump.replace("player", "players"), dump.replace("null","network"),
                    dump.splitlines()[1], dump.replace("PLAYING(3)", "STOPPED(1)")):
            self.assertEqual(state(bad), (None, None))

    def test_signed_sample_player_identity_is_fixed(self):
        app = mock.Mock(install_sha256=android_video.DIGEST, signers=[android_video.SIGNER])
        app.name = android_video.PACKAGE
        android_video.verify_player(app)
        app.signers = [android_video.SIGNER, "altered"]
        with self.assertRaises(ValueError):
            android_video.verify_player(app)
