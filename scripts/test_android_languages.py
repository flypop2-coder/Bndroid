"""Check resource completeness and that captured text comes from the selected language."""
import hashlib
import io
from pathlib import Path
import re
import unittest
from unittest.mock import patch
from xml.etree import ElementTree

import android_address
import android_bill
import android_demo
import android_entry
import android_relay
from android_properties import SUPPORTED_LOCALES


ROOT = Path(__file__).resolve().parents[1] / "fixtures/art-runtime"


def strings(app, tag):
    qualifier = "" if tag == "zh-CN" else "-" + tag[:2]
    path = ROOT / app / "res" / ("values" + qualifier) / "strings.xml"
    return {node.attrib["name"]: node.text.strip('"') for node in ElementTree.parse(path).findall("string")
            if node.get("translatable") != "false"}


class Languages(unittest.TestCase):
    def test_menu_carries_language_until_exit(self):
        with patch("builtins.input", side_effect=["23", "3", "21", "22", "23", "4", "2", "0"]), \
                patch("sys.stdout", new=io.StringIO()) as out, patch.object(android_demo, "launch") as start:
            android_demo.menu()
        self.assertEqual([(item.args[0], item.kwargs["locale"]) for item in start.call_args_list],
                         [("desktop", "ja-JP"), ("gestures", "ja-JP"), ("notes", "ko-KR")])
        self.assertIn("ホーム画面", out.getvalue())
        self.assertIn("홈 화면", out.getvalue())

    def test_translated_resources_keep_all_keys_and_format_arguments(self):
        def signature(table):
            return {key: sorted(re.findall(r"%\d+\$[sd]", value)) for key, value in table.items()}

        for app in ("notes", "app", "address", "bill/base", "relay"):
            reference = signature(strings(app, "zh-CN"))
            for tag in SUPPORTED_LOCALES:
                with self.subTest(app=app, tag=tag):
                    self.assertEqual(signature(strings(app, tag)), reference)

    def test_capture_plans_match_translated_text_and_preserve_user_strings(self):
        digest = "a" * 64
        info = dict(package="org.bndroid.notes", launcher="org.bndroid.notes.NoteActivity", sha256=digest)
        body = "Friday · 周五 · 金曜日 · 금요일"

        def check(plan, index, value):
            self.assertEqual(plan["steps"][index]["expect"]["sha256"], hashlib.sha256(value.encode()).hexdigest())

        for tag in SUPPORTED_LOCALES:
            with self.subTest(tag=tag):
                note = android_entry.notes_plan(info, android_entry.encode("send", body), locale=tag)
                check(note, 0, strings("notes", tag)["saved"])
                check(note, 2, body)
                address = android_address.plan(digest, 3, locale=tag)
                labels = strings("address", tag)
                for index, key in enumerate(("favorited", "loaded", None, "copied_phone", "copied_email",
                                             "loaded", "delete_prompt", "kept", "delete_prompt", "deleted"), 4):
                    check(address, index, labels[key] if key else "林小夏")
                bill = android_bill.plan(digest, locale=tag)
                values = strings("bill/base", tag)
                check(bill, 7, values["saved"])
                check(bill, 9, values["people_count"].replace("%1$d", "2"))
                check(bill, 10, values["equal"].replace("%1$d", "3").replace("%2$s", "¥100.02"))
                token = "01234567"
                relay = android_relay.plan(digest, token, locale=tag)
                check(relay, 0, strings("relay", tag)["receipt"].replace("%1$s", token))
                check(relay, 1, android_relay.EXAMPLE)
