// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! The strip under audio and video: a scrubber with a time readout, and the
//! chop tool (mark a start and an end, save that part as a new file).
//! Spec: docs/timeline.md.

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

pub const HEIGHT: f32 = 50.0;
/// Shorter than this isn't a clip.
const MIN_CLIP: f64 = 0.1;
/// How close to a marker a drag has to start to move it.
const GRAB: f32 = 7.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Seek(f64),
    TogglePlay,
    Save { start: f64, end: f64, exact: bool },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    Head,
    Start,
    End,
}

/// The marks on the open file. A new file starts with none.
#[derive(Debug, Default)]
pub struct Timeline {
    pub start: Option<f64>,
    pub end: Option<f64>,
    /// Re-encode so the cut lands on the exact frame (video only).
    pub exact: bool,
    drag: Option<Drag>,
    sought: f64,
}

impl Timeline {
    pub fn clear(&mut self) {
        self.start = None;
        self.end = None;
        self.drag = None;
    }

    /// Marks the start. An end at or before it is dropped.
    pub fn set_start(&mut self, t: f64) {
        self.start = Some(t.max(0.0));
        if self.end.is_some_and(|e| e <= t) {
            self.end = None;
        }
    }

    /// Marks the end. A start at or after it is dropped.
    pub fn set_end(&mut self, t: f64) {
        self.end = Some(t.max(0.0));
        if self.start.is_some_and(|s| s >= t) {
            self.start = None;
        }
    }

    /// What "save clip" would cut, once at least one mark is set. A missing
    /// start is the beginning; a missing end is the end of the file.
    pub fn range(&self, duration: f64) -> Option<(f64, f64)> {
        if self.start.is_none() && self.end.is_none() {
            return None;
        }
        let s = self.start.unwrap_or(0.0);
        let e = self.end.unwrap_or(duration).min(duration);
        (e - s >= MIN_CLIP).then_some((s, e))
    }

    /// Draws the strip in `rect` and returns what the user asked for.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &mut egui::Ui, rect: Rect, position: f64, duration: f64, paused: bool, has_video: bool, busy: bool) -> Option<Action> {
        let mut action = None;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::BLACK);
        painter.hline(rect.x_range(), rect.min.y + 0.5, Stroke::new(1.0, Color32::from_gray(28)));
        let known = duration > 0.0;

        // The track.
        let track = Rect::from_min_max(Pos2::new(rect.min.x + 14.0, rect.min.y + 6.0), Pos2::new(rect.max.x - 14.0, rect.min.y + 22.0));
        let x_of = |t: f64| track.min.x + (t / duration).clamp(0.0, 1.0) as f32 * track.width();
        let mid = track.center().y;
        painter.hline(track.x_range(), mid, Stroke::new(3.0, Color32::from_gray(48)));
        if known {
            painter.hline(track.min.x..=x_of(position), mid, Stroke::new(3.0, Color32::from_gray(150)));
            if let Some((s, e)) = self.range(duration) {
                let r = Rect::from_min_max(Pos2::new(x_of(s), mid - 5.0), Pos2::new(x_of(e), mid + 5.0));
                painter.rect_filled(r, 0.0, Color32::from_white_alpha(60));
            }
            for (mark, dir) in [(self.start, 1.0), (self.end, -1.0)] {
                if let Some(t) = mark {
                    let x = x_of(t);
                    let pen = Stroke::new(2.0, Color32::WHITE);
                    painter.vline(x, track.min.y..=track.max.y, pen);
                    painter.hline(x.min(x + 5.0 * dir)..=x.max(x + 5.0 * dir), track.min.y + 1.0, pen);
                    painter.hline(x.min(x + 5.0 * dir)..=x.max(x + 5.0 * dir), track.max.y - 1.0, pen);
                }
            }
            painter.circle_filled(Pos2::new(x_of(position), mid), 5.0, Color32::WHITE);
        }
        let resp = ui.interact(track.expand2(Vec2::new(6.0, 0.0)), ui.scope_id().with("track"), Sense::click_and_drag());
        if known {
            if resp.drag_started() || resp.clicked() {
                let x = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()).map_or(0.0, |p| p.x);
                let near = |m: Option<f64>| m.is_some_and(|t| (x_of(t) - x).abs() <= GRAB);
                self.drag = Some(if near(self.start) {
                    Drag::Start
                } else if near(self.end) {
                    Drag::End
                } else {
                    Drag::Head
                });
                self.sought = -1.0;
            }
            if let (Some(drag), Some(p)) = (self.drag, resp.interact_pointer_pos()) {
                if resp.clicked() || resp.dragged() {
                    let t = ((p.x - track.min.x) / track.width()).clamp(0.0, 1.0) as f64 * duration;
                    match drag {
                        Drag::Head => {}
                        Drag::Start => self.set_start(t.min(self.end.map_or(duration, |e| (e - MIN_CLIP).max(0.0)))),
                        Drag::End => self.set_end(t.max(self.start.map_or(0.0, |s| s + MIN_CLIP))),
                    }
                    // The picture follows whatever is being dragged.
                    if (t - self.sought).abs() > 0.02 {
                        self.sought = t;
                        action = Some(Action::Seek(t));
                    }
                }
            }
        }
        if resp.drag_stopped() || resp.clicked() {
            self.drag = None;
        }

        // Play, time, then the chop tool on the right.
        let row = rect.min.y + 36.0;
        let mut x = rect.min.x + 14.0;
        if button(ui, &painter, &mut x, row, if paused { "play" } else { "pause" }, false, true) {
            action = Some(Action::TogglePlay);
        }
        x += 8.0;
        let time = if known { format!("{} / {}", stamp(position), stamp(duration)) } else { stamp(position) };
        painter.text(Pos2::new(x, row), egui::Align2::LEFT_CENTER, &time, FontId::monospace(12.0), Color32::from_gray(225));
        x += 150.0;

        if button(ui, &painter, &mut x, row, "set start", self.start.is_some(), known) {
            self.set_start(position);
        }
        if button(ui, &painter, &mut x, row, "set end", self.end.is_some(), known) {
            self.set_end(position);
        }
        let range = known.then(|| self.range(duration)).flatten();
        if self.start.is_some() || self.end.is_some() {
            if button(ui, &painter, &mut x, row, "clear", false, true) {
                self.clear();
            }
            x += 8.0;
            if has_video {
                let label = if self.exact { "\u{25A0} exact" } else { "\u{25A1} exact" };
                if button(ui, &painter, &mut x, row, label, self.exact, true) {
                    self.exact = !self.exact;
                }
            }
            if button(ui, &painter, &mut x, row, "save clip", true, range.is_some() && !busy) {
                if let Some((start, end)) = range {
                    action = Some(Action::Save { start, end, exact: self.exact && has_video });
                }
            }
            if let Some((s, e)) = range {
                let how = if self.exact && has_video { "re-encoded mp4" } else { "lossless, starts on a keyframe" };
                let note = format!("{} clip · {how}", stamp(e - s));
                if x + 240.0 < rect.max.x {
                    painter.text(Pos2::new(rect.max.x - 14.0, row), egui::Align2::RIGHT_CENTER, note, FontId::proportional(12.0), Color32::from_gray(120));
                }
            }
        }
        action
    }
}

