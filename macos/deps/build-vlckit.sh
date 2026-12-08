#!/bin/bash
# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Builds VLCKit for macOS without the modules that stay under the GPL, so the
# Mac app can ship it under the LGPL. Run on a macOS machine with Xcode
# (.github/workflows/deps-macos.yml does that). Output in $WORK/out:
#   VLCKit-lgpl-macos-arm64.zip  VLCKit.xcframework, COPYING.txt, BUILDINFO.txt
#   vlc-modules.txt              every module compiled into the framework
#
# VideoLAN's own VLCKit package already builds without the GPL decoders, but
# still compiles in the stream output modules (stream_out_*), which VideoLAN
# keeps under the GPL, and the dmxmus demuxer (GPL-2.0-or-later). pry never
# uses either. This is the same build as VideoLAN's, with those modules added
# to the list of modules VLCKit's build script deletes before linking.
set -euo pipefail

# VLCKit 3.7.3 as VideoLAN packaged it: VLCKit-3.7.3-319ed2c0-79128878.tar.xz
# names the VLCKit commit (319ed2c0) and the libvlc commit (79128878). The
# 3.7.3 git tag doesn't point at a commit, so the build checks out the commit.
VLCKIT_TAG="${VLCKIT_TAG:-3.7.3}"
VLCKIT_COMMIT="${VLCKIT_COMMIT:-319ed2c0}"
LIBVLC_COMMIT="${LIBVLC_COMMIT:-79128878}"
WORK="${WORK:-$PWD/work}"
OUT="$WORK/out"
# Matched the way VLCKit 3 matches its own list: any plugin file whose name
# contains the word, so stream_out_ covers every libstream_out_*_plugin.a.
# demux_chromecast is LGPL itself but only works with the chromecast stream
# output, and VLC names it stream_out_chromecast, so it goes too.
REMOVE=(stream_out_ dmxmus demux_chromecast)

rm -rf "$WORK/vlckit" "$OUT"
mkdir -p "$WORK" "$OUT"

git clone https://code.videolan.org/videolan/VLCKit.git "$WORK/vlckit"
cd "$WORK/vlckit"
git checkout --detach "$VLCKIT_COMMIT" || { git branch -r; git tag | tail -20; exit 1; }
vlckit_commit="$(git rev-parse HEAD)"

# The libvlc commit VLCKit is tested against, and the branch it lives on, are
# read from VLCKit's own build script.
script="$(grep -l '^TESTEDHASH=' ./*.sh 2>/dev/null | head -1 || true)"
[ -n "$script" ] || { ls -la; echo "no VLCKit build script with TESTEDHASH found" >&2; exit 1; }
script="${script#./}"
echo "build script: $script"
cp "$script" "$OUT/vlckit-build-script.sh"
echo "::group::$script"; cat -n "$script"; echo "::endgroup::"   # kept with the build log, to see what a failed run did
hash="$(sed -n 's/^TESTEDHASH="\([0-9a-f]*\)".*/\1/p' "$script")"
branch="$(sed -n 's/.*videolan\/vlc\.git --branch \([^ ]*\).*/\1/p' "$script" | head -1)"
[ -n "$hash" ] && [ -n "$branch" ] || { echo "can't find the tested libvlc commit in $script" >&2; exit 1; }
case "$hash" in "$LIBVLC_COMMIT"*|"${LIBVLC_COMMIT:0:${#hash}}") ;; *)
  echo "note: VLCKit tests libvlc $hash, VideoLAN's package names $LIBVLC_COMMIT" ;; esac
echo "VLCKit $VLCKIT_TAG ($vlckit_commit), libvlc $branch @ $hash"

