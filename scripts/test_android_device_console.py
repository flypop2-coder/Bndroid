"""A running device can admit trusted local packages without resetting apps."""
from contextlib import redirect_stdout, redirect_stderr
import io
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
        device = Device(child, self.sdk, {}, "BndroidExample", 5586)
        with mock.patch("android_avd.subprocess.run") as call:
            call.return_value.stdout = b"BndroidExample\n"
            device.shell("content", "call")
            self.assertEqual([subprocess.DEVNULL]*2, [x.kwargs["stdin"] for x in call.call_args_list])
            device.call("shell", "-T", "content", "write", data=b"payload", binary=True)
            self.assertEqual(call.call_args.kwargs["input"], b"payload")
            self.assertIsNone(call.call_args.kwargs["stdin"])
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
        info = (["cert"], "package: name='org.test1' versionCode='1'\n")
        self.device.shell.side_effect = ["package:android", "package:/data/app/1/base.apk"]
        self.device.call.return_value = "Success"
        with mock.patch("android_device_apps.signed", return_value=info), \
                mock.patch.object(console, "launch") as open_app:
            console.handle(shlex.quote(str(self.files[1])))
            open_app.assert_called_once_with(console.apps[1])
            self.assertFalse(console.apps[1].paths[0].exists())
            self.assertEqual(console.remaining, SESSION_BYTES - 8)
            with self.assertRaises(ValueError):
                console.handle(str(self.files[1]))
            self.assertEqual(self.device.call.call_count, 1)
            console.handle("open 1")
            open_app.assert_called_with(console.apps[0])
            with self.assertRaises(ValueError):
                console.handle("open 3")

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
