// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! Quick actions: the few controls in the top bar that change with what's
//! open. The spec both builds follow is docs/quick-actions.md.
//!
//! Everything here is plain state and step tables. Nothing is read from
//! disk and nothing runs at startup; a setting only reaches mpv or the
//! viewer when it changes.

/// Which set of actions the bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Set {
    /// Nothing open, or still detecting.
    None,
    /// Audio or video (mpv): loop and speed.
    Media,
    /// Text view: zoom.
    Text,
    /// Hex view: bytes per row and zoom.
    Hex,
    /// The HTML viewer: zoom, and source to see the markup.
    Page,
    /// The image viewer (v0.4): zoom (fit or steps) and the backdrop.
    Image,
    /// An archive (v0.4): extract, and a password field when it's encrypted.
    Archive,
    /// `Compress with pry` (v0.4): format, password for 7z, compress.
    Compress,
    /// The 3D viewer (v0.6): zoom and reset the view.
    Model,
    /// The code editor (v0.7): zoom, and edit or save.
    Editor,
}

/// Playback speeds, 0.5x to 2x in quarter steps. mpv's `speed` property.
pub const SPEEDS: &[f64] = &[0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
pub const SPEED_DEFAULT: usize = 2;

/// Text and hex zoom, as a factor on the 13 px viewer font.
pub const ZOOMS: &[f32] = &[0.7, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
pub const ZOOM_DEFAULT: usize = 3;

/// Bytes per hex row.
pub const HEX_WIDTHS: &[usize] = &[8, 16, 32];
pub const HEX_WIDTH_DEFAULT: usize = 16;

/// Settings for this window. They carry over when you open the next file.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub looping: bool,
    pub speed: usize,
    pub zoom: usize,
    pub hex_width: usize,
    /// What shows behind transparent pixels in the image viewer.
    pub backdrop: crate::picture::Backdrop,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { looping: false, speed: SPEED_DEFAULT, zoom: ZOOM_DEFAULT, hex_width: HEX_WIDTH_DEFAULT, backdrop: crate::picture::Backdrop::Checker }
    }
}

impl Settings {
    pub fn speed_value(&self) -> f64 {
        SPEEDS[self.speed]
    }

    pub fn zoom_value(&self) -> f32 {
        ZOOMS[self.zoom]
    }

    /// Moves `ix` by `delta` within a table of `len`, stopping at the ends.
    /// Returns true if it moved.
    fn step(ix: &mut usize, len: usize, delta: i32) -> bool {
        let next = (*ix as i64 + delta as i64).clamp(0, len as i64 - 1) as usize;
        let moved = next != *ix;
        *ix = next;
        moved
    }

    pub fn step_speed(&mut self, delta: i32) -> bool {
        Self::step(&mut self.speed, SPEEDS.len(), delta)
    }

    pub fn reset_speed(&mut self) -> bool {
        std::mem::replace(&mut self.speed, SPEED_DEFAULT) != SPEED_DEFAULT
    }

    pub fn step_zoom(&mut self, delta: i32) -> bool {
        Self::step(&mut self.zoom, ZOOMS.len(), delta)
    }

    pub fn reset_zoom(&mut self) -> bool {
        std::mem::replace(&mut self.zoom, ZOOM_DEFAULT) != ZOOM_DEFAULT
    }
}

/// "1x", "0.75x", "1.5x": no trailing zeros.
pub fn speed_label(s: f64) -> String {
    let t = format!("{s:.2}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    format!("{t}x")
}

pub fn zoom_label(z: f32) -> String {
    format!("{}%", (z * 100.0).round() as i32)
}

/// mpv's `speed` takes a plain number.
pub fn speed_arg(s: f64) -> String {
    format!("{s}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_neutral() {
        let s = Settings::default();
        assert_eq!(s.speed_value(), 1.0);
        assert_eq!(s.zoom_value(), 1.0);
        assert_eq!(s.hex_width, 16);
        assert!(!s.looping);
        assert!(HEX_WIDTHS.contains(&HEX_WIDTH_DEFAULT));
    }

    #[test]
    fn speed_steps_stop_at_half_and_double() {
        let mut s = Settings::default();
        assert!(s.step_speed(-1));
        assert_eq!(s.speed_value(), 0.75);
        assert!(s.step_speed(-1));
        assert!(!s.step_speed(-1));
        assert_eq!(s.speed_value(), 0.5);
        for _ in 0..20 {
            s.step_speed(1);
        }
        assert_eq!(s.speed_value(), 2.0);
        assert!(s.reset_speed());
        assert!(!s.reset_speed());
        assert_eq!(s.speed_value(), 1.0);
    }

    #[test]
    fn zoom_steps_and_resets() {
        let mut s = Settings::default();
        assert!(s.step_zoom(1));
        assert_eq!(zoom_label(s.zoom_value()), "110%");
        for _ in 0..20 {
            s.step_zoom(-1);
        }
        assert_eq!(zoom_label(s.zoom_value()), "70%");
        assert!(s.reset_zoom());
        assert_eq!(zoom_label(s.zoom_value()), "100%");
    }

    #[test]
    fn labels() {
        assert_eq!(speed_label(1.0), "1x");
        assert_eq!(speed_label(0.75), "0.75x");
        assert_eq!(speed_label(1.5), "1.5x");
        assert_eq!(speed_label(2.0), "2x");
        assert_eq!(speed_arg(1.25), "1.25");
        assert_eq!(zoom_label(1.25), "125%");
    }
}
