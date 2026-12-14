"""The main/patch data are separate from the signed installation identity."""
import copy
from hashlib import sha256
import io
from pathlib import Path
import tempfile
import unittest
import zipfile

import android_expansion as obb
import android_package_set
from test_support_sdk import fixture_sdk

PACKAGE = "org.sample.test"
MAIN = "main.4." + PACKAGE + ".obb"
PATCH = "patch.7." + PACKAGE + ".obb"
DIR = "Android/obb/" + PACKAGE + "/"
FILES = {MAIN:b"one", PATCH:b"two"}
RECORDS = [dict(name=n, size=len(data), sha256=sha256(data).hexdigest()) for n, data in FILES.items()]


class ExpansionTests(unittest.TestCase):
    @staticmethod
    def read(*entries, limit=100, indexed=False, omit=False):
        with tempfile.TemporaryDirectory() as work, fixture_sdk(
                f"package: name='{PACKAGE}' versionCode='8'") as calls:
            folder = Path(work)
            base = io.BytesIO()
            with zipfile.ZipFile(base, "w") as apk:
                apk.writestr("AndroidManifest.xml", "base")
            path = folder / ("sample.apks" if indexed else "sample.xapk")
            with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as out:
                out.writestr("base.apk", base.getvalue())
                for name, payload in entries:
                    out.writestr(name, payload)
            result = android_package_set.stage(path, folder, folder, "en-US", "sdk", limit+len(base.getvalue())-1, not omit)
            return calls()[0][1], [item["name"] for item in result["expansions"]]

    def test_only_unique_bounded_paths_in_xapk(self):
        good = (DIR+MAIN, FILES[MAIN])
        second = (DIR+PATCH, FILES[PATCH])
        self.assertEqual(self.read(good, second, limit=7), ("base", [MAIN, PATCH]))
        for bad in (dict(omit=True), dict(indexed=True), dict(limit=6)):
            with self.assertRaises(ValueError):
                self.read(good, second, **bad)
        for path in (MAIN, "Android/obb/"+MAIN, "other/"+DIR+MAIN, "/"+DIR+MAIN, DIR+"./"+MAIN, DIR+"../"+MAIN,
                     DIR+"new/"+MAIN, DIR.replace(PACKAGE, "org.other")+MAIN, DIR+MAIN.upper(),
                     DIR+MAIN.replace("4", "2147483648"), DIR+MAIN.replace("4", "0"), DIR+MAIN.replace("4","04"),
                     DIR+MAIN.replace("main", "part"), DIR+"main.1..obb", DIR+MAIN+"/x.obb"):
            with self.subTest(path=path), self.assertRaises(ValueError):
                self.read((path, b"A"))
        symlink = zipfile.ZipInfo(DIR+MAIN)
        symlink.external_attr = 0o120777 << 16
        for filename, payload in [(symlink, b"path"), (DIR+MAIN, b"")]:
            with self.assertRaises(ValueError):
                self.read((filename, payload))
        with self.assertRaises(ValueError):
            self.read(good, (DIR+MAIN.replace(".4.",".5."), b"B"))

    def test_package_version_digest_and_backing_stay_bound(self):
        self.assertEqual(obb.validate(RECORDS, PACKAGE, 8, 6), 6)
        self.assertEqual(obb.validate(RECORDS[1:], PACKAGE, "7", 4), 3)
        for variant in ([], RECORDS*2, [RECORDS[0]]*2, RECORDS+[{}], [dict(RECORDS[0], size=True)],
                        [dict(RECORDS[0], size=0)], [dict(RECORDS[0], sha256="ABC")],
                        [dict(RECORDS[0], package="ignored")]):
            with self.assertRaises(ValueError):
                obb.validate(variant, PACKAGE, 8, 12)
        for package, version, budget in [(PACKAGE, 6, 6), ("org.other", 8, 6), (PACKAGE, 8, 5)]:
            with self.assertRaises(ValueError):
                obb.validate(RECORDS, package, version, budget)
        encoded = obb.encode(RECORDS, FILES)
        inputs = {name:sha256(payload).hexdigest() for name, payload in encoded.items()}
        app = dict(package=PACKAGE, version=8, inputs=inputs, size=100, installed_bytes=101, expansions=RECORDS)
        self.assertEqual(obb.check_receipt(app, 106, 107), 6)
        self.assertEqual(encoded[obb.STAGED+"main.path"], ("storage/emulated/0/"+DIR+MAIN).encode())
        self.assertEqual(encoded[obb.STAGED+"patch"], FILES[PATCH])
        with self.assertRaises(ValueError):
            obb.encode(RECORDS, {**FILES, PATCH:b"bad"})
        for key in inputs:
            broken = copy.deepcopy(app)
            broken["inputs"][key] = "0"*64
            with self.assertRaises(ValueError):
                obb.check_receipt(broken, 106, 107)
        with self.assertRaises(ValueError):
            obb.check_receipt(app, 106, 106)
        with self.assertRaises(ValueError):
            obb.check_receipt(dict(app, inputs={}), 106, 107)
        self.assertNotEqual(obb.pin(RECORDS), obb.pin([dict(RECORDS[0], sha256="b"*64), RECORDS[1]]))

    def test_sdk_stages_exactly_one_copy_and_strips_archive_paths(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            base = io.BytesIO()
            with zipfile.ZipFile(base, "w") as app:
                app.writestr("AndroidManifest.xml", b"manifest")
                app.writestr("classes.dex", b"dex\n039\0")
            archive = root/"postcards.xapk"
            with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as outer:
                outer.writestr("base.apk", base.getvalue())
                outer.writestr(DIR+PATCH, FILES[PATCH])
                outer.writestr(DIR+MAIN, FILES[MAIN])
            listing = f"package: name='{PACKAGE}' versionCode='8'\nsdkVersion:'28'\n"
            def stage(leaf, extra=6):
                folder = root / leaf
                folder.mkdir()
                return android_package_set.stage(archive, folder, Path("sdk"), "en-US", "sdk",
                                                 len(base.getvalue()) + extra, True)

            with fixture_sdk(listing):
                app = stage("exact")
                with self.assertRaises(ValueError):
                    stage("too-small", 5)
            self.assertEqual(app["install_sha256"], sha256(base.getvalue()).hexdigest())
            self.assertEqual([dict(name=e["name"], size=e["size"], sha256=e["sha256"])
                              for e in app["expansions"]], RECORDS)
            for i, item in enumerate(app["expansions"]):
                self.assertEqual(android_package_set.read(item), FILES[item["name"]])
                self.assertEqual(Path(item["path"]).name, f"expansion_{1-i}.bin")
            self.assertFalse((root/"Android").exists())
            with fixture_sdk(listing.replace(PACKAGE, "org.other")), \
                    self.assertRaisesRegex(ValueError, "expansion"):
                stage("wrong")
