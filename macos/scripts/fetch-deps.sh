#!/bin/sh
# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Fetches third-party binaries into macos/Vendor (git-ignored, never committed):
#   - VLCKit: official VideoLAN binary package, LGPL-2.1+
#   - ffmpeg + ffprobe: built from the official source tarball as an LGPL build
#     (no --enable-gpl, no --enable-nonfree, no external libraries)
# Pinned versions and checksums. See macos/THIRD_PARTY.md.
set -eu

VLCKIT_URL="https://download.videolan.org/pub/cocoapods/prod/VLCKit-3.7.3-319ed2c0-79128878.tar.xz"
VLCKIT_SHA="019afdae4e2e2d0f3ac325fac8f7ba0af25dca70b9d157df7d60db88e0be8e5d"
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

if [ ! -d "$V/VLCKit.xcframework" ]; then
  fetch "$VLCKIT_URL" "$VLCKIT_SHA" "$DL/vlckit.tar.xz"
  rm -rf "$DL/vlckit" && mkdir -p "$DL/vlckit"
  tar -xf "$DL/vlckit.tar.xz" -C "$DL/vlckit"
  mv "$DL/vlckit/VLCKit - binary package/VLCKit.xcframework" "$V/"
  cp "$DL/vlckit/VLCKit - binary package/COPYING.txt" "$V/VLCKit-COPYING.txt"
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
