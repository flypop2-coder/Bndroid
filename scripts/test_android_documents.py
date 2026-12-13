from pathlib import Path
import tempfile
import unittest

from android_checkpoint import identity
from android_documents import output, sha, verify, DIGEST, SIGNER, ORIGINAL, SAMPLE, verify_seed, open_action
from android_notifications import catalog, plan
from android_demo import launch


class Workspace(unittest.TestCase):
    def setUp(self):
        self.pkg = dict(package="com.maxistar.textpad", screen="window", sha256=DIGEST,
                        signer_sha256=SIGNER, certificates=[SIGNER], create_document=True, save_to=True)
        self.files = dict(slot=identity(self.pkg, "share-out").hex(), input=dict(generation=0), output=dict(generation=1))
        self.prefix = "ANDROID_LOG pid=19 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
        self.events = ["PICKER_READY count=0", "PICKER_REQUEST kind=create matches=0 limit=1",
                       "LOCAL_CREATED export=1", "PICKER_RESULT count=1", "LOCAL_TAKE mode=3", "LOCAL_WRITE mode=wt",
                       "LOCAL_OUTPUT kind=text bytes=4 sha256=" + sha("cove")]

    def export(self, events, files=None):
        body = "".join(self.prefix + e + "\n" for e in events)
        return output(body + "APK_PROCESS_END pid=19\n", self.pkg, files or self.files)

    def test_export_requires_confirmed_creation_and_checked_volume(self):
        self.assertIsNone(self.export([]))
        self.assertEqual(self.export(self.events), dict(kind="text", bytes=4, sha256=sha("cove")))
        for i in (1, 2, 3, 5, 6):
            with self.subTest(index=i), self.assertRaises(ValueError):
                self.export(self.events[:i] + self.events[i+1:])
        for extra in ("LOCAL_INCOMPLETE", "LOCAL_WRITE_ERROR", self.events[2], self.events[-1]):
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                self.export(self.events + [extra])
        with self.assertRaises(ValueError):
            self.export(self.events, dict(self.files, slot="0"*64))
        with self.assertRaises(ValueError):
            self.export(self.events, dict(self.files, input=dict(generation=1)))
        with self.assertRaises(ValueError):
            self.export([s.replace("bytes=4", "bytes=6400000") for s in self.events])

    def test_approved_binary_and_interactive_only_exports(self):
        verify("com.maxistar.textpad", DIGEST, [SIGNER])
        for values in (("com.maxistar.textpad", "0"*64, [SIGNER]), ("com.other", DIGEST, [SIGNER]),
                       ("com.maxistar.textpad", DIGEST, ["0"*64])):
            with self.assertRaises(ValueError):
                verify(*values)
        with tempfile.TemporaryDirectory() as folder:
            for kw in (dict(tcp=[]), dict(share_out=folder), dict(temporary_contacts=True),
                       dict(profile="new"), dict(pair_with="b.apk"), dict(capture=True)):
                with self.assertRaises(ValueError):
                    launch("apk", "unused.apk", save_to=Path(folder), **kw)

    def test_confirmation_is_tied_to_a_single_editable_source(self):
        self.pkg.update(edit_copy=True, picker=[ORIGINAL])
        rows = ["PICKER_READY count=1", "PICKER_REQUEST kind=open matches=1 limit=1",
                "LOCAL_COPIED export=1 bytes=109", "PICKER_RESULT count=1", "LOCAL_TAKE mode=3",
                "LOCAL_WRITE mode=rw", "LOCAL_WRITE mode=wt", self.events[-1]]
        self.assertEqual(self.export(rows), dict(kind="text", bytes=4, sha256=sha("cove")))
        unchanged = "LOCAL_OUTPUT kind=text bytes=109 sha256=" + ORIGINAL["sha256"]
        self.assertIsNone(self.export(rows[:6]+[unchanged]))
        self.assertIsNone(self.export(rows[:4]))
        for i, wrong in ((1, "PICKER_REQUEST kind=get matches=1 limit=1"),
                         (2, "LOCAL_COPIED export=1 bytes=108"), (2, "LOCAL_CREATED export=1"),
                         (3, "PICKER_RESULT count=0")):
            with self.subTest(row=wrong), self.assertRaises(ValueError):
                self.export(rows[:i]+[wrong]+rows[i+1:])
        with self.assertRaises(ValueError):
            self.export(rows[:2]+["PICKER_RESULT count=0"]+rows[2:])
        with self.assertRaises(ValueError):
            self.export(rows + [rows[2]])

    def test_editable_demo_uses_example_only(self):
        from android_document import load
        verify_seed([load(SAMPLE)[1]])
        with self.assertRaises(ValueError):
            verify_seed([dict(ORIGINAL, sha256="0"*64)])
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "source.txt"
            path.write_text("never touch this")
            with self.assertRaises(ValueError):
                launch("textpad", edit_copy=path, capture=True)
            with self.assertRaises(ValueError):
                launch("apk", edit_copy=path, picker_files=[path])
            with self.assertRaises(ValueError):
                launch("notes", edit_copy=path)
            self.assertEqual(path.read_text(), "never touch this")

    def test_menu_requires_one_visible_entry(self):
        row = self.prefix + "MENU id=menu_document_open x=516 y=208\n"
        self.assertEqual(open_action(row, 19), (516, 208))
        self.assertIsNone(open_action(row, 20))
        self.assertIsNone(open_action(row+row, 19))
        self.assertIsNone(open_action(row.replace("x=516", "x=720")))
        self.assertIsNone(open_action(row.replace("y=208", "y=45")))
        self.assertIsNone(open_action(row.replace("_open", "_open_last")))

    def test_notifications_default_denial_and_owner(self):
        self.assertTrue(catalog({}, {}, "", "19"))
        ready = self.prefix + "NOTIFICATIONS_READY\n"
        pkg = dict(package="org.bndroid.notes", screen="capture", notifications=True, notification_demo=True)
        grant = dict(notifications="1")
        self.assertTrue(catalog(pkg, grant, ready, "19"))
        self.assertFalse(catalog(pkg, grant, ready, "21"))
        self.assertFalse(catalog({}, {}, ready, "19"))
        self.assertFalse(catalog(pkg, {}, ready, "19"))
        self.assertFalse(catalog(dict(pkg, screen="window"), grant, ready, "19"))
        with self.assertRaises(ValueError):
            plan("")
        self.assertTrue(all(0 < x < 720 and 0 < y < 1600 for _, points, _ in plan(
            "message=PREVIEW_CONTROL id=save x=551 y=1490\n")
            for x, y in (points[:2], points[-2:])))
