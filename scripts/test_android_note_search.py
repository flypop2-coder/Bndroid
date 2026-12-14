"""Check the complete Android 16 history request and return path."""
import unittest

from android_note_search import ime_proof, search_proof, verify_search_keyboard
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

    def test_ime_follows_the_active_editor(self):
        prefix = "ANDROID_LOG pid=42 buffer=0 priority=4 tag="
        host, app = prefix + "bndroid-preview message=PREVIEW_", prefix + "bndroid-notes message=NOTE_"
        show = [app + "SEARCH_IME show=1 active=1", host + "TOUCH_KEYS visible=1",
                app + "SEARCH_INSETS visible=1 bottom=524"]
        hide = [app + "SEARCH_IME hide=1 active=1", host + "TOUCH_KEYS visible=0",
                app + "SEARCH_INSETS visible=0 bottom=0"]
        resumed = app + "EDITOR_RESUMED active=1 visible=0"
        log = self.log.replace("APK_FRAME seq=1", "\n".join(show) + "\nAPK_FRAME seq=1")
        log = log.replace("APK_FRAME seq=4", "\n".join(hide) + "\nAPK_FRAME seq=4")
        log = log.replace("APK_FRAME seq=5", resumed + "\nAPK_FRAME seq=5")
        self.assertTrue(ime_proof(log, "42"))
        self.assertFalse(ime_proof(log, "43"))
        for marker in [*show, *hide, resumed, "APK_KEY_FRAME seq=2", "APK_FRAME seq=4"]:
            self.assertFalse(ime_proof(log.replace(marker, "absent"), "42"), marker)
        self.assertFalse(ime_proof(log + resumed + "\n", "42"))
        self.assertFalse(ime_proof(log.replace("bottom=524", "bottom=0"), "42"))

    def test_ime_pixels_are_required_only_while_searching(self):
        empty = bytes(720 * 1600 * 3)
        opened = bytes(720 * 1152 * 3) + bytes.fromhex("fcfefd") * (720 * 448)
        verify_search_keyboard(opened, empty)
        for invalid in ((empty, empty), (opened, opened), (opened, empty[1:])):
            with self.assertRaises(ValueError):
                verify_search_keyboard(*invalid)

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


class CapturePalettes(unittest.TestCase):
    def test_all_editor_controls_have_dimensions_in_both_layouts(self):
        from pathlib import Path
        import xml.etree.ElementTree as ET
        folder = Path(__file__).resolve().parents[1]/"fixtures/art-runtime/notes/res"
        ids = []
        android = "{http://schemas.android.com/apk/res/android}"
        for variant in ("layout", "layout-land"):
            page = ET.parse(folder/variant/"note.xml")
            elements = set()
            for element in page.iter():
                for dim in ("layout_width", "layout_height"):
                    self.assertTrue(element.get(android + dim), (variant, element.tag, dim))
                name = element.get(android + "id")
                if name:
                    elements.add(name.split("/")[-1])
            ids.append(elements)
        self.assertTrue({"body", "save", "restore", "clear", "share", "pick_files", "find_versions"} <= ids[0])
        self.assertEqual(ids[0]-{"side_actions"}, ids[1]-{"side_actions"})

    def test_keyboard_signals_match_both_captured_generations(self):
        from android_contacts import keyboard_top
        from android_key_colors import PALETTES
        from android_notes import verify_pinyin
        for palette in PALETTES:
            bottom = palette.key * 160000 + palette.background * 100000 + palette.action * (448*720-260000)
            pixels = bytes(1076*2160)+palette.strip*(68*720)+bytes(8*2160)+bottom
            verify_search_keyboard(pixels,bytes(len(pixels)))
            self.assertEqual(keyboard_top(pixels), 1076)
            frame = bytearray(720*1600*3)
            for start, end, left, right, color in ((1410,1470,40,680,palette.strip),
                     (1484,1550,40,146,palette.selected),(1500,1538,90,113,palette.selected_ink)):
                for y in range(start, end):
                    frame[2160*y+left*3:2160*y+right*3] = color*(right-left)
            verify_pinyin(frame)
            for y in range(1500,1538):
                frame[2160*y+270:2160*y+339] = palette.selected*23
            with self.assertRaises(RuntimeError):
                verify_pinyin(frame)
