import importlib.util
import io
import re
from pathlib import Path
import struct
import unittest
import warnings
import zipfile

from android_apk_input import inspect_archive, manifest, split_permissions
from android_framework_inputs import APK_INPUTS, APK_JNI_ENTRYPOINTS, apk_inputs_complete
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("build_art_rootfs", Path(__file__).with_name("build-art-rootfs.py"))
builder = importlib.util.module_from_spec(spec)
spec.loader.exec_module(builder)


BADGING = """package: name='org.example.demo' versionCode='7' versionName='7'
minSdkVersion:'26'
targetSdkVersion:'36'
launchable-activity: name='org.example.demo.MainActivity' label='' icon=''
"""


def archive(extra=None):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as out:
        out.writestr("classes.dex", b"dex\n039\0")
        out.writestr("AndroidManifest.xml", b"manifest")
        if extra:
            out.writestr(*extra)
    return buf.getvalue()


class PackageTests(unittest.TestCase):
    def test_signer_rotation_uses_the_unambiguous_api_36_certificate(self):
        from android_apk_input import current_signers
        old, new = "1" * 64, "2" * 64
        legacy = f"Signer (minSdkVersion=24, maxSdkVersion=32) certificate SHA-256 digest: {old}"
        active = f"Signer (minSdkVersion=33, maxSdkVersion=2147483647) certificate SHA-256 digest: {new}"
        stamp = f"Source Stamp Signer certificate SHA-256 digest: {old}"
        row = f"Signer #1 certificate SHA-256 digest: {new}"
        report = f"Number of signers: 1\n{active}\n{legacy}\n{stamp}"
        self.assertEqual(current_signers(report), [new])
        self.assertEqual(current_signers(row + "\n" + stamp), [new])
        self.assertEqual(current_signers(row + "\n" + row.replace("#1", "#2").replace(new, old)), [new, old])
        for invalid in (legacy, stamp, row + "\n" + active, row + "\n" + row, row.replace("#1", "#2"),
                        report.replace("=32", "=36"), report.replace("=33", "=37"),
                        report.replace("signers: 1", "signers: 2"), report.replace("=24", "=35")):
            with self.assertRaisesRegex(ValueError, "ambiguous"):
                current_signers(invalid)

    def test_manifest_is_single_numeric_and_canonical(self):
        package = manifest(BADGING)
        self.assertEqual(package["minimum"], 26)
        self.assertEqual(package["version"], 7)
        self.assertEqual(manifest(BADGING.replace("minSdkVersion", "sdkVersion")), package)
        for bad in (BADGING * 2, BADGING.replace("26", "37"), BADGING.replace("36", "preview"),
                    BADGING.replace("demo", "../demo"), BADGING.replace("demo", "demo\nuid=0"),
                    BADGING.replace("versionName", "split"), BADGING.replace("launchable-", "")):
            with self.assertRaises(ValueError):
                manifest(bad)

    def test_explicit_main_request_is_canonical_and_never_implicit(self):
        no_icon = BADGING.split("launchable-activity:")[0]
        selected = manifest(no_icon, "org.example.demo.Other")
        self.assertTrue(selected["explicit_main"])
        self.assertEqual(selected["launcher"], "org.example.demo.Other")
        self.assertNotIn("explicit_main", manifest(BADGING))
        for invalid in ("", ".Other", "MainActivity", "org.example/A", "a.b\nuid=0", "a." + "b"*254):
            with self.assertRaises(ValueError):
                manifest(no_icon, invalid)

    def test_archive_capacity_only_enlarges_oversize_apk_sessions(self):
        from android_apk_input import MIB, archive_capacity
        for size, expected in ((96, 320), (320, 320), (321, 352), (352, 352), (353, 640), (640, 640)):
            self.assertEqual(archive_capacity(size * MIB, framework=True, apk=True), expected * MIB)
        for size, expected in ((320, 352), (352, 640)):
            self.assertEqual(archive_capacity(size * MIB + 1, framework=True, apk=True), expected * MIB)
        for limit, framework, apk in ((96, False, False), (320, True, False), (640, True, True)):
            with self.assertRaises(ValueError):
                archive_capacity(limit * MIB + 1, framework=framework, apk=apk)
            self.assertEqual(archive_capacity(limit * MIB, framework=framework, apk=apk), limit * MIB)

    def test_install_budgets_count_configuration_and_extracted_libraries(self):
        from android_apk_input import installation_sizes
        from android_splits import Split
        first = archive()
        second = archive(("assets/text", b"12345"))
        info = installation_sizes(first, {"x": b"abc"}, [Split("config.en", second)])
        self.assertEqual(info["installed_bytes"], len(first) + len(second) + 3)
        self.assertEqual(info["unpacked_bytes"], 2 * (8 + 8) + 5)
        for setting, maximum in (("MAX_INSTALLED", info["installed_bytes"] - 1),
                                 ("MAX_APK_BYTES", info["size"] - 1), ("MAX_UNPACKED", 36)):
            with patch("android_apk_input." + setting, maximum), self.assertRaises(ValueError):
                installation_sizes(first, {"x": b"abc"}, [Split("config.en", second)])

    def test_archive_bounds_and_native_abi(self):
        self.assertEqual(inspect_archive(archive()), {})
        elf = b"\x7fELF\x02\x01" + bytes(10) + b"\x03\x00\xb7\x00"
        self.assertEqual(inspect_archive(archive(("lib/arm64-v8a/libfoo.so", elf))), {"libfoo.so": elf})
        with warnings.catch_warnings():
            warnings.simplefilter("ignore", UserWarning)
            for path in ("classes.dex", "/foo", "../foo", "a//b", "a/./b", "a\\b",
                         "lib/arm64-v8a/libfoo.so", "lib/x86/libfoo.so"):
                with self.assertRaises(ValueError, msg=path):
                    inspect_archive(archive((path, b"invalid")))

    def test_apk_namespace_exposes_only_verified_public_ndk_names(self):
        private = {"system/lib64/libandroid_runtime.so": b"internal", "data/app/test/lib/arm64/libandroid.so": b"fake"}
        with self.assertRaisesRegex(ValueError, "libandroid.so"):
            builder.public_libraries(private, True)
        names = ["libandroid.so", "libjnigraphics.so", "libstdc++.so", "libnativewindow.so", "libEGL.so",
                 "libGLESv1_CM.so", "libGLESv2.so", "libGLESv3.so"]
        inputs = {**private, **{"system/lib64/" + name: b"verified" for name in names}}
        for name in names:
            with self.assertRaisesRegex(ValueError, re.escape(name)):
                builder.public_libraries({k: v for k, v in inputs.items() if k != "system/lib64/" + name}, True)
        normal = builder.public_libraries(inputs, False)
        self.assertNotIn(b"libandroid.so", normal)
        self.assertEqual(builder.public_libraries(inputs, True), normal + ("\n".join(names) + "\n").encode())
        self.assertNotIn(b"libandroid_runtime.so", builder.public_libraries(inputs, True))

    def test_profile_authority_is_split_and_uses_expected_package(self):
        package = dict(manifest(BADGING), sha256="a" * 64)
        profiles = builder.service_profiles("framework-apk", package)
        self.assertEqual([p["uid"] for p in profiles], [1000, 1001, 10000, 1002, 1003])
        self.assertEqual(profiles[1]["args"][-3:], ["a" * 64, "36", "7"])
        self.assertEqual(profiles[3]["args"], ["--bound"])
        self.assertIn((2, "u:object_r:user_service:s0"), profiles[2]["service_grants"])
        self.assertFalse(any("window_service" in name for _, name in profiles[2]["service_grants"]))
        for name in ("connectivity", "netstats", "appops", "legacy_permission", "clipboard",
                     "notification", "content", "alarm", "power", "thermal", "jobscheduler", "shortcut",
                     "mount", "batterystats", "batteryproperties", "account", "crossprofileapps",
                     "restrictions", "uimode", "appwidget", "uri_grants"):
            service = f"u:object_r:{name}_service:s0"
            self.assertEqual([(p["uid"], mask) for p in profiles for mask, context in p["service_grants"]
                              if context == service], [(1001, 3), (10000, 2)])
        self.assertEqual([p.get("data_package") for p in profiles], [None, None, "org.example.demo", None, None])
        for p in profiles[2:]:
            self.assertFalse(p["property_grants"] or p["control_grants"] or p["binder_managers"])
            self.assertTrue(all(rights == 2 for rights, _ in p["service_grants"]))
        self.assertNotIn((2, "u:object_r:bndroid_application_service:s0"), profiles[2]["service_grants"])
        self.assertNotIn((2, "u:object_r:activity_service:s0"), profiles[4]["service_grants"])

    def test_kernel_profile_is_independent_of_the_apk_and_host_input_source(self):
        from android_boot import record, template
        first = dict(manifest(BADGING), sha256="a" * 64, activity=True, screen="capture")
        second = dict(first, package="org.other", launcher="org.other.Entry$Page", sha256="b" * 64,
                      version=42, target=33, screen="window")
        profiles = builder.service_profiles("framework-apk", first)
        compiled = template(profiles, first)
        self.assertEqual(compiled, template(builder.service_profiles("framework-apk", second), second))
        self.assertNotEqual(record(first), record(second))
        self.assertEqual(profiles[2]["data_package"], "org.example.demo")
        self.assertEqual(compiled[1]["args"][-2:], ["@bndroid-apk-v1", "--screen"])
        self.assertEqual(compiled[3]["args"], ["--screen"])
        for original, app in zip(profiles, compiled):
            self.assertNotIn("data_package", app)
            for key in ("uid", "gid", "executable", "binder_managers", "device_grants",
                        "service_grants", "property_grants", "control_grants"):
                self.assertEqual(original.get(key), app.get(key))
        with self.assertRaises(ValueError):
            template(profiles, second)
        profiles[2]["device_grants"] = ["scanout"]
        with self.assertRaises(ValueError):
            template(profiles, first)

    def test_boot_record_rejects_unsafe_or_ambiguous_fields(self):
        from android_boot import record
        package = dict(manifest(BADGING), sha256="a" * 64)
        expected = "BNDROID-APK-1\norg.example.demo\norg.example.demo.MainActivity\n" + "a" * 64 + "\n36\n7\n"
        self.assertEqual(record(package), expected.encode("ascii"))
        for change in (dict(package="demo\nuid=0"), dict(package="a.b/other"), dict(launcher="--screen"),
                       dict(target=True), dict(target=37), dict(version=-1), dict(version=2**63),
                       dict(sha256="a" * 63), dict(sha256="G" * 64)):
            with self.assertRaises(ValueError):
                record(dict(package, **change))

    def test_preview_devices_are_only_available_to_the_display_broker(self):
        package = dict(manifest(BADGING), sha256="a" * 64, activity=True, screen="capture")
        profiles = builder.service_profiles("framework-apk", package)
        manager, app, broker, parser = profiles[1:]
        for profile in profiles:
            self.assertLessEqual(len(profile["service_grants"]), 40)
        for service in ("role", "textservices"):
            target = f"u:object_r:{service}_service:s0"
            grants = [(p["uid"], rights) for p in profiles for rights, name in p["service_grants"] if name == target]
            self.assertEqual(grants, [(1001, 3), (10000, 2)])
        self.assertEqual(manager["args"][-1], "--screen")
        self.assertEqual(broker["args"], ["--capture"])
        self.assertEqual(set(broker["device_grants"]), {"pointer", "keyboard", "scanout"})
        self.assertFalse(any(profile.get("device_grants") for profile in profiles if profile != broker))
        tasks = "u:object_r:activity_task_service:s0"
        self.assertIn((2, tasks), app["service_grants"])
        self.assertIn((3, tasks), manager["service_grants"])
        self.assertFalse(any(t == tasks for p in (broker, parser) for _, t in p["service_grants"]))
        devices = "u:object_r:input_service:s0"
        self.assertIn((2, devices), app["service_grants"])
        self.assertIn((3, devices), manager["service_grants"])
        self.assertFalse(any(t == devices for p in (broker, parser) for _, t in p["service_grants"]))
        ime = "u:object_r:input_method_service:s0"
        self.assertIn((2, ime), app["service_grants"])
        self.assertIn((3, ime), manager["service_grants"])
        self.assertFalse(any(t == ime for p in (broker, parser) for _, t in p["service_grants"]))
        target = "u:object_r:bndroid_preview_service:s0"
        self.assertIn((3, target), broker["service_grants"])
        self.assertIn((2, target), manager["service_grants"])
        self.assertFalse(any(t == target for p in (app, parser) for _, t in p["service_grants"]))
        package.pop("screen")
        profiles = builder.service_profiles("framework-apk", package)
        self.assertEqual(profiles[3]["args"], ["--activity"])
        self.assertFalse(any(p.get("device_grants") for p in profiles))
        self.assertFalse(any(t in (ime, tasks, devices) for p in profiles for _, t in p["service_grants"]))

    def test_split_permissions_follow_factory_flags_in_platform_order(self):
        def rule(name, other, flag=""):
            attr = f' featureFlag="{flag}"' if flag else ""
            return (f'<split-permission name="{name}"{attr} targetSdk="36">'
                    f'<new-permission name="{other}"/></split-permission>')

        def parcel(*rules, **defaults):
            return split_permissions("<permissions>" + "".join(rules) + "</permissions>", defaults)

        first = rule("one", "two")
        onward = rule("two", "three", "sensors")
        inverse = rule("three", "four", "!sensors")
        missing = rule("one", "local", "!unknown")
        self.assertEqual(parcel(first, onward, inverse, missing, sensors=True),
                         parcel(first, rule("two", "three")))
        self.assertEqual(parcel(first, onward, inverse, missing, sensors=False),
                         parcel(first, rule("three", "four")))
        self.assertEqual(parcel(first, onward, inverse, missing), parcel(first))

    def test_platform_split_permissions_preserve_utf16_padding_and_target(self):
        xml = """<permissions>
          <split-permission name="a"><new-permission name="bc"/></split-permission>
          <split-permission name="d" featureFlag="optional"><new-permission name="e"/></split-permission>
          <split-permission name="f" targetSdk="29"><new-permission name="g"/></split-permission>
        </permissions>"""
        first = struct.pack("<iii", 2, 1, 1) + b"a\0\0\0" + struct.pack("<ii", 1, 2)
        first += b"b\0c\0\0\0\0\0" + struct.pack("<i", 10001)
        second = struct.pack("<ii", 1, 1) + b"f\0\0\0" + struct.pack("<ii", 1, 1)
        self.assertEqual(split_permissions(xml), first + second + b"g\0\0\0" + struct.pack("<i", 29))
        for bad in ("<permissions/>", xml.replace("29", "-1"), xml.replace('name="bc"', 'name="b c"')):
            with self.assertRaises(ValueError):
                split_permissions(bad)

    @patch("android_framework_inputs.activitythread_inputs_complete", return_value=True)
    def test_apk_inputs_must_share_the_service_source(self, _):
        receipt = dict(services=dict(source_image_sha256="a"),
                       apk=dict(inputs=list(APK_INPUTS), source_image_sha256="a",
                                aconfig=dict(containers=27, flags=2722, samples=45,
                                             files_sha256="a" * 64, sample_sha256="b" * 64)),
                       files={path: dict(source_image_sha256="a") for path in APK_INPUTS})
        self.assertFalse(apk_inputs_complete(receipt))
        receipt["dependencies"] = {path: [] for path in APK_JNI_ENTRYPOINTS}
        self.assertTrue(apk_inputs_complete(receipt))
        self.assertFalse(apk_inputs_complete(receipt, mapped=True))
        old = dict(receipt, apk=dict(receipt["apk"]))
        del old["apk"]["aconfig"]
        self.assertFalse(apk_inputs_complete(old))
        network = "/apex/com.android.tethering/lib64/libframework-connectivity-jni.so"
        receipt["dependencies"].pop(network)
        self.assertFalse(apk_inputs_complete(receipt))
        receipt["dependencies"][network] = []
        receipt["dependencies"][APK_JNI_ENTRYPOINTS[0]].append("/missing.so")
        self.assertFalse(apk_inputs_complete(receipt))
        receipt["dependencies"][APK_JNI_ENTRYPOINTS[0]].clear()
        receipt["files"][APK_INPUTS[0]]["source_image_sha256"] = "b"
        self.assertFalse(apk_inputs_complete(receipt))
        del receipt["files"][APK_INPUTS[0]]
        self.assertFalse(apk_inputs_complete(receipt))
