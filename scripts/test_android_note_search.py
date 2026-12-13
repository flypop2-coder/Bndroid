"""Check the complete Android 16 history request and return path."""
import unittest

from android_note_search import search_proof
from android_notes import DATABASE, PINYIN_KEYS
from android_touch_keys import TOUCH_STEPS


class SearchTests(unittest.TestCase):
    def setUp(self):
        tag = "ANDROID_LOG pid=42 buffer=0 priority=4 tag="
        host, app = tag + "bndroid-preview message=PREVIEW_", tag + "bndroid-notes message="

        def taps(x, y):
            return [f"APK_POINTER action={phase} x={x} y={y}" for phase in (0, 1)]

        def ops(*names):
            return [host + "APPSEARCH operation=" + name + " accepted=1" for name in names]

        events = [host + "CONTROL id=find_versions x=572 y=137", app + DATABASE]
        for x, y, _ in TOUCH_STEPS:
            events.extend(taps(x, y))
        events.extend([*taps(572, 137), "APK_TASK_OPEN seq=1 visit=1", host + "PARENT_STOPPED",
                       host + "CHILD_ATTACHED", *ops("initialize", "setSchema", "removeByQuery", "putDocuments"),
                       app + "NOTE_INDEXED versions=2", host + "CONTROL id=search_versions x=604 y=370"])
        for seq in range(1, 4):
            events.extend([f"APK_FRAME seq={seq} touches=24",
                           f"APK_KEY_FRAME seq={seq} events={len(PINYIN_KEYS) + seq}"])
        events.extend([*taps(604, 370), *ops("search", "getNextPage"), app + "NOTE_RESULTS matches=2 pages=2",
                       "APK_FRAME seq=4 touches=25", *taps(345, 855), *ops("getDocuments"),
                       app + "NOTE_PICKED version=1", *ops("persistToDisk"), host + "CHILD_DESTROYED",
                       "APK_TASK_RESULT seq=1 visit=1", app + "NOTE_FOUND version=1 total=2",
                       host + "PARENT_RESTORED", "APK_FRAME seq=5 touches=26", "APK_SCREEN_CLOSED frames=5"])
        self.log = "\n".join(events) + "\n"

    def test_paged_search_returns_older_revision(self):
        self.assertTrue(search_proof(self.log, "42", 5))
        self.assertFalse(search_proof(self.log, "42", 6))
        self.assertFalse(search_proof(self.log, "43", 5))

    def test_require_real_query_pages_id_lookup_and_parent_frame(self):
        for old, new in [(DATABASE, "NOTE_" + DATABASE), ("x=345", "x=344"),
                         ("id=search_versions", "id=other"), ("events=39", "events=38"),
                         ("getNextPage", "search"), ("getDocuments", "getSchema"), ("accepted=1", "accepted=0"),
                         ("pages=2", "pages=1"), ("touches=25", "touches=26"),
                         ("PICKED version=1", "PICKED version=2"), ("RESTORED", "STOPPED"),
                         ("FOUND version=1", "FOUND version=2"), ("touches=26", "touches=25")]:
            with self.subTest(old=old):
                self.assertFalse(search_proof(self.log.replace(old, new), "42", 5))
