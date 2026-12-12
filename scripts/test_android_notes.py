import unittest

from android_notes import ACTIONS, DATABASE, KEYS, SPLIT, database_proof, editor_proof, text_lines, verify_text


class EditorProofTests(unittest.TestCase):
    def setUp(self):
        prefix = "ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-notes message="
        self.log = ""
        self.frames = 1
        events = 0
        for n, (_, action, details) in enumerate(ACTIONS, 1):
            while events < (SPLIT if n == 1 else len(KEYS)):
                events += 1
                self.frames += 1
                self.log += f"APK_KEY_FRAME seq={self.frames} events={events}\n"
            self.frames += 1
            self.log += f"{prefix}NOTE_{action.upper()}{details}\n"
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
                      cleared=blank, previous=partial, latest=full)
        verify_text(sample)
        for key in sample:
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                verify_text(dict(sample, **{key: partial if sample[key] != partial else full}))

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
