<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# pry for Windows

A black window that opens basically any file, as fast as it can. This folder is the Windows app, written in Rust. It plays audio and video with a scrubber and a chop tool, converts, edits text and code, shows pictures, documents, archives, pages and 3D models, and falls back to text or hex for everything else.

## Use it

```
pry.exe [file]
pry.exe --register      add pry to "Open with" for your user (your default apps stay as they are)
pry.exe --unregister    remove it again
pry.exe --bench file    print timings as JSON, then exit
pry.exe --convert file mp3    convert next to the file (never overwrites), then exit
pry.exe --extract archive.zip   extract next to it into a new folder
pry.exe --compress folder --to 7z [--password pw]   pack next to it (zip, 7z, tar, tar.gz/xz/zst/bz2)
pry.exe --tray          start hidden in the tray (what "Start pry when I sign in" runs)
pry.exe --bench-warm file     time a hand-off to the pry already in the tray
```

**Resident mode** (on by default): the first pry stays in the tray after you close its window, and every later file opens in that same window in about 20 ms. Ctrl+Q or the tray's "Quit pry" really quits. Turn it off with "Keep pry in the tray" in the tray menu or the right-click menu. Spec: [docs/resident.md](../docs/resident.md).

Drag a file onto the window to open it. Right-click anywhere (or press F10) for the menu.

The top bar has quick actions that follow what's open: loop and speed for audio and video, zoom for text, and bytes per row plus zoom for hex. They apply instantly and carry over to the next file until pry closes. Spec: [docs/quick-actions.md](../docs/quick-actions.md).

| Key | Does |
| --- | --- |
| Space | play / pause |
| Left / Right | seek 5 s |
| Up / Down | volume |
| Ctrl+L | loop |
| `[` / `]`, Backspace | slower / faster (0.5x to 2x), back to 1x |
| Ctrl+= / Ctrl+-, Ctrl+0 | zoom text and hex, back to 100% |
| Ctrl+Right / Ctrl+Left | next / previous file in the folder |
| Ctrl+H | switch between text and hex view (replace, while editing) |
| Ctrl+Shift+E, Ctrl+S | edit a text file, save it |
| I / O | mark a clip's start and end (audio and video) |
| Ctrl+E or `convert` | converter: audio and video to mp4, webm, mp3, m4a, opus, flac or wav, saved next to the file |
| F11, double-click video | full screen (Esc leaves) |
| Ctrl+W, close button | close (to the tray when resident) |
| Ctrl+Q | quit |
| Wheel, PgUp/PgDn, Home/End, arrows | scroll text and hex |

Drag the strip under a video or audio file (or the waveform) to seek. `set start`, `set end`, `save clip` cut a part into a new file. Spec: [docs/timeline.md](../docs/timeline.md).

## How it works

