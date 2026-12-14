"""Install-time feature modules, base/feature identity and guest evidence."""
import hashlib
import io
import os
import shutil
import sys
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import android_bill as bill
from android_apk_input import include_apk, verified_package
from android_catalog import split_proof
from android_flow import identity
from android_inspect import choose, inspect_apk
from android_splits import ANDROID, check_dex, install_digest, split_manifest
from test_android_splits import BASE, CONFIG, SIGNER
from test_android_inspect import ICON

BASE_XML = f"""  E: manifest (line=1)
    A: {ANDROID}isolatedSplits(0x0101054b)=true
      E: application (line=4)
"""
FEATURE = CONFIG.replace("config.en", "amount").replace("=false", "=true").replace(
    "      E: application", f"    A: {ANDROID}isFeatureSplit(0x0101055b)=true\n      E: application")
ENTRY = FEATURE.replace("amount", "bill") + ICON + f"""      E: uses-split (line=6)
        A: {ANDROID}name(0x01010003)="amount"
"""
ZH = CONFIG.replace("config.en", "bill.config.zh").replace(
    "      E: application", '    A: configForSplit="bill"\n      E: application')


class IntegrationTests(unittest.TestCase):
    def test_capacity_import_from_repository_root(self):
        # check-art-runtime.sh runs this import in a Python stdin script.
        subprocess.run([sys.executable, "-c", "from scripts.android_apk_input import EXPANDED_ROOTFS, LARGE_ROOTFS, archive_capacity"],
                       cwd=Path(__file__).resolve().parents[1], check=True)

    @unittest.skipUnless(shutil.which("javac") and shutil.which("java"), "requires Java")
    def test_integer_cent_sharing_and_keypad_limits(self):
        source = Path(__file__).resolve().parents[1] / "fixtures/art-runtime/bill/amount/Amount.java"
        with tempfile.TemporaryDirectory() as directory:
            test = Path(directory) / "AmountCheck.java"
            test.write_text("""
import org.bndroid.bill.Amount;
class AmountCheck {
    public static void main(String[] args) {
        Amount bill = new Amount();
        bill.change(-1);
        assert bill.people() == 2;
        for (char key : "00100".toCharArray()) bill.append(key);
        assert bill.share().equals("¥50.00");
        bill.change(1);
        String equal = "%1$d 人平分，合计 %2$s", unequal = "%1$d 人付 %2$s，%3$d 人付 %4$s";
        assert bill.breakdown("", equal, unequal).equals("1 人付 ¥33.34，2 人付 ¥33.33");
        for (char key : "..029".toCharArray()) bill.append(key);
        assert bill.input().equals("100.02") && bill.even() && bill.share().equals("¥33.34");
        Amount saved = Amount.fromDraft(bill.input(), bill.people());
        bill.erase();
        assert bill.input().equals("100.0") && !bill.even();
        assert saved.breakdown("", equal, unequal).equals("3 人平分，合计 ¥100.02");
        assert Amount.fromDraft("0.", 99).input().equals("0.");
        assert Amount.fromDraft("999999.99", 2).share().equals("¥499999.99");
        for (String bad : new String[]{"", "-1", "1.000", "10.2a", "04", "1000000", ".1", null}) {
            try { Amount.fromDraft(bad, 3); throw new AssertionError(); }
            catch (IllegalArgumentException expected) {}
        }
        for (int count : new int[]{1, 100}) {
            try { Amount.fromDraft("9", count); throw new AssertionError(); }
            catch (IllegalArgumentException expected) {}
        }
        bill.clear();
        for (char key : ".01".toCharArray()) bill.append(key);
        assert bill.breakdown("", equal, unequal).equals("1 人付 ¥0.01，2 人付 ¥0.00");
        bill.change(100);
        assert bill.people() == 99;
        bill.clear();
        for (char key : "999999999.99".toCharArray()) bill.append(key);
        assert bill.input().equals("999999.99") && bill.share().equals("¥10101.01");
        for (int i = 0; i < 20; i++) bill.erase();
        assert bill.input().equals("0") && bill.share().equals("¥0.00");
    }
}
""", encoding="utf-8")
            subprocess.run(["javac", "--release", "8", "-encoding", "UTF-8", "-d", directory,
                            source, test], check=True)
            subprocess.run(["java", "-ea", "-cp", directory, "AmountCheck"], check=True)


