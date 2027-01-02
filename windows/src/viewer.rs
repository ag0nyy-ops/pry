// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! Text and hex views read straight from the file.
//!
//! Nothing is read up front. Only the rows on screen are read and decoded each
//! frame. The file isn't memory-mapped: a mapping would stop other programs
//! from rewriting it, and crashes the app if a drive or share goes away.
//! Text needs line positions, so a background thread scans the file once and
//! keeps a sparse index (every 256th line start); a row is found by jumping
//! to the nearest checkpoint and scanning forward. A 4 GB file costs a few MB
//! of index and opens instantly; the scrollbar grows while the scan runs.

use std::borrow::Cow;
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Vec2};

use crate::editor::{find_bar, Find};

pub enum Source {
    /// The open file and its length when it was opened.
    File(File, usize),
    Owned(Vec<u8>),
}

impl Source {
    pub fn len(&self) -> usize {
        match self {
            Source::File(_, len) => *len,
            Source::Owned(v) => v.len(),
        }
    }

    /// Up to `n` bytes at `off`: fewer at the end, or if the file has since
    /// shrunk or can't be read any more.
    fn read(&self, off: usize, n: usize) -> Cow<'_, [u8]> {
        let n = n.min(self.len().saturating_sub(off));
        match self {
            Source::Owned(v) => Cow::Borrowed(&v[off.min(v.len())..off.min(v.len()) + n]),
            Source::File(f, _) => {
                let mut buf = vec![0; n];
                let mut got = 0;
                while got < n {
                    match f.seek_read(&mut buf[got..], (off + got) as u64) {
                        Ok(0) | Err(_) => break,
                        Ok(k) => got += k,
                    }
                }
                buf.truncate(got);
                Cow::Owned(buf)
            }
        }
    }

    pub fn open(path: &Path) -> std::io::Result<Source> {
        let f = File::open(path)?;
        let len = usize::try_from(f.metadata()?.len()).unwrap_or(usize::MAX);
        Ok(Source::File(f, len))
    }
}

/// Reads forward through a source one block at a time.
struct Blocks<'a> {
    src: &'a Source,
    start: usize,
    block: Cow<'a, [u8]>,
}

impl<'a> Blocks<'a> {
    fn new(src: &'a Source) -> Blocks<'a> {
        Blocks { src, start: 0, block: Cow::Borrowed(&[]) }
    }

    /// The bytes from `pos` to the end of the block that holds it.
    fn from(&mut self, pos: usize) -> &[u8] {
        if pos < self.start || pos >= self.start + self.block.len() {
            self.start = pos;
            self.block = self.src.read(pos, 64 << 10);
        }
        &self.block[(pos - self.start).min(self.block.len())..]
    }

    /// Where the next line break at or after `pos` is, else the end.
    fn newline(&mut self, mut pos: usize) -> usize {
        loop {
            let chunk = self.from(pos);
            if chunk.is_empty() {
                return self.src.len();
            }
            if let Some(n) = memchr::memchr(b'\n', chunk) {
                return pos + n;
            }
            pos += chunk.len();
        }
    }
}

const STRIDE: u64 = 256;
const MAX_LINE_BYTES: usize = 4096;
const UTF16_LIMIT: usize = 64 << 20;

#[derive(Default)]
struct LineIndex {
    /// Byte offset of line `k * STRIDE`.
    checkpoints: Vec<u64>,
    lines: u64,
    done: bool,
}

/// A match: its byte offset and length, its line and where that line starts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    at: usize,
    len: usize,
    line: u64,
    line_start: usize,
}

