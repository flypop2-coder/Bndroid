import unittest

from android_notes import ACTIONS, KEYS, editor_proof, text_lines, verify_text


class EditorProofTests(unittest.TestCase):
    def setUp(self):
        self.log = "".join(f"APK_KEY_FRAME seq={i + 1} events={i}\n" for i in range(1, len(KEYS) + 1))
        for n, (_, action) in enumerate(ACTIONS, 1):
            self.log += (f"ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-notes message=NOTE_{action.upper()}\n"
                         f"APK_FRAME seq={20 + n} touches={n}\n")

    def test_all_editor_actions_require_matching_presentations(self):
        self.assertTrue(editor_proof(self.log, "42", 23))
        self.assertFalse(editor_proof(self.log, "4", 23))
        self.assertFalse(editor_proof(self.log, "42", 22))
        for old, new in (("seq=3 ", "seq=2 "), ("events=4", "events=5"),
                         ("NOTE_SAVED", "OTHER"), ("NOTE_CLEARED", "OTHER"),
                         ("NOTE_RESTORED", "OTHER"), ("touches=2", "touches=3")):
            with self.subTest(marker=old):
                self.assertFalse(editor_proof(self.log.replace(old, new), "42", 23))

    def test_both_lines_must_change_and_restore_without_the_caret(self):
        screen = bytearray(720 * 1600 * 3)
        blank = text_lines(screen)
        screen[334 * 2160 + 180 * 3] = 127
        partial = text_lines(screen)
        screen[399 * 2160 + 106 * 3] = 164
        full = text_lines(screen)
        screen[402 * 2160 + 124 * 3] = 42
        sample = dict(typed=full, saved=full, restored=text_lines(screen), cleared=blank)
        verify_text(sample)
        for key in sample:
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                verify_text(dict(sample, **{key: partial}))

    def test_duplicate_and_missing_records_fail(self):
        self.assertFalse(editor_proof(self.log.split("\n", 1)[1], "42", 23))
        self.assertFalse(editor_proof(self.log + self.log, "42", 23))
        self.assertFalse(editor_proof(self.log + self.log.split("events=12\n")[1], "42", 23))


if __name__ == "__main__":
    unittest.main()
