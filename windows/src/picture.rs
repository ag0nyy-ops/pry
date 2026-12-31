// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! The image viewer (v0.4): decoding and the on-screen view.
//! Spec: docs/image-viewer.md.
//!
//! Decoding runs on a worker thread:
//! 1. Windows Imaging Component, the OS's own decoders: png, jpeg, gif, bmp,
//!    tiff, ico, jpeg-xr, dds, webp, plus whatever codecs are installed
//!    (HEIF, AVIF, RAW, JPEG XL). pry ships none of these.
//! 2. The `image` crate for what WIC can't read: tga, hdr, exr, qoi, pnm.
//!
//! EXIF orientation is applied, so phone photos stand the right way up.
//! Huge images are scaled down while decoding (at most 8192 px a side and
//! 40 megapixels), so a 200 MP scan can't eat the machine.

use std::path::Path;

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Vec2};

pub const MAX_SIDE: u32 = 8192;
pub const MAX_PIXELS: u64 = 40_000_000;

/// A decoded image, straight (not premultiplied) RGBA8.
pub struct Decoded {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Size in the file, before any scaling (after orientation).
    pub full_width: u32,
    pub full_height: u32,
    pub frames: u32,
    pub via: &'static str,
}

/// The size to decode at: the full size, or scaled down to fit the limits.
pub fn fit_limits(w: u32, h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (w, h);
    }
    let mut s = 1.0f64;
    s = s.min(MAX_SIDE as f64 / w.max(h) as f64);
    s = s.min((MAX_PIXELS as f64 / (w as f64 * h as f64)).sqrt());
    if s >= 1.0 {
        return (w, h);
    }
    (((w as f64 * s).floor() as u32).max(1), ((h as f64 * s).floor() as u32).max(1))
}

/// Decodes `path`, trying WIC first.
pub fn decode(path: &Path) -> Result<Decoded, String> {
    let wic_err = match wic::decode(path) {
        Ok(d) => return Ok(d),
        Err(e) => e,
    };
    match decode_with_crate(path) {
        Ok(d) => Ok(d),
        Err(e) => Err(format!("{wic_err}; {e}")),
    }
}

fn decode_with_crate(path: &Path) -> Result<Decoded, String> {
    let img = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    let (fw, fh) = (img.width(), img.height());
    let (w, h) = fit_limits(fw, fh);
    let img = if (w, h) != (fw, fh) { img.resize_exact(w, h, image::imageops::FilterType::Triangle) } else { img };
    Ok(Decoded { rgba: img.to_rgba8().into_raw(), width: w, height: h, full_width: fw, full_height: fh, frames: 1, via: "image crate" })
}

/// Applies an EXIF orientation (1 to 8) to an RGBA buffer.
pub fn orient(rgba: Vec<u8>, w: u32, h: u32, orientation: u16) -> (Vec<u8>, u32, u32) {
    if !(2..=8).contains(&orientation) {
        return (rgba, w, h);
    }
    let (w, h) = (w as usize, h as usize);
    // Orientations 5 to 8 swap width and height.
    let (ow, oh) = if orientation >= 5 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; rgba.len()];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match orientation {
                2 => (w - 1 - x, y),         // mirror horizontal
                3 => (w - 1 - x, h - 1 - y), // rotate 180
                4 => (x, h - 1 - y),         // mirror vertical
                5 => (y, x),                 // transpose
                6 => (h - 1 - y, x),         // rotate 90 clockwise
                7 => (h - 1 - y, w - 1 - x), // transverse
                _ => (y, w - 1 - x),         // 8: rotate 90 counter-clockwise
            };
            let s = (y * w + x) * 4;
            let d = (ny * ow + nx) * 4;
            out[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
        }
    }
    (out, ow as u32, oh as u32)
}

mod wic {
    use super::{fit_limits, orient, Decoded};
    use std::path::Path;
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;

    pub fn decode(path: &Path) -> Result<Decoded, String> {
        unsafe {
            // A worker thread of our own: MTA is fine. S_FALSE (already
            // initialised) is fine too.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let r = decode_inner(path).map_err(|e| format!("Windows can't decode it ({})", e.message()));
            r
        }
    }

