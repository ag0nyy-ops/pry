#!/bin/sh
# pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#
# Real-world samples for formats ffmpeg cannot write, from the public FFmpeg
# sample archive (https://samples.ffmpeg.org), into macos/Samples (git-ignored).
# Run after make-samples.sh. Checksums pinned.
set -eu
cd "$(dirname "$0")/.."
OUT="$PWD/Samples"
mkdir -p "$OUT"
B=https://samples.ffmpeg.org

while read -r sha path name; do
  [ -z "$sha" ] && continue
  f="$OUT/$name"
  if [ ! -f "$f" ] || ! echo "$sha  $f" | shasum -a 256 -c - >/dev/null 2>&1; then
    curl -fsSL -o "$f" "$B/$path"
    echo "$sha  $f" | shasum -a 256 -c - >/dev/null || { echo "checksum mismatch: $path" >&2; rm -f "$f"; exit 1; }
  fi
  echo "fetched $name"
done <<'EOF'
9b8e89b81a87001648d58dc9ef440a5b9b8c214a4df07bd22776da1ff6e32004 monkeyaudio/sh3.ape real.ape
6696820264e05fd1dda2355a4ba92d2fc573716881d633553eaee448dd4b2eec A-codecs/tak/lostchord-tak_2_2_0.tak real.tak
2178ba4192b85bd102c433a6f994a5d8ccb63bf76ca50fb9a958a8eca3bd43bd A-codecs/musepack/sv8/Choral.mpc real.mpc
16852768010391248078df61b7e2f46f7b3c35877add049f85917caf13e30e7f A-codecs/lossless/luckynight.shn real.shn
b3518ff8ed6c98c0df57a340bee0e3b8de0a012695848a3a5c557186684e95a0 A-codecs/speex/talk109-q5.spx real.spx
209a2b1a0e35839e7c3842f14d782f6e085e140b859bf250b5e0b2a8876047b1 A-codecs/amr/whatireallywant.amr real.amr
1c55304949fed4c29de04f466b568c8a5c402d5526bf91bdacc6d52a29091c9a ogg/mpeg-in-ogm.ogm real.ogm
aea8f70af58a8b2d758bb242f87fba53bef74f4faa173bf6d5c3ed016b4f9a46 nsv/sample.nsv real.nsv
07feb87437a346c145d4af410399a35196189f677193b689810812335fa2d12b sub/VOB/X.The.Movie.DVDivX-SChiZO.idx vobsub.idx
f6365fb7b00e43281c158832c1a12e36f564913d889eb7f426c4f34cf17393d7 sub/VOB/X.The.Movie.DVDivX-SChiZO.sub vobsub.sub
EOF

# A minimal 4-channel ProTracker module: one looping sample, one note, one pattern.
python3 - "$OUT/sample.mod" <<'EOF'
import math, struct, sys
words = 2000
hdr = b"pry test".ljust(20, b"\0")
hdr += b"tone".ljust(22, b"\0") + struct.pack(">HBBHH", words, 0, 64, 0, words)
hdr += (b"\0" * 22 + struct.pack(">HBBHH", 0, 0, 0, 0, 1)) * 30
hdr += bytes([1, 127]) + bytes(128) + b"M.K."
pattern = bytearray(64 * 4 * 4)
pattern[0:4] = bytes([0x00, 214, 0x10, 0x00])          # row 0, channel 0: sample 1, period 214 (C-3)
data = bytes((int(100 * math.sin(2 * math.pi * i / 32)) & 0xFF) for i in range(words * 2))
open(sys.argv[1], "wb").write(hdr + pattern + data)
print("made sample.mod")
EOF
