<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Third-party software in pry for Windows

pry's own code is MIT (see `LICENSE` at the repo root). The name "pry" is not covered by that license (see `TRADEMARK.md`).

No third-party binaries are committed to git. `scripts/fetch-deps.ps1` downloads them at build time into `windows/vendor/` (ignored by git). They would only ever be attached to a GitHub release, never checked in.

## Runtime binaries

| Binary | Version checked | License | Source | How pry uses it |
| --- | --- | --- | --- | --- |
| `libmpv-2.dll` | mpv v0.42.0, built by `deps/build.sh` (release `deps-win64-2026.12.07`) | **LGPL-3.0-or-later** (mpv `-Dgpl=false`, so mpv itself is LGPL-2.1-or-later; it statically links the LGPL-3.0 ffmpeg below, which makes the dll as a whole LGPL-3.0) | https://github.com/mpv-player/mpv · build: [`deps/build.sh`](deps/build.sh) | loaded at runtime with `LoadLibrary`, only when a media file opens |
| `ffmpeg.exe`, `ffprobe.exe` | n9.1, built by `deps/build.sh` (same release) | **LGPL-3.0-or-later** (`--enable-version3`, no `--enable-gpl`, no `--enable-nonfree`, no OpenH264) | https://ffmpeg.org · build: [`deps/build.sh`](deps/build.sh) | separate process, argument array, never a shell string: waveform peaks, and the converter (v0.3) |

Both are built in GitHub Actions (`.github/workflows/deps.yml`) inside BtbN's `win64-lgpl` build image, pinned by digest, and published as the prerelease `deps-win64-2026.12.07` on this repo. That release is build input, not a pry release. `fetch-deps.ps1` pins both downloads:

```
1f38db96fb3dbb5fe1dc43a80b6e7890ba2488c57a259c6b38f333e9e798cc1e  libmpv-lgpl-win64.zip
6569f4e044939d58d0480ce9c4936940b000a99f5d462f9dfabc7f8233bc0054  ffmpeg-lgpl-win64.zip
```

Each zip carries a `BUILDINFO.txt` with the exact mpv and ffmpeg commits, the build image digest and the ffmpeg configure line. To rebuild, change `deps/TAG` (and `build.sh` if needed) on `main`; the workflow publishes the new prerelease, then update the tag and hashes in `fetch-deps.ps1`.

This libmpv is leaner than the shinchiro build pry used before: no Lua, JavaScript, libarchive, Blu-ray/DVD, rubberband or libavdevice. pry drives mpv through its API and needs none of those.

## Linked into pry.exe (HTML viewer, v0.2)

