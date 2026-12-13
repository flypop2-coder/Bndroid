from pathlib import Path
import tempfile
import unittest

from android_checkpoint import identity
from android_documents import output, sha, verify, DIGEST, SIGNER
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
