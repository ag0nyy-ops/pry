<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# 2D art (v0.6, part 2)

Art apps keep a flattened picture inside their files. pry shows that, in the image viewer, with zoom, backdrop and convert to png/jpg/webp, instead of re-implementing each app's layer engine.

| Format | What pry shows |
| --- | --- |
| psd | the composite image (`psd` crate). psb (large document) isn't supported yet and says so |
| ora (OpenRaster), kra (Krita) | `mergedimage.png` from inside the zip |
| sketch | `previews/preview.png` from inside the zip |
| procreate | `QuickLook/Thumbnail.png`, the preview Procreate itself stores (lower resolution than the canvas) |
| clip (Clip Studio) | the largest PNG preview embedded in the file |
| aseprite, ase | every frame with its duration (`asefile`); one frame shows as a still |
| svgz | gunzipped and shown like svg: as an `<img>`, so its scripts never run |
| ai | modern Illustrator files are PDF underneath and open as pdf |
| sgi (rgb, bw) | pry's decoder: verbatim and RLE, 8 or 16 bits per channel, 1 to 4 channels |
| dpx | pry's decoder: RGB/RGBA/luma, 8 bits, 10 bits packed (method A) or 16 bits, either byte order |
| cin (Cineon) | pry's decoder: 10-bit RGB, shown as stored (log-encoded), not converted |
| xcf (GIMP) | has no stored composite. It opens as hex with "export it from GIMP" |

- The same size cap as images applies (8192 px a side, 40 MP), scaled while decoding.
- Reads are capped at 256 MB per file.

## macOS

The same approach: the composite or preview inside each file, ImageIO for psd (it reads composites natively), and the same small sgi/dpx/cineon decoders.
