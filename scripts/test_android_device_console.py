"""A running device can admit trusted local packages without resetting apps."""
from contextlib import redirect_stdout, redirect_stderr
import io
import json
from pathlib import Path
import shlex
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest import mock

from android_avd import Device, SDK
from android_device_apps import Application, MAX_PACKAGES, SESSION_BYTES, install, prepare
from android_device_console import Console, interactive, wait_for_close
from android_paths import apk_selection
from test_support_sdk import fixture_sdk
import zipfile


class InteractiveInstall(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.output = io.StringIO()
        for ctx in (redirect_stdout(self.output), redirect_stderr(self.output)):
            ctx.__enter__()
            self.addCleanup(ctx.__exit__, None, None, None)
        self.device = mock.Mock()
        self.sdk = SDK(self.root, self.root)
        self.files = [self.root / (name + ".apk") for name in ("a space", "a ' quote ;& $()")]
        for f in self.files:
            f.write_bytes(b"test")
        self.apps = [Application("org.test"+str(i), "1", "1"*64, ["a"*64], (f,))
                     for i, f in enumerate(self.files)]

    def test_foreground_tty_only_and_no_tty_is_forwarded_to_adb(self):
        self.assertFalse(interactive(io.StringIO("apps\n")))
        child = self.device.process
        child.poll.return_value = None
        child.stdin = io.BytesIO()
        child.stdout = io.BytesIO(b'{"code":0,"out":0,"err":0}\n'*2)
        device = Device(child)
        device.shell("content", "call", "--arg", "two words")
        device.call("shell", "-T", "content", "write", data=b"payload", binary=True)
        first, second, body = child.stdin.getvalue().split(b"\n")
        self.assertEqual(json.loads(first), {"args": ["shell", "content call --arg 'two words'"],
                                             "timeout": 12, "bytes": 0})
        self.assertEqual(json.loads(second)["bytes"], 7)
        self.assertEqual(body, b"payload")
        with self.assertRaises(ValueError):
            device.call("shell", data=b"payload", source=io.BytesIO())
        child.poll.return_value = child.wait.return_value = 0
        with mock.patch("android_device_console.sys.stdin", new=io.StringIO(str(self.files[0]))), \
                mock.patch("android_device_console.select.select") as select:
            wait_for_close(device, self.sdk, "zh-CN", [])
            select.assert_not_called()

    def test_new_batch_preflights_every_identifier_before_install(self):
        self.device.shell.return_value = "package:android\npackage:org.test1"
        with self.assertRaises(ValueError):
            install(self.device, self.apps)
        self.device.call.assert_not_called()
        with self.assertRaises(ValueError):
            prepare(self.files, self.root, self.sdk.tools, "ko-KR", existing=["org.example"]*(MAX_PACKAGES-1))
        with self.assertRaises(ValueError):
            prepare(self.files, self.root, self.sdk.tools, "ko-KR", remaining=3)

    def test_keep_an_earlier_success_even_when_android_refuses_a_companion(self):
        console = Console(self.device, self.sdk, "en-US", [])
        self.device.shell.side_effect = ["package:android", "package:/data/app/0/base.apk"]
        self.device.call.side_effect = ["Success", "Failure"]
        with self.assertRaises(ValueError):
            install(self.device, self.apps, installed=console.record)
        self.assertEqual(console.apps, self.apps[:1])
        self.assertEqual(console.remaining, SESSION_BYTES - 4)

    def test_multiple_drops_do_not_replenish_the_install_budget_or_retain_copies(self):
        console = Console(self.device, self.sdk, "ja-JP", self.apps[:1])
        line = shlex.join([str(f) for f in self.files])
        self.assertEqual(apk_selection(line), [p.resolve() for p in self.files])
        link = self.root / "link"
        folder = self.root / "splits"
        folder.mkdir()
        (folder / "base.apk").write_bytes(b"test")
        link.symlink_to(folder)
        with self.assertRaises(ValueError):
            apk_selection(str(link))
        with zipfile.ZipFile(self.files[1], "w") as archive:
            archive.writestr("AndroidManifest.xml", "test")
        info = "package: name='org.test1' versionCode='1'\n"
        self.device.shell.side_effect = ["package:android", "package:/data/app/1/base.apk"]
        self.device.call.return_value = "Success"
        with fixture_sdk(info), \
                mock.patch.object(console, "launch") as open_app:
            console.handle(shlex.quote(str(self.files[1])))
            open_app.assert_called_once_with(console.apps[1])
            self.assertFalse(console.apps[1].paths[0].exists())
            self.assertEqual(console.remaining, SESSION_BYTES - 4 - self.files[1].stat().st_size)
            with self.assertRaises(ValueError):
                console.handle(str(self.files[1]))
            self.assertEqual(self.device.call.call_count, 1)
            console.handle("open 1")
            open_app.assert_called_with(console.apps[0])
            with self.assertRaises(ValueError):
                console.handle("open 3")

    def test_sending_inputs_to_an_installed_app_never_reuses_a_local_copy(self):
        console = Console(self.device, self.sdk, "ja-JP", self.apps)
        path = self.root / "important file.txt"
        payloads = []
        def opened(device, request, target, capture, settle, folder, report):
            self.assertEqual(target, "org.test0")
            self.assertFalse(capture)
            self.assertEqual(report["checks"], [])
            self.assertNotIn(str(self.root), request.config.decode())
            payloads.append((request.staged, request.staged.read_bytes()))
        with mock.patch("android_device_console.dispatch", side_effect=opened):
            for value in (b"first", b"second"):
                path.write_bytes(value)
                console.handle("file 1 " + shlex.quote(str(path)))
                self.assertFalse(payloads[-1][0].exists())
        self.assertEqual([p for _, p in payloads], [b"first", b"second"])
        self.assertNotEqual(payloads[0][0], payloads[1][0])
        self.assertNotIn("important file", self.output.getvalue())
        self.assertEqual(console.inputs, 2)
        self.assertEqual(console.free_bytes, 2*1024**3-11)

    def test_command_receivers_are_session_bound_and_private(self):
        import json
        console = Console(self.device, self.sdk, "en-US", self.apps)
        with mock.patch("android_device_console.dispatch") as opened:
            for command in ("send 0 你好 Hello 世界", "view 1 https://example.org/app?id=2",
                            "search 2 abc def"):
                console.handle(command)
                method, target, value = command.split(" ", 2)
                config = json.loads(opened.call_args.args[1].config)
                self.assertEqual((config["kind"], config["value"]), (method, value))
                self.assertEqual(config["package"], ["org.bndroid.notes", "org.test0", "org.test1"][int(target)])
                self.assertNotIn(value, self.output.getvalue())
            for bad in ("send 3 other", "send 0", "view 0 content://provider/item", "view 2 file:///path",
                        "file 2 /no/such/path", "search -1 bad", "send 1 a\0b"):
                with self.assertRaises((ValueError, OSError)):
                    console.handle(bad)
            self.assertEqual(opened.call_count, 3)
        self.device.shell.assert_not_called()

    def test_initial_and_failed_transfers_count_toward_temporary_disk_budget(self):
        from android_device_transfer import MAX_REQUESTS, MAX_SESSION_INPUT
        initial = mock.Mock(facts={"size": MAX_SESSION_INPUT-3})
        console = Console(self.device, self.sdk, "ko-KR", self.apps, initial)
        self.assertEqual(console.inputs, 1)
        path = self.root / "sample.txt"
        with mock.patch("android_device_console.dispatch", side_effect=ValueError("failed")) as opened:
            path.write_bytes(b"abc")
            with self.assertRaisesRegex(ValueError, "failed"):
                console.handle("file 0 " + str(path))
            for target in (0, 1):
                with self.assertRaises(ValueError):
                    console.handle(f"file {target} " + str(path))
            self.assertEqual((console.inputs, console.free_bytes), (2, 0))
            console.inputs = MAX_REQUESTS
            with self.assertRaises(ValueError):
                console.handle("send 1 ok")
            self.assertEqual(opened.call_count, 1)

    def test_valid_commands_do_not_become_remote_shell_text(self):
        console = Console(self.device, self.sdk, "zh-CN", self.apps)
        console.handle("apps")
        self.assertIn("org.test1", self.output.getvalue())
        self.assertNotIn(str(self.root), self.output.getvalue())
        with mock.patch("android_device_console.landscape") as rotate:
            console.handle("wide")
            console.handle("tall")
            self.assertEqual(rotate.call_args_list, [mock.call(self.device, True), mock.call(self.device, False)])
        with self.assertRaises(ValueError):
            console.handle("home && echo test")
        self.device.shell.assert_not_called()
        console.handle("home")
        self.device.shell.assert_called_once_with("input", "keyevent", "KEYCODE_HOME")


if __name__ == "__main__":
    unittest.main()
