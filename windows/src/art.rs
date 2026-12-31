// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! 2D art formats (v0.6). Spec: docs/art.md.
//!
//! Most art apps keep a flattened picture inside their files; pry shows
//! that instead of re-implementing each app's layer engine:
//! psd (composite), ora/kra (mergedimage.png), sketch (preview.png),
//! procreate (QuickLook thumbnail), clip (embedded PNG preview), aseprite
//! (frames, via asefile), svgz (gunzipped SVG). sgi, dpx and cineon are
//! small enough to decode here. xcf has no stored composite: it says so.

use std::io::Read;
use std::path::Path;

use crate::picture::{fit_limits, Decoded, Frames};

pub enum Art {
    Still(Decoded, &'static str),
    Anim(Frames, &'static str),
    /// An SVG document (from svgz), for the page viewer.
    Svg(Vec<u8>),
}

const MAX_READ: u64 = 256 << 20;

/// `Some` when the file is one of these formats (by magic or extension).
pub fn open(path: &Path, found: &str, ext: &str, head: &[u8]) -> Option<Result<Art, String>> {
    let ext = ext.to_ascii_lowercase();
    let be16 = |o: usize| head.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    Some(match () {
        _ if found == "photoshop" || matches!(ext.as_str(), "psd" | "psb") => psd(path),
        _ if matches!(ext.as_str(), "ora" | "kra") => zip_png(path, &["mergedimage.png"], "merged image"),
        _ if ext == "sketch" => zip_png(path, &["previews/preview.png"], "sketch preview"),
        _ if ext == "procreate" => zip_png(path, &["QuickLook/Thumbnail.png"], "procreate thumbnail"),
        _ if ext == "clip" || head.starts_with(b"CSFCHUNK") => embedded_png(path),
        _ if matches!(ext.as_str(), "aseprite" | "ase") || head.get(4..6) == Some(&[0xE0, 0xA5]) => aseprite(path),
        _ if ext == "svgz" => svgz(path),
        _ if be16(0) == Some(474) && (ext == "sgi" || ext == "rgb" || ext == "rgba" || ext == "bw") => sgi(path),
        _ if head.starts_with(b"SDPX") || head.starts_with(b"XPDS") => dpx(path),
        _ if head.starts_with(&[0x80, 0x2A, 0x5F, 0xD7]) => cineon(path),
        _ if ext == "xcf" || head.starts_with(b"gimp xcf") => Err("GIMP's xcf keeps only layers, no flattened picture to show. Export it from GIMP".into()),
        _ => return None,
    })
}

fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut v = Vec::new();
    f.take(MAX_READ).read_to_end(&mut v).map_err(|e| e.to_string())?;
    Ok(v)
}

/// RGBA at full size, scaled down to the viewer's limits when needed.
fn still(rgba: Vec<u8>, w: u32, h: u32) -> Result<Decoded, String> {
    if rgba.len() != w as usize * h as usize * 4 || w == 0 || h == 0 {
        return Err("bad image size".into());
    }
    let (sw, sh) = fit_limits(w, h);
    let rgba = if (sw, sh) != (w, h) {
        let img = image::RgbaImage::from_raw(w, h, rgba).ok_or("bad buffer")?;
        image::imageops::resize(&img, sw, sh, image::imageops::FilterType::Triangle).into_raw()
    } else {
        rgba
    };
    Ok(Decoded { rgba, width: sw, height: sh, full_width: w, full_height: h, frames: 1, via: "pry" })
}

fn png_bytes(b: &[u8]) -> Result<Decoded, String> {
    let img = image::load_from_memory(b).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = (img.width(), img.height());
    still(img.into_raw(), w, h)
}

/// A tiny file can claim a canvas that would take all memory.
fn fits_in_memory(width: u32, height: u32, frames: u32) -> Result<(), String> {
    let bytes = width as u64 * height as u64 * 4 * frames.max(1) as u64;
    if bytes > crate::picture::MAX_ANIM_BYTES {
        return Err(format!("{width} x {height} with {frames} frame(s) is more than pry can hold in memory"));
    }
    Ok(())
}

fn psd(path: &Path) -> Result<Art, String> {
    let bytes = read_capped(path)?;
    if let Some(b) = bytes.get(14..22) {
        let n = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        fits_in_memory(n(4), n(0), 1)?;
    }
    if bytes.get(4..6) == Some(&[0, 2]) {
        return Err("psb (Photoshop's large document format) isn't supported yet".into());
    }
    let p = psd::Psd::from_bytes(&bytes).map_err(|e| e.to_string())?;
    Ok(Art::Still(still(p.rgba(), p.width(), p.height())?, "photoshop"))
}

fn zip_png(path: &Path, names: &[&str], what: &'static str) -> Result<Art, String> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    for n in names {
        if let Ok(mut f) = z.by_name(n) {
            let mut v = Vec::new();
            (&mut f).take(MAX_READ).read_to_end(&mut v).map_err(|e| e.to_string())?;
            return Ok(Art::Still(png_bytes(&v)?, what));
        }
    }
    Err(format!("no {what} inside the file"))
}

