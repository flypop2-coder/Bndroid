"""BuildApksResult wire fixtures and cross-checks against signed manifest identities."""
import os
import unittest
from unittest.mock import patch
import zipfile

from android_apk_input import include_apk, verified_package
from android_device_apks import best_density, compatible, MAX_TOC, message, select
from android_inspect import inspect_apk
from android_splits import ANDROID, Split, required_types
import test_android_splits as configs


def integer(n):
    result = bytearray()
    while n >= 128:
        result.append(n & 127 | 128)
        n >>= 7
    return bytes(result) + bytes([n])


def field(number, value):
    if type(value) is int:
        return integer(number * 8) + integer(value)
    if isinstance(value, str):
        value = value.encode()
    return integer(number * 8 + 2) + integer(len(value)) + value


def rule(number, values, others=()):
    return field(number, b"".join(field(1, v) for v in values) + b"".join(field(2, v) for v in others))


def version(n):
    return field(1, field(1, n))


def apk(path, name="", target=b"", master=False):
    return field(2, field(1, target) + field(2, path) + field(3, field(1, name) + field(2, int(master))))


def group(contents, module="base", delivery=1, extra=b""):
    return field(2, field(1, field(1, module) + field(6, delivery) + extra) + contents)


def variant(groups, target=b"", number=0):
    return field(1, field(1, target) + groups + field(3, number))


MASTER = apk("splits/base-master_2.apk", master=True)
EN = apk("splits/en.apk", "config.en", rule(3, ["en"]))
ZH = apk("splits/zh.apk", "config.zh", rule(3, ["zh"]))
DENSITY = apk("splits/density.apk", "config.xhdpi", rule(4, [field(1, 6)], [field(2, 240)]))
DIFFERENT = apk("splits/other.apk", "config.x86", rule(1, [field(1, 4)], [field(1, 3)]))
ARM = apk("splits/arm.apk", "config.arm64_v8a", rule(1, [field(1, 3)], [field(1, 4)]))
PATHS = {"splits/" + name + ".apk" for name in ("base-master_2", "en", "zh", "density", "other", "arm")}


class TargetTests(unittest.TestCase):
    def test_installed_api_abi_and_language(self):
        old = variant(group(apk("v1.apk", master=True)), rule(1, [version(21)], [version(29)]))
        index = old + variant(group(MASTER + EN + ZH + DENSITY + DIFFERENT + ARM),
                              rule(1, [version(29)], [version(21)]), 2)
        for locale, lang in (("zh-CN", "zh"), ("en-US", "en")):
            choice = select(index, PATHS | {"v1.apk"}, locale)
            self.assertEqual((choice.variant, choice.skipped), (2, 3))
            self.assertEqual(set(choice.paths.values()), {"", "config." + lang, "config.xhdpi", "config.arm64_v8a"})
        with self.assertRaisesRegex(ValueError, "No APK variant"):
            select(variant(group(MASTER + DIFFERENT)), PATHS, "zh-CN")
        for incompatible in (rule(1, [version(37)]), rule(2, [field(1, 4)]), rule(1, [], [version(21)])):
            with self.assertRaisesRegex(ValueError, "No APK variant"):
                select(variant(group(MASTER), incompatible), PATHS, "en-US")

    def test_japanese_and_korean_language_splits(self):
        translations = apk("ja.apk", "config.ja", rule(3, ["ja"])) + apk("ko.apk", "config.ko", rule(3, ["ko"]))
        index = variant(group(MASTER + EN + ZH + translations))
        for tag in ("ja-JP", "ko-KR"):
            choice = select(index, PATHS | {"ja.apk", "ko.apk"}, tag)
            self.assertEqual(set(choice.paths.values()), {"", "config." + tag[:2]})

    def test_matching_densities_and_language_fallback(self):
        self.assertEqual(best_density([120, 160, 320, 640]), 320)
        self.assertEqual(best_density([480, 640]), 480)
        self.assertEqual(best_density([213, 240]), 240)
        self.assertEqual(best_density([240, 480]), 480)
        self.assertEqual(best_density([300, 640]), 300)
        fallback = rule(3, [], ["de", "zh"])
        for name, ok in (("en-US", True), ("zh-CN", False)):
            self.assertIs(compatible(fallback, {3: "language"}, name), ok)
        with self.assertRaisesRegex(ValueError, "index"):
            compatible(rule(3, ["en"], ["en"]), {3: "language"}, "en-US")

    def test_priority_standalone_and_missing_dependencies(self):
        stand = group(field(2, field(2, "app.apk") + field(4, b"")))
        index = variant(group(MASTER), number=1) + variant(stand, number=3)
        self.assertEqual(select(index, PATHS | {"app.apk"}, "en-US").paths, {"app.apk": ""})
        extra = group(apk("splits/optional.apk", "other", master=True), "other", 2)
        files = PATHS | {"splits/optional.apk"}
        self.assertEqual(len(select(variant(group(MASTER) + extra), files, "en-US").paths), 1)
        dependent = group(apk("child.apk", "child", master=True), "child", extra=field(4, "other"))
        with self.assertRaisesRegex(ValueError, "No APK variant"):
            select(variant(group(MASTER) + extra + dependent), files | {"child.apk"}, "en-US")

    def test_missing_duplicate_and_unsupported_records_are_rejected(self):
        valid = variant(group(MASTER))
        cases = (b"", b"\x00", b"\x80" * 5, b"\x8a\x00\x00", valid[:-1], valid + valid, b"a" * (MAX_TOC + 1),
                 valid + field(3, b"asset-pack"), variant(group(MASTER + MASTER)), variant(group(EN)),
                 variant(group(MASTER + apk("missing.apk", "config.x"))),
                 variant(group(MASTER + apk("splits/en.apk", "other.config.en"))),
                 variant(group(MASTER), field(5, b"texture")), variant(group(MASTER, extra=field(5, field(2, b"")))),
                 variant(group(MASTER + apk("splits/en.apk", "config.en", field(8, b"")))),
                 variant(group(MASTER + apk("splits/en.apk", "config.en", rule(4, [field(1, 0)])))),
                 variant(group(MASTER), rule(1, [version(25), version(29)])))
        for item in cases:
            with self.subTest(size=len(item)), self.assertRaises(ValueError):
                select(item, PATHS, "en-US")
        for data in (field(1, b"") * 129, b"\x0a\x04\x00", field(1, 1), b"\x0a\xff\xff\xff\xff\x10"):
            with self.assertRaises(ValueError):
                message(data, blobs=(1,), repeated=(1,))

    def test_mandatory_split_types_come_from_apk_manifests(self):
        manifest = '  E: manifest (line=1)\n    A: ' + ANDROID
        base = manifest + 'requiredSplitTypes(0x0101064e)="base__abi,base__density"'
        density = Split("config.xhdpi", b"x", manifest=manifest + 'splitTypes(0x0101064f)="base__density"')
        abi = Split("config.arm64_v8a", b"a", manifest=manifest + 'splitTypes(0x0101064f)="base__abi"')
        required_types(base, [abi, density])
        for entries in ([], [abi], [density]):
            with self.assertRaisesRegex(ValueError, "required"):
                required_types(base, entries)


