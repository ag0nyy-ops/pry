#!/usr/bin/env python3
# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
"""Opens every file in macos/Samples with `pry --bench` and prints one row per file.

A media file passes when it plays: audio output started (Core Audio), VLC's clock
moved, or a video track is shown, with no error. Text and hex pass when rows drew.
Exits 1 if anything failed. Needs build/pry.app (scripts/bundle.sh).
"""
import json, pathlib, subprocess, sys

root = pathlib.Path(__file__).resolve().parent.parent
app = root / "build/pry.app/Contents/MacOS/pry"
# Known not to play. Listed so CI fails only on regressions; see the README table.
KNOWN = {
    "real.shn": "VLC 3 has no Shorten decoder",
    "sample.oga": "VLC 3 fails on FLAC in Ogg (Apple plays .oga itself)",
}
failed = False
print("file\tkind\tresult\twindow_ms\tfirst_audio_ms\tdetail")
for f in sorted((root / "Samples").iterdir()):
    if f.name.startswith("."):
        continue
    out = subprocess.run([str(app), "--bench", str(f)], capture_output=True, text=True, timeout=60).stdout
    try:
        d = json.loads(out.strip().splitlines()[-1])
    except (IndexError, ValueError):
        d = {"error": "no bench output"}
    kind = d.get("kind", "?")
    if kind in ("audio", "video"):
        ok = "error" not in d and (d.get("video") is True or "first_audio_ms" in d or "vlc_time_ms" in d)
    else:
        ok = "error" not in d and "rows_ms" in d
    if not ok and f.name in KNOWN:
        d["error"] = f"known: {KNOWN[f.name]}"
    failed |= not ok and f.name not in KNOWN
    detail = " ".join(f"{k}={d[k]}" for k in ("video", "peaks", "subtitle_tracks", "error") if k in d)
    result = "ok" if ok else ("known" if f.name in KNOWN else "FAIL")
    print(f"{f.name}\t{kind}\t{result}\t{d.get('window_ms', '-')}\t{d.get('first_audio_ms', '-')}\t{detail}")
sys.exit(1 if failed else 0)
