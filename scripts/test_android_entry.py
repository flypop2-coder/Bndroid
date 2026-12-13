"""Signed manifest preselection, launch payload and first Activity receipts."""
import json
import unittest

from android_contacts import CARD_COMPONENT, card_wire
from android_demo import launch
from android_entry import decode, encode, notes_plan, profile, receipt, select
from android_flow import encoded
from android_history import index
from android_inspect import components
from test_android_inspect import ANDROID, BASE, ICON, view


def accept(action, attrs="", name=".Receive", flags="", category="DEFAULT"):
    xml = view(name, flags, category=category).replace("action.MAIN", "action." + action)
    if attrs:
        xml += "                  E: data (line=15)\n"
        for field, value in attrs.items():
            xml += f'                    A: {ANDROID}{field}(0x01010026)="{value}"\n'
    return xml


class EntryTests(unittest.TestCase):
    def test_unicode_and_limits(self):
        value = "有空看一下\n🔖 100% + ? & =  \\u2603\r\n"
        wire = encode("send", value)
        self.assertEqual(decode(wire), ("send", "", value))
        self.assertNotIn(value, json.dumps(receipt(wire), ensure_ascii=False))
        for other in (wire + " ", wire + "\n", wire.rstrip("=") + "%", None, "A" * 11001):
            with self.assertRaises(ValueError):
                decode(other)
        for invalid in ("", "  ", "\0action", "🗂" * 2048):
            with self.assertRaises(ValueError):
                encode("search", invalid)
        with self.assertRaises(ValueError):
            encode("send", "abc", "text/plain")

    def test_uri(self):
        for url in ("https:///missing", "file:/abc", "content:missing", "intent://open",
                    "https://a:b@example.org", "javascript:s", "HTTPS://app", "data:text/plain,hi",
                    "https://host:99999", "demo://a/%ZZ", "demo:", "https://a b", "https://a\\b"):
            with self.subTest(url=url), self.assertRaises(ValueError):
                encode("view", url)
        for mime in ("text/*", "Image/PNG", "text/plain; charset=UTF-8", "x\n"):
            with self.assertRaises(ValueError):
                encode("view", "content://sample/2", mime)
        self.assertEqual(decode(card_wire())[2], "content://com.android.contacts/contacts/1")

    def test_signed_filter_preselection(self):
        xml = BASE + ICON + accept("SEND", dict(mimeType="text/*"))
        xml += accept("SEND", dict(mimeType="text/plain"), ".Hidden", f"            A: {ANDROID}exported(0x01010010)=false")
        xml += accept("SEND", dict(mimeType="*/*"), ".Guarded", f'            A: {ANDROID}permission(0x01010006)="pkg.SECRET"')
        xml += accept("SEARCH", name=".Find")
        xml += accept("VIEW", dict(mimeType="vnd.android.cursor.item/contact"), CARD_COMPONENT)
        xml += accept("VIEW", dict(scheme="https", host="*.example.org", port="8443"), ".Link")
        filters = {}
        entries, issues = components(xml, "org.demo", filters=filters)
        self.assertEqual((entries, issues), ({"org.demo.Main": True}, []))
        share = encode("send", "abc")
        self.assertEqual(select(filters, share), "org.demo.Receive")
        self.assertEqual(select(filters, encode("search", "ada")), "org.demo.Find")
        self.assertEqual(select(filters, card_wire()), CARD_COMPONENT)
        self.assertEqual(select(filters, encode("view", "https://app.example.org:8443/test")), "org.demo.Link")
        for url in ("http://app.example.org:8443", "https://app.example.org", "https://invalidexample.org:8443"):
            with self.assertRaises(ValueError):
                select(filters, encode("view", url))
        filters["org.demo.Second"] = filters["org.demo.Receive"]
        with self.assertRaisesRegex(ValueError, "--component"):
            select(filters, share)
        self.assertEqual(select(filters, share, "org.demo.Second"), "org.demo.Second")
        with self.assertRaises(ValueError):
            select(filters, share, "org.demo.Find")

    def test_cannot_mix_filters(self):
        filters = {}
        xml = BASE + accept("SEND", dict(mimeType="text/plain"), category="BROWSABLE")
        xml += accept("SEND", dict(mimeType="image/*"))
        components(xml, "org.demo", filters=filters)
        with self.assertRaises(ValueError):
            select(filters, encode("send", "hello"))

    def test_cli_rejects_incompatible_requests(self):
        for name, kwargs in (("counter", dict(share_text="a")), ("notes", dict(search="a")),
                             ("notes", dict(share_text="📎" * 1001)), ("apk", dict(mime_type="text/plain")),
                             ("apk", dict(view="https://example.org", search="x"))):
            with self.assertRaises(ValueError):
                launch(name, **kwargs)

    def test_entry_evidence(self):
        info = receipt(card_wire())
        stage = dict(entry_intent=info["sha256"])
        package = dict(entry_intent=info, launcher=CARD_COMPONENT, screen="capture")
        marker = ("ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_INTENT "
                  f"kind=view component={CARD_COMPONENT} sha256={info['sha256']}\n")
        launched = "APK_ACTIVITY_SENT seq=1\n"
        frame = "APK_FRAME seq=1 touches=0\n"
        text = launched + marker + frame
        self.assertTrue(profile(package, stage, text, "42"))
        self.assertTrue(profile(package, stage, launched + marker, "42", before_frame=True))
        for bad in (text + marker, text.replace("pid=42", "pid=43"), text.replace("view ", "send "),
                    text.replace(CARD_COMPONENT, "Other"), launched + frame + marker, launched + marker):
            self.assertFalse(profile(package, stage, bad, "42"))
        self.assertFalse(profile(package, {}, text, "42"))
        self.assertFalse(profile({}, {}, text, "42"))
        self.assertFalse(profile(dict(package, explicit_main=True), stage, text, "42"))

    def test_history_keeps_distinct_payloads(self):
        base = dict(package="org.demo", component="org.demo.Find", install_sha256="f" * 64,
                    mode="capture", framework_sha256="0" * 64, build="36", locale="en-US",
                    timezone="UTC", target=36, gaps=[], status="framework-apk-passed")
        rows = [dict(base, run=str(i), entry_intent=receipt(encode("search", q)))
                for i, q in enumerate(["tree", "cloud", "tree"])]
        rows.append(dict(base, run="main"))
        self.assertEqual(index(rows, [])["latest"], ["0", "1", "main"])

    def test_card_after_sparse_frame_log(self):
        from android_contacts import card_proof, card_screen
        prefix = "ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-preview message="
        text = (prefix + "PREVIEW_INTENT kind=view component=example\n"
                + "".join(f"APK_FRAME seq={n} touches=0\n" for n in range(1, 4))
                + prefix + "PREVIEW_BOOK_RECORD table=entities rows=3\n"
                + "APK_ROLE_SMS user=0 installed=0\nAPK_SCREEN_CLOSED frames=24 touches=0\n")
        closed = dict(touches="0", frames="24")
        self.assertTrue(card_proof(text, "42", closed))
        self.assertFalse(card_proof(text, "42", dict(closed, frames="3")))
        self.assertFalse(card_proof(text, "43", closed))
        self.assertFalse(card_proof(text.replace("rows=3", "rows=0"), "42", closed))
        self.assertFalse(card_screen(bytes(720 * 1600 * 3)))

    def test_notes_script_uses_digests(self):
        info = dict(package="org.bndroid.notes", launcher="org.bndroid.notes.NoteActivity",
                    sha256="a" * 64, screen="capture")
        plan = notes_plan(info, encode("send", "Hello world"))
        self.assertEqual([item["tap"] for item in plan["steps"]], ["save", "clear", "restore"])
        self.assertNotIn("Hello", encoded(plan, info))
        self.assertNotIn("Hello", str(plan))
