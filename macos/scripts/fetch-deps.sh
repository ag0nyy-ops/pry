#!/bin/sh
# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Fetches third-party binaries into macos/Vendor (git-ignored, never committed):
#   - VLCKit: VideoLAN's VLCKit 3.7.3 built without its GPL modules (stream
#     output, dmxmus) by macos/deps/build-vlckit.sh and published as a pry
#     prerelease, so it is LGPL-2.1+ only. Apple Silicon (arm64).
#   - ffmpeg + ffprobe: built from the official source tarball as an LGPL build
#     (no --enable-gpl, no --enable-nonfree, no external libraries)
# Pinned versions and checksums. See macos/THIRD_PARTY.md.
set -eu

DEPS_TAG="${DEPS_TAG:-deps-macos-2026.12.07}"
VLCKIT_URL="https://github.com/ag0nyy-ops/pry/releases/download/$DEPS_TAG/VLCKit-lgpl-macos-arm64.zip"
VLCKIT_SHA="3f13f46a4f43edbfe6aef59dce8285101462d18639650681908c4f52a30c6d9e"
FFMPEG_VER="9.1"
FFMPEG_URL="https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VER.tar.xz"
FFMPEG_SHA="1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433"

cd "$(dirname "$0")/.."
V="$PWD/Vendor"
DL="$V/.downloads"
mkdir -p "$DL"

fetch() { # url sha out
  if [ ! -f "$3" ] || ! echo "$2  $3" | shasum -a 256 -c - >/dev/null 2>&1; then
    curl -fsSL -o "$3.part" "$1"
    echo "$2  $3.part" | shasum -a 256 -c - >/dev/null || { echo "checksum mismatch: $1" >&2; rm -f "$3.part"; exit 1; }
    mv "$3.part" "$3"
  fi
}

# BUILDINFO names the build, so an older VLCKit in Vendor (such as VideoLAN's
# official package, which still has GPL modules) is replaced.
if ! grep -qs "$VLCKIT_SHA" "$V/VLCKit-BUILDINFO.txt"; then
  fetch "$VLCKIT_URL" "$VLCKIT_SHA" "$DL/vlckit.zip"
  rm -rf "$DL/vlckit" "$V/VLCKit.xcframework" && mkdir -p "$DL/vlckit"
  ditto -x -k "$DL/vlckit.zip" "$DL/vlckit"
  mv "$DL/vlckit/VLCKit.xcframework" "$V/"
  cp "$DL/vlckit/COPYING.txt" "$V/VLCKit-COPYING.txt"
  { cat "$DL/vlckit/BUILDINFO.txt"; echo "zip sha256: $VLCKIT_SHA"; } > "$V/VLCKit-BUILDINFO.txt"
  rm -rf "$DL/vlckit"
fi

if [ ! -x "$V/ffmpeg/bin/ffmpeg" ]; then
  fetch "$FFMPEG_URL" "$FFMPEG_SHA" "$DL/ffmpeg.tar.xz"
  rm -rf "$DL/ffmpeg-src" && mkdir -p "$DL/ffmpeg-src"
  tar -xf "$DL/ffmpeg.tar.xz" -C "$DL/ffmpeg-src" --strip-components 1
  # ponytail: host arch only; build twice and lipo when Intel releases matter.
  # Neutral prefix: the configure line is embedded in the binary.
  (cd "$DL/ffmpeg-src" && PKG_CONFIG_PATH= PKG_CONFIG_LIBDIR= ./configure \
    --prefix=/opt/pry-ffmpeg \
    --disable-autodetect --disable-doc --disable-ffplay --disable-network --disable-debug \
    --enable-zlib --enable-bzlib --enable-videotoolbox --enable-audiotoolbox \
    --extra-cflags="-mmacosx-version-min=14.0" --extra-ldflags="-mmacosx-version-min=14.0" \
    && make -j"$(sysctl -n hw.ncpu)")
  mkdir -p "$V/ffmpeg/bin"
  for b in ffmpeg ffprobe; do strip -o "$V/ffmpeg/bin/$b" "$DL/ffmpeg-src/$b"; done
  cp "$DL/ffmpeg-src/COPYING.LGPLv2.1" "$V/ffmpeg/COPYING.LGPLv2.1"
  rm -rf "$DL/ffmpeg-src"
  # Refuse to continue if this somehow became a GPL or nonfree build.
  if "$V/ffmpeg/bin/ffmpeg" -hide_banner -buildconf | grep -q -e '--enable-gpl' -e '--enable-nonfree'; then
    echo "ffmpeg build is not LGPL" >&2; exit 1
  fi
fi

echo "deps ready in $V"