    unsafe fn decode_inner(path: &Path) -> windows::core::Result<Decoded> {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frames = decoder.GetFrameCount().unwrap_or(1).max(1);
        let frame = decoder.GetFrame(0)?;
        let (mut fw, mut fh) = (0u32, 0u32);
        frame.GetSize(&mut fw, &mut fh)?;
        let orientation = orientation(&frame).unwrap_or(1);
        let (w, h) = fit_limits(fw, fh);
        let mut src: IWICBitmapSource = frame.cast()?;
        if (w, h) != (fw, fh) {
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(&src, w, h, WICBitmapInterpolationModeFant)?;
            src = scaler.cast()?;
        }
        let conv = factory.CreateFormatConverter()?;
        conv.Initialize(&src, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let stride = w * 4;
        let mut rgba = vec![0u8; stride as usize * h as usize];
        conv.CopyPixels(std::ptr::null(), stride, &mut rgba)?;
        let (rgba, w, h) = orient(rgba, w, h, orientation);
        let (fw, fh) = if orientation >= 5 { (fh, fw) } else { (fw, fh) };
        Ok(Decoded { rgba, width: w, height: h, full_width: fw, full_height: fh, frames, via: "Windows Imaging Component" })
    }

    unsafe fn orientation(frame: &IWICBitmapFrameDecode) -> Option<u16> {
        let reader = frame.GetMetadataQueryReader().ok()?;
        // The photo-metadata policy works across jpeg, tiff, heif and raw.
        for q in ["System.Photo.Orientation", "/app1/ifd/{ushort=274}", "/ifd/{ushort=274}"] {
            let mut v = PROPVARIANT::default();
            if reader.GetMetadataByName(&HSTRING::from(q), &mut v).is_ok() {
                // Orientation is a small integer; nothing to free.
                let inner = &v.Anonymous.Anonymous;
                let o = match inner.vt.0 {
                    18 => Some(inner.Anonymous.uiVal),        // VT_UI2
                    2 => Some(inner.Anonymous.iVal as u16),   // VT_I2
                    19 => Some(inner.Anonymous.ulVal as u16), // VT_UI4
                    3 => Some(inner.Anonymous.lVal as u16),   // VT_I4
                    _ => None,
                };
                if let Some(o) = o.filter(|o| (1..=8).contains(o)) {
                    return Some(o);
                }
            }
        }
        None
    }
}

// ---------------------------------------------------------------------------
// Animation (v0.6): gif, apng and animated webp, decoded frame by frame.

/// Memory cap for all frames together; longer animations stop at the cap.
pub const MAX_ANIM_BYTES: u64 = 512 << 20;

pub struct Frames {
    /// Full-canvas RGBA frames and how long each shows, in ms.
    pub frames: Vec<(Vec<u8>, u32)>,
    pub width: u32,
    pub height: u32,
    /// Frames in the file, when more than were kept.
    pub cut_at: Option<usize>,
}

/// `None` when the file isn't animated (or isn't gif/png/webp), so the still
/// decoder handles it.
pub fn decode_animation(path: &Path) -> Option<Result<Frames, String>> {
    use image::{AnimationDecoder, ImageDecoder};
    // Checked against the header, before the canvas is allocated.
    let limits = || {
        let mut l = image::Limits::default();
        (l.max_image_width, l.max_image_height) = (Some(MAX_SIDE), Some(MAX_SIDE));
        l
    };
    let head = {
        let mut f = std::fs::File::open(path).ok()?;
        let mut h = [0u8; 16];
        std::io::Read::read(&mut f, &mut h).ok()?;
        h
    };
    let reader = || std::io::BufReader::new(std::fs::File::open(path).ok().unwrap());
    let frames: Box<dyn Iterator<Item = image::ImageResult<image::Frame>>> = if head.starts_with(b"GIF8") {
        let mut d = image::codecs::gif::GifDecoder::new(reader()).ok()?;
        d.set_limits(limits()).ok()?;
        Box::new(d.into_frames().into_iter())
    } else if head.starts_with(b"\x89PNG") {
        let d = image::codecs::png::PngDecoder::with_limits(reader(), limits()).ok()?;
        if !d.is_apng().ok()? {
            return None;
        }
        Box::new(d.apng().ok()?.into_frames().into_iter())
    } else if head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" {
        let mut d = image::codecs::webp::WebPDecoder::new(reader()).ok()?;
        d.set_limits(limits()).ok()?;
        if !d.has_animation() {
            return None;
        }
        Box::new(d.into_frames().into_iter())
    } else {
        return None;
    };
    let mut out = Vec::new();
    let (mut w, mut h, mut bytes, mut total) = (0, 0, 0u64, 0usize);
    let mut cut = false;
    for f in frames {
        let f = match f {
            Ok(f) => f,
            Err(e) if out.is_empty() => return Some(Err(e.to_string())),
            Err(_) => break,
        };
        total += 1;
        if cut {
            continue;
        }
        let (n, d) = f.delay().numer_denom_ms();
        // Browsers treat 0 and 10 ms as 100 ms; so does pry.
        let ms = if d == 0 { 100 } else { n / d };
        let ms = if ms <= 10 { 100 } else { ms };
        let buf = f.into_buffer();
        (w, h) = (buf.width(), buf.height());
        if w > MAX_SIDE || h > MAX_SIDE {
            return None;
        }
        bytes += buf.as_raw().len() as u64;
        if bytes > MAX_ANIM_BYTES {
            cut = true;
            continue;
        }
        out.push((buf.into_raw(), ms));
    }
    if out.len() < 2 {
        return None;
    }
    let cut_at = (total > out.len()).then_some(total);
    Some(Ok(Frames { frames: out, width: w, height: h, cut_at }))
}

