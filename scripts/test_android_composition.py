"""Exercise the guest's actual conversion tables and host keyboard plans offline."""
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

import android_flow as flow
from android_touch_keys import LANGUAGE_STEPS


SOURCE = Path(__file__).resolve().parents[1] / "user/app-manager/preview"


class InputTests(unittest.TestCase):
    def test_multilingual_notebook_example(self):
        keys = []
        path = Path(__file__).resolve().parents[1] / "fixtures/art-runtime/multilingual-notes.json"
        steps = flow.load_flow(path, keyboard=keys)["steps"]
        self.assertEqual((len(steps), len(keys)), (10, 7))
        self.assertEqual(sum(len(flow.keyboard_events(text)) for text in keys), 48)
        self.assertEqual([s["tap"] for s in steps[-3:]], ["save", "clear", "restore"])
        self.assertEqual(steps[-1]["expect"], steps[-4]["expect"])
        self.assertNotEqual(steps[-2]["expect"], steps[-1]["expect"])

    def test_key_programs_are_closed_and_bound_to_the_receipt(self):
        sample = [
            dict(type="body", text="nihao", ime="pinyin", candidate=1, expect=dict(id="body", text="你好")),
            dict(type="body", text="nihongo", ime="kana", candidate=3, expect=dict(id="body", text="你好日本語")),
            dict(type="body", text="gksrmf", ime="hangul", expect=dict(id="body", text="你好日本語한글")),
        ]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "sample.json"
            path.write_text(json.dumps(dict(package="org.notes", component="org.notes.Main",
                                            install_sha256="a"*64, steps=sample)))
            keys = []
            plan = flow.load_flow(path, keyboard=keys)
            self.assertNotIn("nihongo", json.dumps(plan))
            self.assertEqual([item["length"] for item in plan["steps"]], [8, 10, 8])
            self.assertEqual(list(flow.keyboard_inputs(plan, json.dumps(keys))), keys)
            self.assertEqual(flow.keyboard_events(keys[1]), ["f4", *"nihongo", "3", "f4"])
            self.assertEqual(flow.keyboard_events(keys[2]), ["f5", *"gksrmf", "f5"])
            keys[1]["candidate"] = 2
            with self.assertRaises(ValueError):
                flow.keyboard_inputs(plan, json.dumps(keys))
        for bad in [dict(ime="kana", text="ctrl+a", candidate=1), dict(ime="kana", text="a", candidate=True),
                    dict(ime="hangul", text="1"), dict(ime="hangul", text="f"*47),
                    dict(ime="kana", text="ka", candidate=6), dict(ime="pinyin", text="a"*25, candidate=1),
                    dict(ime="f12", text="a"), dict(ime="hangul", text="a", candidate=2)]:
            with self.assertRaises(ValueError):
                flow.keyboard_events(bad)

    @unittest.skipUnless(shutil.which("javac") and shutil.which("java"), "requires Java")
    def test_composers_and_real_tablet_coordinates(self):
        program = r"""package org.bndroid.preview;
class ComposeCheck {
    static void japanese(String raw, String expected, String katakana) {
        Kana kana = new Kana();
        for (char c : raw.toCharArray()) assert kana.type(c);
        assert kana.choice(0).equals(expected) : raw + " " + kana.choice(0);
        assert kana.choice(1).equals(katakana);
        assert kana.choice(-1) == null && kana.choice(kana.count()) == null;
        kana.clear();
        assert !kana.pending();
    }

    static void korean(String raw, String expected) {
        Hangul h = new Hangul();
        String value = "";
        for (char c : raw.toCharArray()) value += h.type(c);
        value += h.current();
        assert value.equals(expected) : raw + " " + value;
    }

    public static void main(String[] args) {
        japanese("konnichiwa", "こんにちわ", "コンニチワ");
        japanese("gakkou", "がっこう", "ガッコウ");
        japanese("shin'you", "しんよう", "シンヨウ");
        japanese("kitte", "きって", "キッテ");
        japanese("kyou", "きょう", "キョウ");
        japanese("matcha", "まっちゃ", "マッチャ");
        japanese("ra-men", "らーめん", "ラーメン");
        japanese("kann", "かん", "カン");
        japanese("nihongo", "にほんご", "ニホンゴ");
        japanese("shinkansen", "しんかんせん", "シンカンセン");
        Kana kana = new Kana();
        for (char c : "nihongo".toCharArray()) kana.type(c);
        assert kana.choice(2).equals("日本語");
        kana.erase();
        assert kana.display().equals("にほんg") && kana.choice(2) == null;
        while (kana.type('a')) {}
        assert kana.spelling().length() == 40;
        korean("gksrmf", "한글");
        korean("dkssudgktpdy", "안녕하세요");
        korean("rhk", "과");
        korean("Rk", "까");
        korean("dlfrdj", "읽어");
        korean("rkqtdl", "값이");
        korean("rkqtk", "갑사");
        korean("dksw", "앉");
        korean("dkswk", "안자");
        korean("gksrnr", "한국");
        korean("gksrnrdj", "한국어");
        korean("dml", "의");
        korean("thk", "솨");
        korean("Rnf", "꿀");
        korean("Rho", "꽤");
        korean("Qkffl", "빨리");
        Hangul h = new Hangul();
        for (char c : "dksw".toCharArray()) h.type(c);
        for (String expected : new String[]{"안", "아", "ㅇ", ""}) {
            h.erase();
            assert h.current().equals(expected);
        }
        assert !h.pending();
        assert Hangul.label('r').equals("ㄱ") && Hangul.label('O').equals("ㅒ");
        assert Hangul.label('H').equals("ㅗ");
        TouchKeys keyboard = new TouchKeys();
        keyboard.open(400, false);
        String keys = "";
        for (int i = 0; i < args.length; i += 2)
            keys += (char)keyboard.target(Integer.parseInt(args[i]), Integer.parseInt(args[i+1]));
        assert keys.equals("nihongogksrmf") : keys;
    }
}
"""
        with tempfile.TemporaryDirectory() as tmp:
            test = Path(tmp) / "ComposeCheck.java"
            test.write_text(program, encoding="utf-8")
            subprocess.run(["javac", "-encoding", "UTF-8", "--release", "8", "-d", tmp, test,
                            SOURCE / "Kana.java", SOURCE / "Hangul.java", SOURCE / "TouchKeys.java"], check=True)
            taps = LANGUAGE_STEPS[17:24] + LANGUAGE_STEPS[26:32]
            subprocess.run(["java", "-ea", "-cp", tmp, "org.bndroid.preview.ComposeCheck",
                            *(str(n) for x, y, _ in taps for n in (x, y))], check=True)
