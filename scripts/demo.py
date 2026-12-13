"""Build a disposable UIKit fixture and run it against a local simulator runtime."""
import argparse
import json
import os
from pathlib import Path
import platform
import plistlib
import shutil
import subprocess as sp
import sys
import uuid
from concurrent.futures import ThreadPoolExecutor

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "build"
APP = BUILD / "LaneFixture.app"
BINARY = ROOT / "target/release/simgleis"


def output(*args):
    return sp.check_output(args, text=True).strip()


def select_device(runtime, device):
    catalog = json.loads(output("xcrun", "simctl", "list", "--json"))
    runtimes = sorted(
        (r for r in catalog["runtimes"] if r.get("isAvailable", True)
         and ".iOS-" in r["identifier"] and int(r["version"].split(".")[0]) >= 16 and (not runtime or runtime == r["identifier"])),
        key=lambda r: tuple(map(int, r["version"].split("."))), reverse=True)
    for r in runtimes:
        types = r.get("supportedDeviceTypes") or catalog["devicetypes"]
        for item in types:
            identifier = item["identifier"]
            if (device and identifier == device) or (not device and ".iPhone-" in identifier):
                return r["identifier"], identifier
    sys.exit("No matching iOS simulator. Check Xcode > Settings > Components and xcrun simctl list.")


def build_app(bundle):
    APP.mkdir(parents=True, exist_ok=True)
    sdk = output("xcrun", "--sdk", "iphonesimulator", "--show-sdk-path")
    arch = platform.machine()
    sp.run(["xcrun", "--sdk", "iphonesimulator", "swiftc", "-parse-as-library",
            "-sdk", sdk, "-target", f"{arch}-apple-ios16.0-simulator",
            ROOT / "fixture/LaneFixture.swift", "-o", APP / "LaneFixture"], check=True)
    with (APP / "Info.plist").open("wb") as file:
        plistlib.dump(dict(
            CFBundleExecutable="LaneFixture", CFBundleIdentifier=bundle,
            CFBundleName="LaneFixture", CFBundlePackageType="APPL",
            CFBundleVersion="1", CFBundleShortVersionString="1.0",
            CFBundleSupportedPlatforms=["iPhoneSimulator"],
            MinimumOSVersion="16.0", UIDeviceFamily=[1, 2],
            UILaunchScreen={}, UISupportedInterfaceOrientations=["UIInterfaceOrientationPortrait"],
            UIApplicationSceneManifest={"UIApplicationSupportsMultipleScenes": False,
                                        "UISceneConfigurations": {}}), file)
    sp.run(["codesign", "--force", "--sign", "-", APP], check=True)


def demo_plan(runtime, device, stress):
    plan = json.loads((ROOT / "examples/two-lanes.json").read_text())
    plan.update(runtime=runtime, deviceType=device, app=APP.name)
    for lane, total in zip(plan["lanes"], (30, 35) if stress else (1, 1)):
        start, tap, ready, capture = lane["steps"]
        steps = [start]
        for n in range(1, total + 1):
            steps.extend([tap, {"waitFor": f"{lane['name']}.count.{n}"}])
        lane["steps"] = steps + [ready, capture]
    return plan


def interactive(plan, jobs, view_only=False, devices=2):
    """Stage the fixture on fresh named lanes. Only release this demo's devices."""
    suffix = uuid.uuid4().hex[:10]
    lanes = [plan["lanes"][i % len(plan["lanes"])] for i in range(devices)]
    names = [f"{lane['name']}-{suffix}-{i + 1}" for i, lane in enumerate(lanes)]

    def stage(item):
        name, lane = item
        cmd = [BINARY, "--lane", name]
        sp.run(cmd + ["up", "--device", plan["deviceType"], "--runtime", plan["runtime"]], check=True)
        sp.run(cmd + ["install", APP], check=True)
        sp.run(cmd + ["launch", plan["bundleId"], "--", *lane["launchArgs"]], check=True)
        if not view_only:
            sp.run(cmd + ["wait", lane["steps"][0]["waitFor"]], check=True)

    print("Demo lanes:", *names, flush=True)
    try:
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            list(pool.map(stage, zip(names, lanes)))
        print("Open the local URL below. Ctrl-C releases the demo lanes.", flush=True)
        # The Rust server handles SIGINT and finishes any in-flight action.
        server = sp.Popen([BINARY, "dashboard"] + (["--view-only"] if view_only else []))
        try:
            if server.wait() not in (0, 130):
                raise RuntimeError("Dashboard exited unexpectedly")
        except KeyboardInterrupt:
            if server.poll() is None:
                server.terminate()
            server.wait()
    finally:
        failures = []
        for name in names:
            if sp.run([BINARY, "--lane", name, "release"]).returncode:
                failures.append(name)
        if failures:
            print("Check simgleis status for", *failures, file=sys.stderr)
            if sys.exc_info()[0] is None:
                sys.exit(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--interactive", action="store_true", help="stage devices and serve the dashboard")
    parser.add_argument("--view-only", action="store_true", help="stage devices with simctl only and print a read-only dashboard URL")
    parser.add_argument("--devices", type=int, help="dashboard device count (default 2)")
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--stress", action="store_true", help="assert all 30 buyer and 35 seller taps")
    parser.add_argument("--runtime", help="exact iOS runtime identifier")
    parser.add_argument("--device", help="exact simulator device type identifier")
    parser.add_argument("--prepare-only", action="store_true", help="build and validate without booting")
    args = parser.parse_args()
    if args.view_only:
        args.interactive = True
    if args.devices is not None and (not args.interactive or args.devices < 1):
        parser.error("--devices requires a positive count and --interactive or --view-only")
    if args.interactive and (args.stress or args.prepare_only):
        parser.error("--interactive cannot be combined with --stress or --prepare-only")
    if sys.platform != "darwin":
        sys.exit("The live demo needs macOS and Xcode. Run cargo test --locked for simulated tests.")
    if not args.view_only and platform.machine() != "arm64":
        sys.exit("Use a native Apple Silicon terminal and Python for serve-sim input.")
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    local_bin = ROOT / "node_modules/.bin"
    os.environ["PATH"] = str(local_bin) + os.pathsep + os.environ["PATH"]
    tools = ["cargo", "xcrun", "codesign"]
    if not args.view_only:
        tools.extend(["node", "serve-sim"])
    for tool in tools:
        if not shutil.which(tool):
            sys.exit(f"Missing {tool}. See README.md for setup.")
    os.chdir(ROOT)
    plan = demo_plan(*select_device(args.runtime, args.device), args.stress)
    print(plan["runtime"], plan["deviceType"], flush=True)
    sp.run(["cargo", "build", "--locked", "--release", "--target-dir", ROOT / "target"], check=True)
    build_app(plan["bundleId"])
    path = BUILD / "demo.json"
    path.write_text(json.dumps(plan, indent=2) + "\n")
    sp.run([BINARY, "check", path], check=True)
    if args.interactive:
        interactive(plan, args.jobs, args.view_only, args.devices or 2)
    elif not args.prepare_only:
        os.execv(BINARY, [str(BINARY), "run", str(path), "--jobs", str(args.jobs)])


if __name__ == "__main__":
    main()