pub struct Anim {
    pub textures: Vec<egui::TextureHandle>,
    pub delays: Vec<u32>,
    pub playing: bool,
    pub frame: usize,
    next_at: std::time::Instant,
    pub cut_at: Option<usize>,
}

impl Anim {
    /// Advances the frame clock; returns how long until the next frame.
    fn tick(&mut self) -> Option<std::time::Duration> {
        if !self.playing {
            return None;
        }
        let now = std::time::Instant::now();
        while now >= self.next_at {
            self.frame = (self.frame + 1) % self.textures.len();
            self.next_at += std::time::Duration::from_millis(self.delays[self.frame] as u64);
            // After a long stall (window hidden), don't race to catch up.
            if now.duration_since(self.next_at).as_secs() > 1 {
                self.next_at = now;
            }
        }
        Some(self.next_at - now)
    }

    pub fn toggle(&mut self) {
        self.playing = !self.playing;
        self.next_at = std::time::Instant::now() + std::time::Duration::from_millis(self.delays[self.frame] as u64);
    }
}

// ---------------------------------------------------------------------------
// The view

/// Background behind transparent pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Backdrop {
    Checker,
    Black,
    White,
}

impl Backdrop {
    pub fn next(self) -> Backdrop {
        match self {
            Backdrop::Checker => Backdrop::Black,
            Backdrop::Black => Backdrop::White,
            Backdrop::White => Backdrop::Checker,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Backdrop::Checker => "checker",
            Backdrop::Black => "black",
            Backdrop::White => "white",
        }
    }
}

/// Zoom steps when not fitting to the window.
pub const ZOOMS: &[f32] = &[0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0];

/// The next zoom step from `current` in direction `dir` (+1 or -1).
pub fn step_zoom(current: f32, dir: i32) -> f32 {
    if dir > 0 {
        ZOOMS.iter().copied().find(|&z| z > current * 1.001).unwrap_or(*ZOOMS.last().unwrap())
    } else {
        ZOOMS.iter().rev().copied().find(|&z| z < current * 0.999).unwrap_or(ZOOMS[0])
    }
}

/// Scale that fits `img` inside `view`. Small images stay at 100%.
pub fn fit_scale(img: Vec2, view: Vec2) -> f32 {
    if img.x <= 0.0 || img.y <= 0.0 {
        return 1.0;
    }
    (view.x / img.x).min(view.y / img.y).min(1.0)
}

