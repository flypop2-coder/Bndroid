import base64
import unittest

from android_boot import digest, record
from android_pair import display_label, external_proof, file_proof, proof, send_proof, send_screens, transfer_proof


class PairEvidence(unittest.TestCase):
    def setUp(self):
        apps = [dict(package=p, launcher=p + ".Main", target=35, version=3,
                     uid=10000+i, sha256=str(i) * 64, signer_sha256="a"*64, locale="ko-KR", timezone="UTC") for i, p in enumerate(("org.memo", "org.clock"))]
        self.package = apps[0]
        self.package["peer"] = apps[1]
        lines = []
        for i, app in enumerate(apps):
            app["boot_identity_sha256"] = digest(record(app))
            lines.append(f"LINUX_APK_IDENTITY package={app['package']} sha256={app['sha256']} "
                         f"manager={1 + i*5} profile={2 + i*5}")
        lines.append("LINUX_ROOTFS_OK files=538")
        for i, app in enumerate(apps):
            pid, uid, name = 4 + i*4, app["uid"], app["package"]
            lines.extend([f"APK_REGISTERED pid={pid} package={name} launcher={name}.Main target=35 "
                          f"version=3 uid={uid} sha256={app['sha256']}",
                          f"ANDROID_LOG pid={2**32+pid} buffer=0 priority=4 tag=bndroid-package "
                          f"message=PACKAGE_STAGE_OK pid={pid} uid=1003 package={name} sha256={app['sha256']} "
                          f"signers={app['signer_sha256']} features=3 timezone=UTC locale=ko-KR",
                          f"ACTIVITY_THREAD_ATTACHED pid={pid} uid={uid} profile=2 seq=1",
                          f"APK_BOUND pid={pid} uid={uid} seq=1 package={name}",
                          f"APK_ACTIVITY_STARTED pid={pid} uid={uid} seq=1 launcher={name}.Main"])
        for i in [1, 0, 1]:
            lines.append("APK_OVERVIEW_STOPPED depth=0")
            lines.append(f"APK_PAIR_PARKED lane={i}")
            if lines.count("APK_OVERVIEW_STOPPED depth=0") > 1:
                lines.extend([f"APK_PAIR_SWITCH from={i} to={1-i}", "APK_OVERVIEW_RESUMED depth=0"])
        for i, app in enumerate(apps):
            pid = 4 + i*4
            lines.extend([f"APK_SCREEN_CLOSED pid={pid+1} app_pid={pid} frames=10",
                          f"APK_LIFECYCLE_COMPLETE pid={pid+1} app_pid={pid} seq=1",
                          f"ACTIVITY_THREAD_DEAD pid={pid} uid={app['uid']} profile=2 seq=1"])
        lines += ["LINUX_BINDER_OK opened=12 closed=12 connections=0 transactions=0 buffers=0 "
                  "nodes=0 references=0 call_frames=0 pending_fds=0",
                  "LINUX_THREADS_OK created=41 reaped=41 live=0 waiting=0",
                  "BIONIC_DYNAMIC_RUNTIME_OK native_processes=10 native_reaped=10 native_killed=4 native_exits=6 "
                  "remaining_processes=1 native_handles=0 live_anonymous_pages=0 live_anonymous_tables=0 "
                  "live_file_descriptions=0"]
        self.log = "\n".join(lines) + "\n"

    def test_peer_label_follows_language_and_never_injects_properties(self):
        source = "application-label:'Clock'\napplication-label-ja:'時計'\napplication-label-zh-CN:'时钟'\n"
        for locale, expected in (("en-US", "Clock"), ("zh-CN", "时钟"), ("ja-JP", "時計"), ("ko-KR", "Clock")):
            encoded = display_label(source, locale, "org.demo")
            self.assertEqual(base64.b64decode(encoded).decode(), expected)
        encoded = display_label("application-label:'Bad\nuid=0'", "en-US", "org.demo")
        self.assertEqual(base64.b64decode(encoded), b"demo")

    def test_clipboard_requires_both_foreground_changes_and_callbacks(self):
        keys = [f"APK_KEY_FRAME seq={i+3} events={i}" for i in range(1, 16)]
        lines = [*keys[:11], "APK_PAIR_SWITCH from=0 to=1", "message=COUNTER_CLIP_CHANGED",
                 "message=Displayed count=41", "message=COUNTER_CLIP_PASTED",
                 "message=Displayed count=42", "message=COUNTER_CLIP_COPIED",
                 "message=COUNTER_CLIP_CHANGED", "APK_PAIR_SWITCH from=1 to=0",
                 "message=PREVIEW_PARENT_FRAME seq=41", *keys[11:]]
        transfer_proof("\n".join(lines) + "\n")
        for i in range(len(lines)):
            with self.subTest(index=i), self.assertRaises(ValueError):
                transfer_proof("\n".join(lines[:i] + lines[i+1:]) + "\n")
        lines[11], lines[12] = lines[12], lines[11]
        with self.assertRaises(ValueError):
            transfer_proof("\n".join(lines) + "\n")

    def test_send_requires_one_delivery_after_stop_and_before_resume(self):
        lines = ["message=Displayed count=43", "message=PREVIEW_SHARE_TARGET_AVAILABLE",
                 "message=PREVIEW_SHARE_FRAME state=ready seq=26", "APK_PAIR_SEND from=1 to=0",
                 "APK_OVERVIEW_PAUSED", "APK_OVERVIEW_STOPPED", "APK_PAIR_SWITCH from=1 to=0",
                 "APK_PAIR_DELIVER target=org.bndroid.notes", "message=NOTE_SEND_RECEIVED",
                 "APK_OVERVIEW_RESUMED", "message=PREVIEW_PARENT_FRAME"]
        send_proof("\n".join(lines))
        for i in range(len(lines)):
            with self.subTest(index=i), self.assertRaises(ValueError):
                send_proof("\n".join(lines[:i] + lines[i+1:]))
        with self.assertRaises(ValueError):
            send_proof("\n".join(lines + [lines[8]]))
        lines[7], lines[9] = lines[9], lines[7]
        with self.assertRaises(ValueError):
            send_proof("\n".join(lines))

    def test_external_picture_requires_original_digest_and_send_direction(self):
        sha = "a" * 64
        package = dict(document=dict(sha256=sha, size=345, mime="image/png"),
                       pair_action="share", peer=dict(package="org.bndroid.notes"))
        preview = "ANDROID_LOG pid=123 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
        log = "\n".join([preview + "CONTROL id=share x=200 y=100", preview + "DOCUMENT_OPEN mode=r sha256=" + sha,
                         preview + "SHARE_FILE_READY kind=2", preview + "SHARE_FRAME state=ready seq=3",
                         "APK_PAIR_FILE from=0 to=1 kind=2 bytes=345", "APK_OVERVIEW_PAUSED depth=0",
                         "APK_OVERVIEW_STOPPED depth=0", "APK_PAIR_SWITCH from=0 to=1",
                         "APK_PAIR_INBOX target=org.bndroid.notes kind=2 generation=1",
                         "message=NOTE_INBOX_DIGEST sha256=" + sha, "message=NOTE_INBOX_CHECK size=345 previous=0",
                         "message=NOTE_IMAGE_RECEIVED width=64 height=12", "APK_PAIR_SWITCH from=1 to=0",
                         preview + "CONTROL id=share x=200 y=100"]) + "\n"
        external_proof(log, package, "123")
        for field in ("from=0", "generation=1", "bytes=345", "DIGEST sha256=a", "size=345", "pid=123"):
            with self.assertRaises(ValueError):
                external_proof(log.replace(field, "unexpected", 1), package, "123")

    def test_image_delivery_requires_matching_file_and_replacement_checks(self):
        lines = ["message=NOTE_SEND_RECEIVED"]
        for index in range(2):
            lines += [f"message=Displayed count={44+index}", "message=PREVIEW_SHARE_OPEN chooser=1 kind=stream",
                      "message=PREVIEW_SHARE_FILE_READY kind=2", "message=PREVIEW_SHARE_FRAME state=ready seq=1",
                      "APK_PAIR_FILE from=1 to=0 kind=2 bytes=12345", "APK_OVERVIEW_PAUSED depth=0",
                      "APK_OVERVIEW_STOPPED depth=0", "APK_PAIR_SWITCH from=1 to=0",
                      f"APK_PAIR_INBOX target=org.bndroid.notes kind=2 generation={index+1}",
                      f"message=NOTE_INBOX_CHECK size=12345 previous={index}",
                      "message=NOTE_IMAGE_RECEIVED width=1200 height=540"]
        lines += ["message=NOTE_IMAGE_CLOSED"]
        log = "\n".join(lines) + "\n"
        file_proof(log)
        for old, new in [("from=1 to=0", "from=0 to=1"), ("kind=2", "kind=16"),
                         ("size=12345", "size=12344"), ("previous=1", "previous=0"),
                         ("generation=2", "generation=1"), ("APK_OVERVIEW_STOPPED", "STOP"),
                         ("NOTE_IMAGE_CLOSED", "CANCEL"), ("width=1200", "width=500")]:
            with self.assertRaises(ValueError):
                file_proof(log.replace(old, new, 1))

    def test_only_carets_may_differ_across_share_and_paste(self):
        frames = {n: bytearray(2160*450) for n in ("pasted", "shared", "separate", "reference", "send-reference")}

        def pixel(name, x, y):
            frames[name][y*2160+x*3] ^= 255

        pixel("pasted", 230, 340)
        for name in ("shared", "separate", "send-reference"):
            pixel(name, 90, 420)
        pixel("shared", 124, 420)
        pixel("separate", 167, 420)
        for name in ("separate", "send-reference"):
            pixel(name, 140, 420)
        send_screens(frames)
        for name, x, y in [("shared", 90, 420), ("separate", 140, 420), ("shared", 147, 345)]:
            pixel(name, x, y)
            with self.assertRaises(ValueError):
                send_screens(frames)
            pixel(name, x, y)

    def test_single_boot_two_distinct_tasks(self):
        self.assertEqual(proof(self.log, self.package, True), 2)

    def test_reject_incomplete_or_mixed_sessions(self):
        for before, after in [("uid=10001", "uid=10000"), ("pid=8 ", "pid=4 "),
                              ("locale=ko-KR", "locale=en-US"), ("signers=a", "signers=b"),
                              ("pending_fds=0", "pending_fds=1"),
                              ("lane=1", "lane=0"), ("from=1 to=0", "from=0 to=1"),
                              ("APK_BOUND", "APK_BIND_SENT"), ("live=0", "live=2"),
                              ("frames=10", "frames=0"), ("native_reaped=10", "native_reaped=9"),
                              ("LINUX_ROOTFS_OK", "LINUX_ROOTFS_OK files=42\nLINUX_ROOTFS_OK")]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                proof(self.log.replace(before, after), self.package, True)

    def test_window_does_not_require_automatic_switches(self):
        log = "\n".join(l for l in self.log.splitlines() if "APK_PAIR_" not in l) + "\n"
        self.assertEqual(proof(log, self.package, False), 0)
        with self.assertRaises(ValueError):
            proof(log, self.package, True)