| Component | Version | License | Source | How pry uses it |
| --- | --- | --- | --- | --- |
| `wry` | 0.58 | Apache-2.0 OR MIT | https://github.com/tauri-apps/wry | hosts WebView2 in a child window |
| `webview2-com`, `webview2-com-sys` | 0.39 | MIT (the Rust bindings) | https://github.com/wravery/webview2-rs | WebView2 COM interfaces |
| `WebView2LoaderStatic.lib` | WebView2 SDK 1.0.3800.47, shipped inside `webview2-com-sys` 0.39.1 (matched by SHA-256 against the NuGet package) | BSD-3-Clause style, Microsoft (text in `licenses/WebView2-SDK-LICENSE.txt`) | Microsoft.Web.WebView2 NuGet package | statically linked; finds the system's WebView2 runtime |
| `image` (image viewer, v0.4) | 0.25 | MIT OR Apache-2.0 | https://github.com/image-rs/image | decodes tga, hdr, exr, qoi, netpbm (and fallbacks); encodes png, jpg, webp for the converter |
| `zip` | 9 | MIT | https://github.com/zip-rs/zip2 | reads and writes zip (incl. AES) |
| `sevenz-rust2` | 0.27 | Apache-2.0 | https://crates.io/crates/sevenz-rust2 | reads and writes 7z (incl. AES-256) |
| `tar`, `flate2`, `bzip2`, `lzma-rust2`, `ruzstd` | 0.4, 1, 0.6, 0.26, 0.9 | MIT OR Apache-2.0 / Apache-2.0 (lzma-rust2) / MIT (ruzstd) | crates.io | tar and gz/bz2/xz/zst streams, all pure Rust |
| Windows `tar.exe` (bsdtar, libarchive) | the user's, in System32 | part of Windows | preinstalled | separate process, argument array: lists and extracts rar, cab, iso. pry doesn't ship it |
| lottie-web `lottie_light.min.js` | 5.12.2, SHA-256 pinned in fetch-deps.ps1 | MIT (`LOTTIE-LICENSE.txt` shipped next to it) | https://github.com/airbnb/lottie-web | plays Lottie animations on pry's wrapper page; the light build has no expression support |
| `psd`, `asefile` | 0.3, 0.3 | MIT OR Apache-2.0 / MIT | crates.io | psd composites, aseprite frames |
| `gltf`, `tobj`, `stl_io` | 1.4, 4, 0.11 | MIT OR Apache-2.0 / MIT / MIT | crates.io | read gltf/glb, obj and stl models |
| `ropey` | 1.6 | MIT | https://crates.io/crates/ropey | the editor's text buffer |
| `tree-sitter` + grammars (rust, python, javascript, typescript, json, c, cpp, go, java, c-sharp, html, css, bash, toml-ng, yaml, ruby, lua) | 0.27 / 0.23–0.25 | MIT | https://tree-sitter.github.io | parsing for shading and syntax errors; the grammars are C, compiled into pry.exe |
| `quick-xml` | 0.42 | MIT | https://crates.io/crates/quick-xml | reads docx, pptx, odt, odp and epub XML |
| `calamine` | 0.38 | MIT | https://crates.io/crates/calamine | reads xlsx, xls and ods |
| `cfb` | 0.16 | MIT | https://crates.io/crates/cfb | opens legacy OLE files (doc, ppt) |
| Windows.Data.Pdf | the user's Windows | part of Windows | preinstalled | renders pdf pages to images. pry doesn't ship a PDF engine |
| `windows` | 0.62 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs | Windows Imaging Component bindings (the codecs themselves are the OS's) |
| Microsoft Edge WebView2 Runtime | the user's own (Evergreen, part of Windows 11) | Microsoft | preinstalled | renders pages; pry doesn't ship it |

### License notes (read before any release)

The summary for both platforms is in [`../THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md). `scripts/check-licenses.ps1` is the release gate for the binaries below.

- **WebView2 loader: cleared.** The `WebView2LoaderStatic.lib` inside `webview2-com-sys` 0.39.1 is byte-for-byte the one in the Microsoft.Web.WebView2 1.0.3800.47 NuGet package, whose `LICENSE.txt` is a BSD-3-Clause style license: redistribution in binary form is allowed if the notice travels with it, and Microsoft's name can't be used to promote pry. The text is in `licenses/WebView2-SDK-LICENSE.txt`; put it in the release zip. If `webview2-com-sys` is updated, re-check which SDK it carries.

- **libmpv: cleared.** The dll is mpv built with `-Dgpl=false` (`deps/build.sh`), linked against the LGPL ffmpeg below and nothing GPL. Because that ffmpeg is LGPL-3.0, the dll is distributed under LGPL-3.0-or-later. It's loaded at runtime, so a user can drop in their own build. A release ships `MPV-LICENSE.txt` and `MPV-COPYRIGHT.txt` (fetched next to it) and links to the deps release and `deps/build.sh` as the source. `scripts/check-licenses.ps1` still fails on a GPL libmpv (it reads mpv's embedded configuration for `gpl=false`).
- **ffmpeg is LGPL-3.0 here**, not LGPL-2.1, because the build enables opencore-amr (Apache-2.0), which forces version 3. pry runs it as a separate program, which is the simplest way to stay clear of linking questions. A release must include the LGPL text, link to the exact source, and note that users may swap the exe.
- **OpenH264: cleared, dropped.** `deps/build.sh` removes `--enable-libopenh264` from the configure line and refuses to build if it's still there. pry never needed it: the converter encodes H.264 with Windows' own Media Foundation encoder (`h264_mf`), and `make-samples.ps1` does too (falling back to MPEG-4 video when `h264_mf` isn't there). `check-licenses.ps1` fails on an ffmpeg that has it. ffmpeg's own H.264 *decoder* stays, as in every open-source player; that is a patent question, not a license one, and isn't settled by this.
- **unrar: not used, cleared.** Its license isn't open source (it forbids using the code to recreate the RAR compression algorithm). Since v0.4, RAR, cab and iso are read through Windows' own `tar.exe` (bsdtar, libarchive's own RAR reader, BSD-2-Clause), extract only. pry ships none of it. If unrar is ever added, it will be an optional, separately downloaded component, and flagged before any release.
- **MIDI**: the libmpv build has no software synth, so `.mid` plays nothing (see the README format table). Adding a soundfont means picking one with a license that allows redistribution.

## Rust crates

Compiled into `pry.exe`. All permissive: MIT, Apache-2.0, BSD, ISC, Zlib, Unlicense, Unicode-3.0. One crate (`self_cell`) is dual-licensed "Apache-2.0 OR GPL-2.0-only"; pry uses it under Apache-2.0. `libbz2-rs-sys` is under the bzip2-1.0.6 license (BSD-like). 249 crates in all. Collect their licence texts for a release, and fail on any crate outside the permissive list, with:

```powershell
python scripts/third-party-licenses.py   # -> vendor/THIRD-PARTY-LICENSES.txt
```

22 crates (egui and friends, some tree-sitter grammars, webview2-com, ...) publish no licence file of their own; for those the script uses the standard MIT or Apache-2.0 text from `licenses/` with the crate's authors as holders.

Direct dependencies:

| Crate | License | Source |
| --- | --- | --- |
| eframe / egui | MIT OR Apache-2.0 | https://github.com/emilk/egui |
| memmap2 | MIT OR Apache-2.0 | https://github.com/RazrFalcon/memmap2-rs |
| memchr | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| libloading | ISC | https://github.com/nagisa/rust_libloading |
| windows-sys | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| winreg | MIT | https://github.com/gentoo90/winreg-rs |
| raw-window-handle | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/raw-window-handle |

## Fonts

None bundled. pry uses Segoe UI and Consolas from `%WINDIR%\Fonts` at runtime.