pub struct View {
    pub texture: egui::TextureHandle,
    /// Size of the decoded pixels, and of the image in the file.
    pub size: [u32; 2],
    pub full: [u32; 2],
    pub frames: u32,
    pub format: String,
    /// Which decoder read it (for --bench).
    pub via: &'static str,
    /// None = fit to window; Some(z) = z screen pixels per image pixel
    /// (in points, relative to the full-size image).
    pub zoom: Option<f32>,
    /// Pan offset of the image centre from the view centre, in points.
    pub pan: Vec2,
    /// The scale actually used last frame, for stepping out of fit.
    pub shown_scale: f32,
    /// Set for animated gif, apng and webp (v0.6).
    pub anim: Option<Anim>,
}

impl View {
    pub fn new(ctx: &egui::Context, d: Decoded, format: String) -> View {
        let image = egui::ColorImage::from_rgba_unmultiplied([d.width as usize, d.height as usize], &d.rgba);
        let texture = ctx.load_texture("picture", image, egui::TextureOptions::LINEAR);
        View {
            texture,
            size: [d.width, d.height],
            full: [d.full_width, d.full_height],
            frames: d.frames,
            via: d.via,
            format,
            zoom: None,
            pan: Vec2::ZERO,
            shown_scale: 1.0,
            anim: None,
        }
    }

    /// An animation: one texture per frame, playing from the start.
    pub fn animated(ctx: &egui::Context, f: Frames, format: String) -> View {
        let textures: Vec<egui::TextureHandle> = f
            .frames
            .iter()
            .enumerate()
            .map(|(i, (rgba, _))| {
                let img = egui::ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], rgba);
                ctx.load_texture(format!("anim-{i}"), img, egui::TextureOptions::LINEAR)
            })
            .collect();
        let delays: Vec<u32> = f.frames.iter().map(|x| x.1).collect();
        let first = delays[0];
        View {
            texture: textures[0].clone(),
            size: [f.width, f.height],
            full: [f.width, f.height],
            frames: textures.len() as u32,
            via: "image crate",
            format,
            zoom: None,
            pan: Vec2::ZERO,
            shown_scale: 1.0,
            anim: Some(Anim { textures, delays, playing: true, frame: 0, next_at: std::time::Instant::now() + std::time::Duration::from_millis(first as u64), cut_at: f.cut_at }),
        }
    }

    pub fn zoom_label(&self) -> String {
        match self.zoom {
            None => "fit".into(),
            Some(z) => format!("{}%", (z * 100.0).round() as i32),
        }
    }

    pub fn step(&mut self, dir: i32) {
        self.zoom = Some(step_zoom(self.zoom.unwrap_or(self.shown_scale), dir));
    }

    pub fn fit(&mut self) {
        self.zoom = None;
        self.pan = Vec2::ZERO;
    }

    /// Fit or 100%, as a double-click does.
    pub fn toggle_actual(&mut self) {
        if self.zoom.is_none() && (self.shown_scale - 1.0).abs() > 0.001 {
            self.zoom = Some(1.0);
        } else {
            self.fit();
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, rect: Rect, backdrop: Backdrop) {
        let painter = ui.painter_at(rect);
        let full = Vec2::new(self.full[0] as f32, self.full[1] as f32);
        let scale = self.zoom.unwrap_or_else(|| fit_scale(full, rect.size() - Vec2::splat(16.0)));
        self.shown_scale = scale;
        let size = full * scale;

        // Drag pans; Ctrl+wheel zooms around the pointer.
        let resp = ui.interact(rect, ui.scope_id().with("picture"), Sense::click_and_drag());
        if resp.dragged() {
            self.pan += resp.drag_delta();
        }
        if resp.double_clicked() {
            self.toggle_actual();
        }
        let zoom_delta = ui.input(|i| i.zoom_delta());
        if resp.hovered() && (zoom_delta - 1.0).abs() > 0.001 {
            let before = scale;
            let after = (before * zoom_delta).clamp(ZOOMS[0], *ZOOMS.last().unwrap());
            if let Some(p) = resp.hover_pos() {
                // Keep the point under the cursor still.
                let from_centre = p - rect.center() - self.pan;
                self.pan -= from_centre * (after / before - 1.0);
            }
            self.zoom = Some(after);
        }
        // Keep at least part of the image in view; centre it when it fits.
        let slack = ((size - rect.size()) / 2.0).max(Vec2::ZERO);
        self.pan = self.pan.clamp(-slack, slack);
        let img_rect = Rect::from_center_size(rect.center() + self.pan, size);

        match backdrop {
            Backdrop::Black => {}
            Backdrop::White => {
                painter.rect_filled(img_rect, 0.0, Color32::WHITE);
            }
            Backdrop::Checker => checker(&painter, img_rect.intersect(rect)),
        }
        let tex = match &mut self.anim {
            Some(a) => {
                if let Some(wait) = a.tick() {
                    ui.ctx().request_repaint_after(wait);
                }
                a.textures[a.frame].id()
            }
            None => self.texture.id(),
        };
        painter.image(tex, img_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);

        // One plain line of facts, bottom left.
        let mut info = format!("{} × {} · {}", self.full[0], self.full[1], self.format);
        if self.size != self.full {
            info.push_str(&format!(" · shown at {} × {}", self.size[0], self.size[1]));
        }
        match &self.anim {
            Some(a) => {
                info.push_str(&format!(" · frame {} of {}", a.frame + 1, a.textures.len()));
                if let Some(n) = a.cut_at {
                    info.push_str(&format!(" (of {n}; the rest is over the memory cap)"));
                }
            }
            None if self.frames > 1 => info.push_str(&format!(" · first frame of {}", self.frames)),
            None => {}
        }
        let pos = rect.left_bottom() + Vec2::new(12.0, -10.0);
        let galley = painter.layout_no_wrap(info, FontId::monospace(12.0), Color32::from_gray(200));
        let bg = Rect::from_min_size(pos - Vec2::new(4.0, galley.size().y + 2.0), galley.size() + Vec2::new(8.0, 4.0));
        painter.rect_filled(bg, 0.0, Color32::from_black_alpha(170));
        painter.galley(pos - Vec2::new(0.0, galley.size().y), galley, Color32::from_gray(200));
    }
}

