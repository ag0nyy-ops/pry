// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! Audio waveform: peaks decoded by a bundled ffmpeg process, off the UI
//! thread, drawn progressively while playback is already running.
//!
//! ffmpeg resamples to 8 kHz mono s16. Every 256 samples (32 ms) become one
//! min/max bucket. At draw time buckets are merged to about one pair per
//! pixel column. Finished peaks are cached by path, size and mtime.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

const RATE: u32 = 8000;
const BUCKET: usize = 256;
pub const BUCKETS_PER_SEC: f64 = RATE as f64 / BUCKET as f64;
const CACHE_MAGIC: &[u8; 8] = b"prypeak1";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Default)]
pub struct Peaks {
    pub data: Vec<[i16; 2]>,
    pub done: bool,
    pub failed: Option<String>,
}

pub struct Waveform {
    pub peaks: Arc<Mutex<Peaks>>,
    child: Arc<Mutex<Option<Child>>>,
}

impl Waveform {
    pub fn start(path: &Path, ffmpeg: Option<PathBuf>, repaint: impl Fn() + Send + 'static) -> Waveform {
        let peaks = Arc::new(Mutex::new(Peaks::default()));
        let child = Arc::new(Mutex::new(None));
        let (p, c, path) = (peaks.clone(), child.clone(), path.to_path_buf());
        std::thread::Builder::new()
            .name("peaks".into())
            .spawn(move || {
                let key = cache_key(&path);
                if let Some(data) = key.as_ref().and_then(|k| read_cache(k)) {
                    let mut g = p.lock().unwrap();
                    g.data = data;
                    g.done = true;
                    drop(g);
                    repaint();
                    return;
                }
                match decode(&path, ffmpeg, &p, &c, &repaint) {
                    Ok(()) => {
                        let g = p.lock().unwrap();
                        if let Some(k) = key {
                            write_cache(&k, &g.data);
                        }
                    }
                    Err(e) => p.lock().unwrap().failed = Some(e),
                }
                p.lock().unwrap().done = true;
                repaint();
            })
            .ok();
        Waveform { peaks, child }
    }

    /// Draws the waveform and playhead. Returns a seek target in seconds if
    /// the user clicked or dragged.
    pub fn ui(&self, ui: &mut egui::Ui, rect: Rect, position: f64, duration: f64) -> Option<f64> {
        let area = rect.shrink2(Vec2::new(24.0, rect.height() * 0.18));
        let resp = ui.interact(area, ui.scope_id().with("wave"), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        let mid = area.center().y;
        let half = area.height() / 2.0;
        let white = Color32::from_gray(235);

        let g = self.peaks.lock().unwrap();
        let total = if duration > 0.0 { duration * BUCKETS_PER_SEC } else { g.data.len() as f64 };
        let ppp = ui.ctx().pixels_per_point();
        let cols = (area.width() * ppp).floor().max(1.0) as usize;
        if total > 0.0 && !g.data.is_empty() {
            let per_col = total / cols as f64;
            let col_w = 1.0 / ppp;
            for col in 0..cols {
                let a = (col as f64 * per_col) as usize;
                let b = (((col + 1) as f64 * per_col) as usize).max(a + 1);
                if a >= g.data.len() {
                    break;
                }
                let (mut lo, mut hi) = (i16::MAX, i16::MIN);
                for pk in &g.data[a..b.min(g.data.len())] {
                    lo = lo.min(pk[0]);
                    hi = hi.max(pk[1]);
                }
                let x = area.min.x + col as f32 * col_w;
                let top = mid - hi as f32 / 32768.0 * half;
                let bot = mid - lo as f32 / 32768.0 * half;
                let r = Rect::from_min_max(Pos2::new(x, top.min(mid - 0.5)), Pos2::new(x + col_w, bot.max(mid + 0.5)));
                painter.rect_filled(r, 0.0, white);
            }
        } else {
            painter.line_segment([Pos2::new(area.min.x, mid), Pos2::new(area.max.x, mid)], Stroke::new(1.0, Color32::from_gray(60)));
        }
        if let Some(e) = &g.failed {
            painter.text(area.left_top(), egui::Align2::LEFT_TOP, format!("no waveform: {e}"), egui::FontId::proportional(13.0), Color32::from_gray(140));
        }
        drop(g);

        if duration > 0.0 {
            let x = area.min.x + (position / duration).clamp(0.0, 1.0) as f32 * area.width();
            painter.line_segment([Pos2::new(x, rect.min.y + 8.0), Pos2::new(x, rect.max.y - 8.0)], Stroke::new(1.5, Color32::from_gray(150)));
            painter.text(
                Pos2::new(area.min.x, rect.max.y - 10.0),
                egui::Align2::LEFT_BOTTOM,
                format!("{} / {}", clock(position), clock(duration)),
                egui::FontId::monospace(12.0),
                Color32::from_gray(150),
            );
        }
        if duration > 0.0 && (resp.clicked() || resp.dragged()) {
            if let Some(p) = resp.interact_pointer_pos() {
                let t = ((p.x - area.min.x) / area.width()).clamp(0.0, 1.0) as f64;
                return Some(t * duration);
            }
        }
        None
    }
}

impl Drop for Waveform {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn decode(
    path: &Path,
    ffmpeg: Option<PathBuf>,
    peaks: &Mutex<Peaks>,
    child_slot: &Mutex<Option<Child>>,
    repaint: &dyn Fn(),
) -> Result<(), String> {
    let exe = ffmpeg.ok_or("ffmpeg.exe not found")?;
    // An argument array, never a shell string.
    let mut child = Command::new(exe)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-ac", "1", "-ar", &RATE.to_string(), "-f", "s16le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("couldn't start ffmpeg: {e}"))?;
    let mut out = child.stdout.take().unwrap();
    *child_slot.lock().unwrap() = Some(child);

