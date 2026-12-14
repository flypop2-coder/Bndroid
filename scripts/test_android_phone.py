"""The phone shortcut always uses the same disposable SDK device."""
from dataclasses import replace
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, mock
import argparse
import io
import shutil
import subprocess
import unittest

import android_bill
import android_demo
import android_device
from android_device_apps import Application
from android_phone import prepare_phone, samples, verify


class Phone(TestCase):
    def setUp(self):
        self.choices = samples()
        self.examples = [Application(name, "1", digest, [signer], (path,))
                         for path, name, digest, signer in self.choices]
        self.bill = Application(android_bill.PACKAGE, "2", "a"*64, [android_bill.CERT],
                                tuple(Path(str(i)+".apk") for i in range(4)))

    @unittest.skipUnless(shutil.which("java") and shutil.which("javac"), "requires a JDK")
    def test_library_search_can_find_an_app_in_each_language(self):
        source = Path(__file__).resolve().parents[1] / "user/android-home/AppSearch.java"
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

    @unittest.skipUnless(shutil.which("java") and shutil.which("javac"), "requires a JDK")
    def test_every_wall_and_brightness_round_trips_across_a_paired_task_switch(self):
        source = Path(__file__).resolve().parents[1] / "user/app-manager/preview/ShellPreferences.java"
        with TemporaryDirectory() as tmp:
            test = Path(tmp) / "PreferenceTest.java"
            test.write_text("""package org.bndroid.preview;
public class PreferenceTest {
    public static void main(String[] args) {
        boolean[] used = new boolean[4096];
        for (int scene=0;scene<3;scene++) for (int dim=0;dim<=156;dim++)
            for (int locale=0;locale<4;locale++) for (int v=0;v<=1;v++) {
                int packed = new ShellPreferences(dim,locale,scene,v==1).pack();
                assert !used[packed];
                used[packed] = true;
                if (scene < 2) assert packed == (dim | (locale<<8) | (v<<10) | (scene<<11));
                ShellPreferences result = ShellPreferences.unpack(packed);
                assert result.dim == dim && result.wallpaper == scene;
                assert result.language == locale && result.light == (v==1);
            }
        for (int i=0;i<4096;i++) assert used[i] == (ShellPreferences.unpack(i) != null);
        assert ShellPreferences.unpack(-1) == null && ShellPreferences.unpack(4096) == null;
    }
}""")
            subprocess.run(["javac", "--release", "8", "-encoding", "UTF-8", "-d", tmp, source, test], check=True)
            subprocess.run(["java", "-ea", "-cp", tmp, "org.bndroid.preview.PreferenceTest"], check=True)

    @unittest.skipUnless(shutil.which("java") and shutil.which("javac"), "requires a JDK")
    def test_bottom_gesture_ignores_render_delay_and_accounts_for_real_holds(self):
        source = Path(__file__).resolve().parents[1] / "user/app-manager/preview/GestureHold.java"
        with TemporaryDirectory() as tmp:
            test = Path(tmp) / "HoldTest.java"
            test.write_text("""package org.bndroid.preview;
public class HoldTest {
    public static void main(String[] args) {
        GestureHold hold = new GestureHold();
        hold.reset(360,1584);
        hold.motion(360,720);
        // Release is already queued. A long frame is not an idle input poll.
        assert hold.showHome(864);
        hold.idle(3800);
        hold.idle(3950);
        assert hold.showHome(864);
        hold.motion(364,713);
        hold.idle(4060);
        assert !hold.showHome(871);
        hold.motion(360,520);
        assert hold.showHome(1064);
        assert !hold.showHome(479);
        hold.idle(5800);
        hold.idle(6250);
        assert !hold.showHome(1064);
        hold.reset(340,1588);
        assert hold.showHome(480);
    }
}""")
            subprocess.run(["javac", "--release", "8", "-d", tmp, source, test], check=True)
            subprocess.run(["java", "-ea", "-cp", tmp, "org.bndroid.preview.HoldTest"], check=True)

    def test_phone_without_optional_local_apks(self):
        verify([self.bill], [])
        verify(self.examples + [self.bill], self.choices)
        for item, sample in zip(self.choices, self.examples):
            verify([sample, self.bill], [item])
        for changed in (replace(self.bill, name="other.example"), replace(self.bill, signers=["a"*64]),
                        replace(self.bill, paths=()), replace(self.bill, version="1")):
            with self.assertRaises(ValueError):
                verify([changed], [])

    def test_phone_does_not_install_other_local_apks(self):
        first = self.examples[0]
        for changed in (replace(first, name="org.bndroid.example"), replace(first, signers=[android_bill.CERT]),
                        replace(first, install_sha256="f"*64), replace(first, paths=())):
            with self.assertRaises(ValueError):
                verify([changed, self.bill], self.choices[:1])
        with self.assertRaises(ValueError):
            verify([self.bill], self.choices)
        with TemporaryDirectory() as work:
            folder = Path(work)
            link = folder / "symlink.apk"
            link.symlink_to("unused.apk")
            with mock.patch("android_phone.samples", return_value=[(link, "app", "digest", "signer")]), \
                    self.assertRaises(ValueError):
                prepare_phone(folder, mock.Mock(), "zh-CN")

    def test_demo_is_explicit_and_offline(self):
        args = dict(android=False, demo="phone", check_home=True, capture=True, install=None, locale="ja-JP")
        self.assertTrue(android_device.validate_options(argparse.Namespace(**args)))
        for override in (dict(online=True), dict(install=["x.apk"]), dict(capture=False),
                         dict(photos=["path"]), dict(profile="work"), dict(settle=0)):
            with self.assertRaises(ValueError):
                android_device.validate_options(argparse.Namespace(**{**args, **override}))
        with self.assertRaises(ValueError):
            android_device.run(phone=True, online=True)

    def test_double_click_menu_uses_selected_language(self):
        with mock.patch("builtins.input", side_effect=["23", "4", "31", "0"]), \
                mock.patch("sys.stdout", new=io.StringIO()), mock.patch("android_device.run") as start:
            android_demo.menu()
        start.assert_called_once_with(locale="ko-KR", phone=True)
