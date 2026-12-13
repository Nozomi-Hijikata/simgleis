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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--stress", action="store_true", help="assert all 30 buyer and 35 seller taps")
    parser.add_argument("--runtime", help="exact iOS runtime identifier")
    parser.add_argument("--device", help="exact simulator device type identifier")
    parser.add_argument("--prepare-only", action="store_true", help="build and validate without booting")
    args = parser.parse_args()
    if sys.platform != "darwin":
        sys.exit("The live demo needs macOS and Xcode. Run cargo test --locked for simulated tests.")
    if platform.machine() != "arm64":
        sys.exit("Use a native Apple Silicon terminal and Python for serve-sim input.")
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    local_bin = BUILD / "tools/node_modules/.bin"
    os.environ["PATH"] = str(local_bin) + os.pathsep + os.environ["PATH"]
    for tool in ["node", "cargo", "xcrun", "codesign", "serve-sim"]:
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
    if not args.prepare_only:
        os.execv(BINARY, [str(BINARY), "run", str(path), "--jobs", str(args.jobs)])


if __name__ == "__main__":
    main()
