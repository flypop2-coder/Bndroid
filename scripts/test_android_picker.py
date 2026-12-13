import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from android_demo import launch
from android_picker import catalog, positions, prepare, stage, DEMO_INPUTS, DEMO_RESULT, PREFIX, SAMPLES


class Picker(unittest.TestCase):
    def test_sample_revision(self):
        self.assertEqual(tuple(hashlib.sha256(path.read_bytes()).hexdigest() for path in SAMPLES), DEMO_INPUTS)
        combined = "abc\n" + SAMPLES[2].read_text() + "\n" + SAMPLES[0].read_text()
        self.assertEqual(hashlib.sha256(combined.encode()).hexdigest(), DEMO_RESULT)

    def test_numeric_slots_metadata_and_owner(self):
        files = {}
        data, props = stage(prepare(SAMPLES), files)
        self.assertEqual([m["mime"] for m in data], ["text/plain", "image/png", "text/plain"])
        self.assertNotIn(str(SAMPLES[0].parent), props)
        self.assertNotIn("example.txt", props)
        inputs = {name: hashlib.sha256(value).hexdigest() for name, value in files.items()}
        self.assertEqual(len(inputs), 3)
        package = dict(package="org.bndroid.notes", picker=data, picker_demo=True, screen="capture", inputs=inputs)
        record = "ANDROID_LOG pid=7 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_PICKER_READY count=3\n"
        self.assertTrue(catalog(package, dict(picker="3"), record, 7))
        self.assertFalse(catalog(package, dict(picker="2"), record, 7))
        self.assertFalse(catalog(package, dict(picker="3"), record, 8))
        self.assertFalse(catalog(package, dict(picker="3"), record*2, 7))
        self.assertFalse(catalog(dict(package, tcp=True), dict(picker="3"), record, 7))
        inputs[PREFIX+"0.bin"] = "a" * 64
        self.assertFalse(catalog(package, dict(picker="3"), record, 7))
        self.assertFalse(catalog(dict(inputs=inputs), {}, "", 7))

    def test_edit_copy_does_not_promote_regular_picker_or_multiple_documents(self):
        files = {}
        data, _ = stage(prepare(SAMPLES[:1]), files)
        inputs = {key: hashlib.sha256(value).hexdigest() for key, value in files.items()}
        package = dict(package="org.example.app", screen="window", picker=data, inputs=inputs,
                       edit_copy=True, create_document=True)
        info = dict(picker="1", create_document="1", edit_copy="1")
        event = "ANDROID_LOG pid=7 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_PICKER_READY count=1\n"
        self.assertTrue(catalog(package, info, event, 7))
        for changes in (dict(edit_copy=False), dict(create_document=False), dict(picker=data*2)):
            self.assertFalse(catalog(dict(package, **changes), info, event, 7))
        self.assertFalse(catalog(package, dict(info, edit_copy="0"), event, 7))
        self.assertFalse(catalog(package, dict(picker="1", create_document="1"), event, 7))

    def test_readonly_recheck_and_bounds(self):
        with tempfile.TemporaryDirectory() as root:
            folder = Path(root)
            original = folder / "手帳.txt"
            original.write_text("hello")
            alias = folder / "second.txt"
            alias.symlink_to(original)
            for items in ([], [original] * 2, [original]*9, [alias], [folder], [folder/"gone.zip"]):
                with self.subTest(items=items), self.assertRaises(ValueError):
                    prepare(items)
            ready = prepare([original])
            for bad in ("[]", "{}", "[null]", "[{}]", ready.replace("text/plain", "text/csv")):
                with self.assertRaises(ValueError):
                    stage(bad, {})
            original.write_text("cello")
            with self.assertRaises(ValueError):
                stage(ready, {})
            self.assertEqual(original.read_text(), "cello")
            with patch("android_picker.MAX_TOTAL", 4), self.assertRaises(ValueError):
                prepare([original])

    def test_empty_writable_session_requires_matching_receipt(self):
        record = "ANDROID_LOG pid=7 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_PICKER_READY count=0\n"
        package = dict(package="org.demo", picker=[], create_document=True, screen="window", inputs={})
        info = dict(picker="0", create_document="1")
        self.assertTrue(catalog(package, info, record, 7))
        self.assertFalse(catalog(package, dict(picker="0"), record, 7))
        self.assertFalse(catalog(dict(package, create_document=False), info, record, 7))
        self.assertFalse(catalog(dict(package, save_to=1), info, record, 7))
        self.assertFalse(catalog(dict(save_to=True), {}, "", 7))

    def test_positions_and_launch_exclusions(self):
        record = "message=PREVIEW_CONTROL id=pick_files x=215 y=117\n"
        self.assertEqual(positions(record)[0], ((215, 117), "open"))
        for invalid in ("", record.replace("215", "720"), record + record.replace("215", "310")):
            with self.assertRaises(ValueError):
                positions(invalid)
        for flags in (dict(tcp=[]), dict(open_file="a.txt"), dict(profile="notes"),
                      dict(pair_notes=True), dict(share_out="/tmp"), dict(temporary_contacts=True)):
            with self.subTest(flags=flags), self.assertRaises(ValueError):
                launch("apk", "not-used.apk", picker_files=SAMPLES, **flags)
        with self.assertRaises(ValueError):
            launch("apk", "not-used.apk", documents=True, picker_files=[SAMPLES[0]]*8)

    @unittest.skipUnless(shutil.which("javac") and shutil.which("java"), "No host JDK")
    def test_mime_limits_stable_order_and_create_label(self):
        source = Path(__file__).resolve().parents[1] / "user/app-manager/preview"
        with tempfile.TemporaryDirectory() as tmp:
            probe = Path(tmp) / "Probe.java"
            probe.write_text(r'''package org.bndroid.preview;
import java.util.Arrays;
public class Probe {
    static void check(boolean ok) { if (!ok) throw new AssertionError(); }
    public static void main(String[] args) {
        String[] files = {"application/pdf", "text/plain", "image/png", "image/webp", "video/mp4"};
        PickerRequest r = PickerRequest.filter(PickerRequest.OPEN, "*/*", new String[]{"image/*", "text/plain"}, true, 1, files);
        check(Arrays.equals(r.slots, new int[]{1,2,3}) && r.limit == 8);
        for (int i : new int[]{2,1,0,1,1,-1,8}) r.toggle(i);
        check(r.selected.toString().equals("[3, 1, 2]"));
        r = PickerRequest.filter(PickerRequest.PHOTO, null, null, false, 2, files);
        check(Arrays.equals(r.slots, new int[]{2,3,4}) && r.limit == 2);
        r.toggle(0); r.toggle(2); r.toggle(1);
        check(r.selected.toString().equals("[2, 4]"));
        r = PickerRequest.filter(PickerRequest.GET, "IMAGE/*", null, false, 1, files);
        r.toggle(0); r.toggle(1);
        check(r.selected.toString().equals("[3]"));
        check(PickerRequest.filter(PickerRequest.PICK, "text/*", null, true, 1, files).slots.length == 0);
        check(PickerRequest.filter("x", "*/*", null, false, 1, files) == null);
        check(PickerRequest.filter(PickerRequest.PHOTO, "*/*", null, false, 151, files) == null);
        check(PickerRequest.filter(PickerRequest.OPEN, "*/*", new String[65], true, 1, files) == null);
        r = PickerRequest.create("../résumé\n.txt", "*/*");
        check(r.creating() && !r.title.contains("/") && !r.title.contains("\n") && r.mime.equals("text/plain"));
        check(PickerRequest.create("..","*/*").title.equals("Document"));
        check(PickerRequest.create("doc","text/markdown").mime.equals("text/markdown"));
        PreviewLanguage lang = new PreviewLanguage("zh-CN");
        for (int i = 0; i < 4; i++) {
            lang.select(i);
            check(lang.text("0","1","2","3").equals(String.valueOf(i)));
        }
    }
}
''')
            subprocess.run(["javac", "--release", "8", "-encoding", "UTF-8", "-d", tmp,
                            source/"PickerRequest.java", source/"PreviewLanguage.java", probe], check=True, timeout=30)
            subprocess.run(["java", "-cp", tmp, "org.bndroid.preview.Probe"], check=True, timeout=15)
