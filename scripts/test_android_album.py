import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

import android_album as album
from android_demo import launch
from android_picker import prepare


class Album(unittest.TestCase):
    def setUp(self):
        self.perms = ["android.permission.READ_MEDIA_IMAGES", "android.permission.READ_MEDIA_VIDEO"]

    def test_snapshot_is_numbered_and_bound_to_both_validations(self):
        encoded, mask = album.request(album.SAMPLES, self.perms, 36)
        files = {}
        items, props = album.photos(encoded, files)
        self.assertEqual(mask, "3")
        self.assertEqual(list(files), [album.DIRECTORY + f"/Photo_0{i}.webp" for i in (1, 2)])
        self.assertNotIn("coast", props)
        self.assertNotIn("Users", props)
        self.assertNotIn("storage/", props)
        facts = {k: hashlib.sha256(v).hexdigest() for k, v in files.items()}
        package = dict(package="org.fossify.gallery", signer_sha256=album.SIGNER, sha256=album.DIGEST,
                       media_grants=3, screen="capture", target=36, album=items, album_demo=True, inputs=facts)
        parsed = dict(media_grants="3", album="2")
        log = "ANDROID_LOG pid=99 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_ALBUM_READY count=2 grants=3\n"
        self.assertTrue(album.proof(package, parsed, log, 99))
        for bad in (dict(target=32), dict(media_grants=1), dict(media_grants=True), dict(album=[]),
                    dict(document={}), dict(entry_intent={}), dict(picker=[]), dict(tcp=True),
                    dict(sha256=album.SIGNER), dict(inputs={}), dict(album=list(reversed(items)))):
            self.assertFalse(album.proof(dict(package, **bad), parsed, log, 99))
        self.assertFalse(album.proof(package, parsed, log, 98))
        self.assertFalse(album.proof(package, parsed, log+log, 99))
        self.assertFalse(album.proof(dict(inputs=facts), {}, "", 99))
        with self.assertRaises(ValueError):
            album.photos(encoded, files)
        album.verify(package["package"], album.DIGEST, [album.SIGNER])
        with self.assertRaises(ValueError):
            album.verify(package["package"], album.DIGEST, [album.DIGEST])

    def test_format_permission_and_file_checks(self):
        self.assertEqual(album.request(album.SAMPLES, self.perms[:1], 33)[1], "1")
        self.assertEqual(album.permissions_for_album(self.perms + ["android.permission.ACCESS_MEDIA_LOCATION"], 36), 7)
        self.assertEqual(album.permissions_for_album(self.perms + ["android.permission.ACCESS_FINE_LOCATION"], 36), 3)
        for perms, target in ((self.perms, 32), (self.perms[1:], 35), ([], 33)):
            with self.assertRaises(ValueError):
                album.request(album.SAMPLES, perms, target)
        with tempfile.TemporaryDirectory() as temp:
            f = Path(temp) / "文字.PNG"
            f.write_bytes(b"hello")
            with self.assertRaises(ValueError):
                album.photos(prepare([f]), {})
            f.write_bytes((album.ROOT / "docs/assets/bndroid-mobile-ui-home.png").read_bytes())
            encoded, _ = album.request([f], self.perms, 33)
            files = {}
            album.photos(encoded, files)
            self.assertEqual(files[album.DIRECTORY + "/Photo_01.png"], f.read_bytes())
            f.write_bytes(b"new")
            with self.assertRaises(ValueError):
                album.photos(encoded, {})

    def test_rejects_conflicting_launch_modes(self):
        for kwargs in (dict(pair_notes=True), dict(profile="test"), dict(picker_files=album.SAMPLES),
                       dict(documents=True), dict(open_file="file.jpg"), dict(temporary_contacts=True),
                       dict(share_out=Path(".")), dict(tcp=["a"]), dict(temporary_media=True)):
            with self.assertRaisesRegex(ValueError, "--photo"):
                launch("apk", apk=Path("app.apk"), photos=album.SAMPLES, **kwargs)

    @unittest.skipUnless(shutil.which("javac") and shutil.which("java"), "JDK required")
    def test_media_selection_uses_only_supported_expressions(self):
        harness = '''
package org.bndroid.preview;
final class TestAlbum {
    static void check(boolean yes, String s, String... args) {
        String path = "/storage/emulated/0/Pictures/Bndroid/Photo_01.jpg";
        if (AlbumFilter.matches(s, args, 1, path, "image/jpeg") != yes) throw new AssertionError(s);
    }
    public static void main(String[] args) {
        check(true, null);
        check(true, "_data LIKE ? OR _data LIKE ?", "%.webp", "%.JPG");
        check(true, "_data LIKE ? AND _data NOT LIKE ?", "%/Bndroid/%", "%/Bndroid/%/%");
        check(true, "(_id=? AND is_pending = 0)", "1");
        check(true, "mime_type=? AND media_type=1", "image/jpeg");
        check(true, "_display_name = ?", "Photo_01.jpg");
        check(false, "_id=? OR 1=1", "1");
        check(false, "_data LIKE ? OR _data = ?", "%", "anything");
        check(false, "_data LIKE ?", "%/private/%");
        check(false, "media_type = 3");
        check(false, "_id=?", "1", "2");
        check(false, "bogus");
        check(false, "_data=?", "/system/p.dex");
        check(false, "is_pending = ?");
        check(false, "_data like ?", (String)null);
    }
}
'''
        with tempfile.TemporaryDirectory() as temp:
            src = Path(temp) / "TestAlbum.java"
            src.write_text(harness)
            subprocess.run(["javac", "--release", "8", "-d", temp,
                            album.ROOT / "user/app-manager/preview/AlbumFilter.java", src],
                           check=True, capture_output=True)
            subprocess.run(["java", "-cp", temp, "org.bndroid.preview.TestAlbum"], check=True, capture_output=True)


if __name__ == "__main__":
    unittest.main()
