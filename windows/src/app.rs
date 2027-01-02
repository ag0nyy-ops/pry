// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! The window: a black tab bar with `convert`, and the content below it.

use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Key, Modifiers, Pos2, Rect, Sense, Vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::actions::{self, Set, Settings};
use crate::archive;
use crate::art;
use crate::convert;
use crate::detect::{self, Kind};
use crate::documents;
use crate::html;
use crate::model;
use crate::editor;
use crate::timeline::{self, Timeline};
use crate::text;
use crate::picture;
use crate::resident;
use crate::mpv::Player;
use crate::viewer::{Mode, Source, Viewer};
use crate::waveform::Waveform;
use crate::win::{self, MenuItem, VideoHost};
use crate::{system, Args};

const BAR_H: f32 = 30.0;
const SEEK_STEP: f64 = 5.0;
const VOLUME_STEP: f64 = 5.0;

enum Msg {
    Detected { path: PathBuf, id: u64 },
    View { id: u64, src: std::io::Result<Source>, mode: Mode, banner: Option<String> },
    Player(Result<Player, String>),
    NoPrestart,
    Neighbour(Option<PathBuf>),
    /// A page for the HTML viewer. MHTML arrives already parsed.
    Page { id: u64, path: PathBuf, site: html::Site, doc: Option<&'static str> },
    /// A pdf, loaded by its worker (v0.5).
    Pdf { id: u64, pdf: documents::pdf::Pdf },
    /// Something the page's webview reported, tagged with its open id.
    Html(u64, html::Event),
    /// Another launch handed this resident pry a file. The window is
    /// already shown. `reply` is kept only for `--bench-warm`.
    Remote { req: resident::Request, reply: Option<resident::Reply>, received: Instant, shown: Instant },
    Tray(resident::TrayCmd),
    /// A decoded picture. The texture is made on the UI thread.
    Picture { id: u64, decoded: picture::Decoded, format: &'static str },
    /// An animated gif, apng or webp (v0.6).
    Animation { id: u64, frames: picture::Frames, format: &'static str },
    /// A 3D model (v0.6).
    Model { id: u64, mesh: model::Mesh, format: &'static str },
    /// A text or code file in the editor (v0.7).
    Editor { id: u64, editor: Box<editor::Editor> },
    Archive { id: u64, format: archive::Format, entries: Vec<archive::Entry> },
    /// An entry pulled out of `archive` to look at.
    Preview { id: u64, file: PathBuf, archive: PathBuf },
    /// A short note for the bar.
    Notice(String),
    /// The open file is text, so viewers can offer its source.
    TextFile(u64),
}

enum Content {
    Empty,
    Loading,
    Media,
    View(Viewer),
    Page(html::View),
    Image(picture::View),
    Archive(archive::View),
    Pdf(documents::PdfView),
    Model(model::View),
    Editor(editor::Editor),
    /// "Compress with pry": the items, the chosen format, when the last
    /// item arrived (items that arrive together join one session).
    Compress { sources: Vec<PathBuf>, out: archive::Out, last: Instant },
}

pub struct App {
    hwnd: isize,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    path: Option<PathBuf>,
    /// Bumped on every open, so late results for an old file are dropped.
    open_id: u64,
    content: Content,
    player: Option<Player>,
    player_starting: bool,
    player_error: Option<String>,
    /// mpv has our video child window. A prestarted player only gets it once
    /// the main window is visible: handing it over earlier makes mpv set up
    /// its renderer during our first frame and delays the window ~200 ms.
    wid_given: bool,
    pending_media: Option<PathBuf>,
    video: Option<VideoHost>,
    wave: Option<Waveform>,
    wave_for: Option<PathBuf>,
    /// The scrubber's clip marks.
    timeline: Timeline,
    /// The open file is text (whatever viewer shows it).
    text_file: bool,
    /// The editor is showing a viewer's source; `view` goes back.
    viewing_source: bool,
    convert_open: bool,
    fullscreen: bool,
    /// Loop, speed, zoom and hex width: the bar's quick actions.
    settings: Settings,
    /// The current or last conversion. It outlives switching files.
    convert_job: Option<convert::Job>,
    /// Typed into the bar for an encrypted archive. Kept per window session.
    archive_password: String,
    /// Set when the archive needs a password (shows the field).
    archive_needs_password: bool,
    /// The archive a previewed entry came from, for "back".
    return_to: Option<PathBuf>,
    /// This process is the session's resident pry: closing the window hides
    /// it to the tray instead of quitting.
    resident_on: bool,
    /// This process holds the single-instance pipe, tray shown or not.
    listening: bool,
    tray: Option<resident::Tray>,
    quitting: bool,
    /// Hiding to the tray takes two frames: one to draw the empty window (so
    /// the next show never flashes the old file), then hide.
    hide_stage: u8,
    /// The open file is a page, even while its source or hex is shown.
    opened_as_page: bool,
    page_loaded: bool,
    /// A page waiting for the window to be visible before WebView2 starts:
    /// starting it earlier blocks the first frames and delays the window.
    pending_page: Option<(PathBuf, html::Site)>,
    /// The page is a converted document (v0.5), not a web page: no `source`.
    page_doc: Option<&'static str>,
    /// A short note at the right of the bar, e.g. a link that wasn't followed.
    notice: Option<(String, Instant)>,
    bench: Option<Bench>,
}

/// How a top-bar item looks and reacts.
#[derive(Clone, Copy)]
enum Item {
    /// Plain grey text, not clickable.
    Label,
    /// Clickable text. `active` is drawn white, like an open panel.
    Button { active: bool, enabled: bool },
    /// A clickable value, brighter than a button at rest.
    Value,
}

/// Lays out top-bar items left to right.
struct BarRow {
    x: f32,
    rect: Rect,
}

impl BarRow {
    const FONT: f32 = 14.0;

    fn item(&mut self, ui: &mut egui::Ui, id: &str, text: &str, kind: Item) -> egui::Response {
        let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(Self::FONT), Color32::WHITE);
        let w = galley.size().x;
        // A few px of slack each side so small glyphs like "+" are easy to hit.
        let hit = Rect::from_min_max(Pos2::new(self.x - 4.0, self.rect.min.y), Pos2::new(self.x + w + 4.0, self.rect.max.y));
        let sense = match kind {
            Item::Label | Item::Button { enabled: false, .. } => Sense::hover(),
            _ => Sense::click(),
        };
        let resp = ui.interact(hit, ui.scope_id().with(("bar", id)), sense);
        let color = match kind {
            Item::Label => Color32::from_gray(120),
            Item::Button { enabled: false, .. } => Color32::from_gray(70),
            Item::Button { active, .. } if active || resp.hovered() => Color32::WHITE,
            Item::Button { .. } => Color32::from_gray(150),
            Item::Value if resp.hovered() => Color32::WHITE,
            Item::Value => Color32::from_gray(225),
        };
        let pos = Pos2::new(self.x, self.rect.center().y - galley.size().y / 2.0);
        ui.painter().galley_with_override_text_color(pos, galley, color);
        self.x += w + 7.0;
        resp
    }

    fn gap(&mut self) {
        self.x += 11.0;
    }

    /// "−  value  +": the ends step, the value resets.
    fn stepper(&mut self, ui: &mut egui::Ui, id: &str, value: &str, at_min: bool, at_max: bool) -> i32 {
        let mut out = 0;
        if self.item(ui, &format!("{id}-"), "\u{2212}", Item::Button { active: false, enabled: !at_min }).clicked() {
            out = -1;
        }
        if self.item(ui, &format!("{id}="), value, Item::Value).clicked() {
            out = i32::MIN;
        }
        if self.item(ui, &format!("{id}+"), "+", Item::Button { active: false, enabled: !at_max }).clicked() {
            out = 1;
        }
        out
    }
}

struct Bench {
    /// `started_ms` is the time at `started`, in ms since the measured
    /// process was created: this one (cold), or the launching one (warm).
    started: Instant,
    started_ms: f64,
    frames: u32,
    window_ms: Arc<OnceLock<f64>>,
    first_frame_ms: Option<f64>,
    marks: Vec<(&'static str, f64)>,
    deadline: Instant,
    /// Warm runs answer the launching process instead of printing.
    reply: Option<resident::Reply>,
}

impl Bench {
    fn ms(&self, t: Instant) -> f64 {
        self.started_ms + t.duration_since(self.started).as_secs_f64() * 1000.0
    }
}

/// "3.4 MB, changed 2026-12-30", for files pry can only show as bytes.
fn file_info(path: &std::path::Path) -> String {
    let Ok(m) = std::fs::metadata(path) else { return String::new() };
    let size = match m.len() {
        n if n < 1024 => format!("{n} bytes"),
        n if n < 1 << 20 => format!("{:.1} KB", n as f64 / 1024.0),
        n if n < 1 << 30 => format!("{:.1} MB", n as f64 / f64::from(1 << 20)),
        n => format!("{:.2} GB", n as f64 / f64::from(1 << 30)),
    };
    match m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
        Some(d) => {
            let (y, mo, day) = civil(d.as_secs() as i64 / 86_400);
            format!("{size}, changed {y}-{mo:02}-{day:02}")
        }
        None => size,
    }
}

/// The calendar date `days` after 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

fn system_fonts() -> FontDefinitions {
    let dir = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join("Fonts");
    let mut fonts = FontDefinitions::empty();
    let mut load = |key: &str, files: &[&str]| {
        for f in files {
            if let Ok(bytes) = std::fs::read(dir.join(f)) {
                fonts.font_data.insert(key.into(), FontData::from_owned(bytes).into());
                return true;
            }
        }
        false
    };
    let ui = load("ui", &["segoeui.ttf", "arial.ttf"]);
    let mono = load("mono", &["consola.ttf", "cour.ttf"]);
    let ui_key = if ui { "ui" } else { "mono" };
    let mono_key = if mono { "mono" } else { "ui" };
    fonts.families.insert(FontFamily::Proportional, vec![ui_key.into(), mono_key.into()]);
    fonts.families.insert(FontFamily::Monospace, vec![mono_key.into(), ui_key.into()]);
    if !ui && !mono {
        // No system fonts readable at all: fall back to egui's built-in ones
        // rather than panicking.
        return FontDefinitions::default();
    }
    fonts
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Args, started: Instant, started_ms: f64) -> App {
        let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
        win::style_main_window(hwnd);
        win::guard_shutdown(hwnd);
        cc.egui_ctx.set_fonts(system_fonts());
        // Ctrl+= and Ctrl+- zoom the text and hex views, not the whole UI.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::BLACK;
        visuals.window_fill = Color32::BLACK;
        visuals.override_text_color = Some(Color32::from_gray(225));
        // Square tooltips and menus, like the rest of the window.
        visuals.window_corner_radius = egui::CornerRadius::ZERO;
        visuals.menu_corner_radius = egui::CornerRadius::ZERO;
        for w in [&mut visuals.widgets.noninteractive, &mut visuals.widgets.inactive, &mut visuals.widgets.hovered, &mut visuals.widgets.active, &mut visuals.widgets.open] {
            w.corner_radius = egui::CornerRadius::ZERO;
        }
        cc.egui_ctx.set_visuals(visuals);

        let (tx, rx) = channel();
        let mut app = App {
            hwnd,
            tx,
            rx,
            path: None,
            open_id: 0,
            content: Content::Empty,
            player: None,
            player_starting: false,
            player_error: None,
            wid_given: false,
            pending_media: None,
            video: VideoHost::new(hwnd),
            wave: None,
            wave_for: None,
            timeline: Timeline::default(),
            text_file: false,
            viewing_source: false,
            convert_open: false,
            fullscreen: false,
            settings: Settings::default(),
            convert_job: None,
            opened_as_page: false,
            page_loaded: false,
            pending_page: None,
            page_doc: None,
            notice: None,
            bench: args.bench.then(|| Bench {
                started,
                started_ms,
                frames: 0,
                window_ms: {
                    let slot: Arc<OnceLock<f64>> = Arc::default();
                    let (s, h) = (slot.clone(), hwnd);
                    std::thread::spawn(move || {
                        let _ = s.set(win::wait_visible(h));
                    });
                    slot
                },
                first_frame_ms: None,
                marks: vec![("main", started_ms), ("app_new", win::ms_since_process_start())],
                deadline: Instant::now() + std::time::Duration::from_secs(10),
                reply: None,
            }),
            archive_password: String::new(),
            archive_needs_password: false,
            return_to: None,
            resident_on: false,
            listening: false,
            tray: None,
            quitting: false,
            hide_stage: 0,
        };
        if let Some(server) = args.resident {
            app.start_resident(&cc.egui_ctx, server);
        }
        if args.tray {
            // Started hidden at sign-in. eframe shows the window after its first
            // paint regardless, so keep it invisible until it's hidden for real.
            win::set_transparent(hwnd, true);
            app.hide_stage = 1;
            app.warm_player(&cc.egui_ctx);
        }
        if let Some(pre) = args.prestart {
            let _ = pre.notify.set(cc.egui_ctx.clone());
            app.player_starting = true;
            let (tx, ctx) = (app.tx.clone(), cc.egui_ctx.clone());
            std::thread::spawn(move || {
                let msg = match pre.player.join().ok().flatten() {
                    Some(res) => Msg::Player(res),
                    None => Msg::NoPrestart,
                };
                let _ = tx.send(msg);
                ctx.request_repaint();
            });
        }
        if !args.compress.is_empty() {
            app.content = Content::Compress { sources: args.compress.clone(), out: archive::Out::Zip, last: Instant::now() };
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Title("compress - pry".into()));
        }
        if let Some(f) = args.file {
            app.open(&cc.egui_ctx, f);
        }
        app
    }

    /// Becomes the session's resident pry: listens for launches and adds the
    /// tray icon. Spec: docs/resident.md.
    fn start_resident(&mut self, ctx: &egui::Context, server: resident::Server) {
        let (tx, c, hwnd) = (self.tx.clone(), ctx.clone(), self.hwnd);
        let listening = server.listen(move |req, reply| {
            if req.quit {
                reply.send("ok");
                let _ = tx.send(Msg::Tray(resident::TrayCmd::Quit));
                c.request_repaint();
                return;
            }
            let received = Instant::now();
            // A hidden eframe window runs no frames, so show it from here.
            win::show_window(hwnd);
            let shown = Instant::now();
            // Only a warm bench waits for an answer; everyone else is told
            // "ok" at once so the launching process exits right away.
            let reply = if req.bench_since.is_some() {
                Some(reply)
            } else {
                reply.send("ok");
                None
            };
            let _ = tx.send(Msg::Remote { req, reply, received, shown });
            c.request_repaint();
        });
        if !listening {
            return;
        }
        self.listening = true;
        self.start_tray(ctx);
    }

    fn start_tray(&mut self, ctx: &egui::Context) {
        self.resident_on = true;
        let (tx, c, hwnd) = (self.tx.clone(), ctx.clone(), self.hwnd);
        self.tray = resident::Tray::start(move |cmd| {
            if cmd == resident::TrayCmd::Open {
                win::show_window(hwnd);
            }
            let _ = tx.send(Msg::Tray(cmd));
            c.request_repaint();
        });
    }

    /// Starts libmpv in the background so the next media file opens warm.
    /// Only for the resident pry, and only while nothing is on screen, so
    /// opening a text file never waits on it.
    fn warm_player(&mut self, ctx: &egui::Context) {
        if self.resident_on && self.player.is_none() && !self.player_starting && self.player_error.is_none() {
            self.ensure_player(ctx);
        }
    }

    /// Saves, after asking if another program changed the file meanwhile.
    fn save_asking(hwnd: isize, e: &mut editor::Editor) -> bool {
        if e.changed_on_disk() {
            use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO};
            let name = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let text: Vec<u16> = format!("{name} was changed or deleted by another program. Replace it with your version?").encode_utf16().chain(Some(0)).collect();
            let title: Vec<u16> = "pry".encode_utf16().chain(Some(0)).collect();
            if unsafe { MessageBoxW(hwnd as _, text.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) } != IDYES {
                e.message = Some("not saved".into());
                return false;
            }
        }
        match e.save() {
            Ok(()) => true,
            Err(err) => {
                e.message = Some(format!("couldn't save: {err}"));
                false
            }
        }
    }

