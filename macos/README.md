# pry for macOS

A fast native opener for files that Apple's own apps can't open. **v0.1:** media playback, an audio waveform, and a text or hex view for everything else.

pry is a Swift app (SwiftUI `App` plus AppKit views) and is unsandboxed. It declares its file types with `LSHandlerRank` = `Alternate`, so it never takes over a default handler by itself.

## Using it

Open a file from Finder (Open With → pry), drag it onto the window, or press ⌘O. The bar holds `convert` (disabled until v0.3) and, left of it, quick actions for what's open: loop and speed for audio and video, zoom for text, bytes per row and zoom for hex. They carry over to the next file in the window and aren't saved. Spec: [docs/quick-actions.md](../docs/quick-actions.md).

Any file opens. Audio and video get a player with a scrubber and a chop tool ([docs/timeline.md](../docs/timeline.md)). Text and code, including `.env` and dotfiles, open in an editor ([docs/editor.md](../docs/editor.md)). Pictures, PDFs and documents use macOS's own preview, and everything else shows as hex with its size and date.

| Key | Action |
|-----|--------|
| Space | play / pause |
| ← / → | back / forward 5 seconds |
| ↑ / ↓ | volume |
| ⌘L | loop |
| I / O, ⌘⇧S | mark a clip's start and end, save it |
| ⌘⇧E, ⌘S | edit a text file, save it |
| ⌘F, ⌘G / ⌘⇧G, Escape | find in text and PDFs, next / previous, close |
| [ / ] / Delete | slower / faster / back to 1x |
| ⌘+ (or ⌘=) / ⌘- / ⌘0 | zoom text and hex in / out / back to 100% |
| ⌘] / ⌘[ | next / previous file in the folder |
| click or drag the waveform | seek |

In the text and hex views, use the arrow keys, Page Up/Down, Home/End and Space to scroll. Click or drag to select rows, then ⌘C to copy them.

## How it works

- **Window first.** The window goes up in `applicationWillFinishLaunching`, before anything is read or decoded. A file is opened on the next run-loop turn.
- **Type detection.** Magic bytes first, extension second, so a wrong extension still opens. A `.ts` file is MPEG-TS only if its packets say so; otherwise it is text. The header is read off the main thread.
- **Media.** VLCKit lives in `libPryMedia.dylib`, which is `dlopen`ed the first time a media file opens. Plain launches and text files never load it.
- **Waveform.** Playback starts first. About 150 ms later the bundled LGPL `ffmpeg` decodes mono 8 kHz samples into a pipe, and peaks are drawn as they arrive, one min/max pair per 10 ms, reduced to one pair per pixel. Peaks are cached in `~/Library/Caches/io.github.ag0nyy-ops.pry/peaks/`, keyed by path, size and modification time.
- **Text and hex.** The file is memory-mapped (`.mappedIfSafe`) and only the visible rows are drawn. Text lines get a sparse index (every 64th line start) built in the background. A 4 GB binary file opens with 131 MB resident.
- **Errors.** A file that fails to play shows "Can't play this file." plus its hex dump. VLC reports no decode error, so a file that ends long before its length, or ends without ever showing time or video, counts as failed.

## Spec: matching the Windows build

The Windows build is ahead. These are what macOS needs to match it. The shared specs are in [`docs/`](../docs). This section lists only what's different on a Mac.

### Quick actions

Follow [docs/quick-actions.md](../docs/quick-actions.md). Keys use ⌘ where Windows uses Ctrl: ⌘L loop, ⌘= / ⌘- / ⌘0 zoom. `[` and `]` change speed, as on Windows. VLCKit stands in for mpv: `rate` for speed (0.5 to 2), `repeatMode` or a restart on end for loop.

### HTML viewer (v0.2)

Follow [docs/html-viewer.md](../docs/html-viewer.md), with WKWebView:

- `WKWebpagePreferences.allowsContentJavaScript = false`, plus the same CSP header on every response.
- A `WKURLSchemeHandler` for a `pry:` scheme answers requests from the page's folder (and MHTML parts). Remote loads are blocked by the CSP. A `WKContentRuleList` that blocks `http(s)` loads is a second layer, which Windows can't add as easily.
- `WKWebsiteDataStore.nonPersistent()`.
- `decidePolicyFor navigationAction`: allow only the `pry:` scheme. Anything else is cancelled, and the bar shows `link not followed`.
- Create the web view only when a page opens, after the window is up (the same rule as `libPryMedia.dylib`).
- ⌘W, ⌘E, ⌘H, ⌘] / ⌘[ and zoom must still reach pry while the page is first responder. Handle them in `performKeyEquivalent` before the web view sees them.

### Converter (v0.3)

Follow [docs/converter.md](../docs/converter.md). The macOS build already bundles an LGPL ffmpeg for the waveform, so it can use the same argument lists, with these differences:

- H.264: `h264_videotoolbox` (Apple's encoder) in place of `h264_mf`. Use `-b:v` from the same formula, and no `-pix_fmt nv12` (VideoToolbox negotiates its own).
- Check that the bundled LGPL build has `libmp3lame`, `libopus` and `libvpx-vp9`. If one is missing, hide that target rather than fail on click.
- "show in folder" is `NSWorkspace.activateFileViewerSelecting`.
- Spawn with `Process` and an arguments array, never `/bin/sh -c`.

### Image viewer (v0.4)

Follow [docs/image-viewer.md](../docs/image-viewer.md). Use ImageIO (`CGImageSourceCreateThumbnailAtIndex` with `kCGImageSourceCreateThumbnailWithTransform` for orientation, and `kCGImageSourceThumbnailMaxPixelSize` = 8192 for the cap), which covers HEIC, AVIF, RAW and JPEG XL natively. Fall back to the same Rust-equivalent formats (tga, exr, qoi, netpbm) only if ImageIO can't read them.

### Archives (v0.4)

Follow [docs/archives.md](../docs/archives.md). macOS ships bsdtar (`/usr/bin/bsdtar`, libarchive) too, so rar, cab and iso can go the same way. For zip, 7z and tar.*, either the same Rust crates through a small static library or libarchive, as long as the same safety rules hold: a joined-path check per entry, no links created, and a temp folder renamed at the end.

Compressing (same doc, "Compressing"): use a Finder Quick Action or Services entry for "Compress with pry", gather several items into one archive the same way, and write the same formats. Never rar.

### Documents (v0.5)

Follow [docs/documents.md](../docs/documents.md): PDFKit for pdf, and the same office/rtf/epub → HTML conversions shown in the locked-down WKWebView.

### Animation (v0.6)

Follow [docs/animation.md](../docs/animation.md): ImageIO frames for gif/apng/webp, and the pinned lottie light player in WKWebView with scripts on for that wrapper only.

### 2D art (v0.6)

Follow [docs/art.md](../docs/art.md).

### 3D (v0.6)

Follow [docs/model-viewer.md](../docs/model-viewer.md), with SceneKit.

### Code editor (v0.7)

Follow [docs/editor.md](../docs/editor.md).

### Roadmap (same as Windows)

The full list, with the decisions already made, is [windows/ROADMAP.md](../windows/ROADMAP.md). On a Mac:

- **Resident mode** (built on Windows, spec in [docs/resident.md](../docs/resident.md)): macOS apps already stay running after their last window closes, and Launch Services routes Open With to the running instance (`application(_:open:)`), so no pipe is needed. Keep VLCKit and the Metal or GL context alive. Use a menu bar extra in place of the tray, with "Quit pry" and a setting to turn it off. Autostart through `SMAppService.mainApp`, off by default. Same target: under 50 ms to first frame, warm.
- **v0.4 compressing:** zip, 7z (optional AES-256), tar, tar.gz, tar.xz, tar.zst, tar.bz2. "Compress with pry" as a Finder Quick Action or Services menu entry, not a system-wide default. rar stays extract-only.
- **v0.7 code editor:** tree-sitter coloring, syntax errors only (no LSP, linting, extensions, autocomplete, file tree or tabs), find/replace, go to line, undo, atomic save (`FileManager.replaceItemAt`), read-only by default with ⌘⇧E to edit (⌘E stays convert). Files over 50 MB open read-only with no coloring. A rope buffer to match ropey.

## Building

```sh
cd macos
scripts/fetch-deps.sh      # VLCKit (download) + LGPL ffmpeg (build from source, about 2 min)
scripts/bundle.sh          # → build/pry.app
swift test                 # type detection, peaks, line index
scripts/make-samples.sh    # sample files (needs Homebrew ffmpeg)
scripts/fetch-samples.sh   # real samples for formats ffmpeg can't write
scripts/check-formats.py   # opens every sample with `pry --bench`
scripts/bench.py           # timing medians against the targets
```

`pry --bench [file]` prints one JSON line of timings, in milliseconds since process start, and exits. `--snapshot out.png` also saves the window's views. VLC's video surface is not included in the snapshot.

Third-party binaries are never committed. See [THIRD_PARTY.md](THIRD_PARTY.md).

## Measured speed

Release build. Apple M1 Pro, macOS 27.3. Medians of 7 runs after one warm-up run (`scripts/bench.py`):

| | window visible | first audio | first video frame |
|---|---|---|---|
| launch, no file | 192 ms | | |
| `sample.ogg` (Vorbis) | 194 ms | 277 ms | |
| `sample.mkv` (H.264 + AAC) | 195 ms | 354 ms | 612 ms |
| `unknown.bin` (hex) | 191 ms | | rows drawn at 245 ms |

- **Targets:** window under 200 ms (met, warm), first audio under 300 ms (met for audio files, missed for H.264 video).
- **First audio** is when Core Audio reports pry's process running audio output. VLC's own clock can lag the sound by up to a whole Ogg page, so it isn't used.
- **H.264 video:** in an MPEG-TS or M2TS container, first audio lands at 430–530 ms. VLC starts audio together with the video decoder. Forcing software decoding saved about 50 ms on mkv but would give up VideoToolbox, so it isn't used.
- **Cold start:** the first launch after a fresh build or install takes 550–650 ms while macOS checks signatures and pages in the binaries. Truly cold launches, after a reboot, have not been measured.

## Format status

Every row was tested on this Mac with a real file. `scripts/check-formats.py` repeats the check in CI.

- **works:** pry opened and played the file.
- **skipped (Apple opens it):** AVFoundation (QuickTime, Music) played every track and an Apple app is registered for the type, so pry doesn't declare it. pry still opens it if asked.
- **not supported:** pry shows the error and the hex view.
- **not tested:** no sample yet.

### Audio

| Format | Status | Notes |
|---|---|---|
| ogg | works | Kept although Apple plays Vorbis. Sample: Vorbis. |
| oga | skipped (Apple opens it) | FLAC in Ogg fails in pry: VLC 3 can't play it |
| opus | skipped (Apple opens it) | pry plays it too |
| spx | works | Real Speex sample. macOS maps `.spx` to System Information, so pry is reached through Open With → Other. |
| mka | works | |
| weba | works | |
| wma | works | |
| ape | works | Real sample |
| wv | works | |
| tta | works | |
| tak | works | Real sample (TAK 2.2) |
| mpc | works | Real sample (SV8) |
| ac3 | skipped (Apple opens it) | pry plays it too |
| eac3 | skipped (Apple opens it) | pry plays it too |
| dts | works | |
| dtshd | not tested | no standalone sample |
| amr | skipped (Apple opens it) | pry plays it too |
| ra | works | RealAudio 1.0 (real_144) |
| dsf | not tested | no sample; ffmpeg can't write DSF |
| dff | not tested | no sample |
| shn | not supported | VLC 3 has no Shorten decoder. Shows the error and hex view. |
| voc | works | |
| mod | works | Plays, but has no waveform: the LGPL ffmpeg build has no tracker decoder |
| xm | not tested | no sample |
| s3m | not tested | no sample |
| it | not tested | no sample |

### Video

| Format | Status | Notes |
|---|---|---|
| mkv | works | |
| mk3d | works | |
| webm | works | VP9 + Opus |
| avi | works | QuickTime claims .avi but can't play this sample |
| flv | works | |
| f4v | works | |
| wmv | works | |
| asf | works | |
| ogv | works | VP8 in Ogg; Theora untested (no encoder here) |
| ogm | works | Real sample |
| vob | works | AVFoundation decodes it, but no Apple app is registered for .vob |
| mpg, mpeg | skipped (Apple opens it) | pry plays it too |
| m2v | skipped (Apple opens it) | pry plays it too |
| m2ts, mts | skipped (Apple opens it) | H.264 + AC-3. pry plays it too. |
| ts | skipped (Apple opens it) | H.264 + AAC. pry plays it too. A `.ts` that is TypeScript opens as text. |
| rm | works | RealVideo 1 |
| rmvb | works | RealVideo 2 |
| divx | works | |
| mxf | works | |
| nut | works | |
| ivf | works | VP8 |
| y4m | works | |
| dv | skipped (Apple opens it) | pry plays it too |
| wtv | works | |
| nsv | not supported | Real VP6 + AAC sample: audio plays, but VLCKit 3 shows no video |
| amv | works | |

### Subtitles

| Format | Status | Notes |
|---|---|---|
| srt | works | Loaded automatically with a video of the same name. Checked by subtitle track count; on-screen rendering not checked automatically. |
| ass, ssa, vtt | not tested | |
| sub, idx | not tested | VobSub with its video untested. Opened alone, `.idx` shows as text. |

### Everything else

| Format | Status | Notes |
|---|---|---|
| any other file | works | Text view if it decodes as text (UTF-8, or Windows-1252 per line), otherwise hex. A 4 GB file opens. |
| html, htm, xhtml, svg | not supported | Planned for v0.2 |
| 7z, rar, zst, tzst, cab, cbr, cb7 | not supported | Planned for v0.4 |
| 3D, 2D art, Lottie, animated webp | not supported | Planned for v0.5 |
