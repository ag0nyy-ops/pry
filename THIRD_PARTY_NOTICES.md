<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Third-party notices

pry's own code is MIT (see `LICENSE`). The name "pry" is not covered by that license (see `TRADEMARK.md`). This file lists every piece of other people's software that pry uses, its license, and whether a release can ship it as it is today.

No third-party binaries are in git. The build scripts download them (`windows/scripts/fetch-deps.ps1`, `macos/scripts/fetch-deps.sh`), and they would only ever be attached to a GitHub release. Per-platform details: [`windows/THIRD_PARTY.md`](windows/THIRD_PARTY.md), [`macos/THIRD_PARTY.md`](macos/THIRD_PARTY.md).

## Release status

| Component | Platform | License | Can ship? | What's needed |
| --- | --- | --- | --- | --- |
| `libmpv-2.dll` (shinchiro build) | Windows | GPL-2.0-or-later | **no** | an LGPL libmpv (mpv `-Dgpl=false`, against an LGPL ffmpeg). Pass it to `fetch-deps.ps1 -MpvUrl`. `check-licenses.ps1` fails until it is LGPL |
| `ffmpeg.exe`, `ffprobe.exe` (BtbN lgpl) | Windows | LGPL-3.0-or-later | **not yet** | the license is fine; the build has OpenH264 compiled in. Use an ffmpeg built without `--enable-libopenh264` (`fetch-deps.ps1 -FfmpegUrl`, pinned with `-FfmpegSha256`) |
| WebView2 loader (`WebView2LoaderStatic.lib`, SDK 1.0.3800.47) | Windows | BSD-3-Clause style (Microsoft) | **yes** | ship [`windows/licenses/WebView2-SDK-LICENSE.txt`](windows/licenses/WebView2-SDK-LICENSE.txt); don't use Microsoft's name to promote pry |
| Rust crates in `pry.exe` (249) | Windows | permissive (MIT, Apache-2.0, BSD, ISC, Zlib, Unlicense, Unicode-3.0, CC0, bzip2-1.0.6) | **yes** | ship `THIRD-PARTY-LICENSES.txt` from `windows/scripts/third-party-licenses.py` |
| lottie-web `lottie_light.min.js` 5.12.2 | Windows | MIT | **yes** | `LOTTIE-LICENSE.txt` (fetched next to it) |
| Windows `tar.exe` (bsdtar), Windows.Data.Pdf, WIC, Media Foundation, WebView2 Runtime | Windows | part of Windows | n/a | pry uses the user's copy and ships none of them |
| unrar | both | non-free (forbids recreating RAR compression) | n/a | **not used.** RAR is read through Windows' bsdtar (libarchive's own RAR reader, BSD-2-Clause), extract only |
| VLCKit 3.7.3 | macOS | LGPL-2.1-or-later, but the binary has GPL modules (`stream_out_*`, `dmxmus`) | **no** | a VLCKit build without stream output and `dmxmus`, or ship the Mac app under GPL terms with a source offer |
| FFmpeg 9.1 (built from source) | macOS | LGPL-2.1-or-later | **yes** | ship `COPYING.LGPLv2.1` (already in `bundle.sh`) and a link to the exact source tarball |

## Decisions written down

- **`self_cell`** is offered as "Apache-2.0 OR GPL-2.0-only". pry uses it under Apache-2.0.
- **`libbz2-rs-sys`** is under the bzip2-1.0.6 license (BSD-like). Its text is in the crate licence file.
- **H.264.** pry encodes H.264 only with Windows' own Media Foundation encoder (`h264_mf`), never OpenH264, so a pry ffmpeg doesn't need OpenH264 at all. `make-samples.ps1` no longer uses it either. Removing it from the ffmpeg build takes away the one encoder whose patent cover (Cisco's) only applies to Cisco's own binaries. It doesn't make H.264 patent-free: ffmpeg's and mpv's built-in H.264 decoders are still in the binaries, as in every open-source player. That part is a patent question, not a license one, and isn't settled here.
- **LGPL binaries** (ffmpeg, a future LGPL libmpv) are loaded at runtime or run as separate programs, so a user can swap in their own build. A release must include the LGPL text (LGPL-3.0 also needs the GPL-3.0 text it builds on) and a link to the exact source of that build. `fetch-deps.ps1` writes the download URLs to `vendor/SOURCES.txt` for this.

## Checking before a release

Windows, from `windows/`:

```powershell
./scripts/fetch-deps.ps1 -MpvUrl <lgpl libmpv> -MpvSha256 <hash> -FfmpegUrl <ffmpeg without openh264> -FfmpegSha256 <hash>
./scripts/check-licenses.ps1            # must pass: LGPL libmpv, no gpl/nonfree/openh264 ffmpeg
python scripts/third-party-licenses.py  # writes vendor/THIRD-PARTY-LICENSES.txt, fails on a non-permissive crate
```

CI runs both checks on every build: the licence check in warn-only mode (the dev binaries are still the GPL / OpenH264 ones), and the crate check for real.

The release zip then carries: `LICENSE`, `TRADEMARK.md`, this file, `THIRD-PARTY-LICENSES.txt`, `WebView2-SDK-LICENSE.txt`, `FFMPEG-LICENSE.txt` plus the LGPL/GPL texts, `LOTTIE-LICENSE.txt`, the libmpv license, and `SOURCES.txt`.

This is a working record for the project, not legal advice.