/// Clip Studio files are a SQLite database with PNG previews inside; the
/// largest PNG is the canvas preview.
fn embedded_png(path: &Path) -> Result<Art, String> {
    let b = read_capped(path)?;
    let sig = b"\x89PNG\r\n\x1a\n";
    let mut best: Option<&[u8]> = None;
    let mut i = 0;
    while let Some(off) = b[i..].windows(8).position(|w| w == sig) {
        let start = i + off;
        if let Some(end) = b[start..].windows(8).position(|w| &w[4..8] == b"IEND").map(|e| start + e + 12) {
            let png = &b[start..end.min(b.len())];
            if best.is_none_or(|p| png.len() > p.len()) {
                best = Some(png);
            }
            i = end.min(b.len());
        } else {
            break;
        }
    }
    let png = best.ok_or("no preview picture inside")?;
    Ok(Art::Still(png_bytes(png)?, "clip studio preview"))
}

fn aseprite(path: &Path) -> Result<Art, String> {
    let mut header = [0; 12];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut header)).map_err(|e| e.to_string())?;
    let at = |i: usize| u16::from_le_bytes([header[i], header[i + 1]]) as u32;
    fits_in_memory(at(8), at(10), at(6))?;
    let a = asefile::AsepriteFile::read_file(path).map_err(|e| e.to_string())?;
    let (w, h) = (a.width() as u32, a.height() as u32);
    let n = a.num_frames();
    if n <= 1 {
        let img = a.frame(0).image();
        return Ok(Art::Still(still(img.into_raw(), w, h)?, "aseprite"));
    }
    let frames: Vec<(Vec<u8>, u32)> = (0..n)
        .map(|i| {
            let f = a.frame(i);
            (f.image().into_raw(), f.duration().max(10))
        })
        .collect();
    Ok(Art::Anim(Frames { frames, width: w, height: h, cut_at: None }, "aseprite"))
}

fn svgz(path: &Path) -> Result<Art, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut v = Vec::new();
    flate2::read::MultiGzDecoder::new(f).take(64 << 20).read_to_end(&mut v).map_err(|e| e.to_string())?;
    Ok(Art::Svg(v))
}

// ---------------------------------------------------------------------------
// Small decoders

