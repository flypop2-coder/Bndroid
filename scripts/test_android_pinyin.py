"""Exercise the same composition engine used by the Android preview."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

SOURCE = Path(__file__).resolve().parents[1] / "user/app-manager/preview"

CHECKS = r"""
package org.bndroid.preview;

final class PinyinCheck {
    private static Pinyin typed(String text) {
        Pinyin p = new Pinyin();
        for (char ch : text.toCharArray()) p.type(ch);
        return p;
    }

    private static void take(Pinyin p, int slot, String expected) {
        Pinyin.Choice choice = p.choice(slot);
        if (choice == null || !expected.equals(choice.text))
            throw new AssertionError("Incorrect candidate for " + p.spelling());
        p.accept(choice);
    }

    public static void main(String[] args) {
        Pinyin p = typed("nihaoshijie");
        take(p, 0, "你好");
        assert p.spelling().equals("shijie");
        take(p, 0, "世界");
        assert !p.pending() && p.pages() == 0 && p.choice(0) == null;
        p = typed("ni'hao'ma");
        take(p, 0, "你好吗");
        assert !p.pending();
        take(typed("lv"), 0, "绿");
        take(typed("nv"), 0, "女");
        take(typed("xian"), 0, "现");
        take(typed("xi'an"), 0, "西安");
        take(typed("zhongwen"), 0, "中文");
        take(typed("zhong'wen"), 1, "中");
        take(typed("ta'men"), 1, "她们");
        p = typed("nihao");
        Pinyin.Choice old = p.choice(1);
        p.turn(1);
        assert p.page() == 1 && !p.choice(0).text.equals("你好");
        p.turn(-1);
        assert p.page() == 0;
        take(p, 1, "你");
        p.accept(old);
        take(p, 0, "好");
        p = typed("''a''n");
        assert p.spelling().equals("a'n");
        take(p, 0, "啊");
        assert p.spelling().equals("n") && p.choice(0) == null;
        p.erase();
        p.erase();
        assert !p.pending();
        p = typed("shi");
        assert p.pages() > 6;
        p.turn(100);
        assert p.page() == p.pages() - 1;
        p.erase();
        assert p.page() == 0 && p.choice(5) == null && p.choice(-1) == null;
        for (int n = 0; n < 60; n++) p.type('q');
        assert p.spelling().length() == Pinyin.LIMIT;
        p.clear();
        assert !p.pending() && p.choice(0) == null;
        for (String row : PinyinData.ROWS) {
            String key = row.substring(0, row.indexOf(' '));
            String words = row.substring(key.length() + 1);
            String first = key.contains("'") ? words.split("/")[0] : words.substring(0, 1);
            take(typed(key), 0, first);
        }
    }
}
"""


@unittest.skipUnless(shutil.which("javac") and shutil.which("java"), "JDK not installed")
class PinyinTests(unittest.TestCase):
    def test_preview_dictionary_and_composition(self):
        with tempfile.TemporaryDirectory() as directory:
            test = Path(directory) / "PinyinCheck.java"
            test.write_text(CHECKS, encoding="utf-8")
            subprocess.run(["javac", "--release", "8", "-encoding", "UTF-8", "-d", directory,
                            SOURCE / "Pinyin.java", SOURCE / "PinyinData.java", test], check=True)
            subprocess.run(["java", "-ea", "-cp", directory, "org.bndroid.preview.PinyinCheck"], check=True)


if __name__ == "__main__":
    unittest.main()
