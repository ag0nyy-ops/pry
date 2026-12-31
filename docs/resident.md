<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Resident mode

The first pry you open stays running in the tray after you close its window. Its window, GPU context and libmpv stay ready, so every later file opens in about 20 ms instead of about 300. Windows has it from the `resident-mode` branch. macOS notes are at the end.

## Behaviour

- **One pry per user and session.** The first launch becomes resident. Every later launch (Explorer double-click, Open with, Start menu, drag onto the exe) hands its file to the resident pry and exits. The file opens in the same window, replacing what was there.
- **Close goes to the tray.** The close button, Ctrl+W and Alt+F4 empty the window and hide it. Playback stops, pages are closed, and a running conversion keeps going. Ctrl+Q, the menu's Quit and the tray's "Quit pry" really quit.
- **Warm, but only in the background.** libmpv still isn't loaded for text, hex or pages. The resident pry loads it once its window is hidden (or at sign-in), and keeps mpv's video output alive (`force-window=yes`), so the next video starts as fast as audio.
- **Tray icon.** Left click opens pry. Right click shows the menu:
  - Open pry
  - Keep pry in the tray (on by default; turning it off while hidden quits pry)
  - Start pry when I sign in (off by default)
  - Quit pry
  
  The same two settings are in the window's right-click menu (F10).
- **Turning it off** makes pry behave exactly like before: one process per file, and closing the window quits.

## How it works (Windows)

- **Settings** live in `HKCU\Software\pry` (`Resident`, a DWORD, missing means on). Sign-in is the `pry` value in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, set to `"<pry.exe>" --tray`. Nothing outside HKCU. `--unregister` removes both.
- **Who is resident:** a mutex, `Local\pry-resident-<user SID>` (per session).
- **Hand-off:** a named pipe, `\\.\pipe\pry-<session>-<user SID>`.
  - Its ACL (`D:P(A;;GA;;;<SID>)`) lets only this user connect. Remote clients are rejected (`PIPE_REJECT_REMOTE_CLIENTS`), and the first instance uses `FILE_FLAG_FIRST_PIPE_INSTANCE`, so a pipe someone else created first is never used.
  - Before sending anything, the launching pry checks that the pipe's server process runs as the same user (`GetNamedPipeServerProcessId`, then a token SID compare). Another account can't squat the name and collect file paths.
- **The message** is one line, `open<TAB><bench time><TAB><absolute path>`, answered with `ok`. The launching process calls `AllowSetForegroundWindow` for the resident, so its window can come to the front.
- **A hidden eframe window runs no frames.** The pipe thread shows the window itself (`ShowWindow`, `SetForegroundWindow`), and launches and tray commands are handled in `App::logic`, which eframe still runs for hidden windows.
- **No stale flash.** Hiding takes two frames: draw the empty window, then hide. The next show starts from an empty window, never the last file.
- **`--tray`** (sign-in) starts with the window fully transparent, because eframe shows a window after its first paint whatever it's asked. It's hidden one frame later and made opaque again.
- **Startup races:** if two launches start at once, the one that loses the mutex waits up to 3 s for the winner's pipe and hands its file over.

## Measuring

- `pry --bench <file>` is always a **cold** start: its own process, never resident, never handed off. CI and `check-formats.ps1` use it.
- `pry --bench-warm <file>` hands the file to the running resident pry and prints that pry's timings, measured from **the launching process's creation** (kernel `GetProcessTimes`, same clock as cold). It fails if no pry is resident (`pry --tray` starts one).
- Both print `mode`, `window_ms`, `first_frame_ms` (end of the first UI pass after the window is shown), `first_audio_ms`, `first_video_ms` and marks (`page_loaded` for pages).

Release build on the README's test laptop, median of 5. Warm runs start from the tray each time (the window closed between runs):

| File | Cold first frame | Warm first frame | Cold → warm audio / video / page |
| --- | --- | --- | --- |
| source code (text) | 268 ms | 20 ms | – |
| random binary (hex) | 271 ms | 19 ms | – |
| `sample.ogg` | 291 ms | 20 ms | audio 78 → 65 ms |
| `sample.mkv` | 295 ms | 22 ms | audio 60 → 52 ms, video 571 → 50 ms |
| html page | 329 ms | 23 ms | page ready 1023 → 522 ms |

**Target: under 50 ms from launch to first frame. Met warm (18–24 ms across all runs).** These numbers start at pry.exe's process creation, so they don't include Explorer's own double-click handling before it starts pry. The launching process itself lives about 80 ms, but the file is on screen by then. Pages still start a fresh WebView2 each time, so "page ready" stays around 0.5 s.

## macOS

macOS already keeps apps running after their last window closes, and routes Open With to the running instance through `application(_:open:)`, so it needs no pipe or mutex. Match the rest:

- Keep VLCKit and the render context alive after the window closes.
- A menu bar extra in place of the tray, with the same items.
- Autostart through `SMAppService.mainApp`, off by default.
- The same `--bench-warm` measurement.