# Check out libvlc and apply VLCKit's patches the way its script does, so the
# removal list can be added before anything is built. -n below makes the
# script use this checkout instead of cloning its own.
git clone --branch "$branch" --single-branch https://code.videolan.org/videolan/vlc.git libvlc/vlc
cd libvlc/vlc
git checkout -B localBranch "$hash"
shopt -s nullglob
patches=("$WORK"/vlckit/libvlc/patches/*.patch)
if [ ${#patches[@]} -gt 0 ]; then
  git -c user.name=pry -c user.email=build@pry.invalid am "${patches[@]}"
fi
libvlc_commit="$(git rev-parse HEAD)"

cd "$WORK/vlckit"
# VLCKit 3's script ignores VLC's build.conf and deletes the plugins on its own
# list ("Removing unneeded modules") before it writes the static module list.
# Add the GPL modules to that list.
perl -0pi -e 's/(\n(\s*)blacklist="\n)/$1'"$(printf '$2%s\\n' "${REMOVE[@]}")"'/' "$script"
for m in "${REMOVE[@]}"; do
  grep -qE "^[[:space:]]*$m\$" "$script" || { echo "couldn't add $m to the removal list in $script" >&2; exit 1; }
done
grep -n -A3 '^[[:space:]]*blacklist="$' "$script"

# Release is the default in VLCKit 3 (-d would make a debug build).
./"$script" -n -x -a aarch64

fw_dir="$(find "$WORK/vlckit" -path '*macOS*' -name 'VLCKit.xcframework' -type d | head -1)"
[ -n "$fw_dir" ] || fw_dir="$(find "$WORK/vlckit" -name 'VLCKit.xcframework' -type d | head -1)"
[ -n "$fw_dir" ] || { echo "no VLCKit.xcframework was built" >&2; exit 1; }
bin="$(find "$fw_dir" -path '*VLCKit.framework*' -type f -name VLCKit | head -1)"

# The static module list VLCKit generates (one vlc_entry__<name> per module
# linked into the framework) must not name a GPL module, no GPL plugin
# library may be left in the libvlc install, and the binary must not carry
# their entry points.
hdr="$(find "$WORK/vlckit/Resources" -name 'vlc-plugins-MacOSX*.h' | head -1)"
[ -n "$hdr" ] || hdr="$(find "$WORK/vlckit/Resources" -name 'vlc-plugins-*.h' | head -1)"
[ -n "$hdr" ] || { echo "found no generated module list" >&2; exit 1; }
{ grep -o 'vlc_entry__[A-Za-z0-9_]*' "$hdr" || true; } | sed 's/^vlc_entry__//' | sort -u > "$OUT/vlc-modules.txt"
echo "$(wc -l < "$OUT/vlc-modules.txt" | tr -d ' ') modules in $hdr"
[ -s "$OUT/vlc-modules.txt" ] || { echo "the module list in $hdr is empty" >&2; exit 1; }
gpl='stream_out|dmxmus'
if grep -E "^($gpl)" "$OUT/vlc-modules.txt"; then
  echo "GPL modules are still on the module list" >&2; exit 1
fi
left="$(find "$WORK/vlckit/libvlc/vlc" -path '*install-*' -name 'lib*_plugin.a' | grep -E "lib($gpl)" || true)"
[ -z "$left" ] || { echo "$left"; echo "GPL plugin libraries are still in the libvlc install" >&2; exit 1; }
if [ -n "$bin" ] && { nm "$bin" 2>/dev/null || true; } | grep -E "vlc_entry__($gpl)"; then
  echo "GPL modules are still in the framework binary" >&2; exit 1
fi

pkg="$WORK/pkg"
rm -rf "$pkg" && mkdir -p "$pkg"
cp -R "$fw_dir" "$pkg/"
cp COPYING "$pkg/COPYING.txt"
cat > "$pkg/BUILDINFO.txt" <<INFO
VLCKit $VLCKIT_TAG ($vlckit_commit), macOS arm64, built by pry's macos/deps/build-vlckit.sh
libvlc $branch @ $libvlc_commit (VLCKit's tested commit $hash plus its patches)
Removed modules: ${REMOVE[*]}
Xcode: $(xcodebuild -version | tr '\n' ' ')
Source: https://code.videolan.org/videolan/VLCKit/-/tree/$VLCKIT_TAG and https://code.videolan.org/videolan/vlc/-/commit/$hash
INFO
(cd "$pkg" && ditto -c -k --keepParent VLCKit.xcframework "$OUT/VLCKit-lgpl-macos-arm64.zip" && zip -q "$OUT/VLCKit-lgpl-macos-arm64.zip" COPYING.txt BUILDINFO.txt)
(cd "$OUT" && shasum -a 256 VLCKit-lgpl-macos-arm64.zip > SHA256SUMS.txt && cat SHA256SUMS.txt)
