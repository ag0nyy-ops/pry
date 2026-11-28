<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# pry for Windows

A black window that opens basically any file, as fast as it can. This folder is the Windows app, written in Rust. Status: **v0.3**: media playback, an audio waveform, a converter for audio and video, saved web pages (html, svg, mht) shown with scripts off and no network, and a text/hex fallback for everything else.

## Use it

```
pry.exe [file]
pry.exe --register      add pry to "Open with" for your user (your default apps stay as they are)
pry.exe --unregister    remove it again
pry.exe --bench file    print timings as JSON, then exit
pry.exe --convert file mp3    convert next to the file (never overwrites), then exit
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
| Ctrl+H | switch between text and hex view |
| Ctrl+E or `convert` | converter: audio and video to mp4, webm, mp3, m4a, opus, flac or wav, saved next to the file |
| F11, double-click video | full screen (Esc leaves) |
| Ctrl+W, close button | close (to the tray when resident) |
| Ctrl+Q | quit |
| Wheel, PgUp/PgDn, Home/End, arrows | scroll text and hex |

Click or drag on the waveform to seek.

## How it works

- **Type detection** reads the first 64 KB and checks magic bytes first, extension second, so a file with the wrong extension still opens. `.ts` is a video if it has MPEG-TS sync bytes and TypeScript if it's text.
- **Media** plays through libmpv, loaded with `LoadLibrary` only when a media file shows up, so text files never pay for the 116 MB dll. When pry starts with a media file, mpv starts on a worker thread from `main`, in parallel with the window, and audio begins before the window is even visible. Until the window exists, video decodes into mpv's null output. Once the window is visible, pry hands mpv a disabled child window and swaps the output, so video appears there. Because the child is disabled, clicks, the wheel and drops on the video still reach pry. Compiled GPU shaders are cached in `%LOCALAPPDATA%\pry\mpv-shaders` (first frame ~820 ms → ~510 ms).
- **Waveform**: playback starts first. Then a bundled `ffmpeg` process (started with an argument array, never a shell string) decodes 8 kHz mono, and pry keeps one min/max pair per 32 ms, merged down to about one pair per pixel when drawing. Peaks show up as they decode and are cached in `%LOCALAPPDATA%\pry\peaks`, keyed by path, size and modification time.
- **Pages** (html, htm, xhtml, svg, mht, mhtml) render in WebView2, which starts only when a page opens and only once the window is visible. JavaScript is off, every response carries a Content-Security-Policy that allows only pry's own `http://pry.localhost` origin, and that origin is answered by pry from the page's folder, so nothing is ever fetched from the network. Links out of the file aren't followed. MHTML archives are parsed by pry and served part by part. Spec: [docs/html-viewer.md](../docs/html-viewer.md).
- **Images** decode through Windows Imaging Component first (the OS's own codecs, plus HEIC, AVIF and RAW where those extensions are installed), then the `image` crate for tga, hdr, exr, qoi and netpbm. EXIF orientation is applied, and huge images are scaled to 8192 px / 40 MP while decoding. Spec: [docs/image-viewer.md](../docs/image-viewer.md).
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
| `ogg` | works | plays, waveform; audio in 113 ms |
| `oga` | works | plays, waveform; audio in 100 ms |
| `opus` | works | plays, waveform; audio in 97 ms |
| `spx` | not supported | no sample: the bundled ffmpeg can't write one |
| `mka` | works | plays, waveform; audio in 106 ms |
| `weba` | works | plays, waveform; audio in 95 ms |
| `wma` | works | plays, waveform; audio in 102 ms |
| `ape` | not supported | no sample: the bundled ffmpeg can't write one |
| `wv` | works | plays, waveform; audio in 83 ms |
| `tta` | works | plays, waveform; audio in 102 ms |
| `tak` | not supported | no sample: the bundled ffmpeg can't write one |
| `mpc` | not supported | no sample: the bundled ffmpeg can't write one |
| `ac3` | works | plays, waveform; audio in 90 ms |
| `eac3` | works | plays, waveform; audio in 90 ms |
| `dts` | works | plays, waveform; audio in 93 ms |
| `dtshd` | not supported | no sample: the bundled ffmpeg can't write one |
| `amr` | works | plays, waveform; audio in 90 ms |
| `ra` | works | plays, waveform; audio in 95 ms |
| `dsf` | not supported | no sample: the bundled ffmpeg can't write one |
| `dff` | not supported | no sample: the bundled ffmpeg can't write one |
| `shn` | not supported | no sample: the bundled ffmpeg can't write one |
| `voc` | works | plays, waveform; audio in 91 ms |
| `mod` | not supported | no sample: the bundled ffmpeg can't write one |
| `xm` | not supported | no sample: the bundled ffmpeg can't write one |
| `s3m` | not supported | no sample: the bundled ffmpeg can't write one |
| `it` | not supported | no sample: the bundled ffmpeg can't write one |
| `mp3` | works | plays, waveform; audio in 108 ms |
| `wav` | works | plays, waveform; audio in 159 ms |
| `flac` | works | plays, waveform; audio in 124 ms |
| `aac` | works | plays, waveform; audio in 94 ms |
| `m4a` | works | plays, waveform; audio in 92 ms |
| `m4b` | works | plays, waveform; audio in 86 ms |
| `aif` | works | plays, waveform; audio in 98 ms |
| `aiff` | works | plays, waveform; audio in 88 ms |
| `caf` | works | plays, waveform; audio in 98 ms |
| `au` | works | plays, waveform; audio in 83 ms |
| `mid` | fallback only | hex view: can't play this file: unrecognized file format |
| `midi` | fallback only | hex view: can't play this file: unrecognized file format |

**Video**

| ext | status | why |
| --- | --- | --- |
| `mkv` | works | plays; first frame in 792 ms |
| `mk3d` | works | plays; first frame in 640 ms |
| `webm` | works | plays; first frame in 649 ms |
| `avi` | works | plays; first frame in 663 ms |
| `flv` | works | plays; first frame in 606 ms |
| `f4v` | works | plays; first frame in 682 ms |
| `wmv` | works | plays; first frame in 823 ms |
| `asf` | works | plays; first frame in 712 ms |
| `ogv` | works | plays; first frame in 690 ms |
| `ogm` | not supported | no sample: the bundled ffmpeg can't write one |
| `vob` | works | plays; first frame in 632 ms |
| `mpg` | works | plays; first frame in 653 ms |
| `mpeg` | works | plays; first frame in 822 ms |
| `m2v` | works | plays; first frame in 756 ms |
| `m2ts` | works | plays; first frame in 850 ms |
| `mts` | works | plays; first frame in 709 ms |
| `ts` | works | plays; first frame in 631 ms |
| `rm` | works | plays; first frame in 554 ms |
| `rmvb` | works | plays; first frame in 581 ms |
| `divx` | works | plays; first frame in 667 ms |
| `mxf` | works | plays; first frame in 672 ms |
| `nut` | works | plays; first frame in 671 ms |
| `ivf` | works | plays; first frame in 691 ms |
| `y4m` | works | plays; first frame in 691 ms |
| `dv` | works | plays; first frame in 567 ms |
| `wtv` | works | plays; first frame in 622 ms |
| `nsv` | not supported | no sample: the bundled ffmpeg can't write one |
| `amv` | not supported | no sample: the bundled ffmpeg can't write one |
| `mp4` | works | plays; first frame in 622 ms |
| `m4v` | works | plays; first frame in 548 ms |
| `mov` | works | plays; first frame in 557 ms |
| `3gp` | works | plays; first frame in 623 ms |
| `3g2` | works | plays; first frame in 587 ms |

**Subtitles**

| ext | status | why |
| --- | --- | --- |
| `srt` | works | text view |
| `ass` | works | text view |
| `ssa` | works | text view |
| `vtt` | works | text view |
| `sub` | not supported | no sample: the bundled ffmpeg can't write one |
| `idx` | not supported | no sample: the bundled ffmpeg can't write one |

**Web**

| ext | status | why |
| --- | --- | --- |
| `html` | works | page view, scripts off; page ready at 964 ms |
| `htm` | works | page view, scripts off; page ready at 1141 ms |
| `xhtml` | works | page view, scripts off; page ready at 1052 ms |
| `svg` | works | page view, scripts off; page ready at 1017 ms |
| `mhtml` | works | page view, scripts off; page ready at 1075 ms |
| `mht` | works | page view, scripts off; page ready at 1064 ms |

**Images**

| ext | status | why |
| --- | --- | --- |
| `png` | works | image view (png via Windows Imaging Component) |
| `apng` | works | image view (png via Windows Imaging Component) |
| `jpg` | works | image view (jpeg via Windows Imaging Component) |
| `jpeg` | not supported | no sample: the bundled ffmpeg can't write one |
| `jfif` | not supported | no sample: the bundled ffmpeg can't write one |
| `gif` | works | image view (gif via Windows Imaging Component) |
| `bmp` | works | image view (bmp via Windows Imaging Component) |
| `dib` | not supported | no sample: the bundled ffmpeg can't write one |
| `tif` | not supported | no sample: the bundled ffmpeg can't write one |
| `tiff` | fallback only | hex view: tiff image, shown as hex: Windows can't decode it (The image is unrecognized.); The encoder or decoder for Tiff does not support the color type `Unknown(24)`. |
| `webp` | works | image view (webp via Windows Imaging Component) |
| `ico` | not supported | no sample: the bundled ffmpeg can't write one |
| `cur` | not supported | no sample: the bundled ffmpeg can't write one |
| `tga` | works | image view (targa via image crate) |
| `dds` | not supported | no sample: the bundled ffmpeg can't write one |
| `hdr` | works | image view (radiance hdr via image crate) |
| `exr` | works | image view (exr via image crate) |
| `qoi` | works | image view (qoi via image crate) |
| `pbm` | works | image view (netpbm via image crate) |
| `pgm` | works | image view (netpbm via image crate) |
| `ppm` | works | image view (netpbm via image crate) |
| `pnm` | not supported | no sample: the bundled ffmpeg can't write one |
| `ff` | not supported | no sample: the bundled ffmpeg can't write one |

**Images (extra libraries)**

| ext | status | why |
| --- | --- | --- |
| `avif` | works | image view (avif via Windows Imaging Component) |
| `heic` | not supported | no sample: the bundled ffmpeg can't write one |
| `heif` | not supported | no sample: the bundled ffmpeg can't write one |
| `jxl` | fallback only | hex view: jpeg xl, shown as hex: Windows can't decode it (The component initialization has failed.); The file extension `."jxl"` was not recognized as an image format. |
| `psd` | not supported | no sample: the bundled ffmpeg can't write one |
| `dng` | not supported | no sample: the bundled ffmpeg can't write one |
| `cr2` | not supported | no sample: the bundled ffmpeg can't write one |
| `cr3` | not supported | no sample: the bundled ffmpeg can't write one |
| `nef` | not supported | no sample: the bundled ffmpeg can't write one |
| `arw` | not supported | no sample: the bundled ffmpeg can't write one |
| `raf` | not supported | no sample: the bundled ffmpeg can't write one |
| `orf` | not supported | no sample: the bundled ffmpeg can't write one |
| `rw2` | not supported | no sample: the bundled ffmpeg can't write one |

**Archives**

| ext | status | why |
| --- | --- | --- |
| `zip` | fallback only | hex view: zip, shown as hex. This version doesn't preview it yet. |
| `tar` | fallback only | hex view: tar, shown as hex. This version doesn't preview it yet. |
| `gz` | fallback only | hex view: gzip, shown as hex. This version doesn't preview it yet. |
| `tgz` | fallback only | hex view: gzip, shown as hex. This version doesn't preview it yet. |
| `bz2` | fallback only | hex view: bzip2, shown as hex. This version doesn't preview it yet. |
| `tbz2` | fallback only | hex view: bzip2, shown as hex. This version doesn't preview it yet. |
| `xz` | fallback only | hex view: xz, shown as hex. This version doesn't preview it yet. |
| `txz` | fallback only | hex view: xz, shown as hex. This version doesn't preview it yet. |
| `zst` | fallback only | hex view: zstd, shown as hex. This version doesn't preview it yet. |
| `tzst` | fallback only | hex view: zstd, shown as hex. This version doesn't preview it yet. |
| `7z` | fallback only | hex view: 7z, shown as hex. This version doesn't preview it yet. |
| `rar` | not supported | no sample yet; viewer planned for v0.4 |
| `cab` | not supported | no sample yet; viewer planned for v0.4 |
| `iso` | not supported | no sample yet; viewer planned for v0.4 |
| `jar` | fallback only | hex view: zip, shown as hex. This version doesn't preview it yet. |
| `apk` | fallback only | hex view: zip, shown as hex. This version doesn't preview it yet. |
| `ipa` | fallback only | hex view: zip, shown as hex. This version doesn't preview it yet. |
| `cbz` | fallback only | hex view: zip, shown as hex. This version doesn't preview it yet. |
| `cbr` | not supported | no sample yet; viewer planned for v0.4 |
| `cb7` | not supported | no sample yet; viewer planned for v0.4 |

**Documents**

| ext | status | why |
| --- | --- | --- |
| `pdf` | not supported | no sample yet; viewer planned for v0.5 |
| `doc` | not supported | no sample yet; viewer planned for v0.5 |
| `docx` | not supported | no sample yet; viewer planned for v0.5 |
| `xls` | not supported | no sample yet; viewer planned for v0.5 |
| `xlsx` | not supported | no sample yet; viewer planned for v0.5 |
| `ppt` | not supported | no sample yet; viewer planned for v0.5 |
| `pptx` | not supported | no sample yet; viewer planned for v0.5 |
| `odt` | not supported | no sample yet; viewer planned for v0.5 |
| `ods` | not supported | no sample yet; viewer planned for v0.5 |
| `odp` | not supported | no sample yet; viewer planned for v0.5 |
| `rtf` | not supported | no sample yet; viewer planned for v0.5 |
| `epub` | not supported | no sample yet; viewer planned for v0.5 |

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
| `blend` | not supported | no sample yet; viewer planned for v0.6 |
| `fbx` | not supported | no sample yet; viewer planned for v0.6 |
| `gltf` | not supported | no sample yet; viewer planned for v0.6 |
| `glb` | not supported | no sample yet; viewer planned for v0.6 |
| `dae` | not supported | no sample yet; viewer planned for v0.6 |
| `3mf` | not supported | no sample yet; viewer planned for v0.6 |
| `3ds` | not supported | no sample yet; viewer planned for v0.6 |
| `x3d` | not supported | no sample yet; viewer planned for v0.6 |
| `wrl` | not supported | no sample yet; viewer planned for v0.6 |
| `bvh` | not supported | no sample yet; viewer planned for v0.6 |
| `abc` | not supported | no sample yet; viewer planned for v0.6 |
| `usd` | not supported | no sample yet; viewer planned for v0.6 |
| `usda` | not supported | no sample yet; viewer planned for v0.6 |
| `usdc` | not supported | no sample yet; viewer planned for v0.6 |
| `ply` | not supported | no sample yet; viewer planned for v0.6 |
| `off` | not supported | no sample yet; viewer planned for v0.6 |
| `obj` | not supported | no sample yet; viewer planned for v0.6 |
| `stl` | not supported | no sample yet; viewer planned for v0.6 |
| `usdz` | not supported | no sample yet; viewer planned for v0.6 |

**2D art and renders**

| ext | status | why |
| --- | --- | --- |
| `xcf` | not supported | no sample yet; viewer planned for v0.6 |
| `kra` | not supported | no sample yet; viewer planned for v0.6 |
| `ora` | not supported | no sample yet; viewer planned for v0.6 |
| `aseprite` | not supported | no sample yet; viewer planned for v0.6 |
| `ase` | not supported | no sample yet; viewer planned for v0.6 |
| `clip` | not supported | no sample yet; viewer planned for v0.6 |
| `procreate` | not supported | no sample yet; viewer planned for v0.6 |
| `sketch` | not supported | no sample yet; viewer planned for v0.6 |
| `psb` | not supported | no sample yet; viewer planned for v0.6 |
| `ai` | not supported | no sample yet; viewer planned for v0.6 |
| `svgz` | not supported | no sample yet; viewer planned for v0.6 |
| `dpx` | fallback only | hex view: viewer planned for v0.6 |
| `cin` | not supported | no sample yet; viewer planned for v0.6 |
| `sgi` | fallback only | hex view: viewer planned for v0.6 |

**Animation**

| ext | status | why |
| --- | --- | --- |
| `lottie` | not supported | no sample yet; viewer planned for v0.6 |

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