/// SGI image: verbatim or RLE, 8 or 16 bits per channel, 1 to 4 channels.
pub fn decode_sgi(b: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let be16 = |o: usize| b.get(o..o + 2).map(|x| u16::from_be_bytes([x[0], x[1]])).ok_or("short header");
    let be32 = |o: usize| b.get(o..o + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]])).ok_or("short header");
    if be16(0)? != 474 {
        return Err("not an SGI image".into());
    }
    let (rle, bpc) = (b[2] == 1, b[3] as usize);
    let (w, h, z) = (be16(6)? as usize, be16(8)? as usize, be16(10)?.max(1) as usize);
    if !(bpc == 1 || bpc == 2) || w == 0 || h == 0 || z > 4 || w * h > 100_000_000 {
        return Err("unsupported SGI layout".into());
    }
    let mut planes = vec![vec![0u8; w * h]; z];
    for (c, plane) in planes.iter_mut().enumerate() {
        for y in 0..h {
            let row = &mut plane[y * w..(y + 1) * w];
            if rle {
                let k = y + c * h;
                let start = be32(512 + k * 4)? as usize;
                let mut i = start;
                let mut x = 0;
                while x < w {
                    let count_byte = if bpc == 2 { b.get(i + 1).copied() } else { b.get(i).copied() }.ok_or("RLE runs past the end")?;
                    i += bpc;
                    let n = (count_byte & 0x7f) as usize;
                    if n == 0 {
                        break;
                    }
                    if count_byte & 0x80 != 0 {
                        for _ in 0..n.min(w - x) {
                            row[x] = *b.get(i).ok_or("RLE runs past the end")?;
                            i += bpc;
                            x += 1;
                        }
                    } else {
                        let v = *b.get(i).ok_or("RLE runs past the end")?;
                        i += bpc;
                        for _ in 0..n.min(w - x) {
                            row[x] = v;
                            x += 1;
                        }
                    }
                }
            } else {
                let base = 512 + ((c * h + y) * w) * bpc;
                for (x, px) in row.iter_mut().enumerate() {
                    *px = *b.get(base + x * bpc).ok_or("data runs past the end")?;
                }
            }
        }
    }
    // Rows are stored bottom-up.
    let mut out = vec![255u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let src = (h - 1 - y) * w + x;
            let d = (y * w + x) * 4;
            match z {
                1 | 2 => {
                    out[d..d + 3].fill(planes[0][src]);
                    if z == 2 {
                        out[d + 3] = planes[1][src];
                    }
                }
                _ => {
                    for c in 0..z.min(4) {
                        out[d + c] = planes[c][src];
                    }
                }
            }
        }
    }
    Ok((out, w as u32, h as u32))
}

fn sgi(path: &Path) -> Result<Art, String> {
    let (rgba, w, h) = decode_sgi(&read_capped(path)?)?;
    Ok(Art::Still(still(rgba, w, h)?, "sgi"))
}

/// DPX: RGB or RGBA, 8, 10 (packed, method A) or 16 bits; either byte order.
pub fn decode_dpx(b: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let be = b.starts_with(b"SDPX");
    if !be && !b.starts_with(b"XPDS") {
        return Err("not a DPX file".into());
    }
    let u16_at = |o: usize| b.get(o..o + 2).map(|x| if be { u16::from_be_bytes([x[0], x[1]]) } else { u16::from_le_bytes([x[0], x[1]]) }).ok_or("short header");
    let u32_at = |o: usize| b.get(o..o + 4).map(|x| if be { u32::from_be_bytes([x[0], x[1], x[2], x[3]]) } else { u32::from_le_bytes([x[0], x[1], x[2], x[3]]) }).ok_or("short header");
    let data = u32_at(4)? as usize;
    let (w, h) = (u32_at(772)? as usize, u32_at(776)? as usize);
    let (desc, bits, packing) = (*b.get(800).ok_or("short header")?, *b.get(803).ok_or("short header")?, u16_at(804)?);
    let ch = match desc {
        50 => 3,
        51 => 4,
        6 => 1,
        _ => return Err(format!("DPX descriptor {desc} isn't supported")),
    };
    if w == 0 || h == 0 || w * h > 100_000_000 {
        return Err("bad DPX size".into());
    }
    let mut out = vec![255u8; w * h * 4];
    let put = |out: &mut Vec<u8>, px: usize, c: usize, v: u8| {
        if ch == 1 {
            out[px * 4..px * 4 + 3].fill(v);
        } else {
            out[px * 4 + c] = v;
        }
    };
    match (bits, packing) {
        (8, _) => {
            let row = (w * ch).div_ceil(4) * 4;
            for y in 0..h {
                for x in 0..w {
                    for c in 0..ch {
                        let v = *b.get(data + y * row + x * ch + c).ok_or("data runs past the end")?;
                        put(&mut out, y * w + x, c, v);
                    }
                }
            }
        }
        (10, 1) => {
            // Three 10-bit samples per 32-bit word, padding in the low bits.
            let per_row = (w * ch).div_ceil(3);
            for y in 0..h {
                for s in 0..w * ch {
                    let word = u32_at(data + (y * per_row + s / 3) * 4)?;
                    let v = (word >> (22 - (s % 3) * 10)) & 0x3ff;
                    put(&mut out, y * w + s / ch, s % ch, (v >> 2) as u8);
                }
            }
        }
        (16, _) => {
            for y in 0..h {
                for x in 0..w {
                    for c in 0..ch {
                        let v = u16_at(data + ((y * w + x) * ch + c) * 2)?;
                        put(&mut out, y * w + x, c, (v >> 8) as u8);
                    }
                }
            }
        }
        _ => return Err(format!("{bits}-bit DPX (packing {packing}) isn't supported")),
    }
    Ok((out, w as u32, h as u32))
}