class FeatureTests(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.xml = dict(base=BASE_XML, amount=FEATURE, bill=ENTRY, zh=ZH)
        self.signers = {}
        for i, name in enumerate(self.xml):
            file = self.root / ("base.apk" if i == 0 else f"{5 - i}.apk")
            with zipfile.ZipFile(file, "w") as apk:
                apk.writestr("AndroidManifest.xml", name)
                if name != "zh":
                    apk.writestr("classes.dex", b"dex\n039\0")
        tools = patch("android_apk_input.subprocess.run", side_effect=self.tool)
        tools.start()
        self.addCleanup(tools.stop)

    def tool(self, command, **kwargs):
        with zipfile.ZipFile(command[-1]) as apk:
            name = apk.read("AndroidManifest.xml").decode()
        if command[0].name == "apksigner":
            out = "Signer #1 certificate SHA-256 digest: " + self.signers.get(name, SIGNER)
        elif "badging" in command:
            out = BASE.split("launchable-activity:")[0]
        else:
            out = self.xml[name]
        return subprocess.CompletedProcess(command, 0, out, "")

    def test_feature_launcher_and_order_do_not_depend_on_filenames(self):
        info = inspect_apk(self.root, {})
        self.assertEqual((choose(info), info["dex"], info["split_count"]), ("org.demo.Main", 3, 3))
        self.assertTrue(info["isolated_splits"])
        self.assertEqual([(item["name"], item["kind"], item["parent"]) for item in info["split_apks"]], bill.MODULES)
        self.assertEqual(info["install_sha256"], install_digest(info["apk_sha256"], info["split_apks"], True))
        self.xml["base"] = BASE_XML.replace("=true", "=false")
        other = inspect_apk(self.root, {})
        self.assertFalse(other["isolated_splits"])
        self.assertNotEqual(info["install_sha256"], other["install_sha256"])

    def test_split_signatures_dependencies_and_code_declarations(self):
        self.signers["bill"] = "a" * 64
        with self.assertRaisesRegex(ValueError, "signers"):
            verified_package(self.root, self.root)
        self.signers.clear()
        for bad, reason in ((ENTRY.replace('"amount"', '"absent"'), "dependency"),
                            (ENTRY.replace('"amount"', '"bill"'), "dependency"),
                            (ENTRY.replace("hasCode(0x0101000c)=true", "hasCode(0x0101000c)=false"), "Executable"),
                            (ENTRY.replace("E: activity ", "E: instrumentation "), "manifest"),
                            (ENTRY + ENTRY[ENTRY.index("      E: uses-split"):], "manifest")):
            self.xml["bill"] = bad
            with self.assertRaisesRegex(ValueError, reason):
                verified_package(self.root, self.root)
        self.xml["bill"] = ENTRY
        self.xml["amount"] = FEATURE + ENTRY[ENTRY.index("      E: uses-split"):].replace('"amount"', '"bill"')
        with self.assertRaisesRegex(ValueError, "dependency"):
            verified_package(self.root, self.root)
        self.xml["amount"] = FEATURE
        self.xml["zh"] = ZH.replace("bill", "absent")
        with self.assertRaisesRegex(ValueError, "dependency"):
            verified_package(self.root, self.root)

    def test_explicit_feature_components_are_not_public_main_entries(self):
        for kind in ("service", "receiver", "provider"):
            with self.subTest(kind=kind):
                xml = FEATURE + ICON.replace("E: activity ", f"E: {kind} ")
                self.xml["amount"] = xml.replace(".Main", ".Other")
                info = inspect_apk(self.root, {})
                self.assertEqual(info["entries"], {"org.demo.Main": True})
                self.assertEqual(choose(info), "org.demo.Main")
                for bad in (xml.replace("=true", "=false", 2),
                            xml.replace("hasCode(0x0101000c)=true", "hasCode(0x0101000c)=false"),
                            xml.replace("exported(0x01010010)=true", 'splitName(0x01010549)="bill"'),
                            xml.replace("name(0x01010003)", "notName(0x01010003)", 1)):
                    with self.assertRaises(ValueError):
                        split_manifest(bad, dict(package="org.demo", version=8))
        self.xml["amount"] = FEATURE + ICON.replace("E: activity ", "E: provider ").replace(
            "exported(0x01010010)=true", 'process(0x01010011)=":remote"')
        self.assertTrue(any("独立进程" in reason for reason in inspect_apk(self.root, {})["issues"]))

    def test_code_free_features_and_dex_layout(self):
        xml = FEATURE.replace("hasCode(0x0101000c)=true", "hasCode(0x0101000c)=false")
        self.assertEqual(split_manifest(xml, dict(package="org.demo", version=8)), ("amount", "resources", ""))
        for paths in ([], ["classes2.dex"], ["classes.dex", "classes3.dex"],
                      ["classes.dex", "assets/classes.dex"], ["classes.dex", "classes2.dex"]):
            raw = io.BytesIO()
            with zipfile.ZipFile(raw, "w") as archive:
                for path in paths:
                    archive.writestr(path, b"dex\n039\0")
            if paths == ["classes.dex", "classes2.dex"]:
                check_dex(raw.getvalue(), "code")
            else:
                with self.assertRaisesRegex(ValueError, "feature DEX"):
                    check_dex(raw.getvalue(), "code")
            if paths:
                with self.assertRaisesRegex(ValueError, "Executable"):
                    check_dex(raw.getvalue(), "config")
            else:
                check_dex(raw.getvalue(), "resources")

    def test_rootfs_properties_and_independent_offline_verification(self):
        info = inspect_apk(self.root, {})
        env = dict(BNDROID_APK=str(self.root), BNDROID_APK_COMPONENT=choose(info),
                   BNDROID_APK_SHA256=info["apk_sha256"], BNDROID_APK_SET_SHA256=info["install_sha256"])
        inputs = {"system/etc/permissions/platform.xml": b"""<permissions><split-permission name="X">
               <new-permission name="Y"/></split-permission></permissions>"""}
        stage = self.root / "stage/dex"
        stage.mkdir(parents=True)
        (stage / "classes.dex").write_bytes(b"dex\n039\0")
        with patch.dict(os.environ, env, clear=True):
            pkg = include_apk(inputs, self.root, dict(transactions=dict(APPLICATION_BIND=1)))
        props = inputs["system/etc/bndroid-package.properties"].decode().splitlines()
        self.assertIn("isolated_splits=1", props)
        self.assertIn("split.1.parent=amount", props)
        self.assertIn("split.2.kind=config", props)
        proof = dict(splits="3", modules="2", isolated="1", install=info["install_sha256"])
        self.assertTrue(split_proof(proof, pkg))
        self.assertFalse(split_proof(dict(proof, modules="0"), pkg))
        self.assertFalse(split_proof(proof, dict(pkg, isolated_splits=False)))
        self.assertFalse(split_proof(proof, dict(pkg, configuration_splits=[])))
        self.assertFalse(split_proof(proof, dict(pkg, split_apks=pkg["split_apks"][::-1])))
        pkg["split_apks"][1]["parent"] = "bill"
        digest = install_digest(info["apk_sha256"], pkg["split_apks"], True)
        self.assertFalse(split_proof(dict(proof, install=digest), dict(pkg, install_sha256=digest)))
        self.assertNotEqual(digest, info["install_sha256"])

    def test_draft_proof_requires_provider_service_broadcast_and_observer(self):
        log = "ANDROID_LOG pid=4294967300 buffer=0 priority=4 tag=bndroid-bill message=BILL_"
        flow = log.replace("bndroid-bill message=BILL_", "bndroid-preview message=PREVIEW_FLOW step=")
        events = ["APK_BIND_SENT pid=4", log + "PROVIDER_OK split=amount",
                  "APK_PROVIDERS_READY pid=4 uid=10000 seq=1 count=1", "APK_BOUND pid=4",
                  "APK_ACTIVITY_SENT pid=4", log + "MODULES_OK loaders=3 isolated=1 asset=1",
                  "APK_CONTENT_REGISTER descendants=0", "APK_FRAME seq=1 touches=0", flow + "7 seq=16",
                  "APK_SERVICE_CREATE slot=0 name=org.bndroid.bill.DraftService",
                  "APK_SERVICE_START slot=0 id=1", "APK_SERVICE_DONE slot=0 kind=0 id=0 result=0",
                  log + "SERVICE_OK split=bill", "APK_MANIFEST_RECEIVER scheduled=1",
                  "APK_BROADCAST_SEND scoped=0 delivered=1", "APK_SERVICE_STOP slot=0 id=1",
                  "APK_SERVICE_DONE slot=0 kind=1 id=1 result=2", log + "RECEIVER_OK split=amount",
                  "APK_CONTENT_NOTIFY uris=1 delivered=1", "APK_SERVICE_DONE slot=0 kind=2 id=0 result=0",
                  log + "SAVED_OK notified=1", flow + "10 seq=25",
                  log + "RESTORED_OK amount=1 people=1", flow + "11 seq=27",
                  "APK_ACTIVITY_PAUSED uid=10000", "APK_CONTENT_UNREGISTER removed=1", "APK_SCREEN_CLOSED pid=5"]
        text = "\n".join(events)
        self.assertTrue(bill.draft_proof(text, "4294967300"))
        self.assertEqual(len(bill.plan("e" * 64)["steps"]), 11)
        for event in events:
            with self.subTest(missing=event):
                self.assertFalse(bill.draft_proof(text.replace(event, ""), "4294967300"))
        self.assertFalse(bill.draft_proof(text, "4"))
        self.assertFalse(bill.draft_proof(text + "\n" + events[13], "4294967300"))
        self.assertFalse(bill.draft_proof(text.replace("split=amount", "split=bill"), "4294967300"))

    def test_bill_claim_requires_class_loader_log_in_the_attached_vm(self):
        digest = hashlib.sha256(b"fixture").hexdigest()
        row = dict(component=bill.ENTRY, package=bill.PACKAGE, install_sha256=digest, version=1,
                   isolated_splits=True, flow_sha256=identity(bill.plan(digest, 1)),
                   split_apks=[dict(name=name, kind=kind, parent=parent) for name, kind, parent in bill.MODULES])
        summary = dict(package=dict(signer_sha256=bill.CERT))
        text = ("ANDROID_LOG pid=7 buffer=0 priority=3 tag=AndroidRuntime message=Calling main entry android.app.ActivityThread\n"
                "APK_ACTIVITY_SENT pid=7\n"
                "ANDROID_LOG pid=7 buffer=0 priority=4 tag=bndroid-bill message=BILL_MODULES_OK loaders=3 isolated=1 asset=1\n"
                "APK_FRAME seq=1 touches=0\n")
        bill.verify(row, summary, text)
        for bad in (text.replace("pid=7 buffer=0 priority=4", "pid=9 buffer=0 priority=4"),
                    text.replace("asset=1", "asset=0"), text.replace("seq=1", "seq=2")):
            with self.assertRaises(ValueError):
                bill.verify(row, summary, bad)
        with self.assertRaises(ValueError):
            bill.verify(dict(row, install_sha256="b" * 64), summary, text)


if __name__ == "__main__":
    unittest.main()
