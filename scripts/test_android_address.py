"""The opt-in book, ordinary boots and earlier receipts must remain distinguishable."""
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import android_address as address
import android_demo as demo
import android_history
from android_catalog import contacts_proof
from android_gallery import ADDRESS


class AddressTests(unittest.TestCase):
    def test_no_inherited_profile_or_undeclared_read(self):
        with patch.dict(os.environ, {"BNDROID_ART_ACCEL": "tcg", "BNDROID_APK_TEMPORARY_CONTACTS": "1"}):
            self.assertNotIn("BNDROID_APK_TEMPORARY_CONTACTS", demo.environment())
        with self.assertRaises(ValueError):
            demo.launch("clock", temporary_contacts=True)
        with tempfile.TemporaryDirectory() as tmp:
            apk = Path(tmp) / "example.apk"
            apk.touch()
            data = dict(permissions=["android.permission.WRITE_CONTACTS"], default="org.example.Main",
                        entries={"org.example.Main": True}, issues=[], apk_sha256="b" * 64, install_sha256="b" * 64)
            with patch.object(demo, "RUNS", Path(tmp)), patch.object(demo, "inspect_apk", return_value=data), \
                    patch.object(demo, "describe"), patch.object(demo, "preflight"), patch.object(demo, "run") as run, \
                    patch.object(demo, "environment", side_effect=dict):
                with self.assertRaisesRegex(ValueError, "读取联系人"):
                    demo.launch("apk", apk, temporary_contacts=True)
                run.assert_not_called()
                data["permissions"] = ["android.permission.READ_CONTACTS"]
                demo.launch("apk", apk, temporary_contacts=True)
                self.assertEqual(run.call_args.args[1]["BNDROID_APK_TEMPORARY_CONTACTS"], "1")
                demo.launch("apk", apk)
                self.assertNotIn("BNDROID_APK_TEMPORARY_CONTACTS", run.call_args.args[1])

    def test_only_requested_grants_at_application_start(self):
        package = dict(temporary_contacts=1, screen="capture")
        base = "APK_BIND_SENT pid=4\n"
        tag = "ANDROID_LOG pid=44 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_CONTACTS_READY "
        for grant in "012345678":
            stage = dict(contact_grants=grant)
            line = tag + f"grants={grant} initial=0\n"
            text = base + line + "APK_BOUND pid=4\n"
            self.assertEqual(contacts_proof(text, stage, "44", package), grant in "1357")
            self.assertFalse(contacts_proof(text, stage, "44", {}))
            self.assertFalse(contacts_proof(text, stage, "45", package))
            self.assertFalse(contacts_proof(text + line, stage, "44", package))
        self.assertTrue(contacts_proof(base, {}, "44", {}))
        self.assertFalse(contacts_proof(base, dict(contact_grants="3"), "44", {}))
        self.assertFalse(contacts_proof(base, {}, "44", package))
        row = dict(package="org.example", component="org.example.Main", install_sha256="2"*64,
                   mode="capture", framework_sha256="f"*64, build="x", locale=None, timezone=None,
                   gaps=[], run="empty", checks=[], status=android_history.PASS, target=36)
        self.assertEqual(android_history.index([row, dict(row, run="book", temporary_contacts=1)], [])["latest"],
                         ["empty", "book"])

    def test_all_commits_and_rollback_are_required(self):
        text = self.receipt()
        self.assertTrue(address.proof(text, "4"))
        self.assertFalse(address.proof(text.replace("delivered=1", "delivered=0"), "4"))
        self.assertFalse(address.proof(text.replace("rollback=1", "rollback=0"), "4"))
        self.assertFalse(address.proof(text + "\nAPK_CONTENT_NOTIFY uris=1 delivered=1", "4"))
        self.assertFalse(address.proof(text, "5"))
        self.assertEqual(len(address.plan("b"*64)["steps"]) + 1, len(ADDRESS[3]))

    def test_detail_requires_child_lifecycle_and_both_clipboard_reads(self):
        text = self.receipt(details=True)
        self.assertEqual(len(address.plan("b"*64, 2)["steps"]), 14)
        self.assertTrue(address.proof(text, "4", 2))
        self.assertFalse(address.proof(text, "4"))
        self.assertFalse(address.proof(self.receipt(), "4", 2))
        for old, new in (("CONTENT_START result=0", "CONTENT_START result=1"),
                         ("CHILD_ATTACHED", "ATTACHED"), ("PARENT_RESTORED", "PARENT_PAUSED"),
                         ("visit=1 step=6", "visit=2 step=6"), ("field=phone", "field=email"),
                         ("starred=1", "starred=0"), ("readback=1", "readback=0")):
            self.assertFalse(address.proof(text.replace(old, new), "4", 2), old)

    def test_service_lookups_require_the_manager_and_the_app(self):
        start = "APK_ACTIVITY_SENT pid=4"
        queries = [start, "APK_ROLE_QUERY held_query=0 result=0", "APK_ROLE_QUERY held_query=1 result=0",
                   "APK_SPELL_QUERY type=enabled result=0", "APK_SPELL_QUERY type=current result=0",
                   "APK_SPELL_QUERY type=list result=0", "ANDROID_LOG pid=4 buffer=0 priority=4 "
                   "tag=bndroid-address message=ADDRESS_SERVICES dialer=0 held=0 spelling=0 providers=0"]
        text = self.receipt(details=True).replace(start, "\n".join(queries))
        self.assertTrue(address.proof(text, "4", 3))
        self.assertFalse(address.proof(text, "4", 2))
        for line in queries[1:]:
            self.assertFalse(address.proof(text.replace(line, ""), "4", 3))
        self.assertFalse(address.proof(text + "\nNo service published for: role", "4", 3))
        self.assertFalse(address.proof(text.replace("held=0", "held=1"), "4", 3))

    def test_saved_card_reappears_after_viewing_details(self):
        from android_flow import identity
        digest = "b"*64
        row = dict(package=address.PACKAGE, component=address.ENTRY, version=2, install_sha256=digest,
                   flow_sha256=identity(address.plan(digest, 2)), checks=["flow"])
        log = ("ANDROID_LOG pid=4 buffer=0 priority=3 tag=AndroidRuntime "
               "message=Calling main entry android.app.ActivityThread\n" + self.receipt(details=True))
        shots = {f"step_{i:02d}.png": str(i)*64 for i in range(6, 11)}
        summary = dict(package=dict(signer_sha256=address.CERT), screenshots=shots)
        self.assertFalse(address.demo_capture(dict(row, version=1), summary))
        self.assertFalse(address.demo_capture(dict(row, flow_sha256=digest), summary))
        with self.assertRaises(ValueError):
            address.verify(row, summary, log)
        shots["step_10.png"] = shots["step_06.png"]
        address.verify(row, summary, log)
        row["status"] = android_history.PASS
        self.assertEqual(android_history.label(row), "名片详情与复制")

    def receipt(self, details=False):
        app = "ANDROID_LOG pid=4 buffer=0 priority=4 tag=bndroid-address message=ADDRESS_"
        guest = "ANDROID_LOG pid=4 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
        notify = "APK_CONTENT_NOTIFY uris=1 delivered=1"
        rows = ["APK_BIND_SENT pid=4", guest + "CONTACTS_READY grants=7 initial=0", "APK_BOUND pid=4",
                "APK_ACTIVITY_SENT pid=4", app + "READY empty=1 rollback=1 permissions=1 accounts=0",
                "APK_CONTENT_REGISTER descendants=1", "APK_FRAME seq=1 touches=0"]
        last = 14 if details else 10
        transitions = {i: f"APK_TASK_STEP seq=1 visit=1 step={i}" for i in range(2, 10)}
        for n in range(1, last + 1):
            edit = {2: "insert", 4: "update", 5: "star", last: "delete"}.get(n)
            if edit:
                rows.extend([notify, app + "COMMIT event=" + edit])
            if n == 6:
                rows.append(app + "SEARCH match=1 fields=3")
            if details and n == 7:
                rows.extend(["APK_CONTENT_START result=0", "APK_TASK_OPEN seq=1 visit=1",
                             guest + "PARENT_PAUSED", transitions[2], guest + "PARENT_STOPPED", transitions[3],
                             app + "VIEW source=provider fields=3 starred=1", transitions[4],
                             guest + "CHILD_ATTACHED", guest + "CHILD_FRAME seq=14"])
            if details and n in (8, 9):
                rows.append(app + "COPY field=" + ("phone" if n == 8 else "email") + " readback=1")
            if details and n == 10:
                rows.extend([transitions[5], guest + "CHILD_PAUSED", transitions[6], guest + "CHILD_STOPPED",
                             transitions[7], guest + "CHILD_DESTROYED", transitions[8], transitions[9],
                             guest + "PARENT_RESTORED", guest + "PARENT_FRAME seq=20"])
            rows.append(guest + f"FLOW step={n} seq={n*2}")
        rows.extend(["APK_ACTIVITY_PAUSED uid=10000", "APK_CONTENT_UNREGISTER removed=1", "APK_SCREEN_CLOSED pid=5"])
        return "\n".join(rows)
