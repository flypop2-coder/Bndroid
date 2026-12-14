"""Search aliases for the installed Android launcher APK."""
from pathlib import Path
from tempfile import TemporaryDirectory
import shutil
import subprocess
import unittest


class Phone(unittest.TestCase):
    @unittest.skipUnless(shutil.which("java") and shutil.which("javac"), "requires a JDK")
    def test_library_search_can_find_an_app_in_each_language(self):
        source = Path(__file__).resolve().parents[1] / "user/android-preview/AppSearch.java"
        with TemporaryDirectory() as tmp:
            test = Path(tmp) / "SearchTest.java"
            test.write_text("""package org.bndroid.preview;
public class SearchTest {
    public static void main(String[] args) {
        AppSearch notes = new AppSearch("メモ", "org.bndroid.notes");
        for (String word : new String[]{"Notes", "随手记", "Ｓｕｉ Ｓｈｏｕ Ｊｉ", "메모", "メモ", "めも", "ﾒﾓ"})
            assert notes.score(AppSearch.key(word)) >= 0 : word;
        assert notes.score(AppSearch.key("めも")) == 0;
        assert notes.score(AppSearch.key("メ")) == 1;
        assert notes.score(AppSearch.key("BNDROID")) == 2;
        assert notes.score(AppSearch.key("カレンダー")) < 0;
        AppSearch world = new AppSearch("世界時計", "world");
        for (String name : new String[]{"wor", "时区", "セカイドケイ", "세계 시계"})
            assert world.score(AppSearch.key(name)) >= 0;
        assert world.score("worq") < 0;
        AppSearch app = new AppSearch("Café Browser", "org.user.example");
        assert app.score(AppSearch.key("cafe browser")) == 0;
        assert app.score(AppSearch.key("Org.User.Example")) == 0;
        assert app.score(AppSearch.key("settings")) < 0;
        assert AppSearch.key("ギャラリー").equals(AppSearch.key("ぎゃらりー"));
        assert !AppSearch.key("ギャラリー").equals(AppSearch.key("きゃらりー"));
    }
}""")
            subprocess.run(["javac", "--release", "8", "-encoding", "UTF-8", "-d", tmp, source, test], check=True)
            subprocess.run(["java", "-ea", "-cp", tmp, "org.bndroid.preview.SearchTest"], check=True)
