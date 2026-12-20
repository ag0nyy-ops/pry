<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Image viewer (v0.4)

Pictures open centred on black, fitted to the window (small ones stay at 100%). Windows has it from the `image-viewer` branch.

## Decoding

1. **The OS's own decoders first.** Windows Imaging Component handles png, apng (first frame), jpeg, gif (first frame), bmp, tiff, ico, jpeg-xr, dds and webp. Installed codecs add more: HEIF/HEIC (HEIF Image Extensions), AVIF (AV1 Video Extension), camera RAW (Raw Image Extension). pry ships none of these. On macOS, ImageIO plays the same role.
2. **The `image` crate** for what the OS can't read: tga, hdr, exr, qoi, netpbm (pbm/pgm/ppm/pam), plus tiff, gif, bmp and webp as a second chance.
3. If both fail, the file opens in hex with both reasons and, for heif, avif and raw, which Microsoft Store extension adds a decoder. Known gaps on the test machine: JPEG XL (the Store codec won't initialise for an unpackaged app) and one unusual TIFF sample.

- **EXIF orientation** is applied (`System.Photo.Orientation`, falling back to the raw EXIF tag), so phone photos stand upright.
- **Size cap:** decoded at most 8192 px a side and 40 megapixels, scaled with Fant while decoding. The info line says `shown at W × H` when that happens.
- Decoding runs on the open thread. Only the texture upload is on the UI thread.

## View

- **Zoom:** `zoom − fit +` in the bar. `+` and `−` step through 10, 25, 33, 50, 67, 75, 100, 150, 200, 300, 400, 600, 800, 1200 and 1600 %. Clicking the value goes back to fit. Also Ctrl+= / Ctrl+- / Ctrl+0, Ctrl+wheel (zooms around the pointer) and double-click (fit ↔ 100%).
- **Pan:** drag. The image can't be dragged out of view.
- **Backdrop** for transparency: `checker` (light grey squares), `black` or `white`. It carries over to the next image.
- **Left / Right** walk the folder, like a photo viewer. Ctrl+Left/Right still work everywhere.
- **Info line**, bottom left: `W × H · format`, plus `shown at…` or `first frame of N` when they apply.

## Converting images

`convert` offers **png** (lossless), **jpg** (quality 90, transparency flattened onto white) and **webp** (lossless). It also works from the command line: `pry --convert photo.heic jpg`. Same rules as the media converter: saved next to the file under a free name, hidden temp file renamed at the end. Images over the size cap are refused rather than silently shrunk. EXIF and colour profiles aren't copied.

## Not yet

Animated GIF, APNG and WebP play since v0.6 ([animation.md](animation.md)). 2D art formats (psd, kra, ora, aseprite, sgi, dpx…) open since v0.6 ([art.md](art.md)).
