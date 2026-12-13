#!/usr/bin/env python3
"""Process-level doubles. Each invocation must independently find its device."""
import json
import os
from pathlib import Path
import sys
import time
import uuid

tool = Path(sys.argv[0]).name
args = sys.argv[1:]
mode = os.getenv("MODE")
os.chdir(os.environ["TEST_ROOT"])
devices = Path("devices")
plan = json.loads(Path("plan.json").read_text())


def event(*parts):
    with open("events", "a") as f:
        print(*parts, file=f)


def snapshot():
    result = []
    for file in devices.glob("*/name"):
        try:
            result.append({"udid": file.parent.name, "name": file.read_text(),
                           "state": "Booted" if (file.parent / "booted").exists() else "Shutdown"})
        except FileNotFoundError:
            pass
    return result


if tool == "plutil":
    print("dev.simgleis.LaneFixture")
elif tool == "xcrun":
    simctl, action, arg, *rest = args
    assert simctl == "simctl"
    if action == "list":
        if mode == "inventory":
            event("inventory")
            time.sleep(0.2)
        data = {"devicetypes": [{"identifier": plan["deviceType"]}],
                "runtimes": [{"identifier": plan["runtime"], "isAvailable": mode != "missing"}],
                "devices": {"ios": snapshot()}}
        print(json.dumps(data))
    elif action == "create":
        device = devices / str(uuid.uuid4())
        device.mkdir()
        (device / "name").write_text(arg)
        event("create", device.name)
        print(device.name)
    else:
        device = devices / arg
        name = (device / "name").read_text()
        assert name.startswith("simgleis-")
        event(action, arg)
        if action == "boot":
            (device / "booted").touch()
        if action == "shutdown":
            (device / "booted").unlink(missing_ok=True)
        if action == "erase":
            assert not (device / "booted").exists()
            for field in ["tap", "role"]:
                (device / field).unlink(missing_ok=True)
        if action == "boot" and mode == "overlap":
            deadline = time.monotonic() + 5
            while len(snapshot()) < 3:
                assert time.monotonic() < deadline, "workers did not overlap"
                time.sleep(0.02)
        elif action == "install":
            if mode == "block":
                Path("waiting").touch()
                deadline = time.monotonic() + 8
                while not Path("unblock").exists():
                    assert time.monotonic() < deadline
                    time.sleep(0.02)
            if mode == "interrupt":
                Path("waiting").touch()
                time.sleep(20)
            if mode == "fail" and "-buyer-" in name:
                sys.exit(1)
        elif action == "launch":
            (device / "role").write_text(rest[-1])
        elif action == "io":
            assert rest[:2] == ["screenshot", "--type=png"]
            if os.environ.get("TEST_SCREEN"):
                Path(rest[2]).write_bytes(Path(os.environ["TEST_SCREEN"]).read_bytes())
                sys.exit(0)
            Path(rest[2]).write_bytes(b"\x89PNG\r\n\x1a\n" + arg.encode())
        elif action == "delete":
            if mode == "fail" and "-buyer-" in name:
                sys.exit(1)
            (device / "name").unlink()
elif tool == "simslim":
    if args != ["--help"]:
        action, uid, *opts = args
        assert (devices / uid / "name").is_file()
        if action == "doctor":
            assert opts == ["--requires", "push,storekit"]
        else:
            assert opts[-2:] == ["--profile", "profile.json"]
            if action == "on":
                assert "--no-reboot" in opts
        event(action, uid)
elif tool == "serve-sim":
    assert "SERVE_SIM_URL" not in os.environ
    if args == ["--version"]:
        print("0.1.50")
    elif args[0] == "--no-preview":
        _, quiet, flag, port, uid = args
        assert quiet == "--quiet" and flag == "--port"
        event("helper", uid)
        (devices / uid / "port").write_text(port)
        print(json.dumps({"device": "other" if mode == "wrong" else uid,
                          "port": int(port)}), flush=True)
        time.sleep(30)
    else:
        uid = args[args.index("-d") + 1]
        device = devices / uid
        port = (device / "port").read_text()
        assert args[args.index("--url") + 1] == "http://127.0.0.1:" + port
        role = (device / "role").read_text()
        event(args[0], uid)
        if args[0] == "tap":
            assert all(abs(float(v) - 0.5) < 0.01 for v in args[1:3])
            (device / "tap").touch(exist_ok=False)
            if mode == "uncertain":
                sys.exit(1)
        else:
            assert args[0] == "ax"
            if mode == "broken-ax":
                sys.exit(1)
            key = "open"
            if (device / "tap").exists():
                key = {"buyer": "cart", "seller": "inventory"}[role]
            item = {"id": role + "." + key, "enabled": mode != "disabled",
                    "frame": {"x": 100, "y": 350, "width": 200, "height": 100}}
            print(json.dumps({"screen": {"width": 400, "height": 800},
                              "elements": [item] * (2 if mode == "ambiguous" else 1)}))
else:
    raise AssertionError(tool)
