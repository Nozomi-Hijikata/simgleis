"""Run the actual binary in isolated directories with no Xcode dependency."""
import json
import http.client
from urllib.parse import urlsplit
from concurrent.futures import ThreadPoolExecutor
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
        self.env = dict(
            os.environ, TEST_ROOT=str(self.root), SIMGLEIS_AGENT="default",
            SIMGLEIS_HOME=str(self.root / "state"), SIMGLEIS_LANE_MB="1",
            SIMGLEIS_MAX_LANES="4", SIMGLEIS_RESERVE_MB="0",
            PATH=str(self.root) + ":" + os.environ["PATH"],
            SERVE_SIM_URL="https://invalid.example",
        )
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

    def invoke(self, *args, mode="", code=0, cwd=None):
        p = sp.run([BIN, *args], cwd=cwd or self.root, env=dict(self.env, MODE=mode),
                   timeout=25, capture_output=True, text=True)
        self.assertEqual(p.returncode, code, p.stderr)
        return p.stdout

    def report(self):
        self.run_dir, = (self.root / "runs").iterdir()
        return json.loads((self.run_dir / "report.json").read_text())["lanes"]

    def events(self):
        return (self.root / "events").read_text().splitlines()

    def test_persistent(self):
        first = json.loads(self.invoke("acquire", "--name", "one"))
        self.assertEqual(first, dict(first, state="ready", name="one"))
        self.assertEqual(json.loads(self.invoke("up", "--lane", "one"))["udid"], first["udid"])
        self.invoke("up", "--lane", "one", "--agent", "other", code=2)
        self.invoke("tap", "--lane", "one", "--agent", "other", ".5", ".5", code=2)
        self.invoke("release", "--lane", "one", "--agent", "other", code=2)
        self.invoke("--lane", "one", "install", "Fixture.app")
        self.invoke("--lane", "one", "launch", "dev.simgleis.LaneFixture", "--", "--scenario", "buyer")
        raw = self.invoke("inspect", "--lane", "one")
        self.assertEqual(json.loads(raw)["elements"][0]["id"], "buyer.open")
        self.invoke("tap", "--lane", "one", "1.1", "0", code=2)
        self.invoke("tap", "--lane", "one", ".5", ".5")
        self.invoke("wait", "--lane", "one", "buyer.cart")
        self.invoke("screenshot", "--lane", "one", "-o", "proof.png")
        self.assertTrue((self.root / "proof.png").read_bytes().endswith(first["udid"].encode()))
        self.invoke("screenshot", "--lane", "one", "-o", "proof.png", code=2)
        self.invoke("terminate", "--lane", "one", "dev.simgleis.LaneFixture")
        self.invoke("release", "--lane", "one")
        self.assertEqual(json.loads(self.invoke("status"))["lanes"], [])

    def test_helper_lifetime(self):
        lane = json.loads(self.invoke("up"))
        endpoint = self.root / "state/registry-v1" / ("logs-" + lane["udid"]) / "endpoint"
        self.invoke("launch", "app", "--", "buyer")
        self.invoke("screenshot")
        self.assertFalse(endpoint.exists())
        self.invoke("inspect", mode="wrong", code=2)
        self.assertFalse(endpoint.exists())
        self.invoke("inspect")
        self.assertEqual(json.loads(endpoint.read_text())["lease"], lane["lease"])
        new = json.loads(self.invoke("up", "--share"))
        self.invoke("inspect")
        self.assertEqual(json.loads(endpoint.read_text())["lease"], new["lease"])
        self.invoke("tap", ".5", ".5", mode="uncertain", code=2)
        self.invoke("wait", "buyer.cart")
        self.assertEqual(sum(s.startswith("tap ") for s in self.events()), 1)
        self.assertEqual(sum(s.startswith("helper ") for s in self.events()), 3)
        self.invoke("release", "--pool")
        self.assertFalse(endpoint.exists())

    def test_idle_helper_expires(self):
        lane = json.loads(self.invoke("up"))
        self.invoke("launch", "app", "--", "buyer")
        self.invoke("inspect")
        registry = self.root / "state/registry-v1"
        endpoint = registry / ("logs-" + lane["udid"]) / "endpoint"
        self.assertTrue(endpoint.exists())
        record, = registry.glob("*.json")
        tmp = record.with_suffix(".tmp")
        tmp.write_text(json.dumps(dict(json.loads(record.read_text()), expires=1)))
        tmp.replace(record)
        deadline = time.monotonic() + 4
        while endpoint.exists() and time.monotonic() < deadline:
            time.sleep(0.05)
        self.assertFalse(endpoint.exists())
        self.invoke("inspect", code=2)
        self.invoke("release")

    def test_verified_tap(self):
        self.invoke("up")
        self.invoke("launch", "app", "--", "buyer")
        self.invoke("tap-id", "buyer.open", "--wait-for", "buyer.cart")
        self.assertEqual([e.split()[0] for e in self.events()
                          if e.startswith(("helper ", "tap ", "ax "))],
                         ["helper", "ax", "tap", "ax"])
        self.invoke("release")
        self.invoke("up")
        self.invoke("launch", "app", "--", "buyer")
        self.invoke("tap", ".5", ".5", "--wait-for", "buyer.cart", mode="broken-ax", code=2)
        self.assertEqual(sum(e.startswith("tap ") for e in self.events()), 2)
        self.invoke("release")

    def test_element_tap(self):
        self.invoke("up")
        self.invoke("launch", "app", "--", "buyer")
        self.invoke("tap-id", "seller.open", code=2)
        for mode in ["disabled", "ambiguous"]:
            self.invoke("tap-id", "buyer.open", mode=mode, code=2)
        self.invoke("tap-id", "buyer.open")
        self.invoke("wait", "buyer.cart")
        self.assertEqual(sum(s.startswith("tap ") for s in self.events()), 1)

    def test_exclusive_device_lock(self):
        self.invoke("up")
        self.invoke("up", "--lane", "other")
        with sp.Popen([BIN, "install", "Fixture.app"], cwd=self.root,
                      env=dict(self.env, MODE="block")) as proc:
            try:
                deadline = time.monotonic() + 5
                while not (self.root / "waiting").exists():
                    self.assertLess(time.monotonic(), deadline)
                    time.sleep(0.02)
                self.invoke("release", code=2)
                self.invoke("renew", "--lane", "other")
            finally:
                (self.root / "unblock").touch()
                self.assertEqual(proc.wait(timeout=5), 0)
        self.invoke("release")

    def test_interactive_demo(self):
        script = """
import runpy,sys
from pathlib import Path
demo=runpy.run_path(sys.argv[1])
demo['interactive'].__globals__.update(BINARY=Path(sys.argv[2]), APP=Path('Fixture.app'))
plan=demo['demo_plan']('com.apple.CoreSimulator.SimRuntime.iOS-18-5',
                       'com.apple.CoreSimulator.SimDeviceType.iPhone-16',False)
demo['interactive'](plan,2,devices=4)
"""
        with sp.Popen([sys.executable, "-c", script, ROOT / "scripts/demo.py", BIN],
                      cwd=self.root, env=self.env, stdout=sp.PIPE, text=True) as proc:
            try:
                for line in proc.stdout:
                    if line.startswith("http://127.0.0.1:"):
                        break
                else:
                    self.fail("demo dashboard did not start")
                self.assertEqual(len(json.loads(self.invoke("status"))["lanes"]), 4)
                proc.send_signal(signal.SIGINT)
                self.assertEqual(proc.wait(timeout=10), 0)
                self.assertEqual(json.loads(self.invoke("status"))["lanes"], [])
            finally:
                if proc.poll() is None:
                    proc.kill()

    def test_two_worktrees(self):
        def git(*args):
            sp.run(["git", *args], cwd=self.root, check=True, capture_output=True)
        git("init", "-q")
        git("-c", "user.name=Simulator", "-c", "user.email=test@example.org",
            "commit", "--allow-empty", "-m", "test")
        git("worktree", "add", "--detach", "second", "HEAD")
        first = json.loads(self.invoke("up"))
        second = json.loads(self.invoke("up", cwd=self.root / "second"))
        self.assertNotEqual(first["name"], second["name"])
        self.assertNotEqual(first["udid"], second["udid"])
        self.assertEqual(json.loads(self.invoke("renew", cwd=self.root / "Fixture.app"))["name"], first["name"])
        self.invoke("release", "--lane", first["name"], cwd=self.root / "second", code=2)
        self.invoke("release", cwd=self.root / "second")
        self.invoke("release")

    def test_pool(self):
        warm = json.loads(self.invoke("pool", "warm", "1"))["lanes"][0]
        self.invoke("pool", "warm", "1")
        self.assertEqual(warm["state"], "idle")
        first = json.loads(self.invoke("up", "--agent", "a", "--share"))
        self.assertEqual(warm["udid"], first["udid"])
        self.invoke("launch", "--agent", "a", "app", "--", "buyer")
        self.invoke("release", "--agent", "a", "--pool")
        second = json.loads(self.invoke("up", "--agent", "b"))
        self.assertEqual(second["udid"], first["udid"])
        self.assertNotEqual(first["lease"], second["lease"])
        self.assertFalse(second["shared"])
        self.assertFalse((self.root / "devices" / second["udid"] / "role").exists())
        self.invoke("pool", "drain")
        self.invoke("renew", "--agent", "b")
        self.invoke("release", "--agent", "b", "--pool")
        self.invoke("pool", "drain")
        self.assertEqual(json.loads(self.invoke("status"))["lanes"], [])
        self.assertEqual(sum(s.startswith("create") for s in self.events()), 1)

    def test_resource_admission(self):
        self.env["SIMGLEIS_MAX_LANES"] = "2"
        self.invoke("up", "--agent", "one")
        self.invoke("run", "plan.json")
        self.assertEqual([s.split()[0] for s in self.events() if s.startswith(("create", "delete"))],
                         ["create", "create", "delete", "create", "delete"])
        self.invoke("up", "--agent", "two")
        self.invoke("up", "--agent", "three", code=2)
        self.invoke("run", "plan.json", code=2)
        self.invoke("release", "--agent", "one")
        self.env["SIMGLEIS_RESERVE_MB"] = "999999999"
        self.invoke("up", "--agent", "three", code=2)
        self.assertEqual(json.loads(self.invoke("status"))["capacity"]["free"], 0)
        self.invoke("release", "--agent", "two")

    def test_expiry_and_identity(self):
        e = json.loads(self.invoke("up", "--ttl", "1"))
        time.sleep(1.05)
        self.invoke("renew", code=2)
        self.assertEqual(json.loads(self.invoke("status"))["lanes"][0]["state"], "expired")
        name = self.root / "devices" / e["udid"] / "name"
        original = name.read_text()
        name.write_text("Other device")
        self.invoke("prune", code=2)
        self.assertTrue(name.exists())
        name.write_text(original)
        self.invoke("prune")
        self.assertFalse(name.exists())

    def test_view_only_dashboard(self):
        (self.root / "serve-sim").unlink()
        lanes = [json.loads(self.invoke("up", "--lane", n)) for n in ("buyer","seller")]
        with sp.Popen([BIN, "dashboard", "--view-only"], cwd=self.root, env=dict(self.env, MODE="inventory"),
                      stdout=sp.PIPE, text=True) as proc:
            try:
                url = urlsplit(proc.stdout.readline().strip())
                tags = {}
                def request(op, lane=None, expected=200, tag=""):
                    conn = http.client.HTTPConnection(url.hostname, url.port, timeout=8)
                    body = {"op": op}
                    if lane:
                        body.update(name=lane["name"], lease=lane["lease"])
                    if op == "tap":
                        body.update(x=0.5, y=0.5)
                    conn.request("POST", "/api", json.dumps(body),
                                 {"Content-Type": "application/json", "X-Simgleis": url.fragment, "X-Simgleis-Frame": tag})
                    resp = conn.getresponse()
                    if lane and resp.getheader("X-Simgleis-Frame"):
                        tags[lane["name"]] = resp.getheader("X-Simgleis-Frame")
                    data = resp.read()
                    conn.close()
                    self.assertEqual(resp.status, expected, data)
                    return data
                self.assertTrue(json.loads(request("list"))["viewOnly"])
                with ThreadPoolExecutor(max_workers=2) as pool:
                    frames = list(pool.map(lambda lane: request("screen", lane), lanes))
                self.assertEqual(self.events().count("inventory"), 1)
                for lane, frame in zip(lanes, frames):
                    self.assertTrue(frame.endswith(lane["udid"].encode()))
                    self.assertEqual(request("screen", lane, 204, tags[lane["name"]]), b"")
                    request("tap", lane, 403)
                    request("inspect", lane, 403)
                self.invoke("release", "--lane", "buyer")
                request("screen", lanes[0], 409, tags["buyer"])
                self.assertTrue(request("screen", lanes[1]).endswith(lanes[1]["udid"].encode()))
            finally:
                proc.terminate()
                proc.wait(timeout=5)

    def test_dashboard(self):
        lane = json.loads(self.invoke("up"))
        self.invoke("launch", "app", "--", "buyer")
        with sp.Popen([BIN, "dashboard", "--agent", "viewer"], cwd=self.root, env=self.env,
                      stdout=sp.PIPE, text=True) as proc:
            try:
                url = urlsplit(proc.stdout.readline().strip())
                self.assertEqual(url.hostname, "127.0.0.1")
                def api(op, token=url.fragment, status=200, **extra):
                    conn = http.client.HTTPConnection(url.hostname, url.port, timeout=8)
                    body = {"op": op}
                    if op != "list":
                        body.update(name=lane["name"], lease=lane["lease"])
                    conn.request("POST", "/api", json.dumps(dict(body, **extra)),
                                 {"Content-Type": "application/json", "X-Simgleis": token})
                    resp = conn.getresponse()
                    data = resp.read()
                    conn.close()
                    self.assertEqual(resp.status, status, data)
                    return data
                api("list", token="invalid", status=403)
                self.assertFalse(json.loads(api("list"))["lanes"][0]["controllable"])
                api("screen", status=409)
                lane = json.loads(self.invoke("up", "--share"))
                self.assertTrue(api("screen").endswith(lane["udid"].encode()))
                self.invoke("inspect")
                self.assertIn(b"buyer.open", api("inspect"))
                api("tap", x=0.5, y=0.5)
                self.assertIn(b"buyer.cart", api("inspect"))
                self.assertEqual(sum(s.startswith("helper ") for s in self.events()), 1)
                self.invoke("up", "--private")
                api("screen", status=409)
                self.invoke("release", "--pool")
                self.invoke("up", "--share")
                api("screen", status=409)
            finally:
                proc.terminate()
                proc.wait(timeout=5)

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
                self.assertEqual(json.loads(self.invoke("status"))["capacity"]["batch"], 1)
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


if __name__ == "__main__":
    unittest.main(verbosity=2)
