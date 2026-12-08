<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Third-party notices

pry's own code is MIT (see `LICENSE`). The name "pry" is not covered by that license (see `TRADEMARK.md`). This file lists every piece of other people's software that pry uses, its license, and whether a release can ship it as it is today.

No third-party binaries are in git. The build scripts download them (`windows/scripts/fetch-deps.ps1`, `macos/scripts/fetch-deps.sh`), and they would only ever be attached to a GitHub release. Per-platform details: [`windows/THIRD_PARTY.md`](windows/THIRD_PARTY.md), [`macos/THIRD_PARTY.md`](macos/THIRD_PARTY.md).

## Release status

| Component | Platform | License | Can ship? | What's needed |
| --- | --- | --- | --- | --- |
| `libmpv-2.dll` (mpv `-Dgpl=false`, built by `windows/deps/build.sh`) | Windows | LGPL-3.0-or-later (LGPL mpv + the LGPL-3.0 ffmpeg linked in) | **yes** | ship `MPV-LICENSE.txt`, `MPV-COPYRIGHT.txt` and the LGPL/GPL-3.0 texts, and link the `deps-win64-*` release and `build.sh` as the source |
| `ffmpeg.exe`, `ffprobe.exe` (built by `windows/deps/build.sh`, no OpenH264) | Windows | LGPL-3.0-or-later | **yes** | ship `FFMPEG-LICENSE.txt` and link the exact source (commit in the zip's `BUILDINFO.txt`) |
| WebView2 loader (`WebView2LoaderStatic.lib`, SDK 1.0.3800.47) | Windows | BSD-3-Clause style (Microsoft) | **yes** | ship [`windows/licenses/WebView2-SDK-LICENSE.txt`](windows/licenses/WebView2-SDK-LICENSE.txt); don't use Microsoft's name to promote pry |
| Rust crates in `pry.exe` (249) | Windows | permissive (MIT, Apache-2.0, BSD, ISC, Zlib, Unlicense, Unicode-3.0, CC0, bzip2-1.0.6) | **yes** | ship `THIRD-PARTY-LICENSES.txt` from `windows/scripts/third-party-licenses.py` |
| lottie-web `lottie_light.min.js` 5.12.2 | Windows | MIT | **yes** | `LOTTIE-LICENSE.txt` (fetched next to it) |
| Windows `tar.exe` (bsdtar), Windows.Data.Pdf, WIC, Media Foundation, WebView2 Runtime | Windows | part of Windows | n/a | pry uses the user's copy and ships none of them |
| unrar | both | non-free (forbids recreating RAR compression) | n/a | **not used.** RAR is read through Windows' bsdtar (libarchive's own RAR reader, BSD-2-Clause), extract only |
| VLCKit 3.7.3 (built by `macos/deps/build-vlckit.sh`, no stream output, no `dmxmus`) | macOS | LGPL-2.1-or-later | **yes** | ship `VLCKit-LGPL-2.1.txt` and `VLCKit-BUILDINFO.txt` (already in `bundle.sh`), and link the `deps-macos-*` release and `build-vlckit.sh` as the source |
| FFmpeg 9.1 (built from source) | macOS | LGPL-2.1-or-later | **yes** | ship `COPYING.LGPLv2.1` (already in `bundle.sh`) and a link to the exact source tarball |

## Decisions written down

- **`self_cell`** is offered as "Apache-2.0 OR GPL-2.0-only". pry uses it under Apache-2.0.
- **`libbz2-rs-sys`** is under the bzip2-1.0.6 license (BSD-like). Its text is in the crate licence file.
- **H.264.** pry encodes H.264 only with Windows' own Media Foundation encoder (`h264_mf`), never OpenH264, so a pry ffmpeg doesn't need OpenH264 at all. `make-samples.ps1` no longer uses it either. Removing it from the ffmpeg build takes away the one encoder whose patent cover (Cisco's) only applies to Cisco's own binaries. It doesn't make H.264 patent-free: ffmpeg's and mpv's built-in H.264 decoders are still in the binaries, as in every open-source player. That part is a patent question, not a license one, and isn't settled here.
- **LGPL binaries** (ffmpeg, libmpv, VLCKit) are loaded at runtime or run as separate programs, so a user can swap in their own build. A release must include the LGPL text (LGPL-3.0 also needs the GPL-3.0 text it builds on) and a link to the exact source of that build. `fetch-deps.ps1` writes the download URLs to `vendor/SOURCES.txt` for this.

## Checking before a release

Windows, from `windows/`:

```powershell
./scripts/fetch-deps.ps1              # the pinned LGPL libmpv and ffmpeg from the deps-win64-* release
./scripts/check-licenses.ps1            # must pass: LGPL libmpv, no gpl/nonfree/openh264 ffmpeg
python scripts/third-party-licenses.py  # writes vendor/THIRD-PARTY-LICENSES.txt, fails on a non-permissive crate
```

CI runs both checks on every Windows build, and either one failing fails the build. The Windows binaries come from `windows/deps/build.sh` (workflow `deps.yml`), published as a `deps-win64-*` prerelease on this repo; that prerelease is build input, not a pry release.

macOS: `macos/scripts/fetch-deps.sh` downloads VLCKit from the `deps-macos-*` prerelease (checksum pinned) and builds ffmpeg as LGPL. The VLCKit build itself (`macos/deps/build-vlckit.sh`, workflow `deps-macos.yml`) fails if a GPL module is left in, and its CI step builds pry's media library against the result.

The release zip then carries: `LICENSE`, `TRADEMARK.md`, this file, `THIRD-PARTY-LICENSES.txt`, `WebView2-SDK-LICENSE.txt`, `FFMPEG-LICENSE.txt` plus the LGPL/GPL texts, `LOTTIE-LICENSE.txt`, `MPV-LICENSE.txt`, `MPV-COPYRIGHT.txt`, and `SOURCES.txt`.

This is a working record for the project, not legal advice.
