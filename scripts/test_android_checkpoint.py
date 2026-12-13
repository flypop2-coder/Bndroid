"""Private app files, interrupted saves and typed input, without a local SDK."""
import hashlib
import json
import tempfile
from pathlib import Path
import unittest
from unittest.mock import patch

import android_checkpoint as checkpoint
import android_demo as demo
import android_flow as flow
import android_history as history


def wire(owner, generation=1, extra=None):
    entries = {f"{base}/org.notes": (0o701, b"") for base in checkpoint.MOUNTS}
    entries.update(extra or {})
    body = bytearray()
    for name, (mode, data) in sorted(entries.items()):
        raw = name.encode()
        body.extend(checkpoint.ENTRY.pack(len(raw), mode, len(data), 6))
        body.extend(raw)
        body.extend(data)
    header = checkpoint.HEADER.pack(checkpoint.MAGIC, owner, generation, len(entries),
                                    checkpoint.HEADER.size + len(body), bytes(32))[:-32]
    return header + hashlib.sha256(header + body).digest() + body


class CheckpointTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        base = patch.object(checkpoint, "BASE", self.folder / "app-files")
        base.start()
        self.addCleanup(base.stop)
        self.pkg = dict(package="org.notes", sha256="a"*64, signer_sha256="b"*64,
                        certificates=["b"*64], screen="window")
        self.owner = checkpoint.identity(self.pkg, "test")

    def test_identity_covers_build_split_set_account_and_signature(self):
        for change in (dict(package="org.other"), dict(sha256="d"*64), dict(install_sha256="e"*64),
                       dict(signer_sha256="c"*64, certificates=["c"*64])):
            self.assertNotEqual(self.owner, checkpoint.identity(dict(self.pkg, **change), "test"))
        self.assertNotEqual(self.owner, checkpoint.identity(self.pkg, "other"))
        for label in ("", ".", "a/b", "../x", "/tmp", "TEMP", "a"*33, "0\n"):
            with self.assertRaises(ValueError):
                checkpoint.identity(self.pkg, label)
        for change in (dict(package="../bad"), dict(temporary_contacts=True), dict(screen="application"),
                       dict(signer_sha256="d"*64)):
            with self.assertRaises(ValueError):
                checkpoint.identity(dict(self.pkg, **change), "test")
        with patch.object(demo, "preflight") as run:
            for name in ("contacts", "address", "suite", "directory"):
                with self.assertRaises(ValueError):
                    demo.launch(name, profile="test")
            run.assert_not_called()

    def test_menu_selects_saved_or_temporary_mode_explicitly(self):
        from io import StringIO
        with patch("builtins.input", side_effect=["2", "15", "16", "/tmp/input.apk", "0"]), \
                patch.object(demo, "launch") as launch, patch.object(demo, "local_path", side_effect=Path), \
                patch("sys.stdout", new=StringIO()):
            demo.menu()
        self.assertEqual([(c.args[0], c.kwargs.get("profile")) for c in launch.call_args_list],
                         [("notes", None), ("notes", "default"), ("apk", "default")])

    def test_damaged_names_and_contents_cannot_be_replayed(self):
        owner = self.owner
        file = (0o600, b"notes")
        data = wire(owner, extra={"data/user/0/org.notes/中文": file})
        self.assertEqual(checkpoint.validate(data, owner, "org.notes")["entries"], 6)
        for bad in (data[:-1], data+b"x", data[:50]+bytes(40)+data[90:], data[:-1]+b"!",
                    wire(owner, generation=0), wire(bytes(32))):
            with self.assertRaises(ValueError):
                checkpoint.validate(bad, owner, "org.notes")
        for name in ("../x", "/bad", "data/user/0/org.other", "data/user/0/org.notes/..",
                     "data/user/0/org.notes/missing/sub", "data/user/0/org.notes/\0",
                     "storage/emulated/0/Android/media/org.notes//file"):
            with self.assertRaises(ValueError):
                checkpoint.validate(wire(owner, extra={name: file}), owner, "org.notes")

    def test_interrupted_replace_leaves_original_and_new_name_is_empty(self):
        original = wire(self.owner)
        with checkpoint.session(self.pkg, "test") as save:
            self.assertEqual(save.input, checkpoint.seed(self.owner))
            self.assertFalse(save.path.exists())
            save.result = original
            save.commit()
            self.assertEqual(save.path.stat().st_mode & 0o777, 0o600)
            with self.assertRaises(ValueError), checkpoint.session(self.pkg, "test"):
                self.fail("opened simultaneously")
        with checkpoint.session(self.pkg, "test") as save:
            self.assertEqual(save.before["generation"], 1)
            save.result = wire(self.owner, 2)
            with patch("os.replace", side_effect=OSError("disk full")), self.assertRaises(OSError):
                save.commit()
            self.assertEqual(save.path.read_bytes(), original)
            self.assertFalse(list(save.path.parent.glob(".new-*")))
        with checkpoint.session(self.pkg, "other") as other:
            self.assertEqual(other.before["generation"], 0)
        with self.assertRaises(ValueError), checkpoint.session(dict(self.pkg, sha256="9"*64), "test"):
            self.fail("loaded another installation")
        save.path.unlink()
        save.path.symlink_to(self.folder / "absent")
        with self.assertRaises(OSError), checkpoint.session(self.pkg, "test"):
            self.fail("opened symlink")

    def test_receipt_needs_one_stopped_application_and_matching_generations(self):
        start = checkpoint.validate(checkpoint.seed(self.owner), self.owner, "org.notes")
        end = checkpoint.validate(wire(self.owner), self.owner, "org.notes")
        summary = dict(disk_unchanged=True, app_files=dict(slot=self.owner.hex(), input=start, output=end))
        text = ("APK_FILES_OPEN generation=0 entries=0 bytes=88\nAPK_BOUND pid=4\n"
                "APK_LIFECYCLE_COMPLETE seq=1\nAPK_FILES_SAVED pid=44 generation=1 entries=5 "
                f"bytes={end['bytes']}\nAPK_PROCESS_END pid=44 uid=10000 profile=2 reason=3 code=137\n"
                "BIONIC_DYNAMIC_RUNTIME_OK abi=70\n")
        self.assertEqual(checkpoint.proof(text, self.pkg, summary), summary["app_files"])
        for bad in (text*2, text.replace("pid=44 generation", "pid=43 generation"),
                    text.replace("entries=5", "entries=6"), text.replace("reason=3", "reason=4"),
                    text.replace("APK_LIFECYCLE_COMPLETE", "FAILED")):
            with self.assertRaises(ValueError):
                checkpoint.proof(bad, self.pkg, summary)
        with self.assertRaises(ValueError):
            checkpoint.proof(text, self.pkg, {})
        self.assertIsNone(checkpoint.proof("normal", self.pkg, {}))
        row = dict(package="org.notes", component="org.notes.Main", install_sha256="a"*64,
                   mode="window", framework_sha256="b"*64, build="x", locale=None, timezone=None,
                   status=history.PASS, gaps=[], checks=[], target=35)
        same = dict(row, app_files=summary["app_files"])
        self.assertEqual(history.index([dict(same, run="new"), dict(same, run="old"),
                                        dict(row, run="temporary")], [])["latest"], ["new", "temporary"])

    def test_typing_has_a_bound_editor_and_one_frame_per_key(self):
        path = self.folder / "input.json"
        step = dict(type="body", text="Ab", expect=dict(id="body", text="Ab"))
        raw = dict(package="org.notes", component="org.notes.Main", install_sha256="a"*64, steps=[step])
        path.write_text(json.dumps(raw))
        keys = []
        plan = flow.load_flow(path, keyboard=keys)
        self.assertEqual(list(flow.keyboard_inputs(plan, json.dumps(keys))), ["Ab"])
        self.assertNotIn("Ab", json.dumps(plan))
        package = dict(self.pkg, launcher=raw["component"], screen="capture", flow=plan)
        receipt = flow.plan_record("44", flow.encoded(plan, package))
        prefix = flow.prefix("44")
        text = "\n".join([receipt, "APK_FRAME seq=1 touches=0", prefix+"step=0 seq=1 x=-3 y=-3",
                          "APK_FRAME seq=2 touches=0", "APK_KEY_FRAME seq=2 events=1",
                          "APK_FRAME seq=3 touches=0", "APK_KEY_FRAME seq=3 events=2",
                          prefix+"step=1 seq=3 x=-1 y=-1"])+"\n"
        closed = dict(touches="0", frames="4")
        self.assertTrue(flow.proof(package, text, "44", closed))
        for bad in (text.replace("events=1", "events=2"), text.replace("FRAME seq=3", "FRAME seq=1"),
                    text.replace("x=-3", "x=0"), text.replace("APK_KEY_FRAME", "APK_FRAME_OTHER")):
            self.assertFalse(flow.proof(package, bad, "44", closed))
        with self.assertRaises(ValueError):
            flow.keyboard_inputs(plan, '["AB"]')
        for key in ("", "a"*49, "\n", "ctrl+x", "?", "输入"):
            path.write_text(json.dumps(dict(raw, steps=[dict(step, text=key)])))
            with self.assertRaises(ValueError):
                flow.load_flow(path, keyboard=[])
