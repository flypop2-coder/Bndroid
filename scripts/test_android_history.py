"""Host-side history grouping and origin checks."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import android_demo
import android_history as history


def row(run="check.A", **overrides):
    values = dict(run=run, package="org.example", component="org.example.Home", mode="capture",
                  install_sha256="a" * 64, framework_sha256="b" * 64, sha256="a" * 64, build="android",
                  target=36, minimum=28, locale="zh-CN", timezone="Asia/Shanghai", status=history.PASS,
                  checks=["bind", "frame", "finish"], gaps=[], version=3, abi="DEX",
                  recorded="2026-12-13T00:00:00+00:00", shots=["activity.png"], acceleration="hvf")
    return {**values, **overrides}


class HistoryTests(unittest.TestCase):
    def test_offline_and_tcp_mappings_have_separate_histories(self):
        policy = dict(address="10.0.2.2", port=8080, target="127.0.0.1:9000")
        counts = dict(connected=2, sent=398, received=303)
        online = row("check.mapped", tcp_policy=policy, checks=["TCP mapping", "TCP exchange"],
                     tcp=dict(policy=policy, guest=counts, host=counts))
        rows = [online, row("check.old", tcp_policy=policy), row("check.offline"),
                row("check.other", tcp_policy=dict(policy, target="127.0.0.1:9001"))]
        self.assertEqual(history.index(rows, [])["latest"], ["check.mapped", "check.offline", "check.other"])
        mapped = dict(online, run="check.network", network_api=1,
                      tcp=dict(online["tcp"], network=dict(callbacks=2, released=2, bound=2)))
        self.assertEqual(history.index([mapped, *rows], [])["latest"],
                         ["check.network", "check.mapped", "check.offline", "check.other"])
        self.assertIn("默认网络回调 2 次 · 指定网络连接 2 次", history.element(mapped, True))
        html = history.element(online, True)
        for fragment in ["TCP 双向传输", "10.0.2.2:8080 → 127.0.0.1:9000", "398 B", "303 B"]:
            self.assertIn(fragment, html)

    def test_factory_defaults_are_part_of_the_runtime_profile(self):
        flags = dict(files_sha256="a" * 64, samples=45)
        changed = dict(flags, files_sha256="b" * 64)
        rows = [row("check.new", aconfig=flags), row("check.repeat", aconfig=flags),
                row("check.other", aconfig=changed), row("check.legacy")]
        self.assertEqual(history.index(rows, [])["latest"], ["check.new", "check.other", "check.legacy"])

    def test_index_keeps_failures_and_scopes_diagnostics_to_latest(self):
        warning = "Unavailable service example"
        rows = [row(gaps=[warning]), row("check.B", status="guest-failure", gaps=["old"]),
                row("check.C", mode="window", status="guest-failure", gaps=[warning]),
                row("check.D", install_sha256="c" * 64, target=35), row("check.E", build="other"),
                row("check.F", component="org.example.Other"), row("check.G", locale="en-US")]
        result = history.index(rows, [])
        self.assertEqual(result["latest"], ["check.A", "check.C", "check.D", "check.E", "check.F", "check.G"])
        self.assertEqual(result["targets"]["36"], dict(verified=4, failed=1, diagnostics=2))
        self.assertEqual(result["diagnostics"], {warning: dict(verified=["check.A"], failed=["check.C"])})
        self.assertEqual(len(result["runs"]), 7)
        self.assertIn("首屏", history.label(rows[0]))
        self.assertEqual(history.label(rows[1]), "未通过")

    def test_failed_launch_shows_last_observed_stage_and_worker_peak(self):
        failed = row(status="apk-runtime-crash", stage="initializing",
                     thread_pool=dict(peak=50, capacity=96, exhausted=0), shots=[], checks=[])
        card = history.element(failed, True)
        self.assertIn("已开始初始化应用", card)
        self.assertIn("50 / 96", card)
        self.assertIn("未通过", card)
        self.assertNotIn("已显示首帧", card)

    def test_blocked_capture_keeps_frame_evidence_without_counting_as_a_pass(self):
        limited = row(blocker="Google Play services", gaps=["Play Store missing"])
        report = history.index([limited], [])
        self.assertEqual(report["targets"]["36"], dict(verified=0, failed=1, diagnostics=1))
        self.assertEqual(report["diagnostics"]["Play Store missing"]["failed"], ["check.A"])
        html = history.element(limited, True)
        for fragment in ("依赖受阻", "Google Play services", 'data-blocked="1"', 'data-ok="0"', "activity.png"):
            self.assertIn(fragment, html)
        self.assertTrue(history.passed(row(gaps=["Play Store missing"])))

    def test_single_top_requires_verified_navigation_and_results(self):
        self.assertEqual(history.label(row(checks=["navigation", "results", "singleTop"])), "页面复用与结果回传")
        self.assertEqual(history.label(row(checks=["singleTop"])), "首屏与退出")

    def test_contacts_tabs_have_a_separate_profile_and_label(self):
        first = row(temporary_contacts=1, checks=["temporary-contacts"])
        tabs = row("check.tabs", temporary_contacts=1, contacts_demo=True,
                   checks=["tabs", "organize", "temporary-contacts"])
        self.assertEqual(history.index([first, tabs], [])["latest"], ["check.A", "check.tabs"])
        self.assertEqual(history.label(tabs), "通讯录与整理")
        self.assertIn("首屏", history.label(first))
        self.assertEqual(history.label(dict(tabs, status="missing-contacts-navigation")), "未通过")

    def test_flow_diagnostics_are_distinct_from_normal_first_frames(self):
        completed = row(flow_sha256="f" * 64, checks=["flow", "taps", "text"])
        self.assertIn("操作脚本 " + "f" * 12, history.element(completed, True))
        self.assertIn("点击与文字核对", history.element(completed, True))
        self.assertIn("操作未完成", history.element(dict(completed, status="missing-flow-proof"), True))
        self.assertNotIn("操作脚本 ", history.element(row(), True))

    def test_page_escapes_metadata_and_separates_modes(self):
        data = history.index([row(build="<script>alert(1)</script>", gaps=["Java <fault>"]),
                              row("check.Z", mode="application", shots=[])], [])
        page = history.page(data)
        self.assertNotIn("<script>alert", page)
        self.assertNotIn("<fault>", page)
        self.assertIn("应用初始化", page)
        self.assertIn("../check.A/activity.png", page)
        self.assertNotIn("../check.Z/activity.png", page)
        self.assertNotIn("serial.log", page)

    def test_collect_ignores_links_skips_probes_and_replays_passes(self):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            for name in ("A", "B", "C", "D"):
                path = directory / ("check." + name)
                path.mkdir()
                receipt = dict(mode="framework-apk", full_android_apps=False, package=dict(native_demo=True))
                (path / "summary.json").write_text(json.dumps(receipt))
                log = {"A": "ok", "B": "COUNTER_NATIVE_STOP_ARMED", "C": "stale", "D": "other"}[name]
                (path / "serial.log").write_text(log)
            (directory / "check.link").symlink_to(directory / "check.A", target_is_directory=True)
            (directory / "check.D/activity.png").symlink_to(directory / "check.A/serial.log")
            with patch.object(history, "inspect", side_effect=lambda path: row(path.name, mode="application")), \
                    patch.object(history, "completion_status", side_effect=lambda log, *_: history.PASS if log == "ok" else None):
                rows, skipped = history.collect(directory)
            self.assertEqual([r["run"] for r in rows], ["check.A"])
            self.assertEqual({e["run"]: e["reason"] for e in skipped},
                             {"check.B": "probe", "check.C": "incomplete", "check.D": "incomplete"})

    def test_launcher_needs_neither_sdk_nor_guest_and_preserves_reports(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            with patch.object(android_demo, "RUNS", root), patch.object(android_demo, "environment") as env, \
                    patch.object(history, "collect", return_value=([row()], [])):
                first = android_demo.launch("history")
                second = android_demo.launch("history")
            env.assert_not_called()
            self.assertNotEqual(first, second)
            self.assertTrue(first.is_file())
            self.assertEqual(json.loads(second.with_name("history.json").read_text())["latest"], ["check.A"])
            self.assertTrue(second.with_name("report.md").is_file())
            with self.assertRaisesRegex(ValueError, "还没有"):
                history.report(root)


if __name__ == "__main__":
    unittest.main()