    let mut buf = vec![0u8; BUCKET * 2 * 64];
    let mut carry: Vec<u8> = Vec::new();
    let mut last = std::time::Instant::now();
    let mut batch = Vec::new();
    loop {
        let n = match out.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        carry.extend_from_slice(&buf[..n]);
        let whole = carry.len() / (BUCKET * 2) * (BUCKET * 2);
        batch.extend(carry[..whole].chunks_exact(BUCKET * 2).map(bucket));
        carry.drain(..whole);
        if last.elapsed().as_millis() > 50 {
            peaks.lock().unwrap().data.append(&mut batch);
            repaint();
            last = std::time::Instant::now();
        }
    }
    if carry.len() >= 2 {
        batch.push(bucket(&carry[..carry.len() / 2 * 2]));
    }
    peaks.lock().unwrap().data.append(&mut batch);
    let status = child_slot.lock().unwrap().take().map(|mut c| c.wait());
    match status {
        Some(Ok(s)) if s.success() => Ok(()),
        Some(Ok(s)) => Err(format!("ffmpeg exited with {s}")),
        Some(Err(e)) => Err(e.to_string()),
        None => Err("cancelled".into()),
    }
}

fn bucket(bytes: &[u8]) -> [i16; 2] {
    let (mut lo, mut hi) = (i16::MAX, i16::MIN);
    for s in bytes.chunks_exact(2) {
        let v = i16::from_le_bytes([s[0], s[1]]);
        lo = lo.min(v);
        hi = hi.max(v);
    }
    [lo, hi]
}

fn fnv(bytes: &[u8], mut h: u64) -> u64 {
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

fn cache_key(path: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut h = fnv(full.to_string_lossy().to_lowercase().as_bytes(), 0xcbf2_9ce4_8422_2325);
    h = fnv(&meta.len().to_le_bytes(), h);
    h = fnv(&mtime.to_le_bytes(), h);
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("pry").join("peaks");
    Some(dir.join(format!("{h:016x}.bin")))
}

fn read_cache(file: &Path) -> Option<Vec<[i16; 2]>> {
    let b = std::fs::read(file).ok()?;
    let body = b.strip_prefix(CACHE_MAGIC)?;
    Some(body.chunks_exact(4).map(|c| [i16::from_le_bytes([c[0], c[1]]), i16::from_le_bytes([c[2], c[3]])]).collect())
}

fn write_cache(file: &Path, data: &[[i16; 2]]) {
    let Some(dir) = file.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let mut b = CACHE_MAGIC.to_vec();
    for p in data {
        b.extend_from_slice(&p[0].to_le_bytes());
        b.extend_from_slice(&p[1].to_le_bytes());
    }
    // Write to a temp name and rename, so a crash never leaves half a cache.
    let tmp = file.with_extension("tmp");
    if std::fs::write(&tmp, b).is_ok() {
        let _ = std::fs::rename(tmp, file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_min_max() {
        let samples: Vec<u8> = [-5i16, 7, 0, -32768, 32767].iter().flat_map(|s| s.to_le_bytes()).collect();
        assert_eq!(bucket(&samples), [-32768, 32767]);
    }

    #[test]
    fn clock_format() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(61.9), "1:01");
        assert_eq!(clock(3725.0), "1:02:05");
    }

    #[test]
    fn cache_roundtrip() {
        let dir = std::env::temp_dir().join(format!("pry-test-{}", std::process::id()));
        let f = dir.join("x.bin");
        let data = vec![[-1i16, 1], [-300, 200]];
        write_cache(&f, &data);
        assert_eq!(read_cache(&f), Some(data));
        let _ = std::fs::remove_dir_all(dir);
    }
}
