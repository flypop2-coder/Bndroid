"""Android 16 factory storage, independent of local SDK binaries."""
import hashlib
import struct
import unittest
from unittest.mock import patch

import android_aconfig as config
from android_apk_report import gaps
from android_framework_inputs import canonical_path
from android_sdk_image import OfflineFiles


def sample(name, package="android.xr", flag="demo", value=1):
    prefix = struct.pack("<II", 2, len(name)) + name.encode("ascii")
    blobs = []
    for tag, record in enumerate((
            struct.pack("<I", len(package)) + package.encode() + struct.pack("<IQII", 1, 42, 0, 0),
            struct.pack("<II", 1, len(flag)) + flag.encode() + struct.pack("<HHI", 2, 0, 0))):
        buckets = len(prefix) + 17
        start = buckets + 4
        blobs.append(prefix + struct.pack("<BIIIII", tag, start + len(record), 1, buckets, start, start) + record)
    for tag, byte in ((2, value), (3, 0)):
        size = len(prefix) + 14
        blobs.append(prefix + struct.pack("<BIIIB", tag, size, 1, size - 1, byte))
    return blobs


class FlagTests(unittest.TestCase):
    def test_sdk_members_keep_partition_boundaries(self):
        files = OfflineFiles.__new__(OfflineFiles)
        with patch.object(files, "_platform", return_value=b"data") as read:
            for part in ("product", "vendor"):
                path = f"/{part}/etc/aconfig/flag.val"
                self.assertTrue(canonical_path(path))
                self.assertEqual(files.read(path), b"data")
                for bad in (f"/{part}/etc/other", path + "2", path + "/../flag.val"):
                    self.assertFalse(canonical_path(bad))
                    with self.assertRaises(ValueError):
                        files.read(bad)
            self.assertEqual(read.call_count, 2)
        self.assertEqual(len(config.DESTINATIONS), len(set(config.DESTINATIONS.values())))

    def test_types_boundaries_cycles_and_indices(self):
        tables = sample("system")
        self.assertEqual(config.entries("system", tables), {("android.xr", "demo"): 1})
        for member, offset, value in ((0, 0, 1), (1, 14, 0), (0, 31, 36), (0, -4, 35),
                                      (1, -8, 3), (1, -6, 1), (2, -1, 2), (3, 8, 65)):
            changed = list(tables)
            data = bytearray(changed[member])
            data[offset] = value
            changed[member] = bytes(data)
            with self.subTest(member=member, offset=offset), self.assertRaises(ValueError):
                config.entries("system", changed)
        for member in range(4):
            for length in range(len(tables[member])):
                changed = list(tables)
                changed[member] = changed[member][:length]
                with self.assertRaises(ValueError):
                    config.entries("system", changed)

    def test_duplicate_defaults_cannot_override_another_container(self):
        data = {config.guest(c, m): value for c in config.CONTAINERS
                for m, value in zip(config.MEMBERS, sample(c))}
        with patch.object(config, "REQUIRED", set()), self.assertRaises(ValueError):
            config.prepare(data)

    def test_guest_samples_and_provenance_are_bound_to_each_other(self):
        data, files = {}, {}
        required = sorted(config.REQUIRED)
        for i, container in enumerate(config.CONTAINERS):
            name = required[i] if i < len(required) else "test." + str(i)
            for member, value in zip(config.MEMBERS, sample(container, name, value=i % 2)):
                path = config.source(container, member)
                data[config.guest(container, member)] = value
                files[path] = dict(source_path=path, sha256=hashlib.sha256(value).hexdigest(),
                                   source_image_sha256="a" * 64)
        factory = config.prepare(data)
        probe, facts = factory.probe, factory.facts
        self.assertIs(factory.defaults[required[0] + ".demo"], False)
        self.assertIs(factory.defaults[required[1] + ".demo"], True)
        self.assertEqual(facts["flags"], len(config.CONTAINERS))
        self.assertTrue(probe.startswith(required[0].encode() + b"\tdemo\t0\n"))
        source = dict(files=files, services=dict(source_image_sha256="a" * 64), apk=dict(aconfig=facts))
        spec = "system/etc/bndroid-package.properties"
        data[spec] = b"locale=zh-CN\n"
        package = dict(inputs={spec: hashlib.sha256(data[spec]).hexdigest()})
        config.install(data, package, source, factory)
        self.assertEqual(package["inputs"][spec], hashlib.sha256(data[spec]).hexdigest())
        self.assertEqual(data[config.PROBE], probe)
        self.assertIn(b"aconfig_count=27\n", data[spec])
        with self.assertRaises(ValueError):
            config.install(data, package, source, factory)
        config.check_source(source, package)
        good = dict(aconfig=str(facts["samples"]) + "/" + facts["sample_sha256"])
        self.assertTrue(config.verified(good, package))
        self.assertFalse(config.verified({}, package))
        self.assertFalse(config.verified(good, {}))
        self.assertFalse(config.verified(good, dict(package, inputs={})))
        self.assertFalse(config.verified(dict(aconfig="0/" + facts["sample_sha256"]), package))
        config.check_source(dict(files={}), {})
        with self.assertRaises(ValueError):
            config.check_source(source, {})
        for key in ("source_image_sha256", "sha256", "source_path"):
            fake = dict(files)
            fake[path] = dict(files[path], **{key: "d" * 64})
            with self.assertRaises(ValueError):
                config.check_source(dict(source, files=fake), package)

    def test_each_process_loads_the_same_modules_before_attachment(self):
        def logs(pid, entry):
            owner = f"ANDROID_LOG pid={pid} buffer=0 priority="
            names = sorted(config.REQUIRED) + [f"pkg.{n}" for n in range(len(config.MODULES))]
            return [owner + "3 tag=AndroidRuntime message=Calling main entry " + entry] + [
                owner + f"4 tag=AconfigPackage message={name} is mapped to {module}"
                for name, module in zip(names, config.MODULES)]

        first = logs(4, "PackageStage")
        second = logs(5, "android.app.ActivityThread")
        prefix = first + ["APK_REGISTERED pid=4"]
        end = ["ACTIVITY_THREAD_ATTACHED pid=4"]
        valid = "\n".join(prefix + second + end)
        self.assertTrue(config.loaded_packages(valid, "4", "5"))
        self.assertFalse(config.loaded_packages(valid, "5", "4"))
        self.assertFalse(config.loaded_packages(valid.replace("com.android.wifi", "other"), "4", "5"))
        for bad in [second + second[1:2] + end, second[0:1] + end + second[1:],
                    second[:-1] + end, second + ["tag=AconfigPackage message=failed to map"] + end,
                    [line.replace("pkg.1 ", "another ") for line in second] + end]:
            self.assertFalse(config.loaded_packages("\n".join(prefix + bad), "4", "5"))

    def test_fixed_gap_labels_dont_copy_package_names(self):
        prefix = "ANDROID_LOG pid=4 buffer=0 priority="
        exception = " message=android.os.flagging.AconfigStorageReadException: ERROR_"
        error = prefix + "5 tag=PlatformAconfigPackage" + exception + "CANNOT_READ_STORAGE_FILE: detail\n"
        missing = prefix + "6 tag=FeatureFlagsImplExport" + exception + "PACKAGE_NOT_FOUND: package android.xr cannot be found on the device\n"
        self.assertEqual(gaps(error + missing), ["Platform flag storage unavailable", "XR flags unavailable"])
        self.assertEqual(gaps(missing.replace("android.xr", "user.string")), [])