/// A search on its own thread; dropping it stops it.
struct Search {
    rx: mpsc::Receiver<Option<Hit>>,
    cancel: Arc<AtomicBool>,
    query: String,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

const SEARCH_BLOCK: usize = 1 << 20;

/// The first (`back`: last) match of `q` that starts in `lo..hi`.
fn find_in(src: &Source, q: &[u8], mut lo: usize, mut hi: usize, back: bool, cancel: &AtomicBool) -> Option<usize> {
    while lo < hi && !cancel.load(Ordering::Relaxed) {
        let n = (hi - lo).min(SEARCH_BLOCK);
        let from = if back { hi - n } else { lo };
        // The overlap lets a match run past the block's last start.
        let block = src.read(from, n + q.len() - 1);
        let hit = if back { memchr::memmem::rfind(&block, q) } else { memchr::memmem::find(&block, q) };
        if let Some(i) = hit {
            return Some(from + i);
        }
        if back {
            hi = from;
        } else {
            lo = from + n;
        }
    }
    None
}

/// The match after `from` (`back`: starting before it), wrapping, as the
/// editor does. The line is counted from the nearest checkpoint, so it is
/// right even while the index is still being built.
fn search(src: &Source, index: &Mutex<LineIndex>, q: &[u8], from: usize, back: bool, cancel: &AtomicBool) -> Option<Hit> {
    let len = src.len();
    let (first, second) = if back { ((0, from), (from, len)) } else { ((from, len), (0, from)) };
    let at = find_in(src, q, first.0, first.1, back, cancel).or_else(|| find_in(src, q, second.0, second.1, back, cancel))?;
    let (mut pos, mut line) = {
        let ix = index.lock().unwrap();
        let k = ix.checkpoints.partition_point(|&c| c <= at as u64) - 1;
        (ix.checkpoints[k] as usize, k as u64 * STRIDE)
    };
    let mut line_start = pos;
    while pos < at {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let block = src.read(pos, (at - pos).min(SEARCH_BLOCK));
        if block.is_empty() {
            return None;
        }
        for nl in memchr::memchr_iter(b'\n', &block) {
            line += 1;
            line_start = pos + nl + 1;
        }
        pos += block.len();
    }
    Some(Hit { at, len: q.len(), line, line_start })
}

fn decode(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw).replace('\t', "    ")
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Text,
    Hex,
}

pub struct Viewer {
    src: Arc<Source>,
    pub mode: Mode,
    index: Arc<Mutex<LineIndex>>,
    stop: Arc<AtomicBool>,
    top: u64,
    scroll_px: f32,
    /// One plain line shown above the rows, e.g. why media failed.
    pub banner: Option<String>,
    /// Factor on the 13 px row font (the bar's zoom).
    pub zoom: f32,
    /// Bytes per hex row. Change it with [`Viewer::set_hex_width`].
    hex_width: usize,
    /// Ctrl+F, in the text view.
    find: Option<Find>,
    searching: Option<Search>,
    /// A match the line index hasn't reached yet.
    found: Option<Hit>,
    hit: Option<Hit>,
    message: Option<String>,
}

const FONT_PX: f32 = 13.0;

