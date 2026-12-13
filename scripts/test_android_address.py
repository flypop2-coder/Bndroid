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
        app = "ANDROID_LOG pid=4 buffer=0 priority=4 tag=bndroid-address message=ADDRESS_"
        guest = "ANDROID_LOG pid=4 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
        notify = "APK_CONTENT_NOTIFY uris=1 delivered=1"
        rows = ["APK_BIND_SENT pid=4", guest + "CONTACTS_READY grants=7 initial=0", "APK_BOUND pid=4",
                "APK_ACTIVITY_SENT pid=4", app + "READY empty=1 rollback=1 permissions=1 accounts=0",
                "APK_CONTENT_REGISTER descendants=1", "APK_FRAME seq=1 touches=0"]
        for n in range(1, 11):
            edit = {2: "insert", 4: "update", 5: "star", 10: "delete"}.get(n)
            if edit:
                rows.extend([notify, app + "COMMIT event=" + edit])
            if n == 6:
                rows.append(app + "SEARCH match=1 fields=3")
            rows.append(guest + f"FLOW step={n} seq={n*2}")
        rows.extend(["APK_ACTIVITY_PAUSED uid=10000", "APK_CONTENT_UNREGISTER removed=1", "APK_SCREEN_CLOSED pid=5"])
        text = "\n".join(rows)
        self.assertTrue(address.proof(text, "4"))
        self.assertFalse(address.proof(text.replace("delivered=1", "delivered=0"), "4"))
        self.assertFalse(address.proof(text.replace("rollback=1", "rollback=0"), "4"))
        self.assertFalse(address.proof(text + "\n" + notify, "4"))
        self.assertFalse(address.proof(text, "5"))
        self.assertEqual(len(address.plan("b"*64)["steps"]) + 1, len(ADDRESS[3]))
