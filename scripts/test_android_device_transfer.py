import argparse
import hashlib
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest import mock

from android_device import validate_options
from android_device_apps import NOTES
from android_device_transfer import destination, enable_export, install_request, prepare_request, receive, receipt_from
from android_share import MAX_BYTES


class DeviceTransfer(unittest.TestCase):
    def test_each_request_has_a_single_explicit_target(self):
        opts = dict(android=True, demo=None, apk=None, capture=False, check_home=False, photo=None,
                    picker_file=None, component=None, settle=None, flow=None, online=False)
        def validate(**fields):
            return validate_options(argparse.Namespace(**{**opts, **fields}))
        self.assertTrue(validate(open_file=Path("a.txt")))
        self.assertTrue(validate(share_text="こんにちは", share_out=Path("folder")))
        self.assertTrue(validate(apk=Path("x.apk"), search="Bndroid"))
        for invalid in (dict(view="https://example.test"), dict(search="search"), dict(mime_type="image/png"),
                        dict(share_text="text", open_file=Path("file")), dict(check_home=True, capture=True,
                        share_text="text"), dict(share_out=Path("export"), capture=True),
                        dict(share_text="hi", apk="file.apk", flow="flow.json", capture=True)):
            with self.subTest(values=invalid), self.assertRaises(ValueError):
                validate(**invalid)

    def test_input_data_is_sent_to_the_private_provider_only(self):
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "private name.txt"
            path.write_text("Test\n中日韓 🔤\n")
            request = prepare_request(NOTES, open_file=path)
            self.assertEqual(request.expected, path.read_text())
            self.assertEqual(request.data, path.read_bytes())
            config = json.loads(request.config)
            self.assertEqual(config["name"], path.name)
            self.assertNotIn(str(path.parent), request.config.decode())
            self.assertNotIn("private", repr(request))
            self.assertNotIn("Test", repr(request))
            device = mock.Mock()
            device.call.return_value = b""
            device.shell.side_effect = [
                "Result: Bundle[{receipt=" + hashlib.sha256(b).hexdigest() + "}]"
                for b in (request.data, request.config)]
            install_request(device, request)
            self.assertEqual([c.kwargs["data"] for c in device.call.call_args_list],
                             [request.data, request.config])
            for call in device.call.call_args_list:
                self.assertNotIn("private", str(call.args))
                self.assertNotIn("Test", str(call.args))
                self.assertEqual(call.args[:2], ("shell", "-T"))
            device.shell.side_effect = ["Result: Bundle[{receipt=invalid}]"]
            with self.assertRaises(ValueError):
                install_request(device, request)

    def test_same_named_files_have_disjoint_immutable_uris_and_checked_launch_outcomes(self):
        from android_device_transfer import dispatch
        device = mock.Mock()
        device.call.return_value = b""
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "same name.txt"
            slots = set()
            for payload, outcome in [(b"note", "opened"), (b"other", "failed")]:
                path.write_bytes(payload)
                request = prepare_request(NOTES, open_file=path)
                device.shell.side_effect = ["Result: Bundle[{receipt=" + hashlib.sha256(b).hexdigest() + "}]"
                                            for b in (request.data, request.config)] + [
                    "Status: ok", "Result: Bundle[{receipt=pending}]", "Result: Bundle[{receipt="+outcome+"}]"]
                report = {"checks":[]}
                with mock.patch("android_device_transfer.time.sleep"):
                    if outcome == "opened":
                        dispatch(device, request, NOTES, False, None, None, report)
                        self.assertIn("delivered-request", report["checks"])
                    else:
                        with self.assertRaises(ValueError):
                            dispatch(device, request, NOTES, False, None, None, report)
                        self.assertNotIn("delivered-request", report["checks"])
                input_uri = device.call.call_args_list[-2].args[-1]
                config_uri = device.call.call_args_list[-1].args[-1]
                slot = input_uri.rsplit("/", 1)[1]
                self.assertRegex(slot, r"^[0-9a-f]{32}$")
                self.assertTrue(config_uri.endswith("/config/"+slot))
                self.assertEqual(device.shell.call_args_list[-3].args[-3:], ("--es", "slot", slot))
                self.assertNotIn(slot, repr(report))
                self.assertNotIn(path.name, repr(device.shell.call_args_list))
                slots.add(slot)
            self.assertEqual(len(slots), 2)

    def test_larger_files_stream_from_the_original_snapshot(self):
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "私人短片.mkv"
            with path.open("wb") as data:
                data.seek(8*1024**2)
                data.write(b"A")
            request = prepare_request("sample.viewer", open_file=path, work=path.parent)
            self.assertEqual(request.data, b"")
            self.assertEqual(request.facts["size"], 8*1024**2+1)
            self.assertEqual(request.facts["mime"], "video/x-matroska")
            self.assertEqual(request.facts["sha256"], hashlib.sha256(path.read_bytes()).hexdigest())
            self.assertNotIn(path.name, repr(request))
            self.assertNotIn(str(path.parent), repr(request))
            path.write_bytes(b"changed")
            def stream(*args, source=None, **kwargs):
                if source is not None:
                    source.seek(-1, 2)
                    self.assertEqual(source.read(), b"A")
                return b""
            device = mock.Mock()
            device.call.side_effect = stream
            device.shell.side_effect = ["Result: Bundle[{receipt=" + digest + "}]"
                                        for digest in (request.facts["sha256"], hashlib.sha256(request.config).hexdigest())]
            install_request(device, request)
            self.assertEqual(device.call.call_count, 2)
            self.assertTrue(device.call.call_args_list[0].kwargs["source"].closed)

    def test_stream_bound_and_links_checked_before_copy(self):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            path = folder / "clip.mp4"
            path.touch()
            linked = folder / "link.mp4"
            linked.symlink_to(path)
            for item, size in [(path, 0), (path, 1024**3+1), (linked, 32)]:
                with path.open("wb") as output:
                    output.truncate(size)
                with self.assertRaises(ValueError):
                    prepare_request("example.player", open_file=item, work=folder)
                self.assertFalse((folder/"selected-content.bin").exists())

    def test_link_text_and_search_never_pass_raw_arguments_to_adb(self):
        for options in (dict(view="file:///tmp/doc"), dict(view="content://private/a"),
                        dict(view="intent:foo"), dict(share_text="x", search="x")):
            with self.assertRaises(ValueError):
                prepare_request("org.example.reader", **options)
        with self.assertRaises(ValueError):
            prepare_request(NOTES, share_text="🔤"*1001)
        for name, content in (("view", "https://example.test/books?a=10&b=11"),
                              ("share_text", "Bndroid · 海湾 · 海辺 · 해변\n&$()"),
                              ("search", "a query")):
            value = prepare_request("org.example.reader", activity="org.example.reader.Page", **{name: content})
            self.assertNotIn(content, str(value.facts))
            self.assertEqual(content, json.loads(value.config)["value"])
            self.assertEqual(value.data, b"")

    def test_enable_requires_a_fresh_empty_outbox(self):
        device = mock.Mock()
        device.shell.side_effect = ["Result: Bundle[{receipt=enabled}]", "Result: Bundle[{receipt=saved}]"]
        with self.assertRaises(ValueError):
            enable_export(device)
        device.shell.side_effect = ["Result: Bundle[{receipt=empty}]\ncopy"]
        with self.assertRaises(ValueError):
            receipt_from(device, "poll")

    def test_output_is_a_private_new_file_and_only_acknowledged_after_publish(self):
        sample = "こんにちは 안녕하세요".encode()
        key = f"text-{len(sample)}-{hashlib.sha256(sample).hexdigest()}"
        device = mock.Mock()
        device.call.return_value = sample
        device.shell.return_value = "Result: Bundle[{receipt=saved}]"
        with tempfile.TemporaryDirectory() as work, destination(Path(work)) as target:
            with mock.patch("builtins.print"):
                path = receive(device, target, key)
            self.assertEqual(path.read_bytes(), sample)
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            self.assertEqual(path.parent, Path(work))
            self.assertRegex(path.name, r"^Bndroid-[a-f0-9]{20}\.txt$")
            self.assertEqual(device.shell.call_args.args[-1], key)
            device.shell.reset_mock()
            for broken in ("", key+"x", "text-0-"+"a"*64, f"stream-{MAX_BYTES+1}-"+"a"*64,
                           "text-2-"+"b"*64, key+")", "../../other"):
                with self.subTest(broken=broken), self.assertRaises(ValueError):
                    receive(device, target, broken)
            self.assertEqual(len(os.listdir(work)), 1)
            device.shell.assert_not_called()

    def test_image_types_come_from_the_content_and_lost_ack_is_not_a_second_export(self):
        sample = b"RIFF" + (14).to_bytes(4, "little") + b"WEBPVP8L" + b"\x02\0\0\0ab"
        device = mock.Mock()
        device.shell.side_effect = ValueError("Lost confirmation")
        with tempfile.TemporaryDirectory() as work, destination(Path(work)) as target, mock.patch("builtins.print"):
            for data, expected in ((sample, ".webp"), (sample + b"oversize", ".bin"),
                                   (b"GIF89atest", ".gif"), (b"untrusted.webp", ".bin")):
                device.call.return_value = data
                key = f"stream-{len(data)}-{hashlib.sha256(data).hexdigest()}"
                path = receive(device, target, key)
                self.assertEqual(path.suffix, expected)
                self.assertEqual(path.read_bytes(), data)
            self.assertEqual(len(os.listdir(work)), 4)