impl Viewer {
    pub fn new(src: Source, mode: Mode, repaint: impl Fn() + Send + 'static) -> Viewer {
        // UTF-16 text (with a BOM) is converted once, if it's not huge.
        let utf16 = mode == Mode::Text && src.len() <= UTF16_LIMIT && matches!(&*src.read(0, 2), [0xFF, 0xFE] | [0xFE, 0xFF]);
        let src = match (&mode, utf16.then(|| utf16_text(&src.read(0, src.len()))).flatten()) {
            (Mode::Text, Some(s)) => Source::Owned(s.into_bytes()),
            _ => src,
        };
        let src = Arc::new(src);
        let index = Arc::new(Mutex::new(LineIndex { checkpoints: vec![0], ..Default::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        if mode == Mode::Text {
            let (src, index, stop) = (src.clone(), index.clone(), stop.clone());
            std::thread::Builder::new()
                .name("line-index".into())
                .spawn(move || build_index(&src, &index, &stop, repaint))
                .ok();
        }
        Viewer { src, mode, index, stop, top: 0, scroll_px: 0.0, banner: None, zoom: 1.0, hex_width: 16, find: None, searching: None, found: None, hit: None, message: None }
    }

    pub fn len(&self) -> usize {
        self.src.len()
    }

    /// Changes bytes per hex row, keeping the byte at the top in view.
    pub fn set_hex_width(&mut self, width: usize) {
        let width = width.max(1);
        if width == self.hex_width {
            return;
        }
        let offset = self.top * self.hex_width as u64;
        self.top = offset / width as u64;
        self.hex_width = width;
    }

    fn total_rows(&self) -> u64 {
        match self.mode {
            Mode::Hex => (self.len() as u64).div_ceil(self.hex_width as u64).max(1),
            Mode::Text => {
                let ix = self.index.lock().unwrap();
                ix.lines.max(1)
            }
        }
    }

    /// Starts looking for the next (or previous) match, off the UI thread.
    fn find_next(&mut self, back: bool, repaint: impl Fn() + Send + 'static) {
        let Some(query) = self.find.as_ref().map(|f| f.query.clone()).filter(|q| !q.is_empty()) else { return };
        let from = self.hit.map_or(0, |h| if back { h.at } else { h.at + h.len });
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (src, index, stop, q) = (self.src.clone(), self.index.clone(), cancel.clone(), query.clone());
        std::thread::spawn(move || {
            let _ = tx.send(search(&src, &index, q.as_bytes(), from, back, &stop));
            repaint();
        });
        self.searching = Some(Search { rx, cancel, query });
        self.found = None;
        self.message = None;
    }

    /// Takes a finished search and, once the index reaches it, shows it.
    fn poll_search(&mut self, visible: u64) {
        if let Some(s) = &self.searching {
            if let Ok(res) = s.rx.try_recv() {
                if res.is_none() {
                    self.message = Some(format!("\"{}\" isn't in the file", s.query));
                }
                self.found = res;
                self.searching = None;
            }
        }
        let Some(h) = self.found else { return };
        let ready = {
            let ix = self.index.lock().unwrap();
            ix.done || ix.lines > h.line
        };
        if ready {
            if h.line < self.top || h.line >= self.top + visible {
                self.top = h.line.saturating_sub(5.min(visible / 2));
                self.scroll_px = 0.0;
            }
            self.hit = Some(h);
            self.found = None;
        }
    }

    /// The matched row cut into before, match and after. A match far along
    /// a long line starts the row near it: the view has no sideways scroll.
    fn hit_row(&self, h: Hit, cols: usize) -> (String, String, String) {
        let end = h.at + h.len;
        let mut from = h.line_start;
        if end - from > cols / 2 {
            from = from.max(h.at.saturating_sub(cols / 4));
            while from < h.at && self.src.read(from, 1).first().is_some_and(|b| b & 0xC0 == 0x80) {
                from += 1;
            }
        }
        let mut before = decode(&self.src.read(from, h.at - from));
        if from > h.line_start {
            before.insert(0, '…');
        }
        let rest = self.src.read(end, MAX_LINE_BYTES);
        let rest = rest.split(|&b| b == b'\n').next().unwrap_or_default();
        (before, decode(&self.src.read(h.at, h.len)), decode(rest.strip_suffix(b"\r").unwrap_or(rest)))
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let font = FontId::monospace(FONT_PX * self.zoom);
        let row_h = ui.fonts_mut(|f| f.row_height(&font)).ceil() + 2.0;
        let pad = 10.0;
        let mut body = rect.shrink2(Vec2::new(pad, 6.0));
        let fg = Color32::from_gray(230);
        let grey = Color32::from_gray(140);
        let painter = ui.painter_at(rect);

        if let Some(b) = &self.banner {
            painter.text(body.left_top(), egui::Align2::LEFT_TOP, b, FontId::proportional(14.0), fg);
            body.min.y += row_h + 8.0;
        }

        if self.mode == Mode::Text {
            let (open, f3, shift, esc) = ui.input_mut(|i| {
                let open = i.consume_key(egui::Modifiers::COMMAND, egui::Key::F);
                (open, i.key_pressed(egui::Key::F3), i.modifiers.shift, i.key_pressed(egui::Key::Escape))
            });
            if open {
                self.find.get_or_insert_with(Find::new).focus();
            }
            if esc {
                (self.find, self.searching, self.found, self.hit, self.message) = (None, None, None, None, None);
            }
            let (mut next, mut prev) = (f3 && !shift, f3 && shift);
            if let Some(f) = &mut self.find {
                let r = Rect::from_min_size(body.min, Vec2::new(body.width(), 28.0));
                let (n, p, x) = find_bar(ui, r, f);
                (next, prev) = (next || n, prev || p);
                let status = if self.searching.is_some() || self.found.is_some() { Some("searching…") } else { self.message.as_deref() };
                if let Some(s) = status {
                    painter.text(Pos2::new(x + 12.0, r.center().y), egui::Align2::LEFT_CENTER, s, FontId::proportional(13.0), grey);
                }
                body.min.y += r.height();
            }
            if next || prev {
                let c = ui.ctx().clone();
                self.find_next(prev, move || c.request_repaint());
            }
        }

        let bar_w = 8.0;
        let rows_rect = Rect::from_min_max(body.min, Pos2::new(body.max.x - bar_w - 4.0, body.max.y));
        let bar = Rect::from_min_max(Pos2::new(body.max.x - bar_w, body.min.y), body.max);
        let visible = ((rows_rect.height() / row_h).floor() as u64).max(1);
        self.poll_search(visible);
        let total = self.total_rows();
        let max_top = total.saturating_sub(visible);

        // Input: wheel, keys, scrollbar drag. A text field keeps its keys.
        let typing = ui.ctx().text_edit_focused();
        let resp = ui.interact(rect, ui.scope_id().with("viewer"), Sense::click_and_drag());
        let (wheel, keys) = ui.input(|i| {
            let k = |key| !typing && i.key_pressed(key);
            (
                i.smooth_scroll_delta.y,
                (
                    k(egui::Key::ArrowDown) as i64 - k(egui::Key::ArrowUp) as i64,
                    k(egui::Key::PageDown) as i64 - k(egui::Key::PageUp) as i64,
                    k(egui::Key::Home),
                    k(egui::Key::End),
                ),
            )
        });
        if resp.hovered() || resp.contains_pointer() {
            self.scroll_px -= wheel;
        }
        let mut top = self.top as i64;
        let whole = (self.scroll_px / row_h).trunc();
        if whole != 0.0 {
            top += whole as i64;
            self.scroll_px -= whole * row_h;
        }
        top += keys.0 * 3 + keys.1 * visible as i64;
        if keys.2 {
            top = 0;
        }
        if keys.3 {
            top = max_top as i64;
        }
        let bar_resp = ui.interact(bar, ui.scope_id().with("bar"), Sense::click_and_drag());
        if let Some(p) = bar_resp.interact_pointer_pos() {
            let t = ((p.y - bar.min.y) / bar.height()).clamp(0.0, 1.0) as f64;
            top = (t * max_top as f64) as i64;
        }
        self.top = (top.max(0) as u64).min(max_top);
        if self.top == 0 || self.top == max_top {
            self.scroll_px = 0.0;
        }

        // Scrollbar: hairline track, solid thumb.
        if total > visible {
            painter.rect_filled(bar, 0.0, Color32::from_gray(20));
            let h = (bar.height() * visible as f32 / total as f32).max(24.0);
            let y = bar.min.y + (bar.height() - h) * (self.top as f64 / max_top.max(1) as f64) as f32;
            painter.rect_filled(Rect::from_min_size(Pos2::new(bar.min.x, y), Vec2::new(bar_w, h)), 0.0, grey);
        }

        let rows = match self.mode {
            Mode::Hex => self.hex_rows(self.top, visible),
            Mode::Text => self.text_rows(self.top, visible),
        };
        let painter = ui.painter_at(rows_rect);
        let gutter = match self.mode {
            Mode::Text => {
                let digits = (total.max(1) as f64).log10().floor() as usize + 1;
                ui.fonts_mut(|f| f.glyph_width(&font, '0')) * (digits.max(3) as f32 + 2.0)
            }
            Mode::Hex => 0.0,
        };
        for (i, (num, text)) in rows.into_iter().enumerate() {
            let y = rows_rect.min.y + i as f32 * row_h;
            if let Some(n) = num {
                painter.text(Pos2::new(rows_rect.min.x, y), egui::Align2::LEFT_TOP, n, font.clone(), grey);
            }
            let x = rows_rect.min.x + gutter;
            let mut text = text;
            if let Some(h) = self.hit.filter(|h| h.line == self.top + i as u64) {
                let cols = ((rows_rect.max.x - x) / ui.fonts_mut(|f| f.glyph_width(&font, '0'))).max(8.0) as usize;
                let (before, found, after) = self.hit_row(h, cols);
                let width = |s: &str| painter.layout_no_wrap(s.to_string(), font.clone(), fg).size().x;
                let mark = Rect::from_min_size(Pos2::new(x + width(&before), y), Vec2::new(width(&found), row_h));
                painter.rect_filled(mark, 0.0, Color32::from_gray(80));
                text = before + &found + &after;
            }
            painter.text(Pos2::new(x, y), egui::Align2::LEFT_TOP, text, font.clone(), fg);
        }
    }

    fn hex_rows(&self, top: u64, count: u64) -> Vec<(Option<String>, String)> {
        let len = self.src.len();
        let width = if len > u32::MAX as usize { 12 } else { 8 };
        let per_row = self.hex_width;
        let first = top as usize * per_row;
        let shown = self.src.read(first, count as usize * per_row);
        let mut out = Vec::with_capacity(count as usize);
        for r in top..top + count {
            let start = r as usize * per_row;
            if start >= len && !(start == 0 && len == 0) {
                break;
            }
            let at = start - first;
            let chunk = &shown[at.min(shown.len())..(at + per_row).min(shown.len())];
            let mut s = format!("{start:0width$x}  ");
            for i in 0..per_row {
                match chunk.get(i) {
                    Some(b) => s.push_str(&format!("{b:02x} ")),
                    None => s.push_str("   "),
                }
                // An extra space after every 8 bytes, between groups.
                if i % 8 == 7 && i + 1 < per_row {
                    s.push(' ');
                }
            }
            s.push(' ');
            s.extend(chunk.iter().map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '.' }));
            out.push((None, s));
        }
        out
    }

    fn text_rows(&self, top: u64, count: u64) -> Vec<(Option<String>, String)> {
        let len = self.src.len();
        let mut blocks = Blocks::new(&self.src);
        let start = {
            let ix = self.index.lock().unwrap();
            let k = ((top / STRIDE) as usize).min(ix.checkpoints.len() - 1);
            (ix.checkpoints[k], k as u64 * STRIDE)
        };
        let (mut pos, mut line) = (start.0 as usize, start.1);
        // Walk forward from the checkpoint to the first visible line.
        while line < top && pos < len {
            pos = (blocks.newline(pos) + 1).min(len);
            line += 1;
        }
        let mut out = Vec::with_capacity(count as usize);
        while (out.len() as u64) < count && (pos < len || (pos == 0 && line == 0)) {
            let end = blocks.newline(pos);
            let raw = self.src.read(pos, (end - pos).min(MAX_LINE_BYTES));
            let raw = raw.strip_suffix(b"\r").unwrap_or(&raw);
            let mut text = String::from_utf8_lossy(raw).replace('\t', "    ");
            if end - pos > MAX_LINE_BYTES {
                text.push_str(" …");
            }
            out.push((Some(format!("{}", line + 1)), text));
            line += 1;
            pos = end + 1;
            if len == 0 {
                break;
            }
        }
        out
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn utf16_text(b: &[u8]) -> Option<String> {
    let le = b.starts_with(&[0xFF, 0xFE]);
    let be = b.starts_with(&[0xFE, 0xFF]);
    if !(le || be) || b.len() > UTF16_LIMIT {
        return None;
    }
    let units = b[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) });
    Some(char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect())
}

fn build_index(src: &Source, index: &Mutex<LineIndex>, stop: &AtomicBool, repaint: impl Fn()) {
    let len = src.len();
    let mut buf = vec![0u8; 1 << 20];
    let mut off = 0usize;
    let mut lines = 0u64;
    let mut last_nl_end = 0usize;
    let mut pending = Vec::new();
    let mut last_flush = std::time::Instant::now();
    while off < len {
        let chunk: &[u8] = match src {
            Source::File(f, _) => {
                let want = buf.len().min(len - off);
                match f.seek_read(&mut buf[..want], off as u64) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => &buf[..n],
                }
            }
            Source::Owned(v) => &v[off..(off + buf.len()).min(len)],
        };
        for nl in memchr::memchr_iter(b'\n', chunk) {
            lines += 1;
            last_nl_end = off + nl + 1;
            if lines.is_multiple_of(STRIDE) {
                pending.push(last_nl_end as u64);
            }
        }
        off += chunk.len();
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if last_flush.elapsed().as_millis() > 100 {
            let mut ix = index.lock().unwrap();
            ix.checkpoints.append(&mut pending);
            ix.lines = lines;
            drop(ix);
            repaint();
            last_flush = std::time::Instant::now();
        }
    }
    // A final line without a trailing newline still counts.
    if last_nl_end < len || len == 0 {
        lines += 1;
    }
    let mut ix = index.lock().unwrap();
    ix.checkpoints.append(&mut pending);
    ix.lines = lines;
    ix.done = true;
    drop(ix);
    repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewer(text: &str) -> Viewer {
        let v = Viewer::new(Source::Owned(text.as_bytes().to_vec()), Mode::Text, || {});
        while !v.index.lock().unwrap().done {
            std::thread::yield_now();
        }
        v
    }

