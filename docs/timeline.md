<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Scrubber and chop

A strip under every audio and video file, on both platforms.

- **Scrubber:** click or drag the track to seek; the picture follows. It reads `position / length` with tenths of a second.
- **Chop:** `set start` and `set end` mark the part to keep (keys **I** and **O**), and the marks can be dragged. `save clip` writes it to a new file next to the original, `name clip.ext`, then `name clip (1).ext` and so on. The original is only read.
- **Lossless by default:** the streams are copied, not re-encoded, so it is instant and keeps full quality. A copy can only start on a keyframe, so the clip may begin a little before the start mark.
- **`exact`** (video only) re-encodes to mp4 so the cut lands on the frame: `h264_mf` on Windows, VideoToolbox on macOS.
- If the file's container can't take a copy, the clip goes into `.mkv`.
- ffmpeg is the LGPL build pry already ships with; nothing new is bundled.

The strip is hidden in full screen. On Windows it can also be cancelled from the `convert` row while it saves.
