#!/bin/bash
# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Builds the two runtime binaries a pry release ships, for 64-bit Windows:
#
#   ffmpeg.exe / ffprobe.exe  LGPL, static, without OpenH264
#   libmpv-2.dll              mpv configured with -Dgpl=false, linked against
#                             that same ffmpeg
#
# It runs inside BtbN's win64-lgpl build image, which already holds the
# MinGW cross toolchain and every LGPL-compatible library ffmpeg and mpv use
# (libplacebo, libass, harfbuzz, freetype, lcms2, shaderc, spirv-cross...).
# .github/workflows/deps.yml runs it; the result goes to a "deps-*"
# prerelease that fetch-deps.ps1 downloads. Output lands in /work/out.

set -euxo pipefail

FFMPEG_TAG="${FFMPEG_TAG:-n9.1}"
MPV_TAG="${MPV_TAG:-v0.42.0}"
WORK=/work
cd "$WORK"
rm -rf ffmpeg mpv prefix mpv-prefix out
mkdir -p prefix out

# --- ffmpeg ------------------------------------------------------------------
# The image's configure line enables OpenH264, whose patent licence only
# covers Cisco's own binaries. pry encodes H.264 with Media Foundation
# (h264_mf), so it goes. Refuse anything GPL or nonfree outright.
# soxr is dropped too: it needs OpenMP (libgomp), which a DLL can't link in
# statically here, and both pry and mpv use swresample's own resampler.
FF_CONFIGURE="$(sed -e 's/--enable-libopenh264//g' -e 's/--enable-libsoxr//g' <<<"$FF_CONFIGURE")"
for bad in --enable-gpl --enable-nonfree openh264; do
    if grep -q -- "$bad" <<<"$FF_CONFIGURE"; then echo "configure line has $bad"; exit 1; fi
done

git clone --depth 1 --branch "$FFMPEG_TAG" https://github.com/FFmpeg/FFmpeg.git ffmpeg
cd ffmpeg
./configure --prefix="$WORK/prefix" --pkg-config-flags="--static" $FFBUILD_TARGET_FLAGS $FF_CONFIGURE \
    --extra-cflags="$FF_CFLAGS" --extra-cxxflags="$FF_CXXFLAGS" --extra-libs="$FF_LIBS" \
    --extra-ldflags="$FF_LDFLAGS" --extra-ldexeflags="$FF_LDEXEFLAGS" \
    --cc="$CC" --cxx="$CXX" --ar="$AR" --ranlib="$RANLIB" --nm="$NM" \
    --extra-version=pry || { tail -80 ffbuild/config.log; exit 1; }
make -j"$(nproc)"
make install
cd "$WORK"

# --- libmpv ------------------------------------------------------------------
# -Dgpl=false makes meson refuse any GPL-only part. libavdevice is off (it
# drags in OpenAL, whose GUIDs clash with mpv's WASAPI code). The optional features
# pry doesn't use are switched off so nothing pulls in a library by accident.
git clone --depth 1 --branch "$MPV_TAG" https://github.com/mpv-player/mpv.git mpv
cd mpv
export PKG_CONFIG_PATH="$WORK/prefix/lib/pkgconfig:$FFBUILD_PREFIX/lib/pkgconfig:$FFBUILD_PREFIX/share/pkgconfig"
export PKG_CONFIG_LIBDIR="$PKG_CONFIG_PATH"
meson setup build --cross-file=/cross.meson --prefix="$WORK/mpv-prefix" \
    --buildtype=release --default-library=shared --prefer-static \
    -Dgpl=false -Dlibmpv=true -Dcplayer=false -Dtests=false -Dfuzzers=false -Dbuild-date=false \
    -Dlua=disabled -Djavascript=disabled -Dcplugins=disabled \
    -Drubberband=disabled -Dvapoursynth=disabled -Duchardet=disabled -Dzimg=disabled \
    -Dlibarchive=disabled -Dlibbluray=disabled -Ddvdnav=disabled -Dcdda=disabled -Ddvbin=disabled \
    -Dlibcurl=disabled -Dsdl2-audio=disabled -Dsdl2-video=disabled -Dsdl2-gamepad=disabled \
    -Dlibavdevice=disabled -Dopenal=disabled -Djpeg=disabled -Dcaca=disabled -Dsixel=disabled -Dsubrandr=disabled \
    -Dd3d11=enabled -Dd3d-hwaccel=enabled -Dwasapi=enabled -Dshaderc=enabled -Dspirv-cross=enabled \
    -Dvulkan=enabled -Dlcms2=enabled -Dzlib=enabled -Dwin32-threads=enabled \
    -Dhtml-build=disabled -Dmanpage-build=disabled -Dpdf-build=disabled \
    -Dc_link_args="-static-libgcc -static-libstdc++ -Wl,--gc-sections" \
    -Dcpp_link_args="-static-libgcc -static-libstdc++ -Wl,--gc-sections"
ninja -C build
ninja -C build install
cd "$WORK"

# --- package -----------------------------------------------------------------
dll="$(find mpv-prefix -name 'libmpv-2.dll' | head -n1)"
x86_64-w64-mingw32-strip -s "$dll" prefix/bin/ffmpeg.exe prefix/bin/ffprobe.exe

# The DLL must only need Windows' own DLLs: no MinGW runtime (libstdc++,
# libgcc, winpthread) and no library that would have to ship next to it.
x86_64-w64-mingw32-objdump -p "$dll" | grep 'DLL Name' | tee out/libmpv-imports.txt
if grep -iE 'DLL Name: (lib|.*pthread)' out/libmpv-imports.txt; then
    echo "libmpv-2.dll imports a non-system DLL"; exit 1
fi
grep -q 'gpl=false' "$dll" || { echo "libmpv-2.dll is missing gpl=false"; exit 1; }

mkdir -p pkg/mpv pkg/ffmpeg
cp "$dll" pkg/mpv/
cp mpv/LICENSE.LGPL pkg/mpv/LICENSE.LGPL.txt
cp mpv/Copyright pkg/mpv/Copyright.txt
cp prefix/bin/ffmpeg.exe prefix/bin/ffprobe.exe pkg/ffmpeg/
cp ffmpeg/COPYING.LGPLv3 pkg/ffmpeg/LICENSE.txt

cat > pkg/BUILDINFO.txt <<INFO
ffmpeg $FFMPEG_TAG $(git -C ffmpeg rev-parse HEAD) https://github.com/FFmpeg/FFmpeg
mpv $MPV_TAG $(git -C mpv rev-parse HEAD) https://github.com/mpv-player/mpv
image $BUILD_IMAGE
ffmpeg configure: $FFBUILD_TARGET_FLAGS $FF_CONFIGURE
INFO
cp pkg/BUILDINFO.txt pkg/mpv/ && cp pkg/BUILDINFO.txt pkg/ffmpeg/

(cd pkg/mpv && zip -9 -r "$WORK/out/libmpv-lgpl-win64.zip" .)
(cd pkg/ffmpeg && zip -9 -r "$WORK/out/ffmpeg-lgpl-win64.zip" .)
(cd out && sha256sum *.zip | tee SHA256SUMS.txt)