    /// Before anything that would drop unsaved edits: ask. Yes saves first,
    /// No discards, Cancel stays. True means go ahead.
    fn confirm_leave(&mut self) -> bool {
        let hwnd = self.hwnd;
        let Content::Editor(e) = &mut self.content else { return true };
        if !e.dirty {
            return true;
        }
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_YESNOCANCEL};
        let name = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text: Vec<u16> = format!("Save changes to {name}?").encode_utf16().chain(Some(0)).collect();
        let title: Vec<u16> = "pry".encode_utf16().chain(Some(0)).collect();
        let answer = unsafe { MessageBoxW(self.hwnd as _, text.as_ptr(), title.as_ptr(), MB_YESNOCANCEL | MB_ICONWARNING) };
        go_ahead(answer, || Self::save_asking(hwnd, e))
    }

    fn save_editor(&mut self) {
        let hwnd = self.hwnd;
        if let Content::Editor(e) = &mut self.content {
            // Unsaved edits stay saveable after editing is switched off.
            if e.dirty {
                Self::save_asking(hwnd, e);
            }
        }
    }

    /// A file pulled out of an archive lives in a folder pry deletes on
    /// quit, so nothing may be saved next to it.
    fn refuse_in_preview(&mut self) -> bool {
        let preview = self.path.as_deref().is_some_and(archive::is_preview);
        if preview {
            self.notice = Some(("this is a temporary copy from an archive: extract the archive first".into(), Instant::now()));
        }
        preview
    }

    fn editor_editing(&self) -> bool {
        matches!(&self.content, Content::Editor(e) if e.editing)
    }

    /// Extracts the open archive next to itself, with progress in the
    /// convert row.
    fn start_extract(&mut self, ctx: &egui::Context) {
        if self.job_running() || self.refuse_in_preview() {
            return;
        }
        let (Some(path), Content::Archive(v)) = (self.path.clone(), &self.content) else { return };
        if v.encrypted && self.archive_password.is_empty() {
            self.archive_needs_password = true;
            self.notice = Some(("type the archive's password first".into(), Instant::now()));
            return;
        }
        let (format, total) = (v.format, Some(v.total_size()).filter(|&t| t > 0));
        let pw = (!self.archive_password.is_empty()).then(|| self.archive_password.clone());
        let c = ctx.clone();
        self.convert_job = Some(convert::Job::spawn(&path, "folder".into(), move || c.request_repaint(), move |src, st, ca, ch, cb| {
            archive::extract_all(src, format, pw.as_deref(), total, st, ca, ch, cb).map(|(p, _)| p).map_err(|e| e.to_string())
        }));
        self.convert_open = true;
    }

    fn start_compress(&mut self, ctx: &egui::Context) {
        let Content::Compress { sources, out, .. } = &self.content else { return };
        let (sources, out) = (sources.clone(), *out);
        let Some(first) = sources.first().cloned() else { return };
        let pw = (out.takes_password() && !self.archive_password.is_empty()).then(|| self.archive_password.clone());
        let c = ctx.clone();
        self.convert_job = Some(convert::Job::spawn(&first, format!(".{}", out.ext()), move || c.request_repaint(), move |_, st, ca, _, cb| {
            archive::compress(&sources, out, pw.as_deref(), st, ca, cb).map_err(|e| e.to_string())
        }));
        self.convert_open = true;
    }

    /// Double-click in an archive: pull that one file out and open it.
    fn preview_entry(&mut self, ctx: &egui::Context, name: String) {
        let (Some(path), Content::Archive(v)) = (self.path.clone(), &self.content) else { return };
        let format = v.format;
        let pw = (!self.archive_password.is_empty()).then(|| self.archive_password.clone());
        // A later open or double-click wins over a slow extraction.
        self.open_id += 1;
        let (tx, c, id) = (self.tx.clone(), ctx.clone(), self.open_id);
        std::thread::spawn(move || {
            let msg = match archive::extract_preview(&path, format, &name, pw.as_deref()) {
                Ok(file) => Msg::Preview { id, file, archive: path },
                Err(e) => Msg::Notice(format!("couldn't open {name}: {e}")),
            };
            let _ = tx.send(msg);
            c.request_repaint();
        });
    }

    /// Ctrl+W or the close button: empty the window, then hide it.
    fn to_tray(&mut self, ctx: &egui::Context) {
        if let Some(p) = &self.player {
            p.stop();
        }
        self.open_id += 1;
        self.content = Content::Empty;
        self.path = None;
        self.wave = None;
        self.wave_for = None;
        self.timeline.clear();
        self.text_file = false;
        self.viewing_source = false;
        self.pending_media = None;
        self.pending_page = None;
        self.opened_as_page = false;
        self.notice = None;
        self.convert_open = false;
        if self.fullscreen {
            self.toggle_fullscreen(ctx);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title("pry".into()));
        self.hide_stage = 1;
        ctx.request_repaint();
    }

    /// Ctrl+Q, the menu or the tray: really quit.
    fn quit(&mut self, ctx: &egui::Context) {
        if !self.confirm_leave() {
            return;
        }
        self.quitting = true;
        if win::is_visible(self.hwnd) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            // A hidden window gets no frame to close in. Clean up the same
            // way `on_exit` does, then leave.
            self.shutdown();
            std::process::exit(0);
        }
    }

    /// Stops conversions (removing their temp files), the page, mpv and the
    /// tray icon.
    fn shutdown(&mut self) {
        self.convert_job = None;
        archive::clean_previews();
        self.content = Content::Empty;
        self.wave = None;
        self.player = None;
        self.tray = None;
    }

    /// Ctrl+W: to the tray when resident, else quit.
    fn close_window(&mut self, ctx: &egui::Context) {
        if !self.confirm_leave() {
            return;
        }
        if self.resident_on {
            self.to_tray(ctx);
        } else {
            self.quitting = true; // already asked
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn set_resident(&mut self, ctx: &egui::Context, on: bool) {
        let _ = resident::set_enabled(on);
        if on && !self.resident_on {
            if self.listening {
                self.start_tray(ctx);
            } else if let resident::Claim::Server(s) = resident::claim() {
                self.start_resident(ctx, s);
            }
        } else if !on {
            self.resident_on = false;
            self.tray = None;
            if !win::is_visible(self.hwnd) {
                self.quit(ctx);
            }
        }
    }

    fn ensure_player(&mut self, ctx: &egui::Context) {
        if self.player.is_some() || self.player_starting || self.player_error.is_some() {
            return;
        }
        let Some(wid) = self.video.as_ref().map(|v| v.id()) else {
            self.player_error = Some("couldn't create the video window".into());
            return;
        };
        self.player_starting = true;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("mpv-start".into())
            .spawn(move || {
                let res = match system::find_tool("libmpv-2.dll") {
                    Some(dll) => {
                        let c = ctx.clone();
                        Player::start(&dll, Some(wid), move || c.request_repaint()).inspect(|p| p.mark_wid_set())
                    }
                    None => Err("libmpv-2.dll not found next to pry.exe".into()),
                };
                let _ = tx.send(Msg::Player(res));
                ctx.request_repaint();
            })
            .ok();
    }

    /// Opens a file. Detection reads 64 KB on a worker thread; the window
    /// never waits on disk.
    fn open(&mut self, ctx: &egui::Context, path: PathBuf) {
        if !self.confirm_leave() {
            return;
        }
        self.open_id += 1;
        let id = self.open_id;
        self.content = Content::Loading;
        self.opened_as_page = false;
        self.page_loaded = false;
        self.pending_page = None;
        self.page_doc = None;
        self.notice = None;
        self.return_to = None;
        self.archive_needs_password = false;
        self.wave = None;
        self.wave_for = None;
        self.timeline.clear();
        self.text_file = false;
        self.viewing_source = false;
        if let Some(p) = &self.player {
            if !p.is_current(&path) {
                p.stop();
            }
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{name} - pry")));
        self.path = Some(path.clone());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("open".into())
            .spawn(move || {
                let (panicked, failed, repaint) = (tx.clone(), path.clone(), ctx.clone());
                let opening = std::panic::AssertUnwindSafe(move || {
                let mut head = Vec::with_capacity(detect::HEAD_LEN);
                let read = std::fs::File::open(&path).and_then(|f| f.take(detect::HEAD_LEN as u64).read_to_end(&mut head));
                if let Err(e) = read {
                    let _ = tx.send(Msg::View {
                        id,
                        src: Ok(Source::Owned(Vec::new())),
                        mode: Mode::Hex,
                        banner: Some(format!("couldn't open {}: {e}", path.display())),
                    });
                    ctx.request_repaint();
                    return;
                }
                let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                let found = detect::detect(&head, &ext);
                let textual = detect::looks_like_text(&head) || text::looks_like_legacy(&head);
                if textual && std::fs::metadata(&path).is_ok_and(|m| m.len() <= editor::MAX_EDIT_BYTES) {
                    let _ = tx.send(Msg::TextFile(id));
                }
                // Lottie (v0.6): a json or dotLottie file that is an animation.
                if let Some(json) = html::lottie_json(&path, &head, &ext) {
                    let msg = match system::find_tool("lottie_light.min.js") {
                        Some(player) => Msg::Page { id, path, site: html::Site::Lottie { json, player }, doc: Some("lottie") },
                        None => Msg::View { id, src: Source::open(&path), mode: Mode::Text, banner: Some("Lottie animation, shown as text: lottie_light.min.js isn't next to pry.exe.".into()) },
                    };
                    let _ = tx.send(msg);
                    ctx.request_repaint();
                    return;
                }
                // 3D models (v0.6): several are plain text, so ahead of text.
                if let Some(kind) = model::Kind::from(found.name, &ext) {
                    let msg = match model::load(&path, kind) {
                        Ok(mesh) => Msg::Model { id, mesh, format: kind.label() },
                        Err(e) => Msg::View { id, src: Source::open(&path), mode: if found.kind == Kind::Text { Mode::Text } else { Mode::Hex }, banner: Some(format!("{}, pry couldn't read the model: {e}.", kind.label())) },
                    };
                    let _ = tx.send(msg);
                    ctx.request_repaint();
                    return;
                }
                // 2D art (v0.6), ahead of archives and images: several art
                // formats are zips or gzip underneath.
                if let Some(res) = art::open(&path, found.name, &ext, &head) {
                    let msg = match res {
                        Ok(art::Art::Still(decoded, format)) => Msg::Picture { id, decoded, format },
                        Ok(art::Art::Anim(frames, format)) => Msg::Animation { id, frames, format },
                        Ok(art::Art::Svg(svg)) => Msg::Page { id, path, site: html::Site::Generated { html: html::svg_page(&svg), zip: None }, doc: Some("svgz") },
                        Err(e) => Msg::View { id, src: Source::open(&path), mode: Mode::Hex, banner: Some(format!("{ext}, shown as hex: {e}.")) },
                    };
                    let _ = tx.send(msg);
                    ctx.request_repaint();
                    return;
                }
                // Documents first: a docx is a zip and an rtf is text underneath.
                if let Some(doc) = documents::Doc::from(found.name, &ext, &head, &path) {
                    let msg = if doc == documents::Doc::Pdf {
                        let c = ctx.clone();
                        match documents::pdf::Pdf::open(&path, None, move || c.request_repaint()) {
                            Ok(pdf) => Msg::Pdf { id, pdf },
                            Err(e) => Msg::View { id, src: Source::open(&path), mode: Mode::Hex, banner: Some(format!("pdf, shown as hex: Windows couldn't open it ({e}).")) },
                        }
                    } else {
                        match documents::generate(doc, &path) {
                            Ok(g) => Msg::Page { id, site: html::Site::Generated { html: g.html, zip: g.zip }, path, doc: Some(doc.label()) },
                            Err(e) => {
                                let mode = if doc == documents::Doc::Rtf { Mode::Text } else { Mode::Hex };
                                Msg::View { id, src: Source::open(&path), mode, banner: Some(format!("{}: pry couldn't read it ({e}).", doc.label())) }
                            }
                        }
                    };
                    let _ = tx.send(msg);
                    ctx.request_repaint();
                    return;
                }
                match found.kind {
                    Kind::Media { .. } => {
                        let _ = tx.send(Msg::Detected { path, id });
                    }
                    Kind::Html => {
                        // MHTML is one file holding the page and its parts;
                        // parse it here, off the UI thread.
                        if html::is_mhtml(&head) {
                            match std::fs::read(&path).ok().and_then(|b| html::Mhtml::parse(&b)) {
                                Some(m) => {
                                    let site = html::Site::for_file(&path, Some(Arc::new(m)));
                                    let _ = tx.send(Msg::Page { id, path, site, doc: None });
                                }
                                None => {
                                    let banner = Some("This MHTML archive couldn't be read, so it's shown as text.".to_string());
                                    let _ = tx.send(Msg::View { id, src: Source::open(&path), mode: Mode::Text, banner });
                                }
                            }
                        } else {
                            let site = html::Site::for_file(&path, None);
                            let _ = tx.send(Msg::Page { id, path, site, doc: None });
                        }
                    }
                    // Text up to 50 MB opens in the editor (read-only until Ctrl+Shift+E);
                    // bigger files stay in the read-only view, without shading.
                    Kind::Text if std::fs::metadata(&path).is_ok_and(|m| m.len() <= editor::MAX_EDIT_BYTES) => match editor::Editor::open(&path) {
                        Ok(e) => {
                            let _ = tx.send(Msg::Editor { id, editor: Box::new(e) });
                        }
                        Err(_) => {
                            let _ = tx.send(Msg::View { id, src: Source::open(&path), mode: Mode::Text, banner: None });
                        }
                    },
                    Kind::Text => {
                        let _ = tx.send(Msg::View { id, src: Source::open(&path), mode: Mode::Text, banner: None });
                    }
                    Kind::Image => match picture::decode_animation(&path) {
                        Some(Ok(frames)) => {
                            let _ = tx.send(Msg::Animation { id, frames, format: found.name });
                        }
                        _ => match picture::decode(&path) {
                        Ok(decoded) => {
                            let _ = tx.send(Msg::Picture { id, decoded, format: found.name });
                        }
                        Err(e) => {
                            let hint = match found.name {
                                "heif image" => " Microsoft's HEIF Image Extensions (Microsoft Store) add a decoder.",
                                "avif image" => " Microsoft's AV1 Video Extension (Microsoft Store) adds a decoder.",
                                "camera raw image" | "canon raw" => " Microsoft's Raw Image Extension (Microsoft Store) adds more cameras.",
                                _ => "",
                            };
                            let banner = Some(format!("{}, shown as hex: {e}.{hint}", found.name));
                            let _ = tx.send(Msg::View { id, src: Source::open(&path), mode: Mode::Hex, banner });
                        }
                        },
                    },
                    Kind::Binary if archive::Format::from_detected(found.name, &path).is_some() => {
                        let format = archive::Format::from_detected(found.name, &path).unwrap();
                        match archive::list(&path, format) {
                            Ok(entries) => {
                                let _ = tx.send(Msg::Archive { id, format, entries });
                            }
                            // 7z with encrypted names: nothing to list until
                            // the password is in, but it can still extract.
                            Err(archive::Error::NeedPassword) => {
                                let enc = archive::Entry { name: "(names are encrypted)".into(), size: 0, packed: None, dir: true, encrypted: true, link: false };
                                let _ = tx.send(Msg::Archive { id, format, entries: vec![enc] });
                            }
                            Err(e) => {
                                let banner = Some(format!("{}, shown as hex: pry couldn't read it ({e}).", found.name));
                                let _ = tx.send(Msg::View { id, src: Source::open(&path), mode: Mode::Hex, banner });
                            }
                        }
                    }
                    Kind::Binary => {
                        let banner = Some(format!("{}, shown as hex. No preview for this one. {}", found.name, file_info(&path)));
                        let _ = tx.send(Msg::View { id, src: Source::open(&path), mode: Mode::Hex, banner });
                    }
                    Kind::Unknown => {
                        let banner = Some(format!("unknown file type, shown as hex. {}", file_info(&path)));
                        let _ = tx.send(Msg::View { id, src: Source::open(&path), mode: Mode::Hex, banner });
                    }
                }
                ctx.request_repaint();
                });
                if std::panic::catch_unwind(opening).is_err() {
                    let banner = Some("couldn't read this file as its type, shown as hex".into());
                    let _ = panicked.send(Msg::View { id, src: Source::open(&failed), mode: Mode::Hex, banner });
                    repaint.request_repaint();
                }
            })
            .ok();
    }

    /// Media that can't play falls back to hex, with the reason on top.
    fn fallback_to_hex(&mut self, ctx: &egui::Context, reason: String) {
        let Some(path) = self.path.clone() else { return };
        if let Some(p) = &self.player {
            p.stop();
        }
        self.wave = None;
        let (tx, ctx2, id) = (self.tx.clone(), ctx.clone(), self.open_id);
        std::thread::spawn(move || {
            let _ = tx.send(Msg::View { id, src: Source::open(&path), mode: Mode::Hex, banner: Some(reason) });
            ctx2.request_repaint();
        });
        self.content = Content::Loading;
    }

    fn handle_messages(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Detected { path, id } if id == self.open_id => {
                    self.content = Content::Media;
                    self.pending_media = Some(path);
                    self.ensure_player(ctx);
                }
                Msg::View { id, src, mode, banner } if id == self.open_id => match src {
                    Ok(src) => {
                        let c = ctx.clone();
                        let mut v = Viewer::new(src, mode, move || c.request_repaint());
                        v.banner = banner;
                        self.content = Content::View(v);
                    }
                    Err(e) => {
                        let mut v = Viewer::new(Source::Owned(Vec::new()), Mode::Hex, || {});
                        v.banner = Some(format!("couldn't read the file: {e}"));
                        self.content = Content::View(v);
                    }
                },
                Msg::Player(res) => {
                    self.player_starting = false;
                    match res {
                        Ok(p) => {
                            if self.resident_on {
                                // Keep mpv's video output alive while idle, so a
                                // video handed to the resident starts as fast as audio.
                                p.set("force-window", "yes");
                            }
                            // Anything set before mpv was up. At the defaults
                            // this sends nothing, so first audio isn't touched.
                            if self.settings.looping {
                                p.set_loop(true);
                            }
                            if self.settings.speed != actions::SPEED_DEFAULT {
                                p.set_speed(self.settings.speed_value());
                            }
                            self.player = Some(p);
                        }
                        Err(e) => self.player_error = Some(e),
                    }
                }
                Msg::NoPrestart => {
                    self.player_starting = false;
                    if matches!(self.content, Content::Media) {
                        self.ensure_player(ctx);
                    }
                }
                Msg::Neighbour(Some(p)) => self.open(ctx, p),
                Msg::Pdf { id, pdf } if id == self.open_id => {
                    self.content = Content::Pdf(documents::PdfView::new(pdf));
                }
                Msg::Page { id, path, site, doc } if id == self.open_id => {
                    self.page_doc = doc;
                    self.opened_as_page = true;
                    self.pending_page = Some((path, site));
                }
                Msg::Html(id, e) if id == self.open_id => self.page_event(ctx, e),
                Msg::Remote { req, reply, received, shown } => {
                    self.unhide();
                    if req.compress {
                        let Some(p) = req.path else { continue };
                        if !self.confirm_leave() {
                            continue;
                        }
                        // Explorer runs the verb once per selected item; items
                        // within a second of each other join one session.
                        match &mut self.content {
                            Content::Compress { sources, last, .. } if last.elapsed().as_millis() < 1000 => {
                                if !sources.contains(&p) {
                                    sources.push(p);
                                }
                                *last = Instant::now();
                            }
                            _ => {
                                if let Some(p) = &self.player {
                                    p.stop();
                                }
                                self.open_id += 1;
                                if let Some(p) = &self.player {
                                    p.stop();
                                }
                                self.wave = None;
                                self.wave_for = None;
                                self.timeline.clear();
                                self.pending_media = None;
                                self.pending_page = None;
                                self.return_to = None;
                                self.path = None;
                                self.content = Content::Compress { sources: vec![p], out: archive::Out::Zip, last: Instant::now() };
                                ctx.send_viewport_cmd(egui::ViewportCommand::Title("compress - pry".into()));
                            }
                        }
                        continue;
                    }
                    if let Some(p) = req.path {
                        self.open(ctx, p);
                    }
                    if let (Some(since), Some(reply)) = (req.bench_since, reply) {
                        // Time from the launching process's creation.
                        let now_ms = win::now_filetime().saturating_sub(since) as f64 / 10_000.0;
                        let started_ms = now_ms - received.elapsed().as_secs_f64() * 1000.0;
                        let b = Bench {
                            started: received,
                            started_ms,
                            frames: 0,
                            window_ms: Arc::default(),
                            first_frame_ms: None,
                            marks: vec![("received", started_ms)],
                            deadline: Instant::now() + std::time::Duration::from_secs(10),
                            reply: Some(reply),
                        };
                        let _ = b.window_ms.set(b.ms(shown));
                        self.bench = Some(b);
                    }
                    ctx.request_repaint();
                }
                Msg::Editor { id, mut editor } if id == self.open_id => {
                    // A file pulled out of an archive is a temp copy: saving
                    // it would be thrown away with the temp folder.
                    if self.return_to.is_some() || archive::is_preview(&editor.path) {
                        editor.editable = false;
                        editor.message = Some("inside an archive, so read-only".into());
                    }
                    self.content = Content::Editor(*editor);
                }
                Msg::TextFile(id) if id == self.open_id => self.text_file = true,
                Msg::Model { id, mesh, format } if id == self.open_id => {
                    self.content = Content::Model(model::View::new(mesh, format));
                }
                Msg::Animation { id, frames, format } if id == self.open_id => {
                    self.content = Content::Image(picture::View::animated(ctx, frames, format.trim_end_matches(" image").to_string()));
                }
                Msg::Picture { id, decoded, format } if id == self.open_id => {
                    self.content = Content::Image(picture::View::new(ctx, decoded, format.trim_end_matches(" image").to_string()));
                }
                Msg::Archive { id, format, entries } if id == self.open_id => {
                    let v = archive::View::new(format, entries);
                    self.archive_needs_password = v.encrypted;
                    self.content = Content::Archive(v);
                }
                Msg::Notice(text) => self.notice = Some((text, Instant::now())),
                Msg::Preview { id, file, archive } if id == self.open_id => {
                    self.open(ctx, file);
                    self.return_to = Some(archive);
                }
                Msg::Tray(cmd) => match cmd {
                    resident::TrayCmd::Open => self.unhide(),
                    resident::TrayCmd::ToggleResident => self.set_resident(ctx, !resident::enabled()),
                    resident::TrayCmd::ToggleAutostart => {
                        let _ = resident::set_autostart(!resident::autostart());
                    }
                    resident::TrayCmd::Quit => self.quit(ctx),
                },
                _ => {}
            }
        }
        // Hand a detected media file to mpv once mpv is up.
        if matches!(self.content, Content::Media) {
            if let Some(err) = self.player_error.clone() {
                self.pending_media = None;
                self.fallback_to_hex(ctx, format!("can't play media: {err}"));
            } else if let Some(p) = &self.player {
                let Some(path) = self.pending_media.take() else { return };
                if p.is_current(&path) {
                    return;
                }
                if let Err(e) = p.load(&path) {
                    self.fallback_to_hex(ctx, format!("can't play this file: {e}"));
                }
            }
        }
    }

    fn step_file(&mut self, step: i32) {
        // `open` asks about unsaved edits.
        let Some(cur) = self.path.clone() else { return };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Neighbour(system::neighbour(&cur, step)));
        });
    }

    fn toggle_loop(&mut self) {
        self.settings.looping = !self.settings.looping;
        if let Some(p) = &self.player {
            p.set_loop(self.settings.looping);
        }
    }

    /// `delta` is a step, or `i32::MIN` to go back to 1x.
    fn change_speed(&mut self, delta: i32) {
        let moved = if delta == i32::MIN { self.settings.reset_speed() } else { self.settings.step_speed(delta) };
        if let (true, Some(p)) = (moved, &self.player) {
            p.set_speed(self.settings.speed_value());
        }
    }

    /// `delta` is a step, or `i32::MIN` to go back to 100%.
    fn change_zoom(&mut self, delta: i32) {
        if delta == i32::MIN {
            self.settings.reset_zoom();
        } else {
            self.settings.step_zoom(delta);
        }
    }

    /// Which quick actions fit what's on screen. Hex follows the view, so a
    /// text file switched to hex with Ctrl+H gets the hex actions.
    fn action_set(&self) -> Set {
        match &self.content {
            Content::Media => Set::Media,
            Content::View(v) if v.mode == Mode::Hex => Set::Hex,
            Content::View(_) => Set::Text,
            Content::Page(_) => Set::Page,
            Content::Image(_) => Set::Image,
            Content::Archive(_) => Set::Archive,
            Content::Compress { .. } => Set::Compress,
            // A pdf zooms like text; the stepper scales the page width.
            Content::Pdf(_) => Set::Text,
            Content::Model(_) => Set::Model,
            Content::Editor(_) => Set::Editor,
            Content::Empty | Content::Loading => Set::None,
        }
    }

    /// Starts WebView2 for a page. If it can't start, the page shows as text
    /// with the reason on top.
    fn show_page(&mut self, ctx: &egui::Context, path: &std::path::Path, site: html::Site) {
        self.opened_as_page = true;
        self.page_loaded = false;
        let (tx, c, id) = (self.tx.clone(), ctx.clone(), self.open_id);
        let on_event = move |e| {
            let _ = tx.send(Msg::Html(id, e));
            c.request_repaint();
        };
        match html::View::new(self.hwnd, site, on_event) {
            Ok(v) => self.content = Content::Page(v),
            Err(e) => {
                let banner = Some(format!("The HTML viewer couldn't start (WebView2: {e}), so this page is shown as text."));
                let (tx, ctx, path) = (self.tx.clone(), ctx.clone(), path.to_path_buf());
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::View { id, src: Source::open(&path), mode: Mode::Text, banner });
                    ctx.request_repaint();
                });
            }
        }
    }

    fn page_event(&mut self, ctx: &egui::Context, e: html::Event) {
        use html::Key as K;
        match e {
            html::Event::Loaded => {
                self.page_loaded = true;
                if let Some(b) = &mut self.bench {
                    let t = b.ms(Instant::now());
                    b.marks.push(("page_loaded", t));
                }
            }
            html::Event::Blocked(url) => self.notice = Some((format!("link not followed: {url}"), Instant::now())),
            html::Event::Open(path) => self.open(ctx, path),
            html::Event::Key(k) => match k {
                K::Close => self.close_window(ctx),
                K::Convert => self.convert_open = !self.convert_open,
                K::Hex => self.toggle_view_mode(ctx),
                K::Next => self.step_file(1),
                K::Prev => self.step_file(-1),
                K::ZoomIn => self.change_zoom(1),
                K::ZoomOut => self.change_zoom(-1),
                K::ZoomReset => self.change_zoom(i32::MIN),
                K::Fullscreen => self.toggle_fullscreen(ctx),
                K::Escape if self.fullscreen => self.toggle_fullscreen(ctx),
                K::Escape => {}
                K::Menu => self.menu(ctx),
            },
        }
    }

    /// Between a viewer and the file's text: `source` and `view` in the bar.
    /// The source opens in the editor.
    fn toggle_page_source(&mut self, ctx: &egui::Context) {
        let Some(path) = self.path.clone() else { return };
        match &self.content {
            Content::Page(_) | Content::Model(_) => {
                self.viewing_source = true;
                let (tx, ctx, id) = (self.tx.clone(), ctx.clone(), self.open_id);
                std::thread::spawn(move || {
                    let _ = match editor::Editor::open(&path) {
                        Ok(e) => tx.send(Msg::Editor { id, editor: Box::new(e) }),
                        Err(_) => tx.send(Msg::View { id, src: Source::open(&path), mode: Mode::Text, banner: None }),
                    };
                    ctx.request_repaint();
                });
            }
            Content::View(_) | Content::Editor(_) => {
                // Still the same file: keep the way back to its archive.
                let back = self.return_to.clone();
                self.open(ctx, path);
                self.return_to = back;
            }
            _ => {}
        }
    }

    fn toggle_view_mode(&mut self, ctx: &egui::Context) {
        let leaving_editor = matches!(self.content, Content::Editor(_));
        if leaving_editor && !self.confirm_leave() {
            return;
        }
        if let (true, Some(path)) = (matches!(self.content, Content::Page(_) | Content::Editor(_)), self.path.clone()) {
            let (tx, ctx, id) = (self.tx.clone(), ctx.clone(), self.open_id);
            std::thread::spawn(move || {
                let _ = tx.send(Msg::View { id, src: Source::open(&path), mode: Mode::Hex, banner: None });
                ctx.request_repaint();
            });
            return;
        }
        if let (Content::View(v), Some(path)) = (&self.content, self.path.clone()) {
            let mode = if v.mode == Mode::Hex { Mode::Text } else { Mode::Hex };
            let (tx, ctx, id) = (self.tx.clone(), ctx.clone(), self.open_id);
            std::thread::spawn(move || {
                let _ = tx.send(Msg::View { id, src: Source::open(&path), mode, banner: None });
                ctx.request_repaint();
            });
        }
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        self.fullscreen = !self.fullscreen;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
    }

    /// Marks the clip's start or end where playback is now.
    fn mark(&mut self, start: bool) {
        let Some(p) = &self.player else { return };
        let (loaded, at) = {
            let s = p.state.lock().unwrap();
            (s.loaded, s.position)
        };
        if loaded {
            if start {
                self.timeline.set_start(at);
            } else {
                self.timeline.set_end(at);
            }
        }
    }

    /// Calls off a pending hide, including the see-through first frame of
    /// `--tray`.
    fn unhide(&mut self) {
        self.hide_stage = 0;
        win::set_transparent(self.hwnd, false);
    }

    fn job_running(&self) -> bool {
        self.convert_job.as_ref().is_some_and(|j| !j.state().is_over())
    }

    /// The scrubber strip under audio and video, and what it asks for.
    fn timeline_ui(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some(p) = &self.player else { return };
        let s = p.state.lock().unwrap().clone();
        let busy = self.job_running();
        match self.timeline.ui(ui, rect, s.position, s.duration, s.paused, s.has_video, busy) {
            Some(timeline::Action::Seek(t)) => p.seek_absolute(t),
            Some(timeline::Action::TogglePlay) => p.toggle_pause(),
            Some(timeline::Action::Save { start, end, exact }) => {
                if let (false, Some(path)) = (self.refuse_in_preview(), self.path.clone()) {
                    let c = ui.ctx().clone();
                    self.convert_job = Some(convert::clip(&path, start, end, exact, system::find_tool("ffmpeg.exe"), system::find_tool("ffprobe.exe"), move || c.request_repaint()));
                    self.convert_open = true;
                }
            }
            None => {}
        }
    }

    fn is_media(&self) -> bool {
        matches!(self.content, Content::Media)
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if pressed(Modifiers::COMMAND, Key::L) {
            self.toggle_loop();
        }
        // Ctrl+Shift+E edits (v0.7); checked first, since Ctrl+E would
        // otherwise match it too. Ctrl+E stays convert.
        if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::E) {
            if let Content::Editor(e) = &mut self.content {
                e.toggle_editing();
            }
        } else if pressed(Modifiers::COMMAND, Key::E) {
            self.convert_open = !self.convert_open;
        }
        if matches!(self.content, Content::Editor(_)) && pressed(Modifiers::COMMAND, Key::S) {
            self.save_editor();
        }
        // While editing, Ctrl+H is replace and Ctrl+arrows move by word.
        let editing = self.editor_editing();
        if !editing && pressed(Modifiers::COMMAND, Key::H) {
            self.toggle_view_mode(ctx);
        }
        if pressed(Modifiers::COMMAND, Key::Q) {
            self.quit(ctx);
        }
        if pressed(Modifiers::COMMAND, Key::W) {
            self.close_window(ctx);
        }
        // A text field (find, go to line, password) keeps them for itself.
        let typing = editing || ctx.text_edit_focused();
        if !typing && pressed(Modifiers::COMMAND, Key::ArrowRight) {
            self.step_file(1);
        }
        if !typing && pressed(Modifiers::COMMAND, Key::ArrowLeft) {
            self.step_file(-1);
        }
        if pressed(Modifiers::NONE, Key::F11) {
            self.toggle_fullscreen(ctx);
        }
        if self.fullscreen && pressed(Modifiers::NONE, Key::Escape) {
            self.toggle_fullscreen(ctx);
        }
        if pressed(Modifiers::NONE, Key::F10) {
            self.menu(ctx);
        }
        if matches!(self.content, Content::Image(_)) {
            let zoom_in = pressed(Modifiers::COMMAND, Key::Equals) || pressed(Modifiers::COMMAND, Key::Plus);
            let zoom_out = pressed(Modifiers::COMMAND, Key::Minus);
            let fit = pressed(Modifiers::COMMAND, Key::Num0);
            let space = pressed(Modifiers::NONE, Key::Space);
            // Like a photo viewer: plain arrows walk the folder.
            let next = pressed(Modifiers::NONE, Key::ArrowRight);
            let prev = pressed(Modifiers::NONE, Key::ArrowLeft);
            if let Content::Image(v) = &mut self.content {
                if zoom_in {
                    v.step(1);
                }
                if zoom_out {
                    v.step(-1);
                }
                if fit {
                    v.fit();
                }
                if let (true, Some(a)) = (space, &mut v.anim) {
                    a.toggle();
                }
            }
            if next {
                self.step_file(1);
            }
            if prev {
                self.step_file(-1);
            }
        }
        if matches!(self.action_set(), Set::Text | Set::Hex | Set::Page | Set::Archive) {
            // Ctrl+= and Ctrl++ (Shift is ignored), plus the numpad keys.
            if pressed(Modifiers::COMMAND, Key::Equals) || pressed(Modifiers::COMMAND, Key::Plus) {
                self.change_zoom(1);
            }
            if pressed(Modifiers::COMMAND, Key::Minus) {
                self.change_zoom(-1);
            }
            if pressed(Modifiers::COMMAND, Key::Num0) {
                self.change_zoom(i32::MIN);
            }
        }
        if self.is_media() {
            if pressed(Modifiers::NONE, Key::OpenBracket) {
                self.change_speed(-1);
            }
            if pressed(Modifiers::NONE, Key::CloseBracket) {
                self.change_speed(1);
            }
            if pressed(Modifiers::NONE, Key::Backspace) {
                self.change_speed(i32::MIN);
            }
        }
        if self.is_media() {
            if pressed(Modifiers::NONE, Key::I) {
                self.mark(true);
            }
            if pressed(Modifiers::NONE, Key::O) {
                self.mark(false);
            }
            if let Some(p) = &self.player {
                if pressed(Modifiers::NONE, Key::Space) {
                    p.toggle_pause();
                }
                if pressed(Modifiers::NONE, Key::ArrowRight) {
                    p.seek_relative(SEEK_STEP);
                }
                if pressed(Modifiers::NONE, Key::ArrowLeft) {
                    p.seek_relative(-SEEK_STEP);
                }
                if pressed(Modifiers::NONE, Key::ArrowUp) {
                    p.add_volume(VOLUME_STEP);
                }
                if pressed(Modifiers::NONE, Key::ArrowDown) {
                    p.add_volume(-VOLUME_STEP);
                }
            }
        }
    }

    /// The native menu: every toggle that isn't on screen.
    fn menu(&mut self, ctx: &egui::Context) {
        const PLAY: u32 = 1;
        const LOOP: u32 = 2;
        const NEXT: u32 = 3;
        const PREV: u32 = 4;
        const FULL: u32 = 5;
        const HEX: u32 = 6;
        const CONVERT: u32 = 7;
        const QUIT: u32 = 8;
        const STAY: u32 = 9;
        const LOGIN: u32 = 10;
        const MARK_IN: u32 = 11;
        const MARK_OUT: u32 = 12;
        let media = self.is_media() && self.player.is_some();
        let paused = self.player.as_ref().is_some_and(|p| p.state.lock().unwrap().paused);
        let looping = self.settings.looping;
        let view_mode = match &self.content {
            Content::View(v) => Some(v.mode),
            _ => None,
        };
        let has_file = self.path.is_some();
        let items = [
            MenuItem::Item { id: PLAY, label: if paused { "Play\tSpace" } else { "Pause\tSpace" }, checked: false, enabled: media },
            MenuItem::Item { id: LOOP, label: "Loop\tCtrl+L", checked: looping, enabled: media },
            MenuItem::Item { id: MARK_IN, label: "Set clip start\tI", checked: false, enabled: media },
            MenuItem::Item { id: MARK_OUT, label: "Set clip end\tO", checked: false, enabled: media },
            MenuItem::Separator,
            MenuItem::Item { id: NEXT, label: "Next file in folder\tCtrl+Right", checked: false, enabled: has_file },
            MenuItem::Item { id: PREV, label: "Previous file in folder\tCtrl+Left", checked: false, enabled: has_file },
            MenuItem::Separator,
            MenuItem::Item {
                id: HEX,
                label: "Hex view\tCtrl+H",
                checked: view_mode == Some(Mode::Hex),
                enabled: view_mode.is_some(),
            },
            MenuItem::Item { id: FULL, label: "Full screen\tF11", checked: self.fullscreen, enabled: true },
            MenuItem::Separator,
            MenuItem::Item { id: CONVERT, label: "Convert\tCtrl+E", checked: false, enabled: true },
            MenuItem::Separator,
            MenuItem::Item { id: STAY, label: "Keep pry in the tray", checked: resident::enabled(), enabled: true },
            MenuItem::Item { id: LOGIN, label: "Start pry when I sign in", checked: resident::autostart(), enabled: true },
            MenuItem::Item { id: QUIT, label: "Quit\tCtrl+Q", checked: false, enabled: true },
        ];
        match win::popup_menu(self.hwnd, &items) {
            Some(PLAY) => {
                if let Some(p) = &self.player {
                    p.toggle_pause();
                }
            }
            Some(LOOP) => self.toggle_loop(),
            Some(MARK_IN) => self.mark(true),
            Some(MARK_OUT) => self.mark(false),
            Some(NEXT) => self.step_file(1),
            Some(PREV) => self.step_file(-1),
            Some(HEX) => self.toggle_view_mode(ctx),
            Some(FULL) => self.toggle_fullscreen(ctx),
            Some(CONVERT) => self.convert_open = !self.convert_open,
            Some(QUIT) => self.quit(ctx),
            Some(STAY) => self.set_resident(ctx, !resident::enabled()),
            Some(LOGIN) => {
                let _ = resident::set_autostart(!resident::autostart());
            }
            _ => {}
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let label_rect = Rect::from_min_size(rect.min + Vec2::new(12.0, 0.0), Vec2::new(64.0, rect.height()));
        let resp = ui.interact(label_rect, ui.scope_id().with("convert"), Sense::click());
        let color = if resp.hovered() || self.convert_open { Color32::WHITE } else { Color32::from_gray(150) };
        ui.painter().text(label_rect.left_center(), egui::Align2::LEFT_CENTER, "convert", FontId::proportional(14.0), color);
        if resp.clicked() {
            self.convert_open = !self.convert_open;
        }
        self.quick_actions(ui, Rect::from_min_max(Pos2::new(label_rect.max.x, rect.min.y), rect.max));
        ui.painter().hline(rect.x_range(), rect.max.y - 0.5, egui::Stroke::new(1.0, Color32::from_gray(28)));
    }

    /// The controls after `convert` that change with the open file. Spec:
    /// docs/quick-actions.md.
    fn quick_actions(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let set = self.action_set();
        if set == Set::None {
            return;
        }
        let sep_x = rect.min.x + 4.5;
        ui.painter().vline(sep_x, (rect.center().y - 7.0)..=(rect.center().y + 7.0), egui::Stroke::new(1.0, Color32::from_gray(48)));
        let mut row = BarRow { x: rect.min.x + 18.0, rect };
        let s = self.settings.clone();
        // Looking at a file pulled out of an archive: one click back.
        if let Some(back) = self.return_to.clone() {
            let name = back.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if row.item(ui, "back", &format!("‹ {name}"), Item::Button { active: false, enabled: true }).clicked() {
                self.open(ui.ctx(), back);
                return;
            }
            row.gap();
        }
        match set {
            Set::Editor => {
                self.zoom_stepper(ui, &mut row, &s);
                row.gap();
                let (editing, dirty, editable) = match &self.content {
                    Content::Editor(e) => (e.editing, e.dirty, e.editable),
                    _ => (false, false, false),
                };
                if editing {
                    if row.item(ui, "ed-save", "save", Item::Button { active: false, enabled: dirty }).clicked() {
                        self.save_editor();
                    }
                } else if row.item(ui, "ed-edit", "edit", Item::Button { active: false, enabled: editable }).on_hover_text("Ctrl+Shift+E").clicked() {
                    if let Content::Editor(e) = &mut self.content {
                        e.toggle_editing();
                    }
                }
                if self.viewing_source {
                    row.gap();
                    if row.item(ui, "ed-view", "view", Item::Button { active: false, enabled: true }).clicked() {
                        self.toggle_page_source(ui.ctx());
                    }
                }
            }
            Set::Model => {
                row.item(ui, "zoom-label", "zoom", Item::Label);
                let d = row.stepper(ui, "model-zoom", "view", false, false);
                if let Content::Model(v) = &mut self.content {
                    match d {
                        0 => {}
                        i32::MIN => v.reset(),
                        d => v.zoom(d),
                    }
                }
                row.gap();
                if row.item(ui, "model-reset", "reset", Item::Button { active: false, enabled: true }).clicked() {
                    if let Content::Model(v) = &mut self.content {
                        v.reset();
                    }
                }
                if self.text_file {
                    row.gap();
                    if row.item(ui, "model-source", "source", Item::Button { active: false, enabled: true }).clicked() {
                        self.toggle_page_source(ui.ctx());
                    }
                }
            }
            Set::Compress => {
                let current = match &self.content {
                    Content::Compress { out, .. } => *out,
                    _ => archive::Out::Zip,
                };
                row.item(ui, "to-label", "to", Item::Label);
                for &o in archive::OUTS {
                    if row.item(ui, &format!("out-{}", o.ext()), o.ext(), Item::Button { active: o == current, enabled: true }).clicked() {
                        if let Content::Compress { out, .. } = &mut self.content {
                            *out = o;
                        }
                    }
                }
                if current.takes_password() {
                    row.gap();
                    row.item(ui, "cpw-label", "password", Item::Label);
                    let r = Rect::from_min_size(Pos2::new(row.x, rect.center().y - 10.0), Vec2::new(150.0, 20.0));
                    ui.put(r, egui::TextEdit::singleline(&mut self.archive_password).password(true).hint_text("optional").font(FontId::proportional(13.0)));
                    row.x += 158.0;
                }
                row.gap();
                let busy = self.convert_job.as_ref().is_some_and(|j| !j.state().is_over());
                if row.item(ui, "compress-go", "compress", Item::Button { active: false, enabled: !busy }).clicked() {
                    self.start_compress(ui.ctx());
                }
            }
            Set::Archive => {
                // A failed try that wanted a password shows the field.
                if let Some(convert::State::Failed(e)) = self.convert_job.as_ref().map(|j| j.state()) {
                    if e.contains("password") {
                        self.archive_needs_password = true;
                    }
                }
                let mut go = row.item(ui, "extract", "extract all", Item::Button { active: false, enabled: self.convert_job.as_ref().is_none_or(|j| j.state().is_over()) }).clicked();
                if self.archive_needs_password {
                    row.gap();
                    row.item(ui, "pw-label", "password", Item::Label);
                    let r = Rect::from_min_size(Pos2::new(row.x, rect.center().y - 10.0), Vec2::new(170.0, 20.0));
                    go |= archive::password_field(ui, r, &mut self.archive_password);
                    row.x += 178.0;
                }
                if go {
                    self.start_extract(ui.ctx());
                }
            }
            Set::Media => {
                // Filled square = on, hollow = off, with the word next to it.
                let looping = if s.looping { "\u{25A0} loop" } else { "\u{25A1} loop" };
                if row.item(ui, "loop", looping, Item::Button { active: s.looping, enabled: true }).clicked() {
                    self.toggle_loop();
                }
                row.gap();
                row.item(ui, "speed-label", "speed", Item::Label);
                let label = actions::speed_label(s.speed_value());
                let d = row.stepper(ui, "speed", &label, s.speed == 0, s.speed + 1 == actions::SPEEDS.len());
                if d != 0 {
                    self.change_speed(d);
                }
            }
            Set::Hex => {
                row.item(ui, "bytes-label", "bytes", Item::Label);
                for &w in actions::HEX_WIDTHS {
                    if row.item(ui, &format!("w{w}"), &w.to_string(), Item::Button { active: s.hex_width == w, enabled: true }).clicked() {
                        self.settings.hex_width = w;
                    }
                }
                row.gap();
                self.zoom_stepper(ui, &mut row, &s);
            }
            Set::Text => {
                self.zoom_stepper(ui, &mut row, &s);
                if self.opened_as_page {
                    row.gap();
                    if row.item(ui, "page", "page", Item::Button { active: false, enabled: true }).clicked() {
                        self.toggle_page_source(ui.ctx());
                    }
                }
            }
            Set::Image => {
                let (label, at_min, at_max) = match &self.content {
                    Content::Image(v) => {
                        let z = v.zoom.unwrap_or(v.shown_scale);
                        (v.zoom_label(), z <= picture::ZOOMS[0] + 1e-3, z >= *picture::ZOOMS.last().unwrap() - 1e-3)
                    }
                    _ => ("fit".into(), false, false),
                };
                row.item(ui, "zoom-label", "zoom", Item::Label);
                let d = row.stepper(ui, "img-zoom", &label, at_min, at_max);
                if let Content::Image(v) = &mut self.content {
                    match d {
                        0 => {}
                        i32::MIN => v.fit(),
                        d => v.step(d),
                    }
                }
                row.gap();
                // Animations: pause and play; stills: the backdrop.
                let playing = match &self.content {
                    Content::Image(v) => v.anim.as_ref().map(|a| a.playing),
                    _ => None,
                };
                if let Some(playing) = playing {
                    if row.item(ui, "anim-play", if playing { "pause" } else { "play" }, Item::Button { active: !playing, enabled: true }).clicked() {
                        if let Content::Image(v) = &mut self.content {
                            if let Some(a) = &mut v.anim {
                                a.toggle();
                            }
                        }
                    }
                    return;
                }
                row.item(ui, "bg-label", "backdrop", Item::Label);
                if row.item(ui, "bg", s.backdrop.label(), Item::Button { active: false, enabled: true }).clicked() {
                    self.settings.backdrop = s.backdrop.next();
                }
            }
            Set::Page => {
                self.zoom_stepper(ui, &mut row, &s);
                row.gap();
                // Only files that are text themselves have a source to show.
                if self.text_file && row.item(ui, "source", "source", Item::Button { active: false, enabled: true }).clicked() {
                    self.toggle_page_source(ui.ctx());
                }
            }
            Set::None => {}
        }
        // A note on the right, e.g. a link that wasn't followed. Fades after 4 s.
        if let Some((text, at)) = &self.notice {
            if at.elapsed().as_secs_f32() < 4.0 {
                let font = FontId::proportional(13.0);
                let max_w = (rect.max.x - row.x - 24.0).max(0.0);
                let galley = ui.painter().layout(text.clone(), font, Color32::from_gray(150), max_w);
                let pos = Pos2::new(rect.max.x - 12.0 - galley.size().x, rect.center().y - galley.size().y / 2.0);
                if galley.rows.len() == 1 {
                    ui.painter().galley(pos, galley, Color32::from_gray(150));
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            } else {
                self.notice = None;
            }
        }
    }

    fn zoom_stepper(&mut self, ui: &mut egui::Ui, row: &mut BarRow, s: &Settings) {
        row.item(ui, "zoom-label", "zoom", Item::Label);
        let label = actions::zoom_label(s.zoom_value());
        let d = row.stepper(ui, "zoom", &label, s.zoom == 0, s.zoom + 1 == actions::ZOOMS.len());
        if d != 0 {
            self.change_zoom(d);
        }
    }

    /// The converter row under the bar (v0.3). Spec: docs/converter.md.
    fn convert_panel(&mut self, ui: &mut egui::Ui, rect: Rect) -> f32 {
        enum Do {
            Nothing,
            Start(convert::Target),
            Cancel,
            Show(PathBuf),
            Clear,
            Extract,
        }
        let h = 34.0;
        let r = Rect::from_min_size(rect.min, Vec2::new(rect.width(), h));
        let mut row = BarRow { x: r.min.x + 12.0, rect: r };
        let mut action = Do::Nothing;
        if let Some(job) = &self.convert_job {
            let state = job.state();
            let src = job.source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let what = job.label.clone();
            match &state {
                convert::State::Probing | convert::State::Running { .. } => {
                    let pct = state.fraction().map(|f| format!("  {}%", (f * 100.0) as i32)).unwrap_or_default();
                    row.item(ui, "conv-what", &format!("{src} → {what}{pct}"), Item::Label);
                    if row.item(ui, "conv-cancel", "cancel", Item::Button { active: false, enabled: true }).clicked() {
                        action = Do::Cancel;
                    }
                    // Progress as a white hairline filling the panel's bottom edge.
                    if let Some(f) = state.fraction() {
                        let x = r.min.x + r.width() * f;
                        ui.painter().hline(r.min.x..=x, r.max.y - 1.0, egui::Stroke::new(2.0, Color32::WHITE));
                    }
                }
                convert::State::Finished(p) => {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    row.item(ui, "conv-saved-l", "saved", Item::Label);
                    row.item(ui, "conv-saved", &name, Item::Value);
                    row.gap();
                    if row.item(ui, "conv-show", "show in folder", Item::Button { active: false, enabled: true }).clicked() {
                        action = Do::Show(p.clone());
                    }
                    if row.item(ui, "conv-done", "done", Item::Button { active: false, enabled: true }).clicked() {
                        action = Do::Clear;
                    }
                }
                convert::State::Failed(e) => {
                    row.item(ui, "conv-err", &format!("{src} → {what} failed: {e}"), Item::Value);
                    if row.item(ui, "conv-ok", "ok", Item::Button { active: false, enabled: true }).clicked() {
                        action = Do::Clear;
                    }
                }
                convert::State::Cancelled => {
                    row.item(ui, "conv-x", "cancelled, nothing was saved", Item::Label);
                    if row.item(ui, "conv-ok", "ok", Item::Button { active: false, enabled: true }).clicked() {
                        action = Do::Clear;
                    }
                }
            }
        } else if self.is_media() && self.path.is_some() {
            let has_video = self.player.as_ref().is_some_and(|p| {
                let s = p.state.lock().unwrap();
                s.loaded && s.has_video
            });
            row.item(ui, "conv-to", "to", Item::Label);
            if has_video {
                for &t in convert::VIDEO_TARGETS {
                    let resp = row.item(ui, &format!("conv-{}", t.ext()), t.ext(), Item::Button { active: false, enabled: true });
                    if resp.on_hover_text(t.describe()).clicked() {
                        action = Do::Start(t);
                    }
                }
                row.gap();
                row.item(ui, "conv-audio", "audio only", Item::Label);
            }
            for &t in convert::AUDIO_TARGETS {
                let resp = row.item(ui, &format!("conv-{}", t.ext()), t.ext(), Item::Button { active: false, enabled: true });
                if resp.on_hover_text(t.describe()).clicked() {
                    action = Do::Start(t);
                }
            }
            row.gap();
            row.item(ui, "conv-where", "saved next to the file", Item::Label);
        } else if let (Content::Archive(_), Some(p)) = (&self.content, &self.path) {
            let folder = archive::folder_name(p);
            if row.item(ui, "conv-extract", &format!("extract all to {folder}/"), Item::Button { active: false, enabled: true }).clicked() {
                action = Do::Extract;
            }
        } else if matches!(self.content, Content::Image(_)) && self.path.is_some() {
            row.item(ui, "conv-to", "to", Item::Label);
            for &t in convert::IMAGE_TARGETS {
                let resp = row.item(ui, &format!("conv-{}", t.ext()), t.ext(), Item::Button { active: false, enabled: true });
                if resp.on_hover_text(t.describe()).clicked() {
                    action = Do::Start(t);
                }
            }
            row.gap();
            row.item(ui, "conv-where", "saved next to the file", Item::Label);
        } else {
            row.item(ui, "conv-none", "pry converts audio, video and images. Other files get converters along with their viewers.", Item::Label);
        }
        ui.painter().hline(r.x_range(), r.max.y - 0.5, egui::Stroke::new(1.0, Color32::from_gray(28)));
        match action {
            Do::Nothing => {}
            Do::Start(t) => {
                if let (false, Some(src)) = (self.refuse_in_preview(), self.path.clone()) {
                    let c = ui.ctx().clone();
                    self.convert_job = Some(convert::Job::start(
                        &src,
                        t,
                        system::find_tool("ffmpeg.exe"),
                        system::find_tool("ffprobe.exe"),
                        move || c.request_repaint(),
                    ));
                }
            }
            Do::Cancel => {
                if let Some(j) = &self.convert_job {
                    j.cancel();
                }
            }
            Do::Show(p) => convert::show_in_folder(&p),
            Do::Clear => self.convert_job = None,
            Do::Extract => self.start_extract(ui.ctx()),
        }
        h
    }

    fn empty_hint(ui: &mut egui::Ui, rect: Rect) {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Drop a file here",
            FontId::proportional(15.0),
            Color32::from_gray(110),
        );
    }

    fn media_ui(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some(p) = &self.player else { return };
        let s = p.state.lock().unwrap().clone();
        if let Some(e) = s.error {
            self.fallback_to_hex(ui.ctx(), format!("can't play this file: {e}"));
            return;
        }
        if !s.loaded || s.has_video {
            return;
        }
        // Audio: start peaks once, after playback has started.
        if self.wave_for != self.path {
            let c = ui.ctx().clone();
            self.wave = self.path.as_ref().map(|path| Waveform::start(path, system::find_tool("ffmpeg.exe"), move || c.request_repaint()));
            self.wave_for = self.path.clone();
        }
        if let Some(w) = &self.wave {
            if let Some(t) = w.ui(ui, rect, s.position, s.duration) {
                p.seek_absolute(t);
            }
        }
        if s.paused {
            ui.painter().text(rect.right_top() + Vec2::new(-16.0, 12.0), egui::Align2::RIGHT_TOP, "paused", FontId::proportional(13.0), Color32::from_gray(150));
        }
    }

    fn give_wid(&mut self) {
        if self.wid_given {
            return;
        }
        if let (Some(p), Some(v)) = (&self.player, &self.video) {
            if p.wid_set() || win::is_visible(self.hwnd) {
                if !p.wid_set() {
                    p.set_wid(v.id());
                }
                self.wid_given = true;
            }
        }
    }

    fn place_video(&mut self, ctx: &egui::Context, rect: Rect) {
        let visible = self.is_media() && self.player.as_ref().is_some_and(|p| {
            let s = p.state.lock().unwrap();
            s.loaded && s.has_video && s.error.is_none()
        });
        if let Some(v) = &mut self.video {
            let ppp = ctx.pixels_per_point();
            let (x, y) = ((rect.min.x * ppp).round() as i32, (rect.min.y * ppp).round() as i32);
            let (w, h) = ((rect.width() * ppp).round() as i32, (rect.height() * ppp).round() as i32);
            v.place(x, y, w, h, visible);
        }
    }

    fn bench_tick(&mut self, ctx: &egui::Context) {
        let Some(b) = &mut self.bench else { return };
        b.frames += 1;
        if b.frames == 1 {
            // End of the first ui pass; the frame is presented right after.
            let t = b.ms(Instant::now());
            b.first_frame_ms = Some(t);
            b.marks.push(("frame1_end", t));
        }
        ctx.request_repaint();
        let state = self.player.as_ref().map(|p| p.state.lock().unwrap().clone());
        // Only media has audio and video times; a resident player keeps the
        // last file's.
        let media = matches!(self.content, Content::Media);
        let play_ms = state.as_ref().and_then(|s| s.first_play).filter(|_| media).map(|t| b.ms(t));
        let video_ms = state.as_ref().and_then(|s| s.first_video).filter(|_| media).map(|t| b.ms(t));
        let window_ms = b.window_ms.get().copied();
        let (view, detail) = match &self.content {
            Content::Empty => ("empty", None),
            Content::Loading => ("loading", None),
            Content::Media => match &state {
                Some(s) if s.loaded && s.has_video => ("video", None),
                Some(s) if s.loaded => ("audio", None),
                _ => ("media", None),
            },
            Content::View(v) => (if v.mode == Mode::Hex { "hex" } else { "text" }, v.banner.clone()),
            Content::Page(_) => (match self.page_doc { Some("lottie") => "animation", Some(_) => "document", None => "html" }, self.page_doc.map(str::to_string)),
            Content::Pdf(v) => ("pdf", Some(format!("{} pages", v.page_count()))),
            Content::Editor(e) => ("text", e.lang().map(|l| format!("{l:?}, {} syntax errors", e.error_count()))),
            Content::Model(v) => ("3d", Some(format!("{} triangles {}", v.triangles, v.format))),
            Content::Image(v) => ("image", Some(format!("{} x {} {} via {}", v.full[0], v.full[1], v.format, v.via))),
            Content::Archive(v) => ("archive", Some(format!("{}, {} entries", v.format.label(), v.entries.len()))),
            Content::Compress { sources, .. } => ("compress", Some(format!("{} items", sources.len()))),
        };
        let settled = match view {
            "loading" => false,
            "html" | "document" | "animation" => self.page_loaded,
            "pdf" => matches!(&self.content, Content::Pdf(v) if v.rendered_any),
            "video" => play_ms.is_some() && video_ms.is_some(),
            "audio" => play_ms.is_some(),
            "media" => self.player_error.is_some(),
            _ => true,
        };
        if (window_ms.is_some() && settled) || Instant::now() > b.deadline {
            let num = |v: Option<f64>| v.map_or("null".to_string(), |v| format!("{v:.1}"));
            let text = |v: Option<String>| v.map_or("null".to_string(), |v| format!("{v:?}"));
            let marks: Vec<String> = b.marks.iter().map(|(k, v)| format!("\"{k}\": {v:.1}")).collect();
            let json = format!(
                "{{\"mode\": \"{}\", \"window_ms\": {}, \"first_frame_ms\": {}, \"first_audio_ms\": {}, \"first_video_ms\": {}, \"view\": \"{}\", \"detail\": {}, \"marks\": {{{}}}}}",
                if b.reply.is_some() { "warm" } else { "cold" },
                num(window_ms),
                num(b.first_frame_ms),
                num(play_ms),
                num(video_ms),
                view,
                text(detail.or(self.player_error.clone())),
                marks.join(", ")
            );
            match b.reply.take() {
                // Warm: answer the launching process and stay resident.
                Some(reply) => reply.send(&json),
                None => {
                    println!("{json}");
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            self.bench = None;
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }

    /// Runs every frame, and also while the window is hidden in the tray, so
    /// launches and tray commands are handled either way.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_messages(ctx);
        // The close button: to the tray when resident. Here and not in `ui`,
        // which doesn't run while the window is minimized.
        if !self.quitting && ctx.input(|i| i.viewport().close_requested()) {
            let dirty = matches!(&self.content, Content::Editor(e) if e.dirty);
            if self.resident_on || dirty {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                if dirty {
                    win::show_window(self.hwnd);
                }
                if self.confirm_leave() {
                    if self.resident_on {
                        win::show_window(self.hwnd);
                        self.to_tray(ctx);
                    } else {
                        self.quitting = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // GPU buffers of closed 3D models are freed here, on the GL thread.
        if let Some(gl) = frame.gl() {
            model::empty_trash(gl);
        }
        if self.hide_stage == 2 {
            self.hide_stage = 0;
            win::hide_window(self.hwnd);
            win::set_transparent(self.hwnd, false);
            self.warm_player(&ctx);
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if let Some(first) = dropped.into_iter().next() {
            self.open(&ctx, first);
        }
        self.keyboard(&ctx);

        let full = ctx.content_rect();
        ui.painter().rect_filled(full, 0.0, Color32::BLACK);
        let bar = Rect::from_min_size(full.min, Vec2::new(full.width(), if self.fullscreen { 0.0 } else { BAR_H }));
        if !self.fullscreen {
            self.top_bar(ui, bar);
        }
        let mut content = Rect::from_min_max(Pos2::new(full.min.x, bar.max.y), full.max);
        if self.convert_open && !self.fullscreen {
            content.min.y += self.convert_panel(ui, content);
        }

        let resp = ui.interact(content, ui.scope_id().with("content"), Sense::click());
        if resp.secondary_clicked() {
            self.menu(&ctx);
        }
        if resp.double_clicked() && self.is_media() {
            self.toggle_fullscreen(&ctx);
        }

        // Audio and video keep a strip at the bottom for the scrubber (not in
        // full screen). mpv's window covers its area, so they can't overlap.
        let strip = if self.is_media() && !self.fullscreen && self.player.as_ref().is_some_and(|p| p.state.lock().unwrap().loaded) {
            let r = Rect::from_min_max(Pos2::new(content.min.x, (content.max.y - timeline::HEIGHT).max(content.min.y)), content.max);
            content.max.y = r.min.y;
            Some(r)
        } else {
            None
        };

        let mut preview = None;
        match &mut self.content {
            Content::Empty => Self::empty_hint(ui, content),
            Content::Loading => {}
            Content::Media => self.media_ui(ui, content),
            Content::View(v) => {
                v.zoom = self.settings.zoom_value();
                v.set_hex_width(self.settings.hex_width);
                v.ui(ui, content)
            }
            Content::Image(v) => v.ui(ui, content, self.settings.backdrop),
            Content::Pdf(v) => v.ui(ui, content, self.settings.zoom_value()),
            Content::Model(v) => v.ui(ui, content),
            Content::Editor(e) => e.ui(ui, content, self.settings.zoom_value()),
            Content::Archive(v) => preview = v.ui(ui, content, self.settings.zoom_value()),
            Content::Compress { sources, out, .. } => {
                let painter = ui.painter_at(content);
                let mut y = content.min.y + 12.0;
                let head = format!("compress {} {} into a new .{} next to them", sources.len(), if sources.len() == 1 { "item" } else { "items" }, out.ext());
                painter.text(Pos2::new(content.min.x + 12.0, y), egui::Align2::LEFT_TOP, head, FontId::proportional(14.0), Color32::from_gray(230));
                y += 28.0;
                for s in sources.iter().take(200) {
                    let kind = if s.is_dir() { "folder" } else { "file" };
                    painter.text(Pos2::new(content.min.x + 12.0, y), egui::Align2::LEFT_TOP, kind, FontId::monospace(13.0), Color32::from_gray(120));
                    painter.text(Pos2::new(content.min.x + 76.0, y), egui::Align2::LEFT_TOP, s.display().to_string(), FontId::monospace(13.0), Color32::from_gray(225));
                    y += 20.0;
                }
            }
            Content::Page(v) => {
                v.set_zoom(self.settings.zoom_value() as f64);
                let ppp = ctx.pixels_per_point();
                let (x, y) = ((content.min.x * ppp).round() as i32, (content.min.y * ppp).round() as i32);
                let (w, h) = ((content.width() * ppp).round() as i32, (content.height() * ppp).round() as i32);
                v.place(x, y, w, h, true);
            }
        }
        if let Some(name) = preview {
            self.preview_entry(&ctx, name);
        }
        self.give_wid();
        if self.pending_page.is_some() && win::is_visible(self.hwnd) {
            if let Some((path, site)) = self.pending_page.take() {
                self.show_page(&ctx, &path, site);
            }
        }
        self.place_video(&ctx, content);
        if let Some(r) = strip {
            self.timeline_ui(ui, r);
        }
        win::set_unsaved(self.hwnd, matches!(&self.content, Content::Editor(e) if e.dirty));
        self.bench_tick(&ctx);
        if self.hide_stage == 1 {
            // This empty frame is what the window shows next time; hide on
            // the next pass, once it has been presented.
            self.hide_stage = 2;
            ctx.request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown();
    }
}

/// Whether to go on after "Save changes?". Only an explicit No discards:
/// Cancel stays, and so does 0, which means the box couldn't be shown.
fn go_ahead(answer: i32, save: impl FnOnce() -> bool) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDNO, IDYES};
    match answer {
        IDYES => save(),
        IDNO => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_an_explicit_no_discards_edits() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IDCANCEL, IDNO, IDYES};
        let unsaved = || panic!("only Yes saves");
        assert!(super::go_ahead(IDNO, unsaved));
        assert!(!super::go_ahead(IDCANCEL, unsaved));
        assert!(!super::go_ahead(0, unsaved));
        assert!(super::go_ahead(IDYES, || true));
        assert!(!super::go_ahead(IDYES, || false));
    }

    #[test]
    fn dates() {
        assert_eq!(super::civil(0), (1970, 1, 1));
        assert_eq!(super::civil(20_817), (2026, 12, 30));
        assert_eq!(super::civil(19_782), (2024, 2, 29));
    }
}
