import argparse
import hashlib
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import unittest
from unittest import mock
import zlib

from android_avd import SDK, Device, avd_config, clean_environment, emulator_command, stop_owned
from android_device import import_files, validate_options, write_report
from android_device_apps import component, copy_single, install, metadata, Application
from android_device_ui import (capture_issues, center, foreground, key_position, landscape, locate, notification_prompt, start,
                               swipe_and_hold, tree, verify_png, wait_focus)


class AndroidDeviceTests(unittest.TestCase):
    @staticmethod
    def args(**values):
        flags = dict(android=True, demo=None, install=None, online=False, capture=False,
                     check_home=False, bndroid_keyboard=False,
                     component=None, apk=None, flow=None, settle=None, photo=None, picker_file=None)
        return argparse.Namespace(**{**flags, **values})

    def test_modes_are_disjoint(self):
        self.assertTrue(validate_options(self.args()))
        self.assertTrue(validate_options(self.args(android=False, demo="android")))
        self.assertTrue(validate_options(self.args(apk=Path("example.apk"), capture=True, settle=0)))
        self.assertFalse(validate_options(self.args(android=False, demo="notes")))
        for choices in (dict(android=False, install=["a"]), dict(android=False, online=True), dict(check_home=True),
                        dict(demo="pair"), dict(profile="work"), dict(flow=Path("automatic.json")),
                        dict(component="pkg.Main"), dict(temporary_contacts=True), dict(notifications=True),
                        dict(photo=["1"], picker_file=["2"]), dict(settle=0), dict(settle=float("nan"), capture=True),
                        dict(settle=61, capture=True), dict(review=[])):
            with self.subTest(choices=choices), self.assertRaises(ValueError):
                validate_options(self.args(**choices))

    def test_rotation_is_opt_in_on_the_sdk_device(self):
        self.assertTrue(validate_options(self.args(landscape=True, capture=True)))
        self.assertTrue(validate_options(self.args(landscape=True, apk=Path("app.apk"))))
        for choices in (dict(android=False), dict(demo="phone"), dict(capture=True, check_home=True)):
            with self.assertRaises(ValueError):
                validate_options(self.args(landscape=True, **choices))

    def test_rotation_needs_a_confirmed_sensor_and_unlocked_orientation(self):
        device = mock.Mock()
        device.call.side_effect = ["OK", "acceleration = 9.8:0:0\r\nOK"]
        device.shell.return_value = "free"
        landscape(device)
        device.call.assert_any_call("emu", "sensor", "set", "acceleration", "9.8:0:0")
        device.shell.assert_any_call("wm", "user-rotation", "free")
        device.call.side_effect = ["KO"]
        with self.assertRaises(ValueError):
            landscape(device)
        device.call.side_effect = ["OK"] + ["acceleration = 0:9.8:0\nOK"]*20
        with mock.patch("android_device_ui.time.sleep"), self.assertRaises(ValueError):
            landscape(device)

    def test_landscape_nodes_keep_their_window_rotation(self):
        device = mock.Mock()
        device.shell.side_effect = lambda *args, **options: "UI hierarchy dumped to: " + args[-1]
        for rotation in ("1", "3"):
            device.call.return_value = ('<hierarchy rotation="' + rotation +
                '"><node bounds="[1350,125][1512,195]" rotation="0"/></hierarchy>').encode()
            self.assertEqual(center(tree(device)[0]), (1431, 160))
            with self.assertRaises(ValueError):
                center(dict(bounds="[0,0][480,900]", rotation=rotation))
        device.call.return_value = b'<hierarchy rotation="47"/>'
        with self.assertRaises(ValueError):
            tree(device)
        self.assertEqual(key_position(360, 1538, True), (800, 635))
        self.assertEqual(key_position(360, 1538, False), (360, 1490))

    def test_all_writable_device_paths_are_disposable(self):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            sdk = SDK(Path("/sdk"), Path("/sdk/image"))
            name = "Bndroid0123456789abcdef"
            avd_config(folder, name, sdk.image)
            ini = (folder / (name+".ini")).read_text()
            self.assertIn("path="+str(folder / (name+".avd")), ini)
            config = (folder / (name+".avd/config.ini")).read_text()
            self.assertIn("image.sysdir.1=/sdk/image/", config)
            self.assertIn("hw.lcd.height=1600", config)
            self.assertNotIn("sdcard.path=", config)
            self.assertNotIn("snapshot.path=", config)
            with self.assertRaises(ValueError):
                avd_config(folder, "../other", sdk.image)
            args = emulator_command(sdk, name, 5584, "ko-KR", True, False)
            self.assertEqual(args[-3:], ["-qemu", "-net", "none"])
            for option in ("-read-only", "-no-window", "-no-audio", "-no-cache", "-no-metrics", "-no-snapshot"):
                self.assertIn(option, args)
            visible = emulator_command(sdk, name, 5586, "en-US", False, True)
            self.assertNotIn("-no-window", visible)
            self.assertNotIn("-net", visible)
            self.assertIn("-read-only", visible)

    def test_locale_is_changed_on_the_owned_device(self):
        sdk = SDK(Path("/sdk"), Path("/sdk/image"))
        self.assertNotIn("-change-locale", emulator_command(sdk, "temp", 5584, "zh-CN", True, False))
        device = Device(mock.Mock(), sdk, {}, "temp", 5584)
        device.shell = mock.Mock(side_effect=["en-US", "zh-Hans-CN\nko-KR", "", "zh-Hans-CN"])
        device.language("zh-CN")
        device.shell.assert_any_call("cmd", "locale", "set-device-locale", "zh-Hans-CN")
        device.shell = mock.Mock(side_effect=["en-US", "zh-Hans-CN\nko-KR"])
        with self.assertRaises(ValueError):
            device.language("ja-JP")

    def test_adb_identity_must_match_every_time(self):
        process = mock.Mock()
        process.poll.return_value = None
        sdk = SDK(Path("/sdk"), Path("/sdk/image"))
        device = Device(process, sdk, {}, "Bndroid1", 5584)
        with mock.patch("subprocess.run") as run:
            def result(data):
                return subprocess.CompletedProcess([], 0, stdout=data)
            run.side_effect = [result(b"Bndroid1\nOK\n"), result(b"36\n"), result(b"personal_avd\nOK\n")]
            self.assertEqual(device.shell("getprop", "ro.build.version.sdk"), "36")
            with self.assertRaises(ValueError):
                device.shell("input", "keyevent", "HOME")
            self.assertEqual(run.call_count, 3)
            for record in run.call_args_list:
                self.assertEqual(record.args[0][:3], [sdk.adb, "-s", "emulator-5584"])
            self.assertEqual(run.call_args.args[0][3:], ["emu", "avd", "name"])
            process.poll.return_value = 1
            with self.assertRaises(ValueError):
                device.call("install", "/tmp/app")
            self.assertEqual(run.call_count, 3)

    def test_environment_and_cleanup_never_target_other_processes(self):
        with mock.patch.dict(os.environ, {"ANDROID_SERIAL": "phone", "ANDROID_AVD_HOME": "private",
                                          "ANDROID_ADB_SERVER_PORT": "6601", "ADB_SERVER_SOCKET": "tcp:host:9",
                                          "BNDROID_APK_NOTIFICATIONS": "1", "PATH": "/somewhere"}, clear=True):
            self.assertEqual(clean_environment(), {"PATH": "/somewhere"})
        proc = mock.Mock()
        proc.poll.return_value = None
        proc.wait.side_effect = [subprocess.TimeoutExpired("emulator", 18), 1]
        stop_owned(proc)
        proc.terminate.assert_called_once()
        proc.kill.assert_called_once()
        self.assertEqual(proc.wait.call_count, 2)
        proc.reset_mock()
        proc.poll.return_value = 0
        stop_owned(proc)
        proc.terminate.assert_not_called()

    def test_apk_and_component_identities_are_syntax_checked(self):
        valid = "package: name='org.trial.notes' versionCode='12' versionName='1.0'\n"
        self.assertEqual(metadata(valid + "launchable-activity: name='.Activity$Page' label='Try'"),
                         ("org.trial.notes", "12", "org.trial.notes.Activity$Page"))
        self.assertEqual(metadata(valid)[-1], "")
        for bad in (valid*2, valid.replace("org.trial", "x' + '"), valid.strip() + " split='config.en'",
                    valid.replace("org.trial", "../test"), valid.replace("org.", "app;"), "badging"):
            with self.assertRaises(ValueError):
                metadata(bad)
        for bad in ("one", "../b", "zz.Main;echo", "b.ax\n", "org/test.Activity"):
            with self.assertRaises(ValueError):
                component(bad, "org.test")

    def test_single_apk_is_installed_from_the_verified_snapshot(self):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            local = folder / "user.apk"
            local.write_bytes(b"input")
            target = folder / "base.apk"
            link = folder / "redirect.apk"
            link.symlink_to(local)
            with self.assertRaises(OSError):
                copy_single(link, target, 128)
            with self.assertRaises(ValueError):
                copy_single(local, target, 2)
            digest = copy_single(local, target, 128)
            local.write_bytes(b"changed")
            self.assertEqual(target.read_bytes(), b"input")
            self.assertEqual(digest, hashlib.sha256(b"input").hexdigest())
            device = mock.Mock()
            device.shell.return_value = "package:org.test"
            app = Application("org.test", "1", digest, [], (target,))
            with self.assertRaises(ValueError):
                install(device, [app])
            device.call.assert_not_called()
            device.shell.side_effect = ["package:android", "package:/data/app/base.apk"]
            device.call.return_value = "Success"
            with mock.patch("builtins.print"):
                install(device, [app])
            device.call.assert_called_once_with("install", "--no-incremental", "--user", "0", target, timeout=300)

    def test_file_copy_paths_are_new_and_numbered(self):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            text = folder / "some paper.txt"
            text.write_bytes("日本語".encode())
            result = import_files(folder, None, [text])
            self.assertEqual(result[0][1], "/sdcard/Download/Bndroid/Item_01.txt")
            self.assertEqual(result[0][0].read_bytes(), text.read_bytes())
            self.assertNotIn("some paper", str(result))
            with self.assertRaises(ValueError):
                import_files(folder, [text], None)

    def test_current_focus_is_not_a_background_activity(self):
        name = "org.example.notes"
        expected = (name, name + ".NoteActivity")
        self.assertEqual(foreground("  mCurrentFocus=Window{ab1234 u0 org.example.notes/.NoteActivity}"), expected)
        self.assertEqual(foreground("mCurrentFocus=Window{abc u0 org.example.notes/org.example.notes.NoteActivity}"), expected)
        self.assertIsNone(foreground("  mFocusedApp=ActivityRecord{ab1234 u0 org.example.notes/.NoteActivity}"))
        self.assertIsNone(foreground("  mCurrentFocus=Window{ab1234 u10 org.example.notes/.NoteActivity}"))
        self.assertIsNone(foreground("  mCurrentFocus=Window{ab1234 u0 NotificationShade}"))
        target = {"package": name, "resource-id": name + ":id/save", "enabled": "true", "bounds": "[4,12][80,72]"}
        self.assertEqual(center(locate([target], name, resource="save", active=True)), (42, 42))
        with self.assertRaises(ValueError):
            locate([target, target], name, resource="save")
        with self.assertRaises(ValueError):
            locate([dict(target, enabled="false")], name, resource="save", active=True)
        with self.assertRaises(ValueError):
            center({"bounds": "[500,22][900,400]"})

    def test_only_the_system_prompt_for_the_built_in_editor_is_recognized(self):
        controller = "com.google.android.permissioncontroller"
        base = "com.android.permissioncontroller:id/"
        prompt = {"package": controller, "resource-id": base+"permission_message", "text": "Allow Notes to notify?"}
        allow = {"package": controller, "resource-id": base+"permission_allow_button",
                 "enabled": "true", "bounds": "[100,821][600,903]"}
        self.assertEqual(notification_prompt([prompt, allow], controller, "Notes"), (350, 862))
        for rows in ([prompt], [prompt, allow, allow], [dict(prompt, text="different"), allow],
                     [prompt, dict(allow, enabled="false")], [prompt, dict(allow, package="com.example.permission")],
                     [prompt, {**allow, "resource-id": "com.example:id/permission_allow_button"}]):
            with self.assertRaises(ValueError):
                notification_prompt(rows, controller, "Notes")

    def test_timed_out_tree_uses_a_new_snapshot_path(self):
        device = mock.Mock()
        seen = []
        def dump(*args, **kwargs):
            if args[0] == "rm":
                return ""
            seen.append(args[-1])
            if len(seen) == 1:
                raise subprocess.TimeoutExpired("uiautomator", 22)
            return "UI hierarchy dumped to: " + args[-1]
        device.shell.side_effect = dump
        device.call.return_value = b'<hierarchy rotation="0"><node text="latest"/></hierarchy>'
        with mock.patch("android_device_ui.time.sleep"):
            self.assertEqual(tree(device)[0]["text"], "latest")
        self.assertEqual(len(set(seen)), 2)
        device.call.assert_called_once_with("exec-out", "cat", seen[-1], binary=True)

    def test_a_failed_tree_dump_cannot_return_a_stale_file(self):
        device = mock.Mock()
        device.shell.side_effect = ["", "no root", "", "no root", "", "no root"]
        with mock.patch("android_device_ui.time.sleep"), self.assertRaises(ValueError):
            tree(device)
        device.call.assert_not_called()
        self.assertEqual(device.shell.call_count, 6)

    def test_hold_before_lifting_the_finger(self):
        device = mock.Mock()
        swipe_and_hold(device)
        args = device.call.call_args.args
        self.assertEqual(args[0], "shell")
        self.assertIn("DOWN 360 1592", args[1])
        self.assertIn("MOVE 360 881 && sleep 0.75", args[1])
        self.assertTrue(args[1].endswith("UP 360 880"))

    def test_an_interactive_permission_dialog_does_not_end_the_guest(self):
        device = mock.Mock()
        device.shell.return_value = "Status: ok"
        with mock.patch("android_device_ui.wait_focus") as check:
            start(device, "org.test", "org.test.Activity", verify=False)
            check.assert_not_called()
            start(device, "org.test", "org.test.Activity")
            check.assert_called_once_with(device, "org.test")
        device.shell.return_value = "Error: cannot start"
        with self.assertRaises(ValueError):
            start(device, "org.test", "org.test.Activity", verify=False)

    def test_drop_multiple_installers_also_accepts_an_unquoted_path_with_spaces(self):
        from android_demo import apk_selection
        with tempfile.TemporaryDirectory() as work:
            first = Path(work) / "Example App.apk"
            first.write_bytes(b"a")
            other = Path(work) / "分账"
            other.mkdir()
            (other / "base.apk").write_bytes(b"b")
            self.assertEqual(apk_selection(" "), [])
            self.assertEqual(apk_selection(str(first)), [first.resolve()])
            self.assertEqual(apk_selection(f"'{first}' {other} "), [first.resolve(), other.resolve()])
            with self.assertRaises(ValueError):
                apk_selection(f"'{first}' 'other.md'")

    def test_permission_dialog_is_reported_without_tapping(self):
        device = mock.Mock()
        report = dict(checks=["installed"], target="org.example.app")
        active = ("com.google.android.permissioncontroller", "android.permission.GrantPermissionsActivity")
        with mock.patch("android_device_ui.current", return_value=active), \
                mock.patch("android_device_ui.time.sleep"), mock.patch("android_device_ui.screen") as stop:
            with self.assertRaisesRegex(ValueError, "--capture"), capture_issues(device, "dir", report):
                wait_focus(device, "org.example.app")
            stop.assert_called_once_with(device, "dir", report, "stopped", active[0])
        self.assertEqual(report["failure"]["kind"], "permission-dialog")
        self.assertEqual(report["failure"]["after"], "installed")
        device.shell.assert_not_called()

    def test_never_capture_an_unrelated_app_on_error(self):
        report = dict(checks=[], target="org.actual")
        with mock.patch("android_device_ui.current", return_value=("org.other", "org.other.Home")), \
                mock.patch("android_device_ui.screen") as stop:
            with self.assertRaises(ValueError), capture_issues(mock.Mock(), "dir", report):
                raise ValueError("private file")
            stop.assert_not_called()
        self.assertNotIn("private", str(report))
        self.assertNotIn("org.other", str(report))

    def test_report_contains_no_staging_paths(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            app = Application("org.test", "1", "a"*64, [], (root / "source.apk",))
            report = dict(status="ok", apps=[app.receipt()], screens={}, locale="zh-CN",
                          checks=["<tags>"], target="org.test", runtime="android-sdk")
            write_report(root, report)
            html = (root / "index.html").read_text()
            self.assertIn("&lt;tags&gt;", html)
            self.assertNotIn(work, html)
            self.assertNotIn(work, (root / "session.json").read_text())

    def test_screencap_is_complete_at_the_configured_size(self):
        def chunk(key, payload):
            return (struct.pack(">I", len(payload)) + key + payload
                    + struct.pack(">I", zlib.crc32(key + payload)))
        def png(w, pixels, h=1600):
            header = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
            return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(pixels))
                    + chunk(b"IEND", b""))
        raw = bytes(2161*1600)
        valid = png(720, raw)
        self.assertEqual(verify_png(valid), hashlib.sha256(valid).hexdigest())
        wide = png(1600, bytes(4801*720), 720)
        self.assertEqual(verify_png(wide), hashlib.sha256(wide).hexdigest())
        with self.assertRaises(ValueError):
            verify_png(png(1600, bytes(4801) + b"\x05" + bytes(4801*719-1), 720))
        for bad in (valid[:-1], valid + b".", valid[:25] + b"!" + valid[26:], png(721, raw), png(720, raw[:-1])):
            with self.assertRaises(ValueError):
                verify_png(bad)


if __name__ == "__main__":
    unittest.main()
