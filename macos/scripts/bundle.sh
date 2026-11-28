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
cp -R Vendor/VLCKit.xcframework/macos-arm64_x86_64/VLCKit.framework "$C/Frameworks/"
lipo -thin "$(uname -m)" "$C/Frameworks/VLCKit.framework/Versions/A/VLCKit" -o "$C/Frameworks/VLCKit.framework/Versions/A/VLCKit"
rm -rf "$C/Frameworks/VLCKit.framework/Versions/A/Headers" "$C/Frameworks/VLCKit.framework/Versions/A/PrivateHeaders" \
       "$C/Frameworks/VLCKit.framework/Versions/A/Modules" "$C/Frameworks/VLCKit.framework/Headers" \
       "$C/Frameworks/VLCKit.framework/PrivateHeaders" "$C/Frameworks/VLCKit.framework/Modules"
cp Vendor/ffmpeg/bin/ffmpeg Vendor/ffmpeg/bin/ffprobe "$C/Helpers/"

# Licenses travel with the binaries.
cp ../LICENSE "$C/Resources/licenses/pry-MIT.txt"
cp Vendor/VLCKit-COPYING.txt "$C/Resources/licenses/VLCKit-LGPL-2.1.txt"
cp Vendor/ffmpeg/COPYING.LGPLv2.1 "$C/Resources/licenses/FFmpeg-LGPL-2.1.txt"
cp THIRD_PARTY.md "$C/Resources/licenses/THIRD_PARTY.md"

ID="${SIGN_ID:--}"
codesign --force --sign "$ID" "$C/Frameworks/VLCKit.framework" "$C/Frameworks/libPryMedia.dylib"
codesign --force --sign "$ID" "$C/Helpers/ffmpeg" "$C/Helpers/ffprobe"
codesign --force --sign "$ID" "$APP"
echo "$APP"
