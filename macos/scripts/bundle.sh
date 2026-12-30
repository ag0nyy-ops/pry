#!/bin/sh
# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Builds build/pry.app (release). Run scripts/fetch-deps.sh first.
# Signs ad hoc unless SIGN_ID is set.
set -eu
cd "$(dirname "$0")/.."

swift build -c release --product pry
swift build -c release --product PryMedia
BIN="$(swift build -c release --show-bin-path)"
APP=build/pry.app
C="$APP/Contents"
rm -rf "$APP"
mkdir -p "$C/MacOS" "$C/Frameworks" "$C/Helpers" "$C/Resources/licenses"

cp "$BIN/pry" "$C/MacOS/pry"
cp "$BIN/libPryMedia.dylib" "$C/Frameworks/"
cp Resources/Info.plist "$C/Info.plist"
# Icons: the app's is ready made; the two file icons are built from their 1024 px png.
cp ../assets/icons/pry.icns "$C/Resources/pry.icns"
for kind in video unknown; do
  set="$(mktemp -d)/pry-$kind.iconset"
  mkdir -p "$set"
  for n in 16 32 128 256 512; do
    sips -z $n $n "../assets/icons/pry-$kind-1024.png" --out "$set/icon_${n}x$n.png" >/dev/null
    sips -z $((n * 2)) $((n * 2)) "../assets/icons/pry-$kind-1024.png" --out "$set/icon_${n}x$n@2x.png" >/dev/null
  done
  iconutil -c icns "$set" -o "$C/Resources/pry-$kind.icns"
  rm -rf "$(dirname "$set")"
done
# pry's VLCKit build is a single arm64 slice (macos-arm64).
fw="$(find Vendor/VLCKit.xcframework -maxdepth 2 -path '*macos-*' -name VLCKit.framework -type d | head -1)"
[ -n "$fw" ] || { echo "no macOS slice in Vendor/VLCKit.xcframework, run scripts/fetch-deps.sh" >&2; exit 1; }
cp -R "$fw" "$C/Frameworks/"
vlc_bin="$C/Frameworks/VLCKit.framework/Versions/A/VLCKit"
if [ "$(lipo -archs "$vlc_bin" | wc -w)" -gt 1 ]; then
  lipo -thin "$(uname -m)" "$vlc_bin" -o "$vlc_bin"
fi
rm -rf "$C/Frameworks/VLCKit.framework/Versions/A/Headers" "$C/Frameworks/VLCKit.framework/Versions/A/PrivateHeaders" \
       "$C/Frameworks/VLCKit.framework/Versions/A/Modules" "$C/Frameworks/VLCKit.framework/Headers" \
       "$C/Frameworks/VLCKit.framework/PrivateHeaders" "$C/Frameworks/VLCKit.framework/Modules"
cp Vendor/ffmpeg/bin/ffmpeg Vendor/ffmpeg/bin/ffprobe "$C/Helpers/"

# Licenses travel with the binaries.
cp ../LICENSE "$C/Resources/licenses/pry-MIT.txt"
cp Vendor/VLCKit-COPYING.txt "$C/Resources/licenses/VLCKit-LGPL-2.1.txt"
cp Vendor/VLCKit-BUILDINFO.txt "$C/Resources/licenses/VLCKit-BUILDINFO.txt"
cp Vendor/ffmpeg/COPYING.LGPLv2.1 "$C/Resources/licenses/FFmpeg-LGPL-2.1.txt"
cp THIRD_PARTY.md "$C/Resources/licenses/THIRD_PARTY.md"

ID="${SIGN_ID:--}"
codesign --force --sign "$ID" "$C/Frameworks/VLCKit.framework" "$C/Frameworks/libPryMedia.dylib"
codesign --force --sign "$ID" "$C/Helpers/ffmpeg" "$C/Helpers/ffprobe"
codesign --force --sign "$ID" "$APP"
echo "$APP"