/// A text button, like the top bar's. Advances `x` past it.
fn button(ui: &mut egui::Ui, painter: &egui::Painter, x: &mut f32, y: f32, text: &str, lit: bool, enabled: bool) -> bool {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(13.0), Color32::WHITE);
    let w = galley.size().x;
    let hit = Rect::from_min_max(Pos2::new(*x - 5.0, y - 11.0), Pos2::new(*x + w + 5.0, y + 11.0));
    let resp = ui.interact(hit, ui.scope_id().with(("timeline", text.trim_start_matches(['\u{25A0}', '\u{25A1}', ' ']))), if enabled { Sense::click() } else { Sense::hover() });
    let color = if !enabled {
        Color32::from_gray(70)
    } else if lit || resp.hovered() {
        Color32::WHITE
    } else {
        Color32::from_gray(150)
    };
    painter.galley_with_override_text_color(Pos2::new(*x, y - galley.size().y / 2.0), galley, color);
    *x += w + 12.0;
    enabled && resp.clicked()
}

/// "1:02.3", with hours when needed.
pub fn stamp(secs: f64) -> String {
    let tenths = (secs.max(0.0) * 10.0).floor() as u64;
    format!("{}.{}", crate::waveform::clock((tenths / 10) as f64), tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_stay_in_order() {
        let mut t = Timeline::default();
        assert_eq!(t.range(60.0), None);
        t.set_end(10.0);
        assert_eq!(t.range(60.0), Some((0.0, 10.0)));
        t.set_start(20.0);
        assert_eq!((t.start, t.end), (Some(20.0), None));
        assert_eq!(t.range(60.0), Some((20.0, 60.0)));
        t.set_end(5.0);
        assert_eq!((t.start, t.end), (None, Some(5.0)));
        t.clear();
        assert_eq!(t.range(60.0), None);
    }

    #[test]
    fn a_clip_needs_some_length() {
        let mut t = Timeline::default();
        t.set_start(59.95);
        assert_eq!(t.range(60.0), None);
    }

    #[test]
    fn stamps() {
        assert_eq!(stamp(0.0), "0:00.0");
        assert_eq!(stamp(61.25), "1:01.2");
    }
}
