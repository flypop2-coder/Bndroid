"""The guest gets only the selected immutable file, bound to its launch receipt."""
import base64
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import android_demo as demo
from android_paths import dropped_path
from android_document import AUTHORITY, GUEST, LIMIT, load, note_text, prepare, proof, snapshot, valid, wire
from android_entry import decode, notes_plan, receipt
from android_history import index, label


class DocumentTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.file = self.root / "一份记录 01.txt"
        self.text = "Line one\r\n第二行 📝\n"
        self.file.write_bytes(self.text.encode("utf-8-sig"))
        self.env = {}
        self.facts = prepare(self.env, self.file, None, notes=True)

    def test_drop_and_explicit_choice(self):
        from android_entry import select
        self.assertEqual(dropped_path(str(self.file).replace(" ", "\\ ")), self.file)
        filters = {name: [("view", [{"mimeType": "text/plain"}])] for name in ("a.B", "a.A")}
        with patch("builtins.input", return_value="2"):
            self.assertEqual(select(filters, wire(self.facts), interactive=True), "a.B")
        with patch("builtins.input", return_value=""):
            with self.assertRaises(ValueError):
                select(filters, wire(self.facts), interactive=True)

    def test_snapshot(self):
        data, facts, props = snapshot(self.env)
        self.assertTrue(valid(facts))
        self.assertEqual(facts, self.facts)
        self.assertEqual(data, self.file.read_bytes())
        self.assertEqual(note_text(data, facts), self.text)
        kind, mime, uri = decode(wire(facts))
        self.assertEqual((kind, mime), ("view", "text/plain"))
        self.assertEqual(uri, f"content://{AUTHORITY}/inbox/{hashlib.sha256(data).hexdigest()}/item.txt")
        self.assertNotIn(self.file.name, uri + props + json.dumps(facts, ensure_ascii=False))
        self.assertNotIn(str(self.root), props)
        self.assertNotIn(self.text, props)
        self.assertIn(base64.b64encode(self.file.name.encode()).decode(), props)
        self.assertEqual(self.env["BNDROID_APK_NOTE_TEXT_SHA256"], hashlib.sha256(self.text.encode()).hexdigest())

    def test_file_or_label_changed(self):
        clone = self.root / "other.txt"
        clone.write_bytes(self.file.read_bytes())
        with self.assertRaises(ValueError):
            snapshot(dict(self.env, BNDROID_APK_DOCUMENT=str(clone)))
        self.file.write_bytes(b"Different")
        with self.assertRaises(ValueError):
            snapshot(self.env)

    def test_bad_inputs(self):
        link = self.root / "link.txt"
        link.symlink_to(self.file)
        with self.assertRaises(ValueError):
            load(link)
        with self.assertRaises(ValueError):
            load(self.root)
        for name in ("bad\nname.txt", "escape\\field.txt", "unknown.new"):
            path = self.root / name
            path.write_bytes(b"a")
            with self.assertRaises(ValueError):
                load(path)
        for bad in (b"\xff", b"\0abc", b"\xef\xbb\xbf  ", ("🎵" * 1001).encode()):
            self.file.write_bytes(bad)
            with self.assertRaises(ValueError):
                prepare({}, self.file, None, notes=True)
        with self.file.open("wb") as output:
            with self.assertRaises(ValueError):
                load(self.file)
            output.truncate(LIMIT + 1)
        with self.assertRaises(ValueError):
            load(self.file)

    def test_office_document_routes(self):
        with tempfile.TemporaryDirectory() as folder:
            for ext in ("odt", "ods", "odp", "docx", "xlsx", "pptx"):
                path = Path(folder) / ("Example." + ext.upper())
                path.write_bytes(b"office")
                kind, mime, uri = decode(wire(load(path)[1]))
                self.assertEqual(kind, "view")
                self.assertTrue(mime.startswith("application/vnd."))
                self.assertTrue(uri.endswith("/item." + ext))

    def test_mime_and_scope(self):
        path = self.root / "photo.JPEG"
        path.write_bytes(b"data")
        self.assertEqual(load(path)[1]["mime"], "image/jpeg")
        self.assertEqual(load(path, "image/png")[1]["mime"], "image/png")
        for mime in ("image/*", "Mixed/Case", "image/jpeg\n", ""):
            with self.assertRaises(ValueError):
                load(path, mime)
        for case, params in (("clock", {}), ("notes", dict(share_text="a")),
                             ("apk", dict(tcp=["10.0.2.2:1"])), ("apk", dict(view="example:a"))):
            with self.assertRaises(ValueError):
                demo.launch(case, open_file=path, **params)
        with patch.object(demo, "RUNS", self.root), patch.object(demo, "preflight"), patch.object(demo, "run") as run:
            demo.launch("notes", open_file=self.file, capture=True)
            sent = run.call_args.args[1]
            self.assertEqual(snapshot(sent)[0], self.file.read_bytes())
            info = dict(package="org.bndroid.notes", launcher="org.bndroid.notes.NoteActivity", sha256="f" * 64)
            plan = notes_plan(info, sent["BNDROID_APK_ENTRY"], sent["BNDROID_APK_NOTE_TEXT_SHA256"])
            self.assertEqual(plan["steps"][-1]["expect"]["sha256"], hashlib.sha256(self.text.encode()).hexdigest())

    def test_provider_receipts(self):
        facts = self.facts
        package = dict(document=facts, inputs={GUEST: facts["sha256"]}, entry_intent=receipt(wire(facts)))
        stage = dict(document=facts["sha256"])
        prefix = "ANDROID_LOG pid=45 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_DOCUMENT_"
        ready = (prefix + f"READY bytes={facts['size']} sha256={facts['sha256']} "
                 f"name_sha256={facts['name_sha256']} mime=text/plain\n")
        opened = prefix + f"OPEN mode=r sha256={facts['sha256']}\n"
        before = "APK_BIND_SENT pid=4\n" + ready + "APK_BOUND pid=4\n"
        after = "APK_SCREEN_CLOSED frames=9\n"
        text = before + opened + after
        self.assertTrue(proof(package, stage, text, "45"))
        self.assertTrue(proof(package, stage, before + after, "45"))
        self.assertTrue(proof({}, {}, "", "45"))
        for bad in (text.replace("mode=r", "mode=w"), before + after + opened, opened + text,
                    text.replace("mime=text/plain", "mime=text/html"), text.replace(ready, "")):
            self.assertFalse(proof(package, stage, bad, "45"))
        self.assertFalse(proof({}, {}, text, "45"))
        self.assertFalse(proof(package, stage, text, "46"))
        self.assertFalse(proof(package, {}, text, "45"))
        self.assertFalse(proof(dict(package, tcp={"address": "x"}), stage, text, "45"))
        self.assertFalse(proof(dict(package, inputs={}), stage, text, "45"))
        self.assertFalse(proof(dict(package, entry_intent=None), stage, text, "45"))
        for bad in (dict(size=True), dict(size=0), dict(mime=[]), dict(name_sha256=None), dict(path="x")):
            self.assertFalse(valid(dict(facts, **bad)))

    def test_media_reads_are_session_only(self):
        from android_document import media_grants
        photos = "android.permission.READ_MEDIA_IMAGES"
        videos = "android.permission.READ_MEDIA_VIDEO"
        self.assertEqual(media_grants([photos, videos], 36, "image/png"), 3)
        self.assertEqual(media_grants([videos], "33", "video/mp4"), 2)
        self.assertEqual(media_grants([photos], "34", "image/jpeg"), 1)
        for args in (([videos], 36, "image/png"), ([photos], 36, "video/mp4"), ([], 36, "image/png"),
                     ([photos, videos], 36, "text/plain"), ([photos], 32, "image/png")):
            with self.assertRaises(ValueError):
                media_grants(*args)
        with self.assertRaises(ValueError):
            demo.launch("apk", temporary_media=True)
        with self.assertRaises(ValueError):
            demo.launch("notes", open_file=self.file, temporary_media=True)
        _, facts = load(self.file, "image/png")
        package = dict(document=facts, inputs={GUEST: facts["sha256"]}, entry_intent=receipt(wire(facts)),
                       media_grants=3, target="36")
        stage = dict(document=facts["sha256"], media_grants="3")
        prefix = "ANDROID_LOG pid=45 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_DOCUMENT_"
        text = ("APK_BIND_SENT pid=4\n" + prefix + f"READY bytes={facts['size']} sha256={facts['sha256']} "
                f"name_sha256={facts['name_sha256']} mime=image/png media=3\nAPK_BOUND pid=4\n"
                + prefix + f"OPEN mode=r sha256={facts['sha256']}\nAPK_SCREEN_CLOSED frames=5\n")
        self.assertTrue(proof(package, stage, text, "45"))
        for change in (dict(target="32"), dict(media_grants=True), dict(media_grants=4), dict(media_grants=2)):
            self.assertFalse(proof(dict(package, **change), stage, text, "45"))
        self.assertFalse(proof(package, dict(stage, media_grants="0"), text, "45"))
        self.assertFalse(proof(package, stage, text.replace(" media=3", ""), "45"))

    def test_history(self):
        base = dict(package="org.demo", component="org.demo.Receiver", install_sha256="f" * 64, mode="capture",
                    framework_sha256="0" * 64, build="36", locale="en-US", timezone="UTC", target=36,
                    gaps=[], status="framework-apk-passed", checks=["entry-view", "document-ready"],
                    entry_intent=receipt(wire(self.facts)))
        rows = [dict(base, run="a", document=self.facts),
                dict(base, run="b", document=dict(self.facts, name_sha256="0" * 64))]
        self.assertEqual(index(rows, [])["latest"], ["a", "b"])
        from android_history import passed
        self.assertFalse(passed(rows[0]))
        self.assertTrue(passed(dict(rows[0], checks=["entry-view", "document-open"])))
        self.assertIn("未打开", label(rows[0]))
        self.assertIn("只读文件", label(dict(base, checks=["entry-view", "document-open"])))
