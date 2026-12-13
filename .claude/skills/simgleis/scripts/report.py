"""Check a single simgleis v1 report without touching the simulator."""
import argparse
import json
from pathlib import Path
from uuid import UUID


def check(path, require_overlap):
    report = json.loads(path.read_text())
    if report["version"] != 1 or not report["lanes"]:
        raise ValueError("expected a nonempty v1 report")
    devices = set()
    latest_end = 0
    max_overlap = 0
    ok = True
    intervals = []
    root = path.resolve().parent
    for lane in report["lanes"]:
        name = lane["name"]
        step = (lane.get("error") or {}).get("step")
        print(name, lane["status"], "step", step, "cleanup", lane["cleanup"])
        if lane["status"] != "passed" or lane["cleanup"] != "passed":
            ok = False
        if lane.get("udid"):
            device = UUID(lane["udid"])
            if device in devices:
                print("Duplicate UDID", device)
                ok = False
            devices.add(device)
        else:
            ok = False
        start = lane.get("startedMs")
        if start is not None:
            intervals.append((start, start + lane["durationMs"]))
        for relative in lane["screenshots"]:
            png = (root / relative).resolve()
            if png.parent.parent != root or png.parent.name != name or png.suffix != ".png":
                raise ValueError("unexpected artifact path")
            with png.open("rb") as stream:
                if stream.read(8) != b"\x89PNG\r\n\x1a\n":
                    raise ValueError(f"invalid PNG header in {png}")
            print(" ", png)
    for start, end in sorted(intervals):
        max_overlap = max(max_overlap, min(end, latest_end) - start)
        latest_end = max(latest_end, end)
    print("Largest pairwise lane overlap (ms)", max_overlap)
    return ok and (not require_overlap or max_overlap > 0)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path)
    parser.add_argument("--require-overlap", action="store_true")
    args = parser.parse_args()
    try:
        raise SystemExit(0 if check(args.report, args.require_overlap) else 1)
    except (OSError, KeyError, TypeError, ValueError, AttributeError) as error:
        parser.error(str(error))
