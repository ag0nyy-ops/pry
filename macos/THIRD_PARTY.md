# Third-party components

pry's own code is MIT (see [`../LICENSE`](../LICENSE)). The macOS app uses the components below. **None of their binaries are in this git repository.** `scripts/fetch-deps.sh` downloads or builds them, with pinned versions and checksums. They are attached only to GitHub releases, with their license texts in `pry.app/Contents/Resources/licenses/`.

pry links them dynamically or runs them as separate programs, so you can swap in your own build.

## VLCKit 3.7.3 (media playback)

- License: LGPL-2.1-or-later ([COPYING](https://code.videolan.org/videolan/VLCKit/-/blob/3.x/COPYING))
- Binary: `VLCKit-lgpl-macos-arm64.zip` from the [`deps-macos-2026.12.07`](https://github.com/ag0nyy-ops/pry/releases/tag/deps-macos-2026.12.07) prerelease on this repo (sha256 `3f13f46a4f43edbfe6aef59dce8285101462d18639650681908c4f52a30c6d9e`), built by [`deps/build-vlckit.sh`](deps/build-vlckit.sh) in CI (workflow `deps-macos.yml`). macOS slice: arm64 only, so the Mac app needs Apple Silicon.
- Source: https://code.videolan.org/videolan/VLCKit (commit `319ed2c0`, the one VideoLAN's 3.7.3 package names) and https://code.videolan.org/videolan/vlc (3.0.x at `79128878`, plus VLCKit's own patches). The exact commits are in `BUILDINFO.txt` in the zip, shipped as `pry.app/Contents/Resources/licenses/VLCKit-BUILDINFO.txt`.
- Linked dynamically from `libPryMedia.dylib`. That library is loaded only when a media file is opened.

**Why pry builds its own:** VideoLAN's official package builds without the GPL-only decoders (`--disable-a52 --disable-faad --disable-mad --disable-dvdnav --disable-dvdread --disable-goom ...`), but still links in two kinds of GPL modules:

- the stream output and transcode modules (`stream_out_*`). VideoLAN's own notes say these "stay under GPL".
- the `dmxmus` demuxer, which carries a "GPL version 2 or later" notice.

pry never uses either, so `build-vlckit.sh` runs VideoLAN's own build with those modules added to the list its build script deletes before linking. It also drops the chromecast demux filter: that one is LGPL, but it only works with the chromecast stream output and VLC registers it under that module's name. The build fails if any of them is still on the generated static module list, still in the libvlc install, or has an entry point in the framework binary. The module list of each build is kept as `vlc-modules.txt` in the workflow's artifact. What's left is LGPL-2.1-or-later only, so this is **no longer a release blocker**. See [`../THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md) for the summary of both platforms.

## FFmpeg 9.1 (`ffmpeg`, `ffprobe`: waveform peaks now, the converter in v0.3)

- License: LGPL-2.1-or-later ([COPYING.LGPLv2.1](https://git.ffmpeg.org/gitweb/ffmpeg.git/blob/refs/heads/release/9.1:/COPYING.LGPLv2.1))
- Source: https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz (sha256 `1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433`)
- Built by `scripts/fetch-deps.sh` as an LGPL build: no `--enable-gpl`, no `--enable-nonfree`, no external libraries. The script refuses to continue if the result is a GPL or nonfree build. Configure line:
  `--prefix=/opt/pry-ffmpeg --disable-autodetect --disable-doc --disable-ffplay --disable-network --disable-debug --enable-zlib --enable-bzlib --enable-videotoolbox --enable-audiotoolbox`
- Links only system libraries (`libSystem`, `libz`, `libbz2`, Apple frameworks).
- Run as a separate process with an argument array, never through a shell. Shipped in `pry.app/Contents/Helpers/`.

## Not bundled

- `unrar`: not used. The macOS app has no archive support yet. When it does, RAR should go through libarchive (BSD-2-Clause, extract only), like the Windows build, never unrar.
- Test samples: `scripts/make-samples.sh` generates them locally. `scripts/fetch-samples.sh` downloads them from the public FFmpeg sample archive (https://samples.ffmpeg.org) at test time. They are never committed or shipped.
