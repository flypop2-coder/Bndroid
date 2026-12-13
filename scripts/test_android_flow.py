import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import android_flow as flow
import android_history
import android_demo


class FlowTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name) / "demo.json"
        self.data = dict(package="org.example", component="org.example.Main", install_sha256="2" * 64,
                         steps=[dict(tap="next"), dict(tap="save", expect=dict(id="status", text="已保存"))])
        self.package = dict(package="org.example", launcher="org.example.Main", screen="capture",
                            sha256="1" * 64, install_sha256="2" * 64)
        self.plan = self.load(self.data)
        self.package["flow"] = self.plan
        self.pid = "8589934596"
        self.wire = flow.encoded(self.plan, self.package)
        self.receipt = flow.plan_record(self.pid, self.wire)
        self.closed = dict(touches="2", frames="6")
        p = flow.prefix(self.pid)
        self.records = [
            self.receipt,
            "APK_FRAME seq=1 touches=0",
            f"{p}step=0 seq=1 x=14 y=134",
            "APK_POINTER action=0 x=14 y=134",
            "APK_FRAME seq=2 touches=0",
            "APK_POINTER action=1 x=14 y=134",
            "APK_FRAME seq=3 touches=1",
            f"{p}step=1 seq=3 x=58 y=77",
            "APK_POINTER action=0 x=58 y=77",
            "APK_POINTER action=1 x=58 y=77",
            "APK_FRAME seq=4 touches=2",
            f"{p}step=2 seq=4 x=-2 y=-2",
            "APK_FRAME seq=5 touches=2",
            f"{p}step=2 seq=5 x=-1 y=-1",
            "APK_FRAME seq=6 touches=2",
        ]
        self.text = "\n".join(self.records) + "\n"

    def load(self, data):
        self.path.write_text(json.dumps(data))
        return flow.load_flow(self.path)

    def test_wire_only_passes_ids_and_hashes_to_the_display(self):
        self.assertEqual(self.wire, "next,save:status:" + hashlib.sha256("已保存".encode()).hexdigest())
        self.assertNotIn("已保存", str(self.plan))
        self.assertEqual(flow.names(self.plan), ["step_01", "step_02"])
        self.assertEqual(flow.identity(self.plan), flow.identity(dict(reversed(list(self.plan.items())))))
        self.assertNotEqual(flow.identity(self.plan), flow.identity(dict(self.plan, steps=self.plan["steps"][1:])))
        for change in (dict(package="org.other"), dict(launcher="org.example.Other"),
                       dict(install_sha256="3" * 64), dict(screen="window"), dict(notes_demo=True)):
            with self.assertRaises(ValueError):
                flow.encoded(self.plan, dict(self.package, **change))

    def test_malformed_plans_are_not_actions(self):
        step = self.data["steps"][-1]
        for steps in (None, "type", [], [None], [step] * 17, [dict(tap="save")],
                      [dict(step, tap="x\nkey")], [dict(step, tap="a:b")], [dict(step, position=0)],
                      [dict(step, expect={})], [dict(step, expect=dict(id="x", text="z" * 257))],
                      [dict(step, expect=dict(id="x,", text=""))]):
            with self.assertRaises(ValueError):
                self.load(dict(self.data, steps=steps))
        for raw in (b"{", b'{"steps":[],"steps":[]}', b" " * 16385, b"\xff"):
            self.path.write_bytes(raw)
            with self.assertRaises(ValueError):
                flow.load_flow(self.path)

    def test_cross_checks_android_observations_with_broker_frames(self):
        self.assertTrue(flow.proof(self.package, self.text, self.pid, self.closed))
        for before, after in (("step=1 seq=3", "step=1 seq=2"), ("x=14", "x=720"), ("y=77", "y=1600"),
                              ("action=0", "action=1"), ("step=2", "step=1"), ("x=-1", "x=-2"),
                              ("step=1 seq=3 x=58", "step=1 seq=3 x=59"), ("touches=1", "touches=2"),
                              ("PLAN sha256=", "PLAN sha256=0")):
            self.assertFalse(flow.proof(self.package, self.text.replace(before, after), self.pid, self.closed))
        for n in (0, 1, 2, 3, 5, 6, 7, 8, 9, 12, 13, 14):
            self.assertFalse(flow.proof(self.package, self.text.replace(self.records[n] + "\n", ""),
                                        self.pid, self.closed), n)
        self.assertFalse(flow.proof(self.package, self.text, "123", self.closed))
        self.assertFalse(flow.proof(self.package, self.text, self.pid, dict(self.closed, touches=3)))
        changed = dict(self.plan, steps=[dict(tap="back"), self.plan["steps"][1]])
        self.assertFalse(flow.proof(dict(self.package, flow=changed), self.text, self.pid, self.closed))

    def test_launcher_refuses_other_modes_before_running(self):
        with patch.object(android_demo, "preflight") as preflight:
            for mode, capture in (("apk", False), ("suite", True), ("inspect", False)):
                with self.assertRaises(ValueError):
                    android_demo.launch(mode, capture=capture, flow=self.path)
            preflight.assert_not_called()

    def test_history_separates_scripts_and_first_frames(self):
        row = dict(package="org.example", component="org.example.Main", install_sha256="2" * 64,
                   mode="capture", framework_sha256="f" * 64, build="b", locale=None, timezone=None,
                   gaps=[], run="first", checks=[], status=android_history.PASS, target=35)
        verified = dict(row, run="script", flow_sha256=flow.identity(self.plan), checks=["flow"])
        self.assertEqual(android_history.index([verified, row], [])["latest"], ["script", "first"])
        self.assertEqual(android_history.label(verified), "点击与文字核对")

    def test_component_kinds_cannot_substitute_for_each_other(self):
        from android_catalog import component_query_proof
        lines = ["APK_BIND_SENT pid=4", "APK_RESOLVED_COMPONENT kind=1 single=1",
                 "APK_RESOLVED_COMPONENT kind=1 single=0", "APK_RESOLVED_COMPONENT kind=2 single=0",
                 "APK_RESOLVED_COMPONENT kind=3 single=0", "message=COUNTER_APPLICATION_OK components=1"]
        text = "\n".join(lines)
        self.assertTrue(component_query_proof(text))
        self.assertFalse(component_query_proof(text.replace("kind=3", "kind=1")))
        self.assertFalse(component_query_proof(text.replace(lines[1], "")))
        self.assertFalse(component_query_proof(text + "\nAPK_PM_UNSUPPORTED code=35"))

    def test_example_is_bound_to_a_single_release(self):
        sample = Path(__file__).resolve().parents[1] / "fixtures/art-runtime/opencalc.json"
        plan = flow.load_flow(sample)
        self.assertEqual(len(plan["steps"]), 4)
        self.assertEqual(plan["steps"][-1]["expect"]["sha256"], hashlib.sha256(b"42").hexdigest())
