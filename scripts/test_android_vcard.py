"""Temporary contact imports and SDK search receipts."""
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import android_contacts as contacts
import android_demo as demo
import android_vcard as vcard
from android_preview import capture_pixels, png
from android_catalog import contacts_proof


def card(text):
    return ("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:" + text + "\r\nEND:VCARD\r\n").encode()


class ImportTests(unittest.TestCase):
    def test_folded_and_grouped_properties_and_types(self):
        data, facts = vcard.pack(card("林\\,小\r\n 夏\r\nitem1.TEL;TYPE=home,voice:1234\r\n"
                                      "TEL;TYPE=cell:tel:+12-34\r\nEMAIL;TYPE=work:a@example.org\r\n"
                                      "URL:file:///never-open\r\nNOTE:private"))
        self.assertEqual((facts["count"], facts["rows"]), (1, 4))
        self.assertIn("林,小夏".encode(), data)
        self.assertIn(b"\x02\x01\x00\x041234\x02\x00\x06+12-34\x01\x02", data)
        self.assertNotIn(b"private", data)
        self.assertNotIn(b"file:", data)
        self.assertEqual(vcard.load(vcard.SAMPLE)[1], contacts.EXAMPLE)
        self.assertEqual(vcard.pack(card("a"))[1], vcard.pack(card("a\r\nNOTE:private"))[1])

    def test_malformed_file_never_returns_a_partial_batch(self):
        for invalid in [card(""), card("x\r\nFN:y"), card("valid") + card("broken")[:-11],
                        card("abc\r\nTEL:file://bad"), card("xyz\r\nEMAIL:mailto:abc@example.org"),
                        card("test\r\nTEL;ENCODING=BASE64:123"), card("x" * 1025), b"\xff", b"\0",
                        card("a") * 257, card("a" * 1024) * 97, card("x" + "\r\nTEL:12" * 9),
                        card("x" + "\r\nTEL:12" * 8) * 250, card("bad\\nvalue")]:
            with self.assertRaises(ValueError):
                vcard.pack(invalid)

    def test_escape_and_metadata_limits(self):
        self.assertEqual(vcard.parse(card(r"test\\name"))[0]["FN"], r"test\name")
        self.assertTrue(vcard.valid_facts(contacts.EXAMPLE))
        for invalid in (None, [], dict(contacts.EXAMPLE, sha256=[]), dict(contacts.EXAMPLE, count=True),
                        dict(contacts.EXAMPLE, count=257), dict(contacts.EXAMPLE, rows=52),
                        dict(contacts.EXAMPLE, filename="private")):
            self.assertFalse(vcard.valid_facts(invalid))

    def test_custom_apk_requires_declared_read_permission(self):
        with tempfile.TemporaryDirectory() as folder:
            apk = Path(folder) / "local.apk"
            apk.touch()
            data = dict(permissions=["android.permission.WRITE_CONTACTS"], default="org.example.Main",
                        entries={"org.example.Main": True}, issues=[], apk_sha256="b" * 64, install_sha256="b" * 64)
            with patch.object(demo, "RUNS", Path(folder)), patch.object(demo, "inspect_apk", return_value=data), \
                    patch.object(demo, "describe"), patch.object(demo, "preflight"), patch.object(demo, "run") as run:
                with self.assertRaisesRegex(ValueError, "读取联系人"):
                    demo.launch("apk", apk, vcard=vcard.SAMPLE)
                run.assert_not_called()
                data["permissions"] = ["android.permission.READ_CONTACTS"]
                demo.launch("apk", apk, vcard=vcard.SAMPLE)
                env = run.call_args.args[1]
                self.assertEqual(env["BNDROID_APK_TEMPORARY_CONTACTS"], "1")
                self.assertEqual(env["BNDROID_APK_VCARD_SHA256"], contacts.EXAMPLE["sha256"])
                self.assertNotIn("BNDROID_APK_CONTACT_SEARCH", env)

    def test_launcher_and_snapshot_scope(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "card file.vcf"
            path.write_bytes(card("Example"))
            link = path.with_name("copy.vcf")
            link.symlink_to(path)
            with self.assertRaises(ValueError):
                vcard.load(link)
            with patch.object(demo, "RUNS", Path(folder)), patch.object(demo, "preflight"), \
                    patch.object(demo, "run") as run, patch.dict(os.environ, BNDROID_APK_VCARD="stale"):
                demo.launch("contacts")
                self.assertNotIn("BNDROID_APK_VCARD", run.call_args.args[1])
                demo.launch("directory")
                self.assertEqual(run.call_args.args[1]["BNDROID_APK_VCARD_SHA256"], contacts.EXAMPLE["sha256"])
                from android_entry import decode
                demo.launch("directory", search="ada", capture=True)
                self.assertEqual(run.call_args.args[0], "contact-query")
                env = run.call_args.args[1]
                self.assertEqual(decode(env["BNDROID_APK_ENTRY"]), ("search", "", "ada"))
                self.assertEqual(env["BNDROID_APK_VCARD_SHA256"], contacts.EXAMPLE["sha256"])
                self.assertNotIn("BNDROID_APK_CONTACT_SEARCH", env)
                demo.launch("contacts", capture=True, vcard=path)
                env = run.call_args.args[1]
                self.assertNotIn("BNDROID_APK_CONTACT_SEARCH", env)
                self.assertEqual(env["BNDROID_APK_VCARD_SHA256"], vcard.load(path)[1]["sha256"])
                demo.launch("contacts", capture=True)
                self.assertEqual(run.call_args.args[1]["BNDROID_APK_CONTACT_SEARCH"], "1")
                with self.assertRaises(ValueError):
                    demo.launch("clock", vcard=path)

    def test_receipt_links_stage_import_and_publication(self):
        facts = contacts.EXAMPLE
        sha = facts["sha256"]
        package = dict(vcard=facts, temporary_contacts=1, screen="window", inputs={vcard.GUEST: sha})
        stage = dict(vcard=sha, contact_grants="1")
        tag = "ANDROID_LOG pid=4 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
        rows = ["APK_BIND_SENT pid=4", tag + f"IMPORTED count=3 rows=9 sha256={sha}",
                tag + "CONTACTS_READY grants=1 initial=3", "APK_BOUND pid=4"]
        text = "\n".join(rows)
        self.assertTrue(contacts_proof(text, stage, "4", package))
        for key in ("temporary_contacts", "vcard", "inputs"):
            self.assertFalse(contacts_proof(text, stage, "4", {k: v for k, v in package.items() if k != key}))
        self.assertFalse(contacts_proof(text, dict(stage, vcard="0"*64), "4", package))
        for invalid in (text.replace("initial=3", "initial=0"), text.replace("rows=9", "rows=8"),
                        text + "\n" + rows[1], "\n".join([rows[0], rows[2], rows[1], rows[3]])):
            self.assertFalse(contacts_proof(invalid, stage, "4", package))

    def test_require_directory_query_input_and_filtered_results(self):
        prefix = "ANDROID_LOG pid=4 buffer=0 priority=4 tag=bndroid-preview message="
        query = prefix + "PREVIEW_BOOK_QUERY table=contacts filtered="
        rows = [query + "0 rows=3", "APK_POINTER action=1 x=275 y=64",
                prefix + "PREVIEW_BOOK_DIRECTORIES personal=1 managed=0",
                prefix + "PREVIEW_EDITOR_CONNECTED display=0"]
        for n in range(1, 7):
            if n in (3, 6):
                rows.append(query + ("1 rows=1" if n == 3 else "1 rows=3"))
            rows.extend([f"APK_FRAME seq={n} touches=3", f"APK_KEY_FRAME seq={n} events={n}"])
        rows.append("APK_KEYBOARD events=6 display=0")
        text = "\n".join(rows)
        self.assertTrue(contacts.search_proof(text, prefix))
        delayed = rows.copy()
        directory = delayed.pop(2)
        delayed.insert(delayed.index("APK_FRAME seq=2 touches=3"), directory)
        self.assertTrue(contacts.search_proof("\n".join(delayed), prefix))
        delayed.remove(directory)
        delayed.append(directory)
        self.assertFalse(contacts.search_proof("\n".join(delayed), prefix))
        for old, new in (("rows=1", "rows=10"), ("events=3", "events=4"), ("seq=4 touches=3", "seq=5 touches=3"),
                         ("personal=1", "personal=0"), ("x=275", "x=270"), ("filtered=1 rows=3", "filtered=1 rows=2"),
                         ("table=contacts filtered=1", "table=raw_contacts filtered=1"), ("display=0", "display=1")):
            self.assertFalse(contacts.search_proof(text.replace(old, new), prefix), old)

    def test_contacts_ime_tracks_the_presented_request(self):
        prefix = "ANDROID_LOG pid=5 buffer=0 priority=4 tag="
        tracker = prefix + "ImeTracker message=com.google.android.contacts:"
        root = "ANDROID_LOG pid=5 buffer=0 priority=3 tag=ViewRootImpl message=WindowInsets changed: ime:"
        preview = prefix + "bndroid-preview message=PREVIEW_"
        lines = ["APK_POINTER action=1 x=275 y=64",
                 tracker + "96a: onRequestShow at ORIGIN_CLIENT reason SHOW_SOFT_INPUT fromUser false",
                 preview + "EDITOR_CONNECTED display=0", preview + "TOUCH_KEYS visible=1",
                 root + "[0,0,0,524]", "APK_FRAME seq=25 touches=3", tracker + "96a: onShown",
                 "APK_KEY_FRAME seq=27 events=1", "APK_POINTER action=1 x=48 y=64",
                 tracker + "7bc: onRequestHide at ORIGIN_CLIENT reason HIDE_SOFT_INPUT fromUser false",
                 preview + "TOUCH_KEYS visible=0", root + "null", "APK_FRAME seq=53 touches=4",
                 "APK_POINTER action=0 x=267 y=375"]
        trace = "\n".join(lines) + "\n"
        self.assertTrue(contacts.ime_proof(trace, "5"))
        self.assertFalse(contacts.ime_proof(trace, "4"))
        for marker in lines:
            self.assertFalse(contacts.ime_proof(trace.replace(marker, ""), "5"), marker)
        self.assertFalse(contacts.ime_proof(trace.replace("96a: onShown", "7bc: onShown"), "5"))

        late = lines[:9] + lines[10:13] + [lines[9], tracker + "7bc: onCancelled at PHASE_CLIENT_ALREADY_HIDDEN",
                                           lines[-1]]
        trace = "\n".join(late) + "\n"
        self.assertTrue(contacts.ime_proof(trace, "5"))
        for old, new in [("7bc: onCancelled", "12: onCancelled"), ("ALREADY_HIDDEN", "ALREADY_SHOWN"),
                         ("touches=4", "touches=3"), (root+"null", root+"[0,0,0,524]"),
                         (lines[9], lines[9] + "\n" + preview + "TOUCH_KEYS visible=1"),
                         ("ORIGIN_CLIENT reason HIDE_SOFT_INPUT", "ORIGIN_SERVER reason HIDE_SOFT_INPUT")]:
            self.assertFalse(contacts.ime_proof(trace.replace(old, new), "5"))
        for line in late:
            self.assertFalse(contacts.ime_proof(trace.replace(line, ""), "5"), line)

    def test_screen_content_and_bound_decode(self):
        def screen(*boxes):
            pixels = bytearray(b"\xff" * (720 * 1600 * 3))
            for x, y, width, height in boxes:
                for line in range(y, y + height):
                    start = (line * 720 + x) * 3
                    pixels[start:start + width*3] = bytes(width*3)
            return pixels

        first = screen(*((70, y, 20, 15) for y in (375, 550, 730)))
        empty = screen((100, 40, 120, 15))
        result = screen((100, 40, 55, 10), (70, 205, 20, 15), (184, 205, 100, 10))
        self.assertTrue(contacts.search_screens(first, empty, result, empty))
        self.assertFalse(contacts.search_screens(empty, empty, result, empty))
        self.assertFalse(contacts.search_screens(first, empty, result, result))
        self.assertFalse(contacts.search_screens(first, empty, empty, empty))
        keyboard = (bytes.fromhex("123e39") * (68 * 720) + bytes(8 * 2160)
                    + bytes.fromhex("fcfefd") * 160000 + bytes.fromhex("e0e9e4") * 100000
                    + bytes.fromhex("185c50") * (448 * 720 - 260000))
        opened = empty[:1076*2160] + keyboard
        filtered = result[:1076*2160] + keyboard
        self.assertTrue(contacts.search_screens(first, opened, filtered, opened))
        self.assertFalse(contacts.search_screens(first, opened, result, opened))
        filtered[880*2160:881*2160] = bytes(2160)
        self.assertFalse(contacts.search_screens(first, opened, filtered, opened))
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "capture.png"
            path.write_bytes(png(result))
            self.assertEqual(capture_pixels(path), result)
            for invalid in (png(result)[:-1], png(result + bytes(2160)), png(b""), b"short"):
                path.write_bytes(invalid)
                with self.assertRaises(ValueError):
                    capture_pixels(path)