class IndexedArchiveTests(unittest.TestCase):
    def setUp(self):
        inputs = configs.ConfigTests()
        inputs.setUp()
        self.addCleanup(inputs.doCleanups)
        self.fixtures = inputs
        inputs.write("zh.apk", b"zh")
        self.path = inputs.folder.parent / "Notebook.apks"
        pending = patch("android_apk_input.subprocess.run", side_effect=inputs.sdk)
        pending.start()
        self.addCleanup(pending.stop)

    def write(self, package="org.demo", en="other.apk", toc=None):
        if toc is None:
            toc = field(4, package) + variant(group(MASTER + ZH + EN + DENSITY), number=7)
        with zipfile.ZipFile(self.path, "w", zipfile.ZIP_DEFLATED) as out:
            out.writestr("toc.pb", toc)
            for path, source in [("base-master_2", "base.apk"), ("zh", "zh.apk"),
                                 ("en", en), ("density", "01.apk")]:
                out.write(self.fixtures.folder / source, f"splits/{path}.apk")

    def test_same_selection_at_inspection_and_guest_assembly(self):
        self.write()
        english = inspect_apk(self.path, {})
        chinese = inspect_apk(self.path, {"BNDROID_ANDROID_LOCALE": "zh-CN"})
        self.assertEqual(english["device_set"], dict(variant=7, selected=3, skipped=1, locale="en-US"))
        self.assertNotEqual(chinese["install_sha256"], english["install_sha256"])
        self.assertEqual([s["name"] for s in chinese["configuration_splits"]], ["config.xhdpi", "config.zh"])
        env = {"BNDROID_APK": str(self.path), "BNDROID_APK_SET_SHA256": english["install_sha256"]}
        with patch.dict(os.environ, env, clear=True), self.assertRaisesRegex(ValueError, "changed after inspection"):
            include_apk({}, self.fixtures.folder, {}, locale="zh-CN")
        self.fixtures.signers["zh"] = "a" * 64
        self.assertEqual(inspect_apk(self.path, {}), english)
        with self.assertRaisesRegex(ValueError, "签名证书不同"):
            inspect_apk(self.path, {"BNDROID_ANDROID_LOCALE": "zh-CN"})

    def test_index_cannot_substitute_package_or_split_id(self):
        for invalid in (dict(en="zh.apk"), dict(package="wrong.app")):
            self.write(**invalid)
            with self.assertRaisesRegex(ValueError, "index mismatch"):
                verified_package(self.path, self.fixtures.folder)
        self.write(toc=b"malformed")
        with self.assertRaises(ValueError):
            inspect_apk(self.path, {})