- **Type detection** reads the first 64 KB and checks magic bytes first, extension second, so a file with the wrong extension still opens. `.ts` is a video if it has MPEG-TS sync bytes and TypeScript if it's text.
- **Media** plays through libmpv, loaded with `LoadLibrary` only when a media file shows up, so text files never pay for the 116 MB dll. When pry starts with a media file, mpv starts on a worker thread from `main`, in parallel with the window, and audio begins before the window is even visible. Until the window exists, video decodes into mpv's null output. Once the window is visible, pry hands mpv a disabled child window and swaps the output, so video appears there. Because the child is disabled, clicks, the wheel and drops on the video still reach pry. Compiled GPU shaders are cached in `%LOCALAPPDATA%\pry\mpv-shaders` (first frame ~820 ms → ~510 ms).
- **Waveform**: playback starts first. Then a bundled `ffmpeg` process (started with an argument array, never a shell string) decodes 8 kHz mono, and pry keeps one min/max pair per 32 ms, merged down to about one pair per pixel when drawing. Peaks show up as they decode and are cached in `%LOCALAPPDATA%\pry\peaks`, keyed by path, size and modification time.
- **Pages** (html, htm, xhtml, svg, mht, mhtml) render in WebView2, which starts only when a page opens and only once the window is visible. JavaScript is off, every response carries a Content-Security-Policy that allows only pry's own `http://pry.localhost` origin, and that origin is answered by pry from the page's folder, so nothing is ever fetched from the network. Links out of the file aren't followed. MHTML archives are parsed by pry and served part by part. Spec: [docs/html-viewer.md](../docs/html-viewer.md).
- **Images** decode through Windows Imaging Component first (the OS's own codecs, plus HEIC, AVIF and RAW where those extensions are installed), then the `image` crate for tga, hdr, exr, qoi and netpbm. EXIF orientation is applied, and huge images are scaled to 8192 px / 40 MP while decoding. Spec: [docs/image-viewer.md](../docs/image-viewer.md).
- **Code editor**: text up to 50 MB opens read-only in a ropey + tree-sitter editor (shading, syntax errors, find/replace, go to line, undo). Ctrl+Shift+E edits, Ctrl+S saves atomically. Spec: [docs/editor.md](../docs/editor.md).
- **3D**: gltf/glb, obj, stl, ply, off and 3mf, rendered on the GPU into pry's own framebuffer (orbit, zoom, reset). Spec: [docs/model-viewer.md](../docs/model-viewer.md).
- **2D art**: psd composites, the merged or preview image inside ora, kra, sketch, procreate and clip files, aseprite frames, svgz, and pry's own sgi, dpx and cineon decoders. Spec: [docs/art.md](../docs/art.md).
- **Animation**: gif, apng and animated webp play in the image viewer (512 MB frame cap). Lottie (.json, .lottie) plays with lottie-web's light player, which has no expression support, on the only page where JavaScript is on. Spec: [docs/animation.md](../docs/animation.md).
- **Documents**: pdf is drawn by Windows' own renderer, page by page, as images (no PDF scripts can run). docx, odt, pptx, odp, xlsx, xls, ods, rtf, legacy doc and ppt, and epub are turned into plain HTML by pry and shown with scripts off and no network. Spec: [docs/documents.md](../docs/documents.md).
- **Archives**: zip, 7z and the tar family are read by pry itself (pure Rust). rar, cab and iso go through Windows' own `tar.exe` (libarchive). Extraction never writes outside its new folder, never creates links, and only appears under its final name once it's complete. Double-click an entry to preview it. Spec: [docs/archives.md](../docs/archives.md).
- **Converter**: the bundled ffmpeg runs as its own process (argument array, absolute paths, no console). It writes to a hidden temp file next to the source, which is renamed to a free name (`name.mp3`, `name (1).mp3`, …) only after a clean finish, so nothing is ever overwritten or left half-written. H.264 uses Windows' Media Foundation encoder. Spec: [docs/converter.md](../docs/converter.md).
- **Text and hex** use a memory map and only decode the rows on screen. Text line positions come from a background scan that keeps every 256th line start, so a 1.5 GB text file needs about 1 MB of index. The scan reads in 1 MB chunks instead of faulting in the map. Measured on a 1.5 GB text file: 71 MB working set. On a 4.5 GB binary file: 68 MB.
- Opening a file never runs it. Scripts and executables are only displayed.

## Speed

Release build, `pry.exe --bench`, on the target laptop (Windows 11, i7-10750H, GTX 1660 Ti mobile). Three runs each, warm disk cache.

| File | Window visible | First audio | First video frame |
| --- | --- | --- | --- |
| `tone.ogg` (Vorbis) | 266–293 ms | 108–121 ms | – |
| `test.mkv` (MPEG-4 + Vorbis) | 262–281 ms | 112–121 ms | 493–521 ms |
| `test.webm` (VP9 + Opus) | 273–289 ms | 110–127 ms | 505–532 ms |
| source code (text) | 256–279 ms | – | – |
| random binary (hex) | 247–254 ms | – | – |

The spec's targets are a window under 200 ms and first audio under 300 ms. **First audio meets its target. The window misses its target by about 70 ms**, and the reason is measured: on this laptop the OpenGL context lands on the NVIDIA driver, and a bare `ChoosePixelFormat` there costs about 150 ms by itself, before pry draws anything. What was tried:

- wgpu instead of OpenGL: 530–1050 ms (DX12, either GPU). Worse.
- Preloading the GL driver on a thread: no change.
- Steering OpenGL to the Intel GPU: the NVIDIA driver loads anyway.

`window_ms` is when Windows reports the window visible (polled with `IsWindowVisible`), counted from process creation (`GetProcessTimes`), so it includes loader time.

## Formats

Every extension from the spec. A row says `works` only if a real sample was opened by pry and played or shown. The table is generated by `scripts/check-formats.ps1 -UpdateReadme` from samples made by `scripts/make-samples.ps1`. Timings in the table come from single runs.

<!-- formats:start -->

**Audio**

| ext | status | why |
| --- | --- | --- |
| `ogg` | works | plays, waveform; audio in 82 ms |
| `oga` | works | plays, waveform; audio in 74 ms |
| `opus` | works | plays, waveform; audio in 76 ms |
| `spx` | not supported | no sample: the bundled ffmpeg can't write one |
| `mka` | works | plays, waveform; audio in 72 ms |
| `weba` | works | plays, waveform; audio in 76 ms |
| `wma` | works | plays, waveform; audio in 73 ms |
| `ape` | not supported | no sample: the bundled ffmpeg can't write one |
| `wv` | works | plays, waveform; audio in 70 ms |
| `tta` | works | plays, waveform; audio in 74 ms |
| `tak` | not supported | no sample: the bundled ffmpeg can't write one |
| `mpc` | not supported | no sample: the bundled ffmpeg can't write one |
| `ac3` | works | plays, waveform; audio in 75 ms |
| `eac3` | works | plays, waveform; audio in 78 ms |
| `dts` | works | plays, waveform; audio in 77 ms |
| `dtshd` | not supported | no sample: the bundled ffmpeg can't write one |
| `amr` | works | plays, waveform; audio in 85 ms |
| `ra` | works | plays, waveform; audio in 75 ms |
| `dsf` | not supported | no sample: the bundled ffmpeg can't write one |
| `dff` | not supported | no sample: the bundled ffmpeg can't write one |
| `shn` | not supported | no sample: the bundled ffmpeg can't write one |
| `voc` | works | plays, waveform; audio in 79 ms |
| `mod` | not supported | no sample: the bundled ffmpeg can't write one |
| `xm` | not supported | no sample: the bundled ffmpeg can't write one |
| `s3m` | not supported | no sample: the bundled ffmpeg can't write one |
| `it` | not supported | no sample: the bundled ffmpeg can't write one |
| `mp3` | works | plays, waveform; audio in 74 ms |
| `wav` | works | plays, waveform; audio in 131 ms |
| `flac` | works | plays, waveform; audio in 75 ms |
| `aac` | works | plays, waveform; audio in 75 ms |
| `m4a` | works | plays, waveform; audio in 76 ms |
| `m4b` | works | plays, waveform; audio in 75 ms |
| `aif` | works | plays, waveform; audio in 76 ms |
| `aiff` | works | plays, waveform; audio in 86 ms |
| `caf` | works | plays, waveform; audio in 77 ms |
| `au` | works | plays, waveform; audio in 74 ms |
| `mid` | fallback only | hex view: can't play this file: unrecognized file format |
| `midi` | fallback only | hex view: can't play this file: unrecognized file format |

**Video**

| ext | status | why |
| --- | --- | --- |
| `mkv` | works | plays; first frame in 556 ms |
| `mk3d` | works | plays; first frame in 558 ms |
| `webm` | works | plays; first frame in 552 ms |
| `avi` | works | plays; first frame in 556 ms |
| `flv` | works | plays; first frame in 536 ms |
| `f4v` | works | plays; first frame in 530 ms |
| `wmv` | works | plays; first frame in 546 ms |
| `asf` | works | plays; first frame in 538 ms |
| `ogv` | works | plays; first frame in 531 ms |
| `ogm` | not supported | no sample: the bundled ffmpeg can't write one |
| `vob` | works | plays; first frame in 593 ms |
| `mpg` | works | plays; first frame in 546 ms |
| `mpeg` | works | plays; first frame in 571 ms |
| `m2v` | works | plays; first frame in 527 ms |
| `m2ts` | works | plays; first frame in 539 ms |
| `mts` | works | plays; first frame in 568 ms |
| `ts` | works | plays; first frame in 535 ms |
| `rm` | works | plays; first frame in 543 ms |
| `rmvb` | works | plays; first frame in 540 ms |
| `divx` | works | plays; first frame in 610 ms |
| `mxf` | works | plays; first frame in 537 ms |
| `nut` | works | plays; first frame in 548 ms |
| `ivf` | works | plays; first frame in 650 ms |
| `y4m` | works | plays; first frame in 537 ms |
| `dv` | works | plays; first frame in 547 ms |
| `wtv` | works | plays; first frame in 546 ms |
| `nsv` | not supported | no sample: the bundled ffmpeg can't write one |
| `amv` | not supported | no sample: the bundled ffmpeg can't write one |
| `mp4` | works | plays; first frame in 545 ms |
| `m4v` | works | plays; first frame in 544 ms |
| `mov` | works | plays; first frame in 551 ms |
| `3gp` | works | plays; first frame in 516 ms |
| `3g2` | works | plays; first frame in 560 ms |

**Subtitles**

| ext | status | why |
| --- | --- | --- |
| `srt` | works | text view |
| `ass` | works | text view |
| `ssa` | works | text view |
| `vtt` | works | text view |
| `sub` | not supported | no sample here (making one needs the app that writes it) |
| `idx` | not supported | no sample here (making one needs the app that writes it) |

**Web**

| ext | status | why |
| --- | --- | --- |
| `html` | works | page view, scripts off; page ready at 945 ms |
| `htm` | works | page view, scripts off; page ready at 989 ms |
| `xhtml` | works | page view, scripts off; page ready at 980 ms |
| `svg` | works | page view, scripts off; page ready at 1107 ms |
| `mhtml` | works | page view, scripts off; page ready at 973 ms |
| `mht` | works | page view, scripts off; page ready at 937 ms |

**Images**

| ext | status | why |
| --- | --- | --- |
| `png` | works | image view (png via Windows Imaging Component) |
| `apng` | works | image view (png via image crate) |
| `jpg` | works | image view (jpeg via Windows Imaging Component) |
| `jpeg` | not supported | no sample here (making one needs the app that writes it) |
| `jfif` | not supported | no sample here (making one needs the app that writes it) |
| `gif` | works | image view (gif via image crate) |
| `bmp` | works | image view (bmp via Windows Imaging Component) |
| `dib` | not supported | no sample here (making one needs the app that writes it) |
| `tif` | not supported | no sample here (making one needs the app that writes it) |
| `tiff` | fallback only | hex view: tiff image, shown as hex: Windows can't decode it (The image is unrecognized.); The encoder or decoder for Tiff does not support the color type `Unknown(24)`. |
| `webp` | works | image view (webp via Windows Imaging Component) |
| `ico` | not supported | no sample here (making one needs the app that writes it) |
| `cur` | not supported | no sample here (making one needs the app that writes it) |
| `tga` | works | image view (targa via image crate) |
| `dds` | not supported | no sample here (making one needs the app that writes it) |
| `hdr` | works | image view (radiance hdr via image crate) |
| `exr` | works | image view (exr via image crate) |
| `qoi` | works | image view (qoi via image crate) |
| `pbm` | works | image view (netpbm via image crate) |
| `pgm` | works | image view (netpbm via image crate) |
| `ppm` | works | image view (netpbm via image crate) |
| `pnm` | not supported | no sample here (making one needs the app that writes it) |
| `ff` | not supported | no sample here (making one needs the app that writes it) |

**Images (extra libraries)**

| ext | status | why |
| --- | --- | --- |
| `avif` | works | image view (avif via Windows Imaging Component) |
| `heic` | not supported | no sample here (making one needs the app that writes it) |
| `heif` | not supported | no sample here (making one needs the app that writes it) |
| `jxl` | fallback only | hex view: jpeg xl, shown as hex: Windows can't decode it (The component initialization has failed.); The file extension `."jxl"` was not recognized as an image format. |
| `psd` | not supported | no sample here (making one needs the app that writes it) |
| `dng` | not supported | no sample here (making one needs the app that writes it) |
| `cr2` | not supported | no sample here (making one needs the app that writes it) |
| `cr3` | not supported | no sample here (making one needs the app that writes it) |
| `nef` | not supported | no sample here (making one needs the app that writes it) |
| `arw` | not supported | no sample here (making one needs the app that writes it) |
| `raf` | not supported | no sample here (making one needs the app that writes it) |
| `orf` | not supported | no sample here (making one needs the app that writes it) |
| `rw2` | not supported | no sample here (making one needs the app that writes it) |

**Archives**

| ext | status | why |
| --- | --- | --- |
| `zip` | works | archive view (zip, 1 entries) |
| `tar` | works | archive view (tar, 1 entries) |
| `gz` | works | archive view (tar.gz, 1 entries) |
| `tgz` | works | archive view (tar.gz, 1 entries) |
| `bz2` | works | archive view (tar.bz2, 1 entries) |
| `tbz2` | works | archive view (tar.bz2, 1 entries) |
| `xz` | works | archive view (tar.xz, 1 entries) |
| `txz` | works | archive view (tar.xz, 1 entries) |
| `zst` | works | archive view (tar.zst, 1 entries) |
| `tzst` | works | archive view (tar.zst, 1 entries) |
| `7z` | works | archive view (7z, 1 entries) |
| `rar` | not supported | no sample here (making one needs the app that writes it) |
| `cab` | not supported | no sample here (making one needs the app that writes it) |
| `iso` | not supported | no sample here (making one needs the app that writes it) |
| `jar` | works | archive view (zip, 1 entries) |
| `apk` | works | archive view (zip, 1 entries) |
| `ipa` | works | archive view (zip, 1 entries) |
| `cbz` | works | archive view (zip, 1 entries) |
| `cbr` | not supported | no sample here (making one needs the app that writes it) |
| `cb7` | not supported | no sample here (making one needs the app that writes it) |

**Documents**

| ext | status | why |
| --- | --- | --- |
| `pdf` | works | pdf, drawn by Windows (1 pages) |
| `doc` | not supported | no sample here (making one needs the app that writes it) |
| `docx` | works | docx as a page, scripts off |
| `xls` | not supported | no sample here (making one needs the app that writes it) |
| `xlsx` | works | xlsx as a page, scripts off |
| `ppt` | not supported | no sample here (making one needs the app that writes it) |
| `pptx` | works | pptx as a page, scripts off |
| `odt` | works | odt as a page, scripts off |
| `ods` | works | ods as a page, scripts off |
| `odp` | works | odp as a page, scripts off |
| `rtf` | works | rtf as a page, scripts off |
| `epub` | works | epub as a page, scripts off |

**Text and code**

| ext | status | why |
| --- | --- | --- |
| `txt` | works | text view |
| `md` | works | text view |
| `markdown` | works | text view |
| `log` | works | text view |
| `csv` | works | text view |
| `tsv` | works | text view |
| `json` | works | text view |
| `jsonl` | works | text view |
| `xml` | works | text view |
| `yaml` | works | text view |
| `yml` | works | text view |
| `toml` | works | text view |
| `ini` | works | text view |
| `cfg` | works | text view |
| `conf` | works | text view |
| `env` | works | text view |
| `plist` | works | text view |
| `rs` | works | text view |
| `swift` | works | text view |
| `py` | works | text view |
| `js` | works | text view |
| `mjs` | works | text view |
| `cjs` | works | text view |
| `ts` | works | text view |
| `tsx` | works | text view |
| `jsx` | works | text view |
| `css` | works | text view |
| `scss` | works | text view |
| `java` | works | text view |
| `kt` | works | text view |
| `c` | works | text view |
| `h` | works | text view |
| `cpp` | works | text view |
| `hpp` | works | text view |
| `cc` | works | text view |
| `cs` | works | text view |
| `go` | works | text view |
| `rb` | works | text view |
| `php` | works | text view |
| `pl` | works | text view |
| `lua` | works | text view |
| `r` | works | text view |
| `dart` | works | text view |
| `zig` | works | text view |
| `sh` | works | text view |
| `bash` | works | text view |
| `zsh` | works | text view |
| `ps1` | works | text view |
| `bat` | works | text view |
| `cmd` | works | text view |
| `sql` | works | text view |
| `diff` | works | text view |
| `patch` | works | text view |
| `lock` | works | text view |
| `gitignore` | works | text view |
| `Dockerfile` | works | text view |
| `Makefile` | works | text view |

**3D**

| ext | status | why |
| --- | --- | --- |
| `blend` | not supported | no sample here (making one needs the app that writes it) |
| `fbx` | not supported | no sample here (making one needs the app that writes it) |
| `gltf` | works | 3d view (4 triangles gltf) |
| `glb` | not supported | no sample here (making one needs the app that writes it) |
| `dae` | not supported | no sample here (making one needs the app that writes it) |
| `3mf` | works | 3d view (4 triangles 3mf) |
| `3ds` | not supported | no sample here (making one needs the app that writes it) |
| `x3d` | not supported | no sample here (making one needs the app that writes it) |
| `wrl` | not supported | no sample here (making one needs the app that writes it) |
| `bvh` | not supported | no sample here (making one needs the app that writes it) |
| `abc` | not supported | no sample here (making one needs the app that writes it) |
| `usd` | not supported | no sample here (making one needs the app that writes it) |
| `usda` | not supported | no sample here (making one needs the app that writes it) |
| `usdc` | not supported | no sample here (making one needs the app that writes it) |
| `ply` | works | 3d view (4 triangles ply) |
| `off` | works | 3d view (4 triangles off) |
| `obj` | works | 3d view (4 triangles obj) |
| `stl` | works | 3d view (4 triangles stl) |
| `usdz` | not supported | no sample here (making one needs the app that writes it) |

**2D art and renders**

| ext | status | why |
| --- | --- | --- |
| `xcf` | not supported | no sample here (making one needs the app that writes it) |
| `kra` | not supported | no sample here (making one needs the app that writes it) |
| `ora` | not supported | no sample here (making one needs the app that writes it) |
| `aseprite` | not supported | no sample here (making one needs the app that writes it) |
| `ase` | not supported | no sample here (making one needs the app that writes it) |
| `clip` | not supported | no sample here (making one needs the app that writes it) |
| `procreate` | not supported | no sample here (making one needs the app that writes it) |
| `sketch` | not supported | no sample here (making one needs the app that writes it) |
| `psb` | not supported | no sample here (making one needs the app that writes it) |
| `ai` | not supported | no sample here (making one needs the app that writes it) |
| `svgz` | not supported | no sample here (making one needs the app that writes it) |
| `dpx` | works | image view (dpx via pry) |
| `cin` | not supported | no sample here (making one needs the app that writes it) |
| `sgi` | works | image view (sgi via pry) |

**Animation**

| ext | status | why |
| --- | --- | --- |
| `lottie` | works | lottie, light player (no expressions) |

**Fallback**

| ext | status | why |
| --- | --- | --- |
| `unknownbin` | works | hex view |
<!-- formats:end -->

## Build

You need Rust (stable) and Windows 10 or 11.

```powershell
cd windows
./scripts/fetch-deps.ps1        # libmpv-2.dll, ffmpeg.exe, ffprobe.exe -> vendor/ (not in git)
cargo test
cargo build --release
./target/release/pry.exe some-file.mkv
```

Dev builds find the binaries in `vendor/`. Release builds look next to `pry.exe`, then on `PATH`.

Format check:

```powershell
./scripts/make-samples.ps1
./scripts/check-formats.ps1 -UpdateReadme
```

Third-party code and licenses: [THIRD_PARTY.md](THIRD_PARTY.md).
