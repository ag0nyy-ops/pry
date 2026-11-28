<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Converter (v0.3)

`convert` in the bar (Ctrl+E) opens one row under it. For audio and video it lists the formats the file can become. One click starts the conversion, and the result lands next to the source. Both builds follow this page. Windows has it from the `converter` branch.

## Targets

| Target | From | What it makes |
| --- | --- | --- |
| `mp4` | video | H.264 + AAC 160k, `+faststart`. Plays almost anywhere |
| `webm` | video | VP9 (CRF 32) + Opus 128k |
| `mp3` | audio or video | LAME VBR, about 190k (`-q:a 2`) |
| `m4a` | audio or video | AAC 192k |
| `opus` | audio or video | Opus 160k in Ogg |
| `flac` | audio or video | lossless |
| `wav` | audio or video | 16-bit PCM |

- Video targets show only when the file really has video (cover art doesn't count). For video files the row reads `to mp4 webm  audio only mp3 m4a opus flac wav`.
- Video keeps its first video track and first audio track. Subtitles, extra audio tracks and chapters are dropped.
- **H.264 bitrate** is about 0.1 bit per pixel per frame (6.2 Mbps at 1080p30), clamped to 0.5–20 Mbps.
- **The H.264 encoder** is the system's own. On Windows that's Media Foundation (`h264_mf`), which pry doesn't ship, so pry carries no H.264 encoder of its own and avoids the OpenH264 patent question in THIRD_PARTY.md. On macOS use VideoToolbox (`h264_videotoolbox`).
- Other files (text, hex, pages) show one line saying pry converts audio and video. Image, archive and document conversions come with their viewers.

## Rules

1. **Never overwrite.** The output is `name.ext`, else `name (1).ext`, `name (2).ext`, and so on. The final name is picked when the conversion finishes, so a file created meanwhile is never replaced. ffmpeg also runs with `-n`.
2. **Nothing half-written.** ffmpeg writes to a hidden `.name.ext.pry-<pid>.part` in the same folder, which is renamed only after a clean exit. Cancel, a failure or closing pry deletes it.
3. **No shell.** ffmpeg and ffprobe run with argument arrays, absolute paths (so a file named `-x.mkv` can't be read as an option) and no console window.
4. **One at a time per window.** A conversion keeps running when you open another file. The row shows it until you dismiss it.
5. **Plain results.** Running: `converting a.mkv to .mp3  42%` with `cancel`, and a white hairline filling the row's bottom edge. Done: `saved a.mp3` with `show in folder` and `done`. Failed: `couldn't convert a.mkv to .mp3: <ffmpeg's last error line>` with `ok`.

Progress comes from ffmpeg's `-progress pipe:1` (`out_time_us`) against ffprobe's duration. With no known duration it shows no percentage.

## Command line

```
pry --convert <file> <mp4|webm|mp3|m4a|opus|flac|wav>
```

Prints progress in 10% steps and `saved <path>`, then exits 0. Prints `couldn't convert: <why>` and exits 1 on failure, or exits 2 for bad arguments. The window build uses the same code.

## Measured

Windows, release build, the 4-second 320×240 sample (`--convert`, whole process): mp4 0.8 s, webm 1.2 s, mp3, opus, flac and wav 0.2–0.26 s, m4a 0.4 s. Every output was checked with ffprobe for codec and duration.
