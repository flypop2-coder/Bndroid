"""Checks for the offline compatibility report and its evidence boundaries."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from android_apk_report import gaps, inspect, markdown, runtime_progress, progress_text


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

    def test_gallery_manager_digest_requires_matching_local_binary(self):
        binary = self.folder / "bndroid-app-manager"
        digest = hashlib.sha256(b"build").hexdigest()
        self.root["owned_inputs_sha256"] = {"/system/bin/bndroid-app-manager": digest}
        self.assertIsNone(self.read()["manager_sha256"])
        binary.write_bytes(b"build")
        self.assertEqual(self.read()["manager_sha256"], digest)
        binary.write_bytes(b"other build")
        with self.assertRaisesRegex(ValueError, "different app manager"):
            self.read()
        binary.unlink()
        binary.symlink_to(self.folder / "summary.json")
        with self.assertRaisesRegex(ValueError, "invalid app manager"):
            self.read()

    def test_reusable_kernel_requires_policy_record_and_ordered_identity(self):
        from android_boot import digest, record
        wire, manifest = record(self.package), b"arg=@bndroid-apk-v1\n"
        self.package.update(boot_identity_sha256=digest(wire), launch_policy_sha256=digest(manifest))
        self.summary["kernel_sha256"] = "e" * 64
        (self.folder / "rootfs.identity").write_bytes(wire)
        (self.folder / "rootfs.launch").write_bytes(manifest)
        line = "LINUX_APK_IDENTITY package=example.test sha256=" + self.package["sha256"] + " manager=1 profile=2\n"
        boot = "LINUX_ROOTFS_OK files=420\nAPK_REGISTERED pid=4\n"
        log = self.folder / "serial.log"
        for bad in (boot, line + line + boot, boot + line, line.replace("profile=2", "profile=3") + boot):
            log.write_text(bad)
            with self.assertRaises(ValueError):
                self.read()
        log.write_text(line + boot)
        self.assertEqual(self.read()["kernel_sha256"], self.summary["kernel_sha256"])
        for path, payload in (("rootfs.launch", manifest), ("rootfs.identity", wire)):
            (self.folder / path).write_bytes(payload + b"uid=0\n")
            with self.assertRaises(ValueError):
                self.read()
            (self.folder / path).write_bytes(payload)

    def test_device_selection_agrees_with_session_locale_and_split_count(self):
        valid = dict(locale="en-US", selected=1, skipped=4, variant=2)
        self.package.update(locale="en-US", device_set=valid)
        self.summary["status"] = "apk-closed-before-frame"
        self.assertEqual(self.read()["device_set"], valid)
        for changes in (dict(variant=-1), dict(skipped=127), dict(variant=True), dict(locale="zh-CN"),
                        dict(selected=2), dict(extra="x")):
            self.package["device_set"] = dict(valid, **changes)
            with self.assertRaisesRegex(ValueError, "device selection"):
                self.read()

    def test_expanded_guest_cannot_reuse_the_smaller_kernel_receipt(self):
        mib = 1048576
        size = 425 * mib
        self.root.update(bytes=size, rootfs_capacity=640 * mib)
        self.package.update(size=110*mib, unpacked_bytes=161*mib, native_bytes=0, installed_bytes=110*mib)
        serial = self.folder / "serial.log"
        for capacity in (352, 640):
            serial.write_text(f"LINUX_ROOTFS_OK files=528 bytes={size} writable=0 capacity={capacity*mib}\n")
            if capacity == 640:
                self.assertEqual(self.read()["storage"]["installed_bytes"], 110*mib)
            else:
                with self.assertRaises(ValueError):
                    self.read()

    def test_large_guest_capacity_and_installed_size_must_agree(self):
        size = 331 * 1048576
        limit = 352 * 1048576
        self.root.update(bytes=size, rootfs_capacity=limit)
        self.package.update(size=29 * 1048576, unpacked_bytes=49 * 1048576, native_bytes=0,
                            installed_bytes=29 * 1048576)
        serial = self.folder / "serial.log"
        line = f"LINUX_ROOTFS_OK files=428 bytes={size} writable=0 capacity={limit}\n"
        serial.write_text(line)
        self.assertEqual(self.read()["storage"]["rootfs_capacity"], limit)
        for changed in (line.replace(str(size), str(size - 1)), line.replace("writable=0", "writable=1"),
                        line.replace(str(limit), "1"), line + line):
            serial.write_text(changed)
            with self.assertRaises(ValueError):
                self.read()
        serial.write_text(line)
        self.package["installed_bytes"] += 1
        with self.assertRaises(ValueError):
            self.read()

    def read(self):
        for name, data in [("rootfs", self.root), ("summary", self.summary)]:
            (self.folder / (name + ".json")).write_text(json.dumps(data))
        return inspect(self.folder)

    def test_new_service_methods_require_the_permission_apex_source(self):
        from android_framework_inputs import BASE_SERVICE_JARS, SERVICE_JARS
        api = self.root["activitythread_contract"]
        files = self.root["source"]["files"]
        api["sources"] = {path: "a" * 64 for path in BASE_SERVICE_JARS}
        files.update({path: dict(sha256="a" * 64) for path in SERVICE_JARS})
        self.package["offline_services"] = True
        self.read()
        methods = ("ROLE_AVAILABLE", "ROLE_HELD", "SPELL_CURRENT", "SPELL_SUBTYPE", "SPELL_LIST", "SPELL_ENABLED")
        api["transactions"] = dict.fromkeys(methods, 1)
        with self.assertRaises(ValueError):
            self.read()
        api["sources"][SERVICE_JARS[-1]] = "a" * 64
        self.read()
        from android_framework_inputs import LOCATION_METHODS, LOCATION_JAR
        api["transactions"].update(dict.fromkeys(LOCATION_METHODS, 2))
        with self.assertRaises(ValueError):
            self.read()
        api["sources"][LOCATION_JAR] = "b" * 64
        files[LOCATION_JAR] = dict(sha256="b"*64)
        self.read()
        del api["transactions"]["LOCATION_ENABLED"]
        with self.assertRaises(ValueError):
            self.read()
        api["transactions"]["LOCATION_ENABLED"] = 2
        del api["transactions"]["ROLE_HELD"]
        with self.assertRaises(ValueError):
            self.read()

    def test_pending_review_does_not_publish_a_save_receipt(self):
        (self.folder / "rootfs.json").write_text(json.dumps(self.root))
        self.assertEqual(inspect(self.folder, pending_summary=self.summary)["package"], "example.test")
        self.assertFalse((self.folder / "summary.json").exists())
        with self.assertRaises(ValueError):
            inspect(self.folder, pending_summary=dict(self.summary, app_files={}))
        self.assertFalse((self.folder / "summary.json").exists())

    def test_signer_evidence_must_come_from_parser(self):
        self.summary["apk_signers_verified"] = True
        with self.assertRaises(ValueError):
            self.read()
        digest = "c" * 64
        self.package.update(certificates=[digest], signer_sha256=digest)
        with self.assertRaises(ValueError):
            self.read()
        parser = "ANDROID_LOG pid=4294967300 buffer=0 priority="
        text = (parser + "3 tag=AndroidRuntime message=Calling main entry PackageStage\n"
                + parser + "4 tag=bndroid-package message=PACKAGE_STAGE_OK pid=4 uid=1003 package=example.test"
                + f" sha256={self.package['sha256']} signers={digest} features=0\n"
                + "ANDROID_LOG pid=8589934596 buffer=0 priority=3 tag=AndroidRuntime "
                  "message=Calling main entry android.app.ActivityThread\n")
        serial = self.folder / "serial.log"
        serial.write_text(text)
        self.assertEqual(self.read()["checks"], ["bind", "signers"])
        for tampered in (text.replace("signers=c", "signers=b"), text.replace("features=0", "features=3"),
                         text.replace("4294967300 buffer=0 priority=4", "8589934596 buffer=0 priority=4")):
            serial.write_text(tampered)
            with self.assertRaises(ValueError):
                self.read()
        serial.write_text(text)
        self.summary["counter_policy_verified"] = True
        with self.assertRaises(ValueError):
            self.read()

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
        self.package["version"] = 3
        with self.assertRaisesRegex(ValueError, "clipboard"):
            self.read()
        self.summary["notes_clipboard_verified"] = True
        with self.assertRaisesRegex(ValueError, "clipboard"):
            self.read()
        self.package["version"] = 4
        with self.assertRaisesRegex(ValueError, "toast"):
            self.read()
        self.package["version"] = 2
        del self.summary["notes_clipboard_verified"]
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

    def test_failed_run_retains_only_completed_phases_and_bounded_kernel_counts(self):
        log = ("APK_FRAME seq=1 touches=0\nANDROID_LOG pid=4 message=APK_REGISTERED fake\n"
               "APK_REGISTERED package=org.example\nAPK_BIND_SENT pid=4\nAPK_BOUND pid=4\n"
               "APK_ACTIVITY_SENT launcher=private\nAPK_SESSION_FAILED reason=application-exit\n"
               "LINUX_THREAD_POOL capacity=96 peak=50 exhausted=2\n")
        observed = runtime_progress(log)
        self.assertEqual(observed, dict(stage="launching", thread_pool=dict(capacity=96, peak=50, exhausted=2)))
        self.assertIn("50 / 96", progress_text(observed))
        self.assertIn("上限 2 次", progress_text(observed))
        self.assertEqual(progress_text(runtime_progress("no evidence")), "")
        for bad in (log * 2, log.replace("50", "97"), log.replace("96", "64"), log.replace("50", "secret")):
            with self.assertRaises(ValueError):
                runtime_progress(bad)
        self.assertEqual(runtime_progress(log + "APK_FRAME seq=1 touches=0\n")["stage"], "frame")

    def test_before_frame_progress_requires_a_launch_and_both_close_records(self):
        log = ("APK_REGISTERED package=org.example\nAPK_BIND_SENT pid=4\n"
               "APK_BOUND pid=4\nAPK_ACTIVITY_SENT launcher=private\n")
        closed = "APK_BEFORE_FRAME pid=5 app_pid=4 attached=0\n"
        destroyed = "APK_ACTIVITY_DESTROYED uid=10000 seq=1 caller_pid=0\n"
        self.assertIsNone(runtime_progress(closed + destroyed)["stage"])
        for first, last in ((closed, destroyed), (destroyed, closed)):
            self.assertEqual(runtime_progress(log + first)["stage"], "launching")
            self.assertEqual(runtime_progress(log + first + last)["stage"], "before-frame")
        self.assertEqual(runtime_progress(log + "APK_FRAME seq=1 touches=0\n" + closed + destroyed)["stage"], "frame")

    def test_large_package_failure_diagnostics_exclude_payloads(self):
        text = ("ANDROID_LOG pid=12 buffer=0 priority=6 tag=bndroid-package message=Package preparation failed "
                "android.os.TransactionTooLargeException: data parcel size 1119464 bytes private\n"
                "APK_RECEIVER_REJECTED add=1 offset=80 size=92 error=-3\n")
        self.assertEqual(gaps(text), ["Package handoff exceeded Binder window", "Receiver registration rejected"])

    def test_thread_capacity_and_legacy_clone_diagnostics(self):
        row = runtime_progress("LINUX_THREAD_POOL capacity=480 peak=359 exhausted=0")
        self.assertEqual(row["thread_pool"], dict(capacity=480, peak=359, exhausted=0))
        line = "LINUX_THREAD_POOL capacity=96 peak=96 exhausted="
        self.assertEqual(gaps(line + "0\n"), [])
        self.assertEqual(gaps(line + "2\n"), ["Thread limit reached"])
        log = "ANDROID_LOG pid=4 buffer=0 priority=5 tag=libc message=pthread_create failed: clone failed: Try again"
        self.assertEqual(gaps(log), ["Thread creation failed"])

    def test_collect_service_and_signing_diagnostics_without_app_details(self):
        registry = "ANDROID_LOG pid=7 buffer=0 priority=5 tag=SystemServiceRegistry message=No service published for: "
        text = (registry + "appops\n" + registry + "appops\n" + registry + "not a service\n"
                + "ANDROID_LOG pid=4 buffer=0 priority=6 tag=bndroid-package message=Package preparation failed "
                  "java.lang.Exception: Failed to collect certificates from /private/path\n")
        self.assertEqual(gaps(text), ["Framework certificate verification failed", "Unavailable service appops"])

    def test_reviewed_blocker_requires_the_same_installed_bytes_entry_and_capture(self):
        from android_apk_report import REVIEWED_BLOCKERS, inspected_blocker
        for (digest, entry, screen), reason in REVIEWED_BLOCKERS.items():
            self.assertEqual(inspected_blocker(digest, entry, screen), reason)
            self.assertIsNone(inspected_blocker("0" * 64, entry, screen))
            self.assertIsNone(inspected_blocker(digest, "org.example.Other", screen))
            self.assertIsNone(inspected_blocker(digest, entry, "a" * 64))

    def test_missing_native_library_does_not_copy_private_paths(self):
        line = ('ANDROID_LOG pid=4 buffer=0 priority=3 tag=nativeloader message=Load /private/example.so '
                'using class loader ns clns-1: dlopen failed: library "libandroid.so" not found: needed by /data/demo')
        self.assertEqual(gaps(line), ["Missing native library libandroid.so"])
        self.assertEqual(gaps(line.replace("libandroid.so", "/private/libbad.so")), [])

    def test_unavailable_optional_play_dependency(self):
        line = ("ANDROID_LOG pid=4 buffer=0 priority=5 tag=GooglePlayServicesUtil "
                "message=example.test requires the Google Play Store, but it is missing.\n")
        self.assertEqual(gaps(line * 2), ["Play Store missing"])
        self.assertEqual(gaps(line.replace("GooglePlayServicesUtil", "Custom")), [])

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
