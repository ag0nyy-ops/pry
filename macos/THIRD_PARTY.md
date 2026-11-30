# Third-party components

pry's own code is MIT (see [`../LICENSE`](../LICENSE)). The macOS app uses the components below. **None of their binaries are in this git repository.** `scripts/fetch-deps.sh` downloads or builds them, with pinned versions and checksums. They are attached only to GitHub releases, with their license texts in `pry.app/Contents/Resources/licenses/`.

pry links them dynamically or runs them as separate programs, so you can swap in your own build.

## VLCKit 3.7.3 (media playback)

- License: LGPL-2.1-or-later ([COPYING](https://code.videolan.org/videolan/VLCKit/-/blob/3.x/COPYING))
- Binary: official VideoLAN package `VLCKit-3.7.3-319ed2c0-79128878.tar.xz` from https://download.videolan.org/pub/cocoapods/prod/ (sha256 `019afdae4e2e2d0f3ac325fac8f7ba0af25dca70b9d157df7d60db88e0be8e5d`). macOS slice: arm64 + x86_64.
- Source: https://code.videolan.org/videolan/VLCKit (branch `3.x`) and https://code.videolan.org/videolan/vlc (3.0.x). The libvlc build inside the package includes FFmpeg 4.4.5 (LGPL).
- Linked dynamically from `libPryMedia.dylib`. That library is loaded only when a media file is opened.

**License flag:** VideoLAN builds this binary with the GPL-only decoders turned off (`--disable-a52 --disable-faad --disable-mad --disable-dvdnav --disable-dvdread --disable-goom ...`). Some GPL-licensed modules are still compiled in:

- the stream output and transcode modules (`stream_out_*`). VideoLAN's own notes say these "stay under GPL".
- the `dmxmus` demuxer, which carries a "GPL version 2 or later" notice.

pry never calls stream output or transcoding, but those modules ship inside the binary. A release that bundles this VLCKit binary is therefore a combined work under the GPL. pry's MIT code is GPL-compatible, so the source stays MIT, but the **release binary** would carry GPL terms. No release has been published yet. The way out is a VLCKit build without those modules (`--disable-sout` and no `dmxmus`), built in CI. **Still open, and it blocks a macOS release.** See [`../THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md) for the summary of both platforms.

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
