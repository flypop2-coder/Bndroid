"""Checks for the offline compatibility report and its evidence boundaries."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from android_apk_report import gaps, inspect, markdown


class ReportTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.package = dict(package="example.test", launcher="example.test.Main", sha256="b" * 64,
                            inputs={"data/app/example.test/base.apk": "b" * 64},
                            version=1, minimum=26, target=36, native="false", counter_demo=False)
        self.root = dict(mode="framework-apk", package=self.package,
                         activitythread_contract=dict(sha256="a" * 64),
                         source=dict(source=dict(build_fingerprint="build"),
                                     files={"/system/framework/framework.jar": dict(sha256="a" * 64)}))
        self.summary = dict(mode="framework-apk", package=self.package, status="framework-apk-passed",
                            disk_unchanged=True, apk_application_bound_verified=True)
        (self.folder / "serial.log").write_text("private app log\n")

    def read(self):
        for name, data in [("rootfs", self.root), ("summary", self.summary)]:
            (self.folder / (name + ".json")).write_text(json.dumps(data))
        return inspect(self.folder)

    def test_distinguish_bind_from_capture(self):
        self.assertEqual(self.read()["checks"], ["bind"])
        self.package.update(activity=True, screen="capture")
        with self.assertRaises(ValueError):
            self.read()
        self.summary.update(activity_started_verified=True, software_preview_verified=True,
                            screenshots={"activity.png": hashlib.sha256(b"example").hexdigest()})
        image = self.folder / "activity.png"
        image.write_bytes(b"example")
        row = self.read()
        self.assertEqual(row["checks"], ["bind", "start", "frame"])
        self.assertNotIn("private app log", "\n".join(markdown([row])))
        self.summary.update(activity_finished_verified=False)
        with self.assertRaises(ValueError):
            self.read()
        self.summary.update(activity_finished_verified=True)
        self.assertEqual(self.read()["checks"], ["bind", "start", "frame", "finish"])
        self.summary.update(counter_back_verified=True)
        with self.assertRaises(ValueError):
            self.read()
        self.summary.update(counter_back_verified=False)
        image.write_bytes(b"other")
        with self.assertRaises(ValueError):
            self.read()

    def test_counter_capture_requires_navigation(self):
        self.package.update(package="org.bndroid.counter", launcher="org.bndroid.counter.MainActivity",
                            activity=True, counter_demo=True, screen="capture",
                            inputs={"data/app/org.bndroid.counter/base.apk": "b" * 64})
        shots = {}
        self.summary.update(activity_started_verified=True, software_preview_verified=True,
                            counter_input_verified=True, counter_back_verified=True,
                            activity_finished_verified=True, screenshots=shots)
        for name in ("activity", "increment", "reset", "details", "returned"):
            data = name.encode()
            shots[name + ".png"] = hashlib.sha256(data).hexdigest()
            (self.folder / (name + ".png")).write_bytes(data)
            if name == "reset":
                self.assertIn("back", self.read()["checks"])  # old format
                self.package.update(version=2)
                with self.assertRaisesRegex(ValueError, "navigation"):
                    self.read()
        self.summary["counter_navigation_verified"] = True
        with self.assertRaisesRegex(ValueError, "navigation"):
            self.read()  # screenshots alone cannot prove a child ran

    def test_new_notebook_needs_both_revisions_and_private_database_io(self):
        self.package.update(package="org.bndroid.notes", launcher="org.bndroid.notes.NoteActivity",
                            activity=True, notes_demo=True, screen="capture", version=2,
                            inputs={"data/app/org.bndroid.notes/base.apk": "b" * 64})
        names = ("activity", "first", "typed", "saved", "cleared", "restored", "previous", "latest")
        shots = {}
        for name in names:
            data = name.encode()
            shots[name + ".png"] = hashlib.sha256(data).hexdigest()
            (self.folder / (name + ".png")).write_bytes(data)
        self.summary.update(activity_started_verified=True, software_preview_verified=True,
                            notes_keyboard_verified=True, activity_finished_verified=True,
                            screenshots=shots)
        with self.assertRaises(ValueError):
            self.read()
        self.summary["notes_sqlite_verified"] = True
        with self.assertRaises(ValueError):
            self.read()
        (self.folder / "serial.log").write_text("APK_PRIVATE_IO pid=42 locks=7 shared_maps=2\n"
                                                 "APK_PROCESS_END pid=42 uid=10000 profile=2\n")
        self.assertIn("SQLite", self.read()["checks"])
        del shots["previous.png"]
        with self.assertRaises(ValueError):
            self.read()

    def test_reject_inconsistent_receipts(self):
        self.summary["package"] = dict(self.package, version=2)
        with self.assertRaises(ValueError):
            self.read()
        self.summary["package"] = self.package
        self.root["activitythread_contract"]["sha256"] = "c" * 64
        with self.assertRaises(ValueError):
            self.read()

    def test_failure_has_no_pass_checks(self):
        self.summary.update(status="apk-application-exit", counter_jni_verified=True)
        self.assertEqual(self.read()["checks"], [])
        self.summary.update(mode="other")
        self.assertIsNone(self.read())

    def test_reject_missing_evidence(self):
        self.summary["disk_unchanged"] = False
        with self.assertRaises(ValueError):
            self.read()
        self.summary.update(disk_unchanged=True, activity_started_verified=True,
                            software_preview_verified=True, screenshots={})
        self.package.update(activity=True, screen="capture", counter_demo=True)
        with self.assertRaises(ValueError):
            self.read()

    def test_deduplicate_diagnostics_without_copying_messages(self):
        text = ("APK_ACTIVITY_MANAGER_UNSUPPORTED code=215\n"
                "LINUX_SYSCALL_UNSUPPORTED pid=7 number=208\n"
                "LINUX_SIGNAL_FATAL pid=7 tid=4 signal=6\n"
                "ANDROID_LOG pid=7 buffer=4 priority=6 tag=AndroidRuntime "
                "message=FATAL EXCEPTION: main Process: example, PID: 7 java.lang.Error: personal data\n")
        self.assertEqual(gaps(text * 2), ["Binder ACTIVITY_MANAGER #215", "Java java.lang.Error",
                                          "Signal 6", "arm64 syscall #208"])


if __name__ == "__main__":
    unittest.main()
