#!/bin/sh
# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Generates short sample files for the format checklist into macos/Samples
# (git-ignored). Needs an ffmpeg with the usual encoders on PATH, e.g. Homebrew's.
# Formats ffmpeg cannot write are skipped and reported.
set -u
cd "$(dirname "$0")/.."
OUT="$PWD/Samples"
rm -rf "$OUT" && mkdir -p "$OUT"
FF="${FFMPEG:-ffmpeg} -v error -y -nostdin"
A="-f lavfi -i sine=frequency=440:sample_rate=44100:duration=3"
V="-f lavfi -i testsrc2=size=320x240:rate=25:duration=3"
skipped=""

mk() { # name, then ffmpeg args
  n="$1"; shift
  # shellcheck disable=SC2086
  if $FF "$@" "$OUT/$n" 2>/dev/null && [ -s "$OUT/$n" ]; then echo "made $n"
  else rm -f "$OUT/$n"; skipped="$skipped $n"; fi
}

# Audio
mk sample.ogg  $A -ac 2 -c:a vorbis -strict -2
mk sample.oga  $A -c:a flac -f ogg
mk sample.opus $A -c:a libopus
mk sample.spx  $A -ar 16000 -c:a libspeex -f ogg
mk sample.mka  $A -c:a flac
mk sample.weba $A -c:a libopus -f webm
mk sample.wma  $A -c:a wmav2
mk sample.wv   $A -c:a wavpack
mk sample.tta  $A -c:a tta
mk sample.ac3  $A -c:a ac3
mk sample.eac3 $A -c:a eac3
mk sample.dts  $A -ar 48000 -c:a dca -strict -2 -f dts
mk sample.amr  $A -ar 8000 -ac 1 -c:a libopencore_amrnb -b:a 12.2k
mk sample.ra   $A -ar 8000 -ac 1 -c:a real_144 -f rm
mk sample.voc  $A -c:a pcm_u8
mk sample.mp3  $A -c:a libmp3lame
mk sample.flac $A -c:a flac
mk sample.wav  $A

# Video
mk sample.mkv  $V $A -c:v libx264 -c:a aac -shortest
mk sample.mk3d $V $A -c:v libx264 -c:a aac -shortest -f matroska
mk sample.webm $V $A -c:v libvpx-vp9 -c:a libopus -shortest
mk sample.avi  $V $A -c:v mpeg4 -c:a libmp3lame -shortest
mk sample.divx $V $A -c:v mpeg4 -vtag DIVX -c:a libmp3lame -shortest -f avi
mk sample.flv  $V $A -c:v libx264 -c:a aac -shortest
mk sample.f4v  $V $A -c:v libx264 -c:a aac -shortest -f f4v
mk sample.wmv  $V $A -c:v wmv2 -c:a wmav2 -shortest
mk sample.asf  $V $A -c:v wmv2 -c:a wmav2 -shortest -f asf
mk sample.ogv $V $A -c:v libvpx -c:a libopus -shortest -f ogg   # no Theora encoder: VP8 in Ogg
mk sample.vob  $V $A -c:v mpeg2video -c:a ac3 -ar 48000 -shortest -f vob
mk sample.mpg  $V $A -c:v mpeg1video -c:a mp2 -shortest -f mpeg
mk sample.mpeg $V $A -c:v mpeg2video -c:a mp2 -shortest -f mpeg
mk sample.m2v  $V -c:v mpeg2video -f mpeg2video
mk sample.ts   $V $A -c:v libx264 -c:a aac -shortest -f mpegts
mk sample.m2ts $V $A -c:v libx264 -c:a ac3 -ar 48000 -shortest -f mpegts -mpegts_m2ts_mode 1
mk sample.mts  $V $A -c:v libx264 -c:a ac3 -ar 48000 -shortest -f mpegts -mpegts_m2ts_mode 1
mk sample.rm   $V $A -c:v rv10 -c:a ac3 -shortest -f rm
mk sample.rmvb $V $A -c:v rv20 -c:a ac3 -shortest -f rm
mk sample.mxf  $V $A -c:v mpeg2video -c:a pcm_s16le -ar 48000 -shortest -f mxf
mk sample.nut  $V $A -c:v mpeg4 -c:a flac -shortest
mk sample.ivf  $V -c:v libvpx
mk sample.y4m  -f lavfi -i testsrc2=size=160x120:rate=25:duration=1 -pix_fmt yuv420p
mk sample.dv   -f lavfi -i testsrc2=size=720x480:rate=30000/1001:duration=2 -f lavfi -i sine=sample_rate=48000:duration=2 -c:v dvvideo -c:a pcm_s16le -ac 2 -pix_fmt yuv411p -f dv
mk sample.wtv  $V $A -c:v mpeg2video -c:a mp2 -shortest -f wtv
mk sample.amv  -f lavfi -i testsrc2=size=160x120:rate=25:duration=2 -f lavfi -i sine=sample_rate=22050:duration=2 -c:v amv -c:a adpcm_ima_amv -ac 1 -pix_fmt yuvj420p -strict -1 -block_size 882 -shortest
mk sample.mp4  $V $A -c:v libx264 -c:a aac -shortest
mk sample.mov  $V $A -c:v libx264 -c:a aac -shortest

# Subtitles next to a video, loaded automatically by the player
cp "$OUT/sample.mkv" "$OUT/subbed.mkv" 2>/dev/null && printf '1\n00:00:00,000 --> 00:00:03,000\npry subtitle test\n' > "$OUT/subbed.srt"

# Type detection edge cases
printf 'const x: number = 1;\nexport default x;\n' > "$OUT/typescript.ts"   # .ts that is text
cp "$OUT/sample.mkv" "$OUT/wrong-extension.txt" 2>/dev/null               # media with a lying extension
head -c 65536 /dev/urandom > "$OUT/unknown.bin"
printf 'plain text\nsecond line\n' > "$OUT/notes.xyz"

echo "skipped (no encoder or muxer here):$skipped"
