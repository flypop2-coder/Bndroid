"""One-shot local sharing, directory constraints and reviewed screen interactions."""
import hashlib
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import android_checkpoint as checkpoint
import android_demo as demo
import android_share as share
from test_android_checkpoint import wire


class ShareTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        self.pkg = dict(package="org.notes", sha256="a"*64, signer_sha256="b"*64,
                        certificates=["b"*64], screen="window", share_out=True)
        self.data = "Bndroid\n你好 日本語 한글".encode()
        self.receipt = dict(kind="text", bytes=len(self.data), sha256=hashlib.sha256(self.data).hexdigest())
        self.env = patch.dict(os.environ, BNDROID_APK_SHARE_OUT=str(self.folder))
        self.env.start()
        self.addCleanup(self.env.stop)

    def test_share_only_reads_the_fixed_slot_on_a_new_volume(self):
        with checkpoint.session(self.pkg, None) as session:
            self.assertEqual(session.before["generation"], 0)
            self.assertIsNone(session.path)
            with self.assertRaises(ValueError):
                session.commit()
            extra = {"data/user/0/org.notes/private.txt": (0o600, b"other")}
            session.result = wire(session.owner, extra=extra)
            with self.assertRaises(ValueError):
                session.shared_bytes()
            extra["data/user/0/org.notes/bndroid-share-out.bin"] = (0o600, self.data)
            session.result = wire(session.owner, extra=extra)
            self.assertEqual(session.shared_bytes(), self.data)
            session.result += b"x"
            with self.assertRaises(ValueError):
                session.shared_bytes()
        self.assertEqual(list(self.folder.iterdir()), [])

    def test_exact_bytes_exclusive_create_and_no_host_path(self):
        with share.destination(self.pkg) as target, patch("secrets.token_hex", return_value="7"*20):
            for bad in (dict(self.receipt, bytes=1), dict(self.receipt, sha256="0"*64)):
                with self.assertRaises(ValueError):
                    share.publish(target, self.data, bad)
            self.assertFalse(list(self.folder.iterdir()))
            path = share.publish(target, self.data, self.receipt)
            self.assertEqual(path.parent, self.folder)
            self.assertEqual(path.suffix, ".txt")
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            with self.assertRaises(FileExistsError):
                share.publish(target, self.data, self.receipt)
            self.assertEqual(path.read_bytes(), self.data)
            unknown = share.publish(target, self.data, dict(self.receipt, kind="stream"))
            self.assertEqual(unknown.suffix, ".bin")
            self.assertEqual(unknown.read_bytes(), self.data)

    def test_no_implicit_access_and_no_profile(self):
        link = self.folder / "link"
        link.symlink_to(self.folder, target_is_directory=True)
        with self.assertRaises(ValueError):
            share.directory(link)
        with share.destination({}) as target:
            self.assertIsNone(target)
        self.assertNotIn("BNDROID_APK_SHARE_OUT", demo.environment())
        for kw in (dict(profile="work"), dict(tcp=[]), dict(temporary_contacts=True),
                   dict(capture=True), dict(share_action="share"),
                   dict(capture=True, share_action="../share", share_text="text")):
            with self.assertRaises(ValueError):
                demo.launch("notes", share_out=self.folder, **kw)
        with self.assertRaises(ValueError), checkpoint.session(self.pkg, "work"):
            self.fail("saved profile used for export")

    def test_ordered_share_control_copy_and_confirm(self):
        p = share.prefix("44")
        state = dict(slot=checkpoint.identity(self.pkg, "share-out").hex(),
                     input=dict(generation=0), output=dict(generation=1))
        pkg = dict(self.pkg, screen="capture", share_action="share")
        log = p.replace("SHARE_", "CONTROL id=share x=270 y=120\n")
        for i, ((x, y), action) in enumerate([((270, 120), "ready"), (share.COPY, "copied"),
                                               (share.SAVE["text"], "queued"), (share.CLOSE, "closed")], 1):
            log += "".join(f"APK_POINTER action={a} x={x} y={y}\n" for a in (0, 1))
            if i == 1:
                log += p + "OPEN chooser=1 kind=text\n"
            if i == 3:
                log += p + "QUEUE kind=text bytes={bytes} sha256={sha256}\n".format(**self.receipt)
            log += f"APK_FRAME seq={2*i} touches={i}\n{p}FRAME state={action} seq={2*i}\n"
        end = "APK_SCREEN_CLOSED frames=8 touches=4\nAPK_PROCESS_END pid=44\n"
        self.assertIsNone(share.proof(end, self.pkg, state))
        self.assertEqual(share.proof(log + end, pkg, state), self.receipt)
        for bad in (log.replace("y=1326", "y=1200"), log.replace("copied", "ready"),
                    log.replace("id=share", "id=other"), log.replace("pid=44", "pid=45"),
                    log.replace("touches=4", "touches=3"), log.replace("state=ready", "state=closed"),
                    log.replace("kind=text", "kind=stream", 1), log + log):
            with self.assertRaises(ValueError):
                share.proof(bad + end, pkg, state)

    def test_menu_uses_chosen_language_and_ignores_blank_directory(self):
        answers = ["23", "4", "24", "", "24", str(self.folder), "0"]
        with patch("builtins.input", side_effect=answers), patch("builtins.print"), patch.object(demo, "launch") as run:
            demo.menu()
            run.assert_called_once_with("notes", interactive=True, locale="ko-KR", share_out=self.folder)