fn dpx(path: &Path) -> Result<Art, String> {
    let (rgba, w, h) = decode_dpx(&read_capped(path)?)?;
    Ok(Art::Still(still(rgba, w, h)?, "dpx"))
}

/// Cineon: 10-bit RGB packed like DPX method A. Shown as stored
/// (log-encoded), not converted to linear.
pub fn decode_cineon(b: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let u32_at = |o: usize| b.get(o..o + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]])).ok_or("short header");
    if u32_at(0)? != 0x802A_5FD7 {
        return Err("not a Cineon file".into());
    }
    let data = u32_at(4)? as usize;
    let (w, h) = (u32_at(200)? as usize, u32_at(204)? as usize);
    if w == 0 || h == 0 || w * h > 100_000_000 {
        return Err("bad Cineon size".into());
    }
    let mut out = vec![255u8; w * h * 4];
    for px in 0..w * h {
        let word = u32_at(data + px * 4)?;
        for c in 0..3 {
            out[px * 4 + c] = (((word >> (22 - c * 10)) & 0x3ff) >> 2) as u8;
        }
    }
    Ok((out, w as u32, h as u32))
}

fn cineon(path: &Path) -> Result<Art, String> {
    let (rgba, w, h) = decode_cineon(&read_capped(path)?)?;
    Ok(Art::Still(still(rgba, w, h)?, "cineon (log, as stored)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_huge_claimed_canvas_is_refused_before_decoding() {
        let mut header = vec![0u8; 160];
        header[4..6].copy_from_slice(&0xA5E0u16.to_le_bytes());
        header[6..8].copy_from_slice(&1u16.to_le_bytes());
        header[8..10].copy_from_slice(&60000u16.to_le_bytes());
        header[10..12].copy_from_slice(&60000u16.to_le_bytes());
        let path = std::env::temp_dir().join(format!("pry-art-{}.aseprite", std::process::id()));
        std::fs::write(&path, &header).unwrap();
        let err = aseprite(&path).err().unwrap();
        assert!(err.contains("more than pry can hold"), "{err}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn sgi_verbatim_and_rle() {
        // 2 x 2 RGB, verbatim. Rows bottom-up: bottom row first.
        let mut b = vec![0u8; 512];
        b[0..2].copy_from_slice(&474u16.to_be_bytes());
        b[2] = 0;
        b[3] = 1;
        b[4..6].copy_from_slice(&3u16.to_be_bytes());
        b[6..8].copy_from_slice(&2u16.to_be_bytes());
        b[8..10].copy_from_slice(&2u16.to_be_bytes());
        b[10..12].copy_from_slice(&3u16.to_be_bytes());
        // R plane: bottom row 10,20 top row 30,40; G and B zero.
        b.extend_from_slice(&[10, 20, 30, 40, 0, 0, 0, 0, 0, 0, 0, 0]);
        let (px, w, h) = decode_sgi(&b).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(px[0], 30, "top-left comes from the top (last) row");
        assert_eq!(px[8], 10);
        // The same image, RLE: one literal run per row.
        let mut r = b[..512].to_vec();
        r[2] = 1;
        let rows = 2 * 3;
        let table_end = 512 + rows * 8;
        let mut data = Vec::new();
        let mut starts = Vec::new();
        for (c, vals) in [[[10, 20], [30, 40]], [[0, 0], [0, 0]], [[0, 0], [0, 0]]].iter().enumerate() {
            for (y, row) in vals.iter().enumerate() {
                starts.push((c * 2 + y, table_end + data.len()));
                data.extend_from_slice(&[0x82, row[0], row[1], 0]);
            }
        }
        r.resize(table_end, 0);
        for (k, s) in starts {
            r[512 + k * 4..512 + k * 4 + 4].copy_from_slice(&(s as u32).to_be_bytes());
        }
        r.extend_from_slice(&data);
        assert_eq!(decode_sgi(&r).unwrap().0, px);
    }

    #[test]
    fn dpx_10_bit_packed() {
        let mut b = vec![0u8; 2048];
        b[0..4].copy_from_slice(b"SDPX");
        b[4..8].copy_from_slice(&2048u32.to_be_bytes());
        b[772..776].copy_from_slice(&1u32.to_be_bytes());
        b[776..780].copy_from_slice(&1u32.to_be_bytes());
        b[800] = 50;
        b[803] = 10;
        b[804..806].copy_from_slice(&1u16.to_be_bytes());
        // R=1023, G=512, B=0 in one word, padding in the low 2 bits.
        let word: u32 = (1023 << 22) | (512 << 12);
        b.extend_from_slice(&word.to_be_bytes());
        let (px, w, h) = decode_dpx(&b).unwrap();
        assert_eq!((w, h), (1, 1));
        assert_eq!(&px[..4], &[255, 128, 0, 255]);
    }

    #[test]
    fn cineon_packed() {
        let mut b = vec![0u8; 1024];
        b[0..4].copy_from_slice(&0x802A_5FD7u32.to_be_bytes());
        b[4..8].copy_from_slice(&1024u32.to_be_bytes());
        b[200..204].copy_from_slice(&1u32.to_be_bytes());
        b[204..208].copy_from_slice(&1u32.to_be_bytes());
        b.extend_from_slice(&((1023u32 << 22) | (4 << 2)).to_be_bytes());
        let (px, _, _) = decode_cineon(&b).unwrap();
        assert_eq!(&px[..4], &[255, 0, 1, 255]);
    }

    #[test]
    fn zipped_previews_and_svgz() {
        use std::io::Write;
        let d = std::env::temp_dir().join(format!("pry-art-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        for (ext, inner) in [("ora", "mergedimage.png"), ("kra", "mergedimage.png"), ("sketch", "previews/preview.png"), ("procreate", "QuickLook/Thumbnail.png")] {
            let p = d.join(format!("x.{ext}"));
            let mut w = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
            w.start_file(inner, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&png).unwrap();
            w.finish().unwrap();
            match open(&p, "zip", ext, b"PK") {
                Some(Ok(Art::Still(img, _))) => assert_eq!((img.width, img.height), (3, 2), "{ext}"),
                _ => panic!("{ext} didn't open"),
            }
        }
        // A clip file: some bytes, then the preview PNG.
        let clip = d.join("x.clip");
        let mut c = b"CSFCHUNK....".to_vec();
        c.extend_from_slice(&png);
        c.extend_from_slice(b"trailing");
        std::fs::write(&clip, &c).unwrap();
        assert!(matches!(open(&clip, "binary", "clip", &c), Some(Ok(Art::Still(_, _)))));
        let svgz = d.join("x.svgz");
        let mut gz = flate2::write::GzEncoder::new(std::fs::File::create(&svgz).unwrap(), flate2::Compression::default());
        gz.write_all(b"<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
        gz.finish().unwrap();
        assert!(matches!(open(&svgz, "gzip", "svgz", &[0x1f, 0x8b]), Some(Ok(Art::Svg(s))) if s.starts_with(b"<svg")));
        assert!(matches!(open(&d.join("y.xcf"), "binary", "xcf", b"gimp xcf v011"), Some(Err(_))));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
