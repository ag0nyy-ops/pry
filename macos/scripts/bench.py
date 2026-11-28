#!/usr/bin/env python3
# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
"""Runs `pry --bench` several times and prints medians against the targets:
window visible < 200 ms, first audio < 300 ms (Core Audio output start).

On GitHub Actions, misses become ::warning:: annotations: CI runners are slower
and noisier than a real Mac, so they flag regressions instead of failing the build.
Needs build/pry.app (scripts/bundle.sh) and macos/Samples (scripts/make-samples.sh).
"""
import json, os, pathlib, statistics, subprocess

root = pathlib.Path(__file__).resolve().parent.parent
app = root / "build/pry.app/Contents/MacOS/pry"
runs = int(os.environ.get("BENCH_RUNS", "7"))
targets = {"window_ms": 200, "first_audio_ms": 300}
ci = os.environ.get("GITHUB_ACTIONS") == "true"

def bench(args):
    out = subprocess.run([str(app), "--bench", *args], capture_output=True, text=True, timeout=60).stdout
    return json.loads(out.strip().splitlines()[-1])

for label, args in [("empty window", []), ("ogg", [str(root / "Samples/sample.ogg")]),
                    ("mkv", [str(root / "Samples/sample.mkv")]), ("hex", [str(root / "Samples/unknown.bin")])]:
    bench(args)   # warm-up: the first launch after a build pays for signature checks and paging in
    results = [bench(args) for _ in range(runs)]
    line = [label]
    for key in ("window_ms", "first_audio_ms", "first_frame_ms", "rows_ms"):
        vals = [r[key] for r in results if key in r]
        if not vals:
            continue
        med = statistics.median(vals)
        line.append(f"{key}={med:.0f}")
        if key in targets and med > targets[key]:
            msg = f"{label}: {key} median {med:.0f} ms is over the {targets[key]} ms target"
            print(f"::warning::{msg}" if ci else f"OVER TARGET: {msg}")
    print("  ".join(line))
