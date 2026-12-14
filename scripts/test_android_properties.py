import os
from pathlib import Path
import struct
import unittest
from unittest.mock import patch

from android_properties import (SUPPORTED_LOCALES, compile_area, encode_properties,
                                runtime_properties, session_locale, session_timezone)
from android_rust import boot

SOURCE = {"package_properties": "AndroidVersion.ApiLevel=36.1\nPkg.Revision=3\n"}
BOOT_PROPERTIES = {"ro.product.name": "bndroid", "ro.product.cpu.abilist": "arm64-v8a",
                   "ro.product.cpu.abilist32": "", "ro.product.cpu.abilist64": "arm64-v8a"}


class PropertyEncodingTests(unittest.TestCase):
    def test_session_selects_only_guest_time_zones_and_supported_locales(self):
        zones = b"UTC".ljust(52, b"\0") + b"Asia/Shanghai".ljust(52, b"\0")
        data = b"tzdata2025b\0" + struct.pack(">III", 24, 128, 128) + zones
        with patch.object(Path, "resolve", return_value=Path("/etc/zoneinfo/Asia/Shanghai")):
            self.assertEqual(session_timezone(data), "Asia/Shanghai")
            self.assertEqual(session_timezone(data, "UTC"), "UTC")
        with patch.object(Path, "resolve", side_effect=OSError):
            self.assertEqual(session_timezone(data), "UTC")
        for zone in ("Nowhere", "../UTC", "UTC\n", "Asia/Fake"):
            with self.assertRaises(ValueError):
                session_timezone(data, zone)
        with self.assertRaises(ValueError):
            session_timezone(data[:-1])
        self.assertEqual(tuple(boot("locales")), SUPPORTED_LOCALES)
        for tag in SUPPORTED_LOCALES:
            with patch.dict(os.environ, BNDROID_ANDROID_LOCALE=tag):
                self.assertEqual(session_locale(), tag)
                with patch.dict(os.environ, BNDROID_ANDROID_TIMEZONE="Asia/Shanghai",
                                BNDROID_APK_ACTIVITY="1", BNDROID_APK_SCREEN="capture"):
                    actual, payload = compile_area(SOURCE, "apk", data)
                    self.assertEqual(actual["persist.sys.timezone"], "Asia/Shanghai")
                    self.assertEqual(actual["persist.sys.locale"], tag)
                    self.assertEqual(actual["dalvik.vm.heapsize"], "40m")
                    self.assertEqual(actual["debug.choreographer.vsync"], "false")
                    self.assertEqual(payload, encode_properties(actual, [k for k in actual if not k.startswith("ro.")]))
        with patch.dict(os.environ, BNDROID_ANDROID_LOCALE="xx-X"):
            with self.assertRaises(ValueError):
                session_locale()

    def test_service_profiles_only_publish_their_own_readiness_keys(self):
        client, app = "bndroid.runtime.client_ready", "bndroid.application.ready"
        for mode in (None, "identities", "services", "client", "bridge", "activitythread"):
            values, data = compile_area(SOURCE, mode)
            self.assertEqual("servicemanager.ready" in values, mode is not None)
            self.assertEqual(client in values, mode in ("client", "bridge"))
            self.assertEqual(app in values, mode == "activitythread")
            self.assertNotIn("persist.sys.locale", values)
            self.assertEqual(len(data), 128 * 1024)
        with self.assertRaises(ValueError):
            compile_area(SOURCE, "apk", b"invalid")
        with self.assertRaises(ValueError):
            compile_area(SOURCE, None, b"invalid")

    def test_mutable_keys_require_explicit_native_publication_and_start_empty(self):
        values = {**BOOT_PROPERTIES, "ro.property_service.version": "2", "servicemanager.ready": ""}
        with self.assertRaises(ValueError):
            encode_properties(values)
        area = encode_properties(values, mutable=("servicemanager.ready",))
        self.assertIn(b"servicemanager.ready\0", area)
        self.assertNotIn(b"true", area)
    def test_framework_version_requires_the_frozen_source(self):
        props = runtime_properties({"package_properties": "AndroidVersion.ApiLevel=36.1\nPkg.Revision=3\n"})
        self.assertEqual(len(props), 13)
        self.assertEqual(props["ro.build.version.sdk_full"], "36.1")
        self.assertEqual(props["ro.build.version.all_codenames"], "REL")
        self.assertEqual(props["ro.product.name"], "bndroid")
        self.assertEqual(len(encode_properties(props)), 128 * 1024)
        for version in ("", "35", "36", "37.1"):
            with self.assertRaises(ValueError):
                runtime_properties({"package_properties": "AndroidVersion.ApiLevel=" + version})

    def test_boot_image_is_deterministic_and_bounded(self):
        encoded = encode_properties(BOOT_PROPERTIES)
        self.assertEqual(encoded, encode_properties(dict(reversed(list(BOOT_PROPERTIES.items())))))
        self.assertEqual(len(encoded), 128 * 1024)

    def test_mutable_names_ambiguous_names_and_unrepresentable_values_are_rejected(self):
        for name, value in (("persist.example", "1"), ("ro..example", "1"), ("ro.x/escape", "1"),
                            ("ro.example", "a\0b"), ("ro.example", "a" * 92),
                            ("ro.example", "界" * 31)):
            with self.assertRaises(ValueError):
                encode_properties({name: value})
        with self.assertRaisesRegex(ValueError, "exceeds 128 KiB"):
            encode_properties({"ro." + "a" * (128 * 1024): "value"})


if __name__ == "__main__":
    unittest.main()