    #[test]
    fn a_file_is_read_as_it_is_now() {
        let path = std::env::temp_dir().join(format!("pry-view-{}.txt", std::process::id()));
        std::fs::write(&path, "one\ntwo\nthree\n").unwrap();
        let v = Viewer::new(Source::open(&path).unwrap(), Mode::Text, || {});
        // Nothing is locked: the file can be cut short and the view still draws.
        std::fs::write(&path, "o").unwrap();
        let rows: Vec<String> = v.text_rows(0, 5).into_iter().map(|r| r.1).collect();
        assert_eq!(rows.first().map(String::as_str), Some("o"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn counts_lines_with_and_without_trailing_newline() {
        assert_eq!(viewer("a\nb\nc").total_rows(), 3);
        assert_eq!(viewer("a\nb\nc\n").total_rows(), 3);
        assert_eq!(viewer("").total_rows(), 1);
    }

    #[test]
    fn rows_from_deep_checkpoints() {
        let text: String = (0..2000).map(|i| format!("line {i}\r\n")).collect();
        let v = viewer(&text);
        let rows = v.text_rows(1500, 3);
        let got: Vec<&str> = rows.iter().map(|r| r.1.as_str()).collect();
        assert_eq!(got, ["line 1500", "line 1501", "line 1502"]);
        assert_eq!(rows[0].0.as_deref(), Some("1501"));
    }

    #[test]
    fn find_wraps_both_ways_and_across_blocks() {
        // "needle" straddles the first block's end, and again on the last line.
        let text = format!("{}needle\nx\n\tneedle", "a".repeat(SEARCH_BLOCK - 3));
        let v = viewer(&text);
        let go = |q: &str, from, back| search(&v.src, &v.index, q.as_bytes(), from, back, &AtomicBool::new(false));
        let first = go("needle", 0, false).unwrap();
        assert_eq!((first.at, first.line, first.line_start), (SEARCH_BLOCK - 3, 0, 0));
        let second = go("needle", first.at + first.len, false).unwrap();
        assert_eq!((second.line, second.at - second.line_start), (2, 1));
        assert_eq!(go("needle", second.at + second.len, false), Some(first));
        assert_eq!(go("needle", second.at, true), Some(first));
        assert_eq!(go("needle", first.at, true), Some(second));
        assert_eq!(go("absent", 0, false), None);
        assert_eq!(v.hit_row(first, 80).1, "needle");
        assert!(v.hit_row(first, 80).0.starts_with('…'));
        assert_eq!(v.hit_row(second, 80), ("    ".into(), "needle".into(), String::new()));
    }

    #[test]
    fn find_runs_off_the_ui_thread_and_scrolls_to_the_match() {
        let mut v = viewer(&format!("{}needle\n", "x\n".repeat(1000)));
        v.find = Some(Find::new());
        v.find.as_mut().unwrap().query = "needle".into();
        v.find_next(false, || {});
        while v.searching.is_some() {
            v.poll_search(20);
            std::thread::yield_now();
        }
        assert_eq!(v.hit.map(|h| h.line), Some(1000));
        assert!(v.top <= 1000 && 1000 < v.top + 20, "top {}", v.top);
    }

    #[test]
    fn hex_rows_format() {
        let v = Viewer::new(Source::Owned((0u8..20).collect()), Mode::Hex, || {});
        let rows = v.hex_rows(0, 5);
        assert_eq!(rows.len(), 2);
        assert!(rows[0].1.starts_with("00000000  00 01 02 03 04 05 06 07  08 09"));
        assert!(rows[1].1.starts_with("00000010  10 11 12 13"));
    }

    #[test]
    fn hex_width_changes_rows_and_keeps_place() {
        let mut v = Viewer::new(Source::Owned((0u8..=255).collect()), Mode::Hex, || {});
        v.set_hex_width(8);
        assert_eq!(v.total_rows(), 32);
        assert_eq!(v.hex_rows(1, 1)[0].1, "00000008  08 09 0a 0b 0c 0d 0e 0f  ........");
        v.set_hex_width(32);
        assert_eq!(v.total_rows(), 8);
        let row = &v.hex_rows(0, 1)[0].1;
        assert!(row.starts_with("00000000  00 01 02 03 04 05 06 07  08 "));
        assert!(row.contains("17  18 19"), "groups of 8: {row}");
        // The byte at the top stays in view: row 5 at 16 wide is byte 80,
        // which is row 2 (byte 64) at 32 wide, then row 8 at 8 wide.
        v.set_hex_width(16);
        v.top = 5;
        v.set_hex_width(32);
        assert_eq!(v.top, 2);
        v.set_hex_width(8);
        assert_eq!(v.top, 8);
    }

    #[test]
    fn utf16_is_decoded() {
        let mut b = vec![0xFF, 0xFE];
        for u in "hi\nthere".encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(utf16_text(&b).as_deref(), Some("hi\nthere"));
    }
}
