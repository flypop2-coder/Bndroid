"""Host-only launcher tests. Guests run through the explicit suite option."""
import io
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import android_demo as demo
from android_gallery import BILL, CLOCK, OPENCALC, SCENES, gallery


class DemoTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def test_apple_silicon_acceleration_and_session_isolation(self):
        help_text = subprocess.CompletedProcess([], 0, "Accelerators supported\nhvf\ntcg\n")
        with patch.dict(os.environ, {"BNDROID_APK": "other.apk", "BNDROID_APK_SCREEN": "--window",
                                     "BNDROID_APK_CRASH_PROBE": "1", "BNDROID_KEEP_RUNTIME_IMAGES": "1"},
                        clear=True), patch("platform.system", return_value="Darwin"), \
                patch("platform.machine", return_value="arm64"), patch("subprocess.run", return_value=help_text):
            env = demo.environment()
            self.assertEqual(env["BNDROID_ART_ACCEL"], "hvf")
            self.assertEqual(env["BNDROID_KEEP_RUNTIME_IMAGES"], "0")
            self.assertFalse(any(k.startswith("BNDROID_APK") for k in env))
            with patch.dict(os.environ, {"BNDROID_GIC_VERSION": "3"}):
                self.assertEqual(demo.environment()["BNDROID_ART_ACCEL"], "tcg")
            with patch.dict(os.environ, {"BNDROID_GIC_VERSION": "3,secure=on"}), self.assertRaises(ValueError):
                demo.environment()
            help_text.stdout = "tcg\n"
            self.assertEqual(demo.environment()["BNDROID_ART_ACCEL"], "tcg")
            os.environ["BNDROID_ART_ACCEL"] = "bad"
            with self.assertRaises(ValueError):
                demo.environment()

    def test_automatic_share_requires_explicit_task_document_and_control(self):
        with patch.object(demo, "environment", side_effect=AssertionError("unexpected build")):
            for flags in [dict(pair_notes=True, pair_with="x.apk"),
                          dict(pair_notes=True, share_out=self.root),
                          dict(pair_notes=True, send_to_notes="share"),
                          dict(pair_notes=True, capture=True, send_to_notes="share"),
                          dict(capture=True, open_file="a.png", send_to_notes="share"),
                          dict(pair_notes=True, open_file="a.png", capture=True, send_to_notes="a/b"),
                          dict(pair_notes=True, tcp="example.org:80")]:
                with self.assertRaises(ValueError):
                    demo.launch("apk", **flags)

    def test_guide_requires_no_sdk_or_vm(self):
        launcher = demo.ROOT / "Bndroid.command"
        for args, answers in [(["--guide"], ""), ([], "？\n0\n")]:
            result = subprocess.run([launcher, *args], input=answers, text=True, check=True,
                                    env=dict(os.environ, ANDROID_SDK_ROOT=str(self.root)),
                                    capture_output=True, timeout=240)
            self.assertIn("Android 应用快速上手", result.stdout)
            self.assertIn("--suite --with-clock --with-opencalc", result.stdout)
            self.assertIn("F12", result.stdout)

    def test_scenario_receives_typed_paths(self):
        with patch.object(demo, "launch") as run:
            demo.scenario(dict(route="guest", args={"name":"apk", "apk":"input.apk", "photos":["a", "b"]}))
            run.assert_called_once_with(name="apk", apk=Path("input.apk"), photos=[Path("a"), Path("b")])
        with self.assertRaises(ValueError):
            demo.scenario(dict(route="android", args={"installs":["任意.apk"], "locale":"ko-KR"}))

    def test_received_descriptor_is_closed_before_launch(self):
        with tempfile.TemporaryFile() as req:
            req.write(b'{"route":"guest","args":{"name":"check"}}')
            req.seek(0)
            fd = os.dup(req.fileno())
            def verify(**kw):
                self.assertEqual(kw, {"name":"check"})
                with self.assertRaises(OSError):
                    os.fstat(fd)
            with patch("sys.argv", ["runner", "--scenario-fd", str(fd)]), patch.object(demo, "launch", verify):
                self.assertEqual(demo.main(), 0)

    def test_local_paths_are_always_one_argument(self):
        path = self.root / "我的 $demo; --notes.apk"
        path.touch()
        cmd = demo.command("apk", False, path, "demo.Main")
        self.assertEqual(cmd[1:], ["--window", "--component", "demo.Main", "--", path.resolve()])
        self.assertEqual(demo.local_path("'" + str(path) + "' "), path.resolve())
        self.assertEqual(demo.local_path(str(path).replace(" ", "\\ ")), path.resolve())
        with self.assertRaises(ValueError):
            demo.local_path("one.apk other.apk")
        self.assertEqual(demo.command("notes", False)[1:], ["--window", "--notes"])
        self.assertEqual(demo.command("counter", True)[1:], ["--capture", "--native"])
        self.assertEqual(demo.command("paint", True)[-3:], ["--app", "paint", "--capture"])
        self.assertEqual(demo.command("clock", False)[-3:], ["--app", "clock", "--window"])

    def test_calculator_checks_pinned_inputs_and_only_automates_captures(self):
        from android_flow import load_flow
        plan = load_flow(demo.CALC_FLOW)
        path = self.root / "application.apk"
        path.touch()
        info = dict(package=plan["package"], default=plan["component"], apk_sha256=plan["install_sha256"],
                    install_sha256=plan["install_sha256"], configuration_splits=[], issues=[],
                    entries={plan["component"]: True}, signers=[demo.CALC_CERT])
        with patch.object(demo, "CALC_APK", path), patch.object(demo, "inspect_apk", return_value=info), \
                patch.object(demo, "run") as run:
            env = {}
            demo.calculator(env, True)
            self.assertIn("BNDROID_APK_FLOW", run.call_args.args[1])
            self.assertEqual(env, {})
            demo.calculator(env, False)
            self.assertNotIn("BNDROID_APK_FLOW", run.call_args.args[1])
            info["signers"] = ["b" * 64]
            with self.assertRaisesRegex(ValueError, "签名"):
                demo.calculator(env, True)
            self.assertEqual(run.call_count, 2)

    def test_eight_capture_suite_and_the_two_distinct_address_books(self):
        cases = []
        def capture(case, env, save):
            self.assertTrue(save)
            cases.append(case)
            return self.root / ("check." + case)
        with patch.object(demo, "RUNS", self.root), patch.object(demo, "environment", return_value={}), \
                patch.object(demo, "preflight"), patch.object(demo, "run_demo", side_effect=capture), \
                patch.object(demo, "report") as report:
            demo.launch("suite", with_clock=True, with_bill=True, with_opencalc=True,
                        with_address=True, with_contacts=True)
            self.assertEqual(cases, list(demo.REVIEW_CASES))
            self.assertEqual(cases[-2:], ["address", "contacts"])
            self.assertEqual(len(cases), 8)
            report.assert_called_once_with([self.root / ("check." + case) for case in cases])
        self.assertEqual(demo.command("contacts", False)[-3:], ["--app", "contacts", "--window"])

    def test_suite_continues_after_failure_without_publishing_a_pass(self):
        with patch.object(demo, "RUNS", self.root), patch.object(demo, "environment", return_value={}), \
                patch.object(demo, "preflight"), patch.object(demo, "run") as run, patch.object(demo, "report") as report:
            run.side_effect = [ValueError("first"), self.root, self.root]
            with self.assertRaisesRegex(ValueError, "first"):
                demo.launch("suite")
            self.assertEqual([call.args[0] for call in run.call_args_list], list(demo.DEMOS))
            self.assertTrue(all(call.kwargs["capture"] for call in run.call_args_list))
            report.assert_not_called()

    def test_gallery_describes_only_verified_factory_defaults(self):
        from android_gallery import flag_note
        table = dict(files_sha256="b" * 64, flags=2722, samples=45)
        item = dict(checks=["Aconfig"], aconfig=table)
        old = dict(checks=[])
        self.assertEqual(flag_note({"paint": (old, {})}), "")
        cases = {"paint": (item, {}), "counter": (item, {})}
        self.assertIn("抽查 45 项", flag_note(cases))
        cases["counter"] = old, {}
        self.assertIn("旧记录", flag_note(cases))
        cases["counter"] = dict(item, aconfig=dict(table, files_sha256="c" * 64)), {}
        self.assertIn("不同", flag_note(cases))

    def test_gallery_reviews_three_distinct_demos_on_one_framework(self):
        folders = [self.root / ("check." + key) for key in demo.DEMOS]
        for path in folders:
            path.mkdir()
        def validate(folder):
            key = folder.name.split(".")[1]
            row = dict(run=folder.name, package=demo.DEMOS[key][1], component="x.Entry", target=36,
                       framework_sha256="a" * 64, build="build", minimum=28, mode="capture", abi="DEX",
                       sha256="b" * 64, status="framework-apk-passed", checks=["bind"], gaps=[])
            shots = {scene + ".png": "c" * 64 for scene, _ in SCENES[key][-1]}
            return key, row, shots
        with patch.object(demo, "RUNS", self.root), patch.object(demo, "validate_capture", side_effect=validate), \
                patch("sys.stdout", new=io.StringIO()):
            output = demo.report(folders[::-1])
            html = output.read_text()
            self.assertEqual(html.count("<img "), 16)
            self.assertEqual(html.count(" checked>"), 3)
            self.assertNotIn("https://", html)
            self.assertNotIn("<script", html)
            self.assertIn("../check.counter/updated.png", html)
            self.assertTrue(output.with_name("report.json").is_file())
            with self.assertRaisesRegex(ValueError, "重复"):
                demo.report([folders[0], folders[0], folders[2]])
            with self.assertRaisesRegex(ValueError, "目录"):
                demo.report([self.root / "wrong", *folders[1:]])
            records = [validate(f) for f in folders]
            records[-1][1]["build"] = "other"
            with patch.object(demo, "validate_capture", side_effect=records), self.assertRaisesRegex(ValueError, "框架"):
                demo.report(folders)
            records[1][1]["checks"].append("clipboard")
            records[1][2].update({name + ".png": "d" * 64 for name in ["cut", "pasted", "undone"]})
            updated = gallery({key: (row, shots) for key, row, shots in records})
            self.assertEqual(updated.count("<img "), 19)
            self.assertIn("撤销粘贴", updated)
            records[1][1]["checks"].append("toast")
            records[1][2]["toast.png"] = "e" * 64
            updated = gallery({key: (row, shots) for key, row, shots in records})
            self.assertEqual(updated.count("<img "), 20)
            self.assertIn("保存提示", updated)
            records[2][1]["checks"].append("stack")
            records[2][2].update({name + ".png": "f" * 64 for name in ("steps", "chosen", "kept")})
            updated = gallery({key: (row, shots) for key, row, shots in records})
            self.assertEqual(updated.count("<img "), 23)
            self.assertIn("加 5 并返回", updated)
            records[2][1]["checks"].append("panel")
            records[2][2].update({key + ".png": "f" * 64 for key in ("confirm", "retained")})
            panel = gallery({key: (row, shots) for key, row, shots in records})
            self.assertEqual(panel.count("<img "), 25)
            self.assertIn("确认清零", panel)
            top = {key: (row, shots) for key, row, shots in records}
            _, counter, images = records[2]
            top["counter"] = (dict(counter, checks=[*counter["checks"], "singleTop"]), dict(images))
            with self.assertRaisesRegex(ValueError, "截图集合"):
                gallery(top)
            top["counter"][1].update({"large.png": "1"*64, "small.png": "2"*64})
            top["counter"][0]["manager_sha256"] = "c" * 64
            ranges = gallery(top)
            self.assertIn("不同版本的运行记录", ranges)
            self.assertIn("管理器 " + "c" * 12, ranges)
            self.assertEqual(ranges.count("<img "), 27)
            self.assertLess(ranges.index("steps.png"), ranges.index("large.png"))
            self.assertLess(ranges.index("large.png"), ranges.index("small.png"))
            self.assertLess(ranges.index("small.png"), ranges.index("chosen.png"))
            records[2][1]["build"] = "build"
            clock = self.root / "check.clock"
            clock.mkdir()
            row = dict(records[0][1], run=clock.name, package=demo.ALL_DEMOS["clock"][1], checks=["tabs", "stopwatch"])
            hashes = {key + ".png": "e" * 64 for key, _ in CLOCK[-1]}
            with patch.object(demo, "validate_capture", side_effect=[*records, ("clock", row, hashes)]):
                four = demo.report([*folders, clock]).read_text()
            self.assertEqual(four.count("<img "), 33)
            self.assertIn("../check.clock/elapsed.png", four)
            self.assertIn("持续走时", four)
            calc = self.root / "check.calculator"
            calc_row = dict(row, package=demo.REVIEW_CASES["opencalc"][1], run=calc.name, checks=["flow"])
            calc_shots = {key + ".png": "a" * 64 for key, _ in OPENCALC[-1]}
            mixed = [*records, ("clock", row, hashes), ("opencalc", calc_row, calc_shots)]
            with patch.object(demo, "validate_capture", side_effect=mixed):
                five = demo.report([*folders, clock, calc]).read_text()
            self.assertEqual(five.count("<img "), 38)
            self.assertIn("5 项通过", five)
            self.assertIn("../check.calculator/step_04.png", five)
            bill = self.root / "check.bill"
            bill_row = dict(row, package=demo.REVIEW_CASES["bill"][1], run=bill.name, checks=["flow"])
            bill_shots = {key + ".png": "f" * 64 for key, _ in BILL[-1]}
            with patch.object(demo, "validate_capture", side_effect=[*mixed, ("bill", bill_row, bill_shots)]):
                six = demo.report([*folders, clock, calc, bill]).read_text()
            self.assertEqual(six.count("<img "), 46)
            self.assertIn("6 项通过", six)
            self.assertIn("../check.bill/step_07.png", six)
            self.assertIn("部分历史记录", six)
            draft_row = dict(bill_row, checks=["flow", "draft-restore"])
            draft_shots = {**bill_shots, **{f"step_{i:02}.png": "0" * 64 for i in range(8, 12)}}
            new = {key: (item, images) for key, item, images in mixed}
            new["bill"] = draft_row, draft_shots
            restored = gallery(new)
            self.assertIn("../check.bill/step_11.png", restored)
            self.assertIn("取回金额和人数", restored)
            new["bill"] = draft_row, bill_shots
            with self.assertRaisesRegex(ValueError, "截图"):
                gallery(new)
            for _, record, _ in mixed:
                record["kernel_sha256"] = "9" * 64
            with patch.object(demo, "validate_capture", side_effect=mixed), patch("sys.stdout", new_callable=io.StringIO) as output:
                same = demo.report([*folders, clock, calc]).read_text()
            self.assertIn("同一内核镜像 · SHA-256 999999999999", output.getvalue())
            self.assertIn("同一内核镜像 · SHA-256 999999999999", same)
            mixed[-1][1]["kernel_sha256"] = "0" * 64
            self.assertIn("2 份不同的内核", gallery({key: (r, s) for key, r, s in mixed}))
            records[1][1]["checks"].append("pinyin")
            records[1][2]["pinyin.png"] = "9" * 64
            chinese = gallery({key: (row, shots) for key, row, shots in records})
            self.assertEqual(chinese.count("<img "), 26)
            self.assertLess(chinese.index("拼音选词"), chinese.index("输入「你好」"))
            records[1][1]["checks"].append("touch-keyboard")
            for step in ("keyboard", "symbols", "candidates", "mixed"):
                records[1][2][step + ".png"] = "5" * 64
            tablet = gallery({key: (row, shots) for key, row, shots in records})
            self.assertEqual(tablet.count("<img "), 30)
            self.assertIn("打开触摸键盘", tablet)
            records[1][1]["checks"].extend(["kana", "hangul", "ime-insets"])
            for step in ("kana", "korean"):
                records[1][2][step + ".png"] = "6" * 64
            multilingual = gallery({key: (row, shots) for key, row, shots in records})
            self.assertEqual(multilingual.count("<img "), 32)
            self.assertLess(multilingual.index("罗马字转日文"), multilingual.index("切换韩语两套式键盘"))
            records[0][2].pop("stroke.png")
            with self.assertRaisesRegex(ValueError, "截图"):
                gallery({key: (row, shots) for key, row, shots in records})


if __name__ == "__main__":
    unittest.main()