fn checker(painter: &egui::Painter, r: Rect) {
    if r.width() <= 0.0 || r.height() <= 0.0 {
        return;
    }
    const CELL: f32 = 8.0;
    painter.rect_filled(r, 0.0, Color32::from_gray(255));
    let cols = (r.width() / CELL).ceil() as i32;
    let rows = (r.height() / CELL).ceil() as i32;
    // A huge zoomed image could mean a lot of cells; above that, plain grey.
    if (cols as i64) * (rows as i64) > 40_000 {
        painter.rect_filled(r, 0.0, Color32::from_gray(230));
        return;
    }
    for y in 0..rows {
        for x in 0..cols {
            if (x + y) % 2 == 0 {
                let cell = Rect::from_min_size(r.min + Vec2::new(x as f32 * CELL, y as f32 * CELL), Vec2::splat(CELL)).intersect(r);
                painter.rect_filled(cell, 0.0, Color32::from_gray(222));
            }
        }
    }
}

/// Encodes a decoded image for the converter. `jpg` drops alpha onto white.
pub fn encode(d: &Decoded, ext: &str, out: &Path) -> Result<(), String> {
    let img = image::RgbaImage::from_raw(d.width, d.height, d.rgba.clone()).ok_or("bad pixel buffer")?;
    let f = std::fs::File::create(out).map_err(|e| e.to_string())?;
    let mut w = std::io::BufWriter::new(f);
    match ext {
        "png" => image::DynamicImage::ImageRgba8(img).write_to(&mut w, image::ImageFormat::Png),
        "jpg" => {
            let mut rgb = image::RgbImage::new(d.width, d.height);
            for (p, q) in img.pixels().zip(rgb.pixels_mut()) {
                let a = p[3] as u32;
                for c in 0..3 {
                    q[c] = ((p[c] as u32 * a + 255 * (255 - a)) / 255) as u8;
                }
            }
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, 90);
            rgb.write_with_encoder(enc)
        }
        "webp" => image::DynamicImage::ImageRgba8(img).write_to(&mut w, image::ImageFormat::WebP),
        _ => return Err(format!("can't write .{ext}")),
    }
    .map_err(|e| e.to_string())?;
    use std::io::Write;
    w.flush().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_keep_aspect() {
        assert_eq!(fit_limits(4000, 3000), (4000, 3000));
        assert_eq!(fit_limits(16384, 1000), (8192, 500));
        let (w, h) = fit_limits(20000, 10000); // 200 MP
        assert!(w as u64 * h as u64 <= MAX_PIXELS && w <= MAX_SIDE);
        assert!(((w as f64 / h as f64) - 2.0).abs() < 0.01);
    }

    #[test]
    fn orientation_moves_pixels() {
        // 2 x 1: red, green.
        let px = vec![255, 0, 0, 255, 0, 255, 0, 255];
        let (o, w, h) = orient(px.clone(), 2, 1, 6); // 90° clockwise -> 1 x 2
        assert_eq!((w, h), (1, 2));
        assert_eq!(&o[..4], &[255, 0, 0, 255]); // red on top
        let (o, _, _) = orient(px.clone(), 2, 1, 2); // mirrored
        assert_eq!(&o[..4], &[0, 255, 0, 255]);
        let (o, w, h) = orient(px.clone(), 2, 1, 8); // 90° counter-clockwise
        assert_eq!((w, h), (1, 2));
        assert_eq!(&o[..4], &[0, 255, 0, 255]); // green on top
        assert_eq!(orient(px.clone(), 2, 1, 1).0, px);
    }

    #[test]
    fn zoom_steps() {
        assert_eq!(step_zoom(1.0, 1), 1.5);
        assert_eq!(step_zoom(1.0, -1), 0.75);
        assert_eq!(step_zoom(0.42, 1), 0.5); // from a fit scale
        assert_eq!(step_zoom(16.0, 1), 16.0);
        assert_eq!(step_zoom(0.1, -1), 0.1);
        assert_eq!(fit_scale(Vec2::new(4000.0, 2000.0), Vec2::new(800.0, 800.0)), 0.2);
        assert_eq!(fit_scale(Vec2::new(100.0, 50.0), Vec2::new(800.0, 800.0)), 1.0);
    }

    #[test]
    fn crate_fallback_and_encode_round_trip() {
        let dir = std::env::temp_dir().join(format!("pry-picture-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A 3 x 2 half-transparent image through png and back.
        let d = Decoded { rgba: (0..24).map(|i| (i * 10) as u8).collect(), width: 3, height: 2, full_width: 3, full_height: 2, frames: 1, via: "test" };
        let png = dir.join("t.png");
        encode(&d, "png", &png).unwrap();
        let back = decode(&png).unwrap();
        assert_eq!((back.width, back.height), (3, 2));
        assert_eq!(back.rgba, d.rgba);
        let jpg = dir.join("t.jpg");
        encode(&d, "jpg", &jpg).unwrap();
        assert_eq!(decode(&jpg).map(|x| (x.width, x.height)).unwrap(), (3, 2));
        // tga has no WIC codec: the crate reads it.
        let tga = dir.join("t.tga");
        image::RgbaImage::from_raw(3, 2, d.rgba.clone()).unwrap().save(&tga).unwrap_or(());
        if tga.exists() {
            assert_eq!(decode(&tga).unwrap().via, "image crate");
        }
        assert!(decode(&dir.join("missing.png")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Regression: images must route to the viewer and decode, per format,
    /// through the same steps the open thread takes (detect, then decode).
    fn opens_as_image(ext: &str, write: impl FnOnce(&Path)) {
        let dir = std::env::temp_dir().join(format!("pry-open-{ext}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("sample.{ext}"));
        write(&path);
        let head = std::fs::read(&path).unwrap();
        let found = crate::detect::detect(&head[..head.len().min(crate::detect::HEAD_LEN)], ext);
        assert_eq!(found.kind, crate::detect::Kind::Image, "{ext} detected as {found:?}");
        let d = decode(&path).unwrap_or_else(|e| panic!("{ext} didn't decode: {e}"));
        assert_eq!((d.width, d.height), (8, 6), "{ext}");
        // WebP's Windows codec is an optional component (the "Webp Image
        // Extensions" app). Windows Server doesn't have it, so the CI runner
        // falls back to the image crate. Expect the OS decoder only where
        // Windows can decode the file itself; everything else must use it.
        let want = if ext == "webp" && wic::decode(&path).is_err() { "image crate" } else { "Windows Imaging Component" };
        assert_eq!(d.via, want, "{ext} decoded through the wrong decoder");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn sample_rgba() -> image::RgbaImage {
        image::RgbaImage::from_fn(8, 6, |x, y| image::Rgba([(x * 30) as u8, (y * 40) as u8, 128, 255]))
    }

    #[test]
    fn png_opens() {
        opens_as_image("png", |p| sample_rgba().save(p).unwrap());
    }

    #[test]
    fn jpg_opens() {
        opens_as_image("jpg", |p| image::DynamicImage::ImageRgba8(sample_rgba()).to_rgb8().save(p).unwrap());
    }

    #[test]
    fn gif_opens() {
        opens_as_image("gif", |p| sample_rgba().save(p).unwrap());
    }

    #[test]
    fn webp_opens() {
        opens_as_image("webp", |p| sample_rgba().save(p).unwrap());
    }

    #[test]
    fn heic_routes_to_the_viewer() {
        // No HEIC encoder exists to make one here; check routing by header.
        let mut head = vec![0, 0, 0, 0x18];
        head.extend_from_slice(b"ftypmif1\0\0\0\0mif1heic");
        assert_eq!(crate::detect::detect(&head, "heic").kind, crate::detect::Kind::Image);
        assert_eq!(crate::detect::detect(&head, "HEIC").kind, crate::detect::Kind::Image);
        // With a real file (PRY_TEST_HEIC=path), it must decode too. That
        // needs Windows' HEIF codec, which CI machines may not have.
        if let Some(p) = std::env::var_os("PRY_TEST_HEIC") {
            let d = decode(Path::new(&p)).expect("heic decodes");
            assert!(d.width > 0 && d.height > 0);
        }
    }

    #[test]
    fn gif_animation_frames_and_delays() {
        let dir = std::env::temp_dir().join(format!("pry-anim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.gif");
        {
            let f = std::fs::File::create(&path).unwrap();
            let mut enc = image::codecs::gif::GifEncoder::new(f);
            enc.set_repeat(image::codecs::gif::Repeat::Infinite).unwrap();
            for (i, ms) in [(0u8, 50u32), (1, 0), (2, 200)] {
                let img = image::RgbaImage::from_pixel(4, 3, image::Rgba([i * 100, 0, 0, 255]));
                let frame = image::Frame::from_parts(img, 0, 0, image::Delay::from_numer_denom_ms(ms, 1));
                enc.encode_frame(frame).unwrap();
            }
        }
        let f = decode_animation(&path).expect("animated").expect("decodes");
        assert_eq!((f.width, f.height, f.frames.len()), (4, 3, 3));
        let delays: Vec<u32> = f.frames.iter().map(|x| x.1).collect();
        assert_eq!(delays, vec![50, 100, 200], "0 ms shows as 100 ms, like browsers");
        assert_eq!(f.frames[1].0[0], 100, "frames keep their own pixels");
        // A still png isn't an animation.
        let png = dir.join("s.png");
        image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 0, 255])).save(&png).unwrap();
        assert!(decode_animation(&png).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A tiny file can claim a huge canvas; allocating it would abort pry.
    #[test]
    fn huge_animation_canvas_is_left_to_the_still_decoder() {
        let path = std::env::temp_dir().join(format!("pry-huge-{}.gif", std::process::id()));
        // A 65535 x 65535 screen holding two 1 x 1 frames.
        let mut gif = b"GIF89a\xff\xff\xff\xff\x80\0\0\0\0\0\xff\xff\xff".to_vec();
        for _ in 0..2 {
            gif.extend_from_slice(b"\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0");
        }
        gif.push(0x3b);
        std::fs::write(&path, gif).unwrap();
        let got = decode_animation(&path);
        std::fs::remove_file(&path).unwrap();
        assert!(got.is_none());
    }
}
