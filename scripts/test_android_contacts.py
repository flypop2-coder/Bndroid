"""The signed SDK workflow needs real tabs, input, detail data and Back."""
import unittest

import android_contacts as contacts


class ContactsTests(unittest.TestCase):
    def setUp(self):
        self.app = dict(package=contacts.PACKAGE, launcher=contacts.COMPONENT,
                        sha256=contacts.EXPECTED, signer_sha256=contacts.SIGNER, explicit_main=True,
                        locale="zh-CN", screen="capture", temporary_contacts=1)
        self.log = ("ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-preview "
                    "message=PREVIEW_CONTACTS_READY grants=7 initial=0\nAPK_FRAME seq=1 touches=0\n")
        for i, (_, x) in enumerate(contacts.TABS, 1):
            self.log += "".join(f"APK_POINTER action={a} x={x} y={contacts.Y}\n" for a in [0, 1])
            self.log += f"APK_FRAME seq={i*10} touches={i}\n"
        self.closed = dict(touches="2", frames="20")

    def test_require_exact_application_profile_and_events(self):
        self.assertTrue(contacts.proof(self.app, self.log, "42", self.closed))
        for old, new in [("grants=7", "grants=1"), ("pid=42", "pid=43"), ("y=1514", "y=1660"),
                         ("action=0", "action=1"), ("x=528", "x=190"), ("seq=10", "seq=0"),
                         ("APK_FRAME seq=10 touches=1", ""), ("seq=20", "seq=21")]:
            self.assertFalse(contacts.proof(self.app, self.log.replace(old, new, 1), "42", self.closed))
        for field in ("signer_sha256", "sha256", "temporary_contacts", "explicit_main", "screen", "locale"):
            copy = self.app.copy()
            del copy[field]
            self.assertFalse(contacts.eligible(copy))
        self.assertFalse(contacts.eligible(dict(self.app, split_count=1)))
        self.assertFalse(contacts.eligible(dict(self.app, flow={"steps": []})))

    def test_fragment_needs_search_session_data_and_frames(self):
        tag = "ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-preview message="
        rows = ["APK_KEY_FRAME seq=40 events=6", "APK_POINTER action=1 x=48 y=64",
                "APK_POINTER action=1 x=267 y=375", tag + "PREVIEW_APPSEARCH operation=initialize accepted=1",
                tag + "PREVIEW_APPSEARCH operation=setSchema accepted=1",
                tag + "PREVIEW_BOOK_RECORD table=entities rows=3", "APK_FRAME seq=50 touches=5",
                tag + "PREVIEW_BOOK_QUERY table=contacts filtered=0 rows=3",
                "APK_FRAME seq=60 touches=5", "APK_KEY_FRAME seq=60 events=7"]
        text = "\n".join(rows) + "\n"
        self.assertTrue(contacts.detail_proof(text, tag))
        for a, b in [("events=6", "events=7"), ("pid=42", "pid=43"), ("accepted=1", "accepted=0"),
                     ("setSchema", "getSchema"), ("table=contacts", "table=data"),
                     ("rows=3", "rows=30"), ("x=267", "x=275"), ("seq=50 touches=5", "seq=50 touches=4"),
                     ("KEY_FRAME seq=60", "KEY_FRAME seq=49")]:
            self.assertFalse(contacts.detail_proof(text.replace(a, b), tag), a)
        self.assertFalse(contacts.proof(dict(self.app, contact_detail=True), self.log, "42", self.closed))

    def test_role_queries_need_a_handled_sms_lookup_after_opening(self):
        lines = ["APK_ROLE_QUERY held_query=1 result=0", "APK_POINTER action=1 x=267 y=375",
                 "APK_ROLE_SMS user=0 installed=0", "APK_SCREEN_CLOSED frames=70"]
        text = "\n".join(lines)
        self.assertTrue(contacts.role_proof(text))
        for line in lines:
            self.assertFalse(contacts.role_proof(text.replace(line, "")))
        self.assertFalse(contacts.role_proof(text + "\nAPK_ROLE_UNSUPPORTED code=23"))
        self.assertFalse(contacts.role_proof("\n".join([lines[0], lines[2], lines[1], lines[3]])))

    def test_require_tab_selection_and_visible_content(self):
        pixels = bytearray(b"\xef" * (720 * 1600 * 3))
        x = contacts.TABS[0][1]
        for y in range(contacts.Y - 10, contacts.Y + 11):
            start = (y * 720 + x - 50) * 3
            pixels[start:start+300] = bytes([220, 226, 249]) * 100
        self.assertFalse(contacts.matches(pixels, x))
        saved = bytes(pixels)
        pixels[2160*200:2160*220] = bytes(2160*20)
        self.assertTrue(contacts.matches(pixels, x))
        self.assertFalse(contacts.matches(pixels, contacts.TABS[1][1]))
        self.assertGreater(contacts.body_difference(saved, pixels), 1200)
        with self.assertRaises(ValueError):
            contacts.matches(b"short", x)
