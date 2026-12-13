"""Run the actual binary in isolated directories with no Xcode dependency."""
import json
import runpy
import os
from pathlib import Path
import signal
import subprocess as sp
import sys
import tempfile
import time
import unittest

BIN = Path(sys.argv.pop()).resolve()
ROOT = Path(__file__).resolve().parents[1]


class Contract(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.env = dict(os.environ, PATH=str(self.root) + ":" + os.environ["PATH"],
                        SERVE_SIM_URL="https://invalid.example")
        for cmd in ["serve-sim", "xcrun", "plutil"]:
            (self.root / cmd).symlink_to(ROOT / "tests/fake.py")
        self.plan = json.loads((ROOT / "examples/two-lanes.json").read_text())
        self.plan["app"] = "Fixture.app"
        (self.root / "Fixture.app").mkdir()
        self.existing = self.root / "devices/untouched/name"
        self.existing.parent.mkdir(parents=True)
        self.existing.write_text("Developer phone")
        self.save()

    def tearDown(self):
        self.assertEqual(self.existing.read_text(), "Developer phone")

    def save(self):
        (self.root / "plan.json").write_text(json.dumps(self.plan))

    def invoke(self, *args, mode="", code=0):
        p = sp.run([BIN, *args], cwd=self.root, env=dict(self.env, MODE=mode),
                   timeout=25, capture_output=True, text=True)
        self.assertEqual(p.returncode, code, p.stderr)

    def report(self):
        self.run_dir, = (self.root / "runs").iterdir()
        return json.loads((self.run_dir / "report.json").read_text())["lanes"]

    def events(self):
        return (self.root / "events").read_text().splitlines()

    def test_demo_plan(self):
        demo = runpy.run_path(str(ROOT / "scripts/demo.py"))
        for stress in (False, True):
            self.plan = demo["demo_plan"]("ios", "phone", stress)
            self.save()
            self.invoke("check", "plan.json")
            for lane, total in zip(self.plan["lanes"], (30, 35) if stress else (1, 1)):
                self.assertEqual(lane["steps"][-3], {"waitFor": f"{lane['name']}.count.{total}"})

    def verify_report(self, *args, code=0):
        script = ROOT / ".agents/skills/simgleis/scripts/report.py"
        result = sp.run([sys.executable, script, self.run_dir / "report.json", *args],
                        capture_output=True, text=True)
        self.assertEqual(result.returncode, code, result.stderr + result.stdout)

    def test_parallel(self):
        self.invoke("run", "plan.json", mode="overlap")
        lanes = self.report()
        self.assertEqual([l["name"] for l in lanes], ["buyer", "seller"])
        self.verify_report("--require-overlap")
        self.assertNotEqual(lanes[0]["udid"], lanes[1]["udid"])
        for lane in lanes:
            self.assertEqual(lane["cleanup"], "passed")
            png = self.run_dir / lane["screenshots"][0]
            self.assertTrue(png.read_bytes().endswith(lane["udid"].encode()))
        self.assertEqual(len(list(self.root.glob("devices/*/name"))), 1)

    def test_bounded_screenshot_only(self):
        (self.root / "serve-sim").unlink()
        self.plan["lanes"].append({"name": "third"})
        for lane in self.plan["lanes"]:
            lane["steps"] = [{"screenshot": "test"}]
        self.save()
        self.invoke("run", "plan.json", "-j", "1")
        self.report()
        self.verify_report()
        self.verify_report("--require-overlap", code=1)
        self.assertEqual([line.split()[0] for line in self.events()
                          if line.startswith(("create", "delete"))], ["create", "delete"] * 3)

    def test_preflight(self):
        self.invoke("run", "plan.json", mode="missing", code=2)
        self.invoke("run", "plan.json", "-j", "0", code=2)
        for step in [{"tap": [-1, 0]}, {"unknown": True}, {"screenshot": "../escape"},
                     {"tap": [0, 0], "waitFor": "x"}, {"screenshot": "cart"}]:
            self.plan["lanes"][0]["steps"][0] = step
            self.save()
            self.invoke("run", "plan.json", code=2)
        self.assertFalse((self.root / "events").exists())

    def test_slim_profile(self):
        (self.root / "simslim").symlink_to(ROOT / "tests/fake.py")
        self.plan.update(slimProfile="profile.json", requires=["push", "storekit"])
        self.save()
        self.invoke("run", "plan.json", code=2)
        self.assertFalse((self.root / "events").exists())
        (self.root / "profile.json").write_text('{"name":"test"}')
        self.invoke("run", "plan.json")
        for lane in self.report():
            order = [s.split()[0] for s in self.events() if s.endswith(lane["udid"])]
            self.assertEqual(order[3:7], ["on", "verify", "doctor", "install"])

    def test_wrong_target(self):
        self.invoke("run", "plan.json", mode="wrong", code=1)
        self.assertFalse(any(s.startswith(("tap", "ax")) for s in self.events()))
        self.assertTrue(all(l["cleanup"] == "passed" for l in self.report()))

    def test_uncertain_tap(self):
        self.invoke("run", "plan.json", mode="uncertain", code=1)
        self.assertEqual(sum(s.startswith("tap") for s in self.events()), 2)
        for lane in self.report():
            self.assertEqual(lane["error"]["step"], 2)

    def test_recovery(self):
        self.invoke("run", "plan.json", mode="fail", code=1)
        failed, passed = self.report()
        self.verify_report(code=1)
        self.assertEqual(passed["status"], "passed")
        self.assertTrue(failed["cleanupError"] and failed["error"])
        name = self.root / "devices" / failed["udid"] / "name"
        original = name.read_text()
        name.write_text("someone else")
        self.invoke("cleanup", self.run_dir, code=1)
        self.assertEqual(name.read_text(), "someone else")
        name.write_text(original)
        self.invoke("cleanup", self.run_dir)
        self.invoke("cleanup", self.run_dir)
        self.assertFalse(name.exists())

    def test_cancel(self):
        with sp.Popen([BIN, "run", "plan.json", "-j", "1"], cwd=self.root,
                      env=dict(self.env, MODE="interrupt"), stdout=sp.DEVNULL) as proc:
            try:
                deadline = time.monotonic() + 8
                while not (self.root / "waiting").exists():
                    self.assertLess(time.monotonic(), deadline)
                    time.sleep(0.02)
                run, = (self.root / "runs").iterdir()
                self.invoke("cleanup", run, code=2)
                proc.send_signal(signal.SIGINT)
                self.assertEqual(proc.wait(timeout=5), 130)
            finally:
                if proc.poll() is None:
                    proc.kill()
        a, b = self.report()
        self.assertEqual([a["status"], b["status"]], ["cancelled"] * 2)
        self.assertEqual(a["cleanup"], "passed")
        self.assertIsNone(b["udid"])


unittest.main(verbosity=2)
