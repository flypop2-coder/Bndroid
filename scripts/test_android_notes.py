import unittest

from android_notes import (ACTIONS, CLIP_CLEARED, CLIP_COPIED, CLIP_CUT, CLIP_KEYS, CLIP_READY,
                           DATABASE, KEYS, SPLIT, database_proof, editor_proof, text_lines, toast_proof,
                           verify_text, verify_toast)


class EditorProofTests(unittest.TestCase):
    def setUp(self):
        self.trace(False)

    def trace(self, clipboard):
        prefix = "ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-notes message="
        self.log = prefix + CLIP_READY + "\n" if clipboard else ""
        keys = CLIP_KEYS if clipboard else KEYS
        self.frames = 1
        events = 0
        for n, (_, action, details) in enumerate(ACTIONS, 1):
            while events < (SPLIT if n == 1 else len(keys)):
                if keys[events] in ("ctrl+c", "ctrl+x"):
                    self.log += prefix + (CLIP_COPIED if keys[events] == "ctrl+c" else CLIP_CUT) + "\n"
                events += 1
                self.frames += 1
                self.log += f"APK_KEY_FRAME seq={self.frames} events={events}\n"
            self.frames += 1
            self.log += f"{prefix}NOTE_{action.upper()}{details}\n"
            if clipboard and n == 2:
                self.log += prefix + CLIP_CLEARED + "\n"
            if n == len(ACTIONS):
                self.log += prefix + DATABASE + "\n"
            self.log += f"APK_FRAME seq={self.frames} touches={n}\n"

    def test_all_editor_actions_require_matching_presentations(self):
        self.assertTrue(editor_proof(self.log, "42", self.frames))
        self.assertFalse(editor_proof(self.log, "4", self.frames))
        self.assertFalse(editor_proof(self.log, "42", self.frames - 1))
        for old, new in (("seq=3 ", "seq=2 "), ("events=4", "events=5"),
                         ("NOTE_SAVED", "OTHER"), ("NOTE_CLEARED", "OTHER"),
                         ("NOTE_RESTORED", "OTHER"), ("touches=2", "touches=3"),
                         ("NOTE_PREVIOUS version=1", "NOTE_PREVIOUS version=2"),
                         ("NOTE_LATEST", "MISSING"), ("wal=1", "wal=0"),
                         ("rollback=1", "rollback=0"), ("reopen=1", "reopen=0"),
                         ("integrity=1", "integrity=0")):
            with self.subTest(marker=old):
                self.assertFalse(editor_proof(self.log.replace(old, new), "42", self.frames))

    def test_clipboard_requires_ordered_same_process_callbacks(self):
        self.assertFalse(editor_proof(self.log, "42", self.frames, True))
        self.trace(True)
        self.assertTrue(editor_proof(self.log, "42", self.frames, True))
        self.assertFalse(editor_proof(self.log, "42", self.frames))
        for marker in [CLIP_READY, CLIP_COPIED, CLIP_CUT, CLIP_CLEARED]:
            row = next(line for line in self.log.splitlines(keepends=True) if marker in line)
            for replacement in ["", row * 2, row.replace("pid=42", "pid=43")]:
                self.assertFalse(editor_proof(self.log.replace(row, replacement), "42", self.frames, True))

    def test_both_lines_must_change_and_restore_without_the_caret(self):
        screen = bytearray(720 * 1600 * 3)
        blank = text_lines(screen)
        screen[334 * 2160 + 180 * 3] = 127
        partial = text_lines(screen)
        screen[334 * 2160 + 219 * 3] = 127
        self.assertEqual(text_lines(screen), partial)
        screen[399 * 2160 + 106 * 3] = 164
        full = text_lines(screen)
        screen[402 * 2160 + 124 * 3] = 42
        sample = dict(first=partial, typed=full, saved=full, restored=text_lines(screen),
                      cleared=blank, previous=partial, latest=full, cut=blank, pasted=full, undone=blank)
        verify_text(sample)
        for key in sample:
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                verify_text(dict(sample, **{key: partial if sample[key] != partial else full}))

    def test_toast_callbacks_follow_their_own_screen_frames(self):
        prefix = "ANDROID_LOG pid=42 buffer=0 priority=4 tag="
        note = prefix + "bndroid-notes message=NOTE_"
        preview = prefix + "bndroid-preview message=PREVIEW_TOAST_FRAME seq="
        lines = [note + "NOTIFICATIONS_DISABLED"]
        for i, cause in enumerate(("cancel", "timeout"), 1):
            _, action, details = ACTIONS[i - 1]
            lines.extend([note + action.upper() + details, f"APK_FRAME seq={i*2} touches={i}",
                          preview + f"{i*2} visible=1", note + f"TOAST_SHOWN version={i}",
                          f"APK_FRAME seq={i*2+1} touches={i}", preview + f"{i*2+1} visible=0",
                          f"APK_TOAST_HIDE id={i} reason={cause} elapsed_ms={i*1100}",
                          note + f"TOAST_HIDDEN version={i}"])
        lines.append(note + "CLEARED")
        log = "\n".join(lines)
        self.assertTrue(toast_proof(log, "42", 6))
        for line in lines:
            for change in ("", line + "\n" + line):
                self.assertFalse(toast_proof(log.replace(line, change), "42", 6))
        for old, new in (("pid=42", "pid=43"), ("seq=3", "seq=1"), ("timeout", "cancel"),
                         ("2200", "1999"), ("touches=2", "touches=3"), ("visible=1", "visible=0")):
            self.assertFalse(toast_proof(log.replace(old, new), "42", 6))

    def test_toast_needs_dark_background_and_light_lettering(self):
        after = bytes([248]) * (720 * 1600 * 3)
        visible = bytearray(after)
        with self.assertRaises(RuntimeError):
            verify_toast(visible, after)
        visible[1172*2160:1234*2160] = bytes(62 * 2160)
        with self.assertRaises(RuntimeError):
            verify_toast(visible, after)
        visible[1190*2160:1193*2160] = bytes([252]) * (3 * 2160)
        verify_toast(visible, after)

    def test_duplicate_and_missing_records_fail(self):
        self.assertFalse(editor_proof(self.log.split("\n", 1)[1], "42", self.frames))
        self.assertFalse(editor_proof(self.log + self.log, "42", self.frames))
        self.assertFalse(editor_proof(self.log + self.log.split("events=12\n")[1], "42", self.frames))

    def test_database_needs_private_io_in_the_right_process(self):
        record = "APK_PRIVATE_IO pid=42 locks=12 shared_maps=1\n"
        self.assertTrue(database_proof(record, "42"))
        for log in ("", record * 2, record.replace("42", "43"), record.replace("locks=12", "locks=0"),
                    record.replace("maps=1", "maps=0"), record.replace("locks=12", "locks=-1")):
            self.assertFalse(database_proof(log, "42"))


if __name__ == "__main__":
    unittest.main()
