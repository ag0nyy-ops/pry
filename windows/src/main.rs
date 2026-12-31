// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// chunks_exact reads clearer than as_chunks for byte pairs.
#![allow(clippy::chunks_exact_to_as_chunks)]

mod actions;
mod app;
mod archive;
mod art;
mod convert;
mod detect;
mod documents;
mod editor;
mod html;
mod model;
mod mpv;
mod picture;
mod resident;
#[cfg_attr(not(test), allow(dead_code))]
mod safepath;
mod system;
mod text;
mod timeline;
mod viewer;
mod waveform;
mod win;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

const USAGE: &str = "pry [file]
  --bench [file]   print window and first-audio timings as JSON, then exit
  --register       add pry to \"Open with\" for this user (defaults stay as they are)
  --unregister     remove it again
  --convert <file> <mp4|webm|mp3|m4a|opus|flac|wav|png|jpg|webp>
                   convert next to the source (never overwrites), print progress, then exit
  --extract <archive> [--password pw]
                   extract next to the archive into a new folder, then exit
  --compress <files...> [--to zip|7z|tar|tar.gz|tar.xz|tar.zst|tar.bz2] [--password pw]
                   pack next to the first item (without --to: choose in the window)
  --tray           start hidden in the tray (resident mode, used at sign-in)
  --quit           ask the resident pry to quit (before reinstalling)
  --bench-warm [file]
                   time a hand-off to the resident pry, print JSON, then exit";

pub struct Args {
    pub file: Option<PathBuf>,
    pub bench: bool,
    pub prestart: Option<Prestart>,
    /// Set when this process is the resident pry for the session.
    pub resident: Option<resident::Server>,
    /// Start hidden in the tray (sign-in autostart).
    pub tray: bool,
    /// `--compress` without `--to`: open the compress view for these.
    pub compress: Vec<PathBuf>,
}

/// libmpv started from `main`, in parallel with window and GL setup, which
/// takes ~250 ms on its own. Files that can only be audio start playing here.
pub struct Prestart {
    pub player: std::thread::JoinHandle<Option<Result<mpv::Player, String>>>,
    pub notify: Arc<OnceLock<eframe::egui::Context>>,
}

fn prestart(path: PathBuf) -> Prestart {
    let notify: Arc<OnceLock<eframe::egui::Context>> = Arc::default();
    let n = notify.clone();
    let player = std::thread::spawn(move || {
        use std::io::Read;
        let mut head = Vec::with_capacity(detect::HEAD_LEN);
        std::fs::File::open(&path).and_then(|f| f.take(detect::HEAD_LEN as u64).read_to_end(&mut head)).ok()?;
        let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let found = detect::detect(&head, &ext);
        let detect::Kind::Media { audio_hint } = found.kind else { return None };
        let dll = match system::find_tool("libmpv-2.dll") {
            Some(d) => d,
            None => return Some(Err("libmpv-2.dll not found next to pry.exe".into())),
        };
        let res = mpv::Player::start(&dll, None, move || {
            if let Some(c) = n.get() {
                c.request_repaint();
            }
        });
        // Start playing now. Video decodes into a null output until the
        // window hands mpv its child window (set_wid swaps the output).
        let _ = audio_hint;
        if let Ok(p) = &res {
            let _ = p.load_audio_first(&path);
        }
        Some(res)
    });
    Prestart { player, notify }
}

fn attach_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(pid: u32) -> i32;
    }
    // A GUI-subsystem exe has no console; borrow the parent's for CLI output.
    unsafe { AttachConsole(u32::MAX) };
}

/// The window's icon: a small png of pry's logo, built in.
fn icon() -> eframe::egui::IconData {
    image::load_from_memory_with_format(include_bytes!("../../assets/icons/pry-64.png"), image::ImageFormat::Png)
        .map(|i| {
            let i = i.into_rgba8();
            eframe::egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }
        })
        .unwrap_or_default()
}

/// `pry --convert <file> <target>`: the converter without a window, for
/// scripts and for testing. Returns the exit code.
fn convert_cli(rest: &[std::ffi::OsString]) -> i32 {
    let (Some(file), Some(target)) = (rest.first(), rest.get(1).and_then(|t| t.to_str())) else {
        eprintln!("usage: pry --convert <file> <mp4|webm|mp3|m4a|opus|flac|wav|png|jpg|webp>");
        return 2;
    };
    let Some(target) = convert::Target::parse(target) else {
        eprintln!("unknown target '{target}'. Use one of: mp4 webm mp3 m4a opus flac wav png jpg webp");
        return 2;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let job = convert::Job::start(
        std::path::Path::new(file),
        target,
        system::find_tool("ffmpeg.exe"),
        system::find_tool("ffprobe.exe"),
        move || {
            let _ = tx.send(());
        },
    );
    let mut last_pct = -1;
    while rx.recv().is_ok() {
        let s = job.state();
        if let Some(f) = s.fraction() {
            let pct = (f * 100.0) as i32;
            if pct / 10 != last_pct / 10 {
                println!("{pct}%");
                last_pct = pct;
            }
        }
        match s {
            convert::State::Finished(p) => {
                println!("saved {}", p.display());
                return 0;
            }
            convert::State::Failed(e) => {
                eprintln!("couldn't convert: {e}");
                return 1;
            }
            convert::State::Cancelled => return 1,
            _ => {}
        }
    }
    1
}

/// `pry --extract <archive> [--password pw]`: extract next to the archive,
/// without a window. Returns the exit code.
fn extract_cli(rest: &[std::ffi::OsString]) -> i32 {
    let Some(file) = rest.first().map(PathBuf::from) else {
        eprintln!("usage: pry --extract <archive> [--password <password>]");
        return 2;
    };
    let password = rest.iter().position(|a| a == "--password").and_then(|i| rest.get(i + 1)).map(|p| p.to_string_lossy().into_owned());
    let mut head = Vec::new();
    let _ = std::fs::File::open(&file).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, detect::HEAD_LEN as u64), &mut head));
    let ext = file.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let found = detect::detect(&head, &ext);
    let Some(format) = archive::Format::from_detected(found.name, &file) else {
        eprintln!("not an archive pry can open ({})", found.name);
        return 2;
    };
    let total = archive::list(&file, format).ok().map(|e| e.iter().map(|x| x.size).sum::<u64>()).filter(|&t| t > 0);
    let (tx, rx) = std::sync::mpsc::channel();
    let job = convert::Job::spawn(
        &file,
        "folder".into(),
        move || {
            let _ = tx.send(());
        },
        move |src, st, ca, ch, cb| archive::extract_all(src, format, password.as_deref(), total, st, ca, ch, cb).map(|(p, _)| p).map_err(|e| e.to_string()),
    );
    while rx.recv().is_ok() {
        match job.state() {
            convert::State::Finished(p) => {
                println!("extracted to {}", p.display());
                return 0;
            }
            convert::State::Failed(e) => {
                eprintln!("couldn't extract: {e}");
                return 1;
            }
            convert::State::Cancelled => return 1,
            _ => {}
        }
    }
    1
}

/// `pry --compress <paths...> --to <format> [--password pw]`: pack without a
/// window. Returns the exit code.
fn compress_cli(rest: &[std::ffi::OsString]) -> i32 {
    let mut paths = Vec::new();
    let (mut to, mut password) = (None, None);
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--to") => to = it.next().and_then(|v| v.to_str()).and_then(archive::Out::parse),
            Some("--password") => password = it.next().map(|v| v.to_string_lossy().into_owned()),
            _ => paths.push(std::path::absolute(a).unwrap_or_else(|_| PathBuf::from(a))),
        }
    }
    if rest.iter().zip(rest.iter().skip(1)).any(|(a, b)| a == "--to" && b.to_string_lossy().eq_ignore_ascii_case("rar")) {
        eprintln!("pry never writes rar (it only extracts it). Try 7z or zip.");
        return 2;
    }
    let Some(out) = to else {
        eprintln!("usage: pry --compress <files or folders> --to <zip|7z|tar|tar.gz|tar.xz|tar.zst|tar.bz2> [--password pw]");
        return 2;
    };
    if paths.is_empty() {
        eprintln!("nothing to compress");
        return 2;
    }
    if password.is_some() && !out.takes_password() {
        eprintln!("only 7z takes a password");
        return 2;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let first = paths[0].clone();
    let job = convert::Job::spawn(
        &first,
        format!(".{}", out.ext()),
        move || {
            let _ = tx.send(());
        },
        move |_, st, ca, _, cb| archive::compress(&paths, out, password.as_deref(), st, ca, cb).map_err(|e| e.to_string()),
    );
    while rx.recv().is_ok() {
        match job.state() {
            convert::State::Finished(p) => {
                println!("saved {}", p.display());
                return 0;
            }
            convert::State::Failed(e) => {
                eprintln!("couldn't compress: {e}");
                return 1;
            }
            convert::State::Cancelled => return 1,
            _ => {}
        }
    }
    1
}

enum Joined {
    /// A running pry took everything: this process is done.
    HandedOff,
    /// This process is now the resident pry.
    Resident(resident::Server),
    Alone,
}

/// Gives this launch to a running pry, or claims the resident role. Compress
/// items the running pry took are removed from `compress`.
fn join_resident(
    open: &resident::Request,
    compress: &mut Vec<PathBuf>,
    mut send: impl FnMut(&resident::Request, u32) -> bool,
    claim: impl FnOnce() -> resident::Claim,
) -> Joined {
    let compressing = !compress.is_empty();
    // Each item goes to the resident pry, which gathers items that arrive
    // together into one compress session.
    let mut pass = |wait| {
        if !compressing {
            return send(open, wait);
        }
        compress.retain(|p| !send(&resident::Request { path: Some(p.clone()), bench_since: None, quit: false, compress: true }, wait));
        compress.is_empty()
    };
    if pass(0) {
        return Joined::HandedOff;
    }
    match claim() {
        resident::Claim::Server(s) => Joined::Resident(s),
        // Another pry is becoming resident right now: give it what's left.
        resident::Claim::Busy if pass(3000) => Joined::HandedOff,
        _ => Joined::Alone,
    }
}

fn main() {    let started = std::time::Instant::now();
    let started_ms = win::ms_since_process_start();

    let mut argv: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    // `--compress <paths>`: with `--to`, pack and exit; without, open the
    // compress view (`Compress with pry` in Explorer runs this).
    let mut compress_paths: Vec<PathBuf> = Vec::new();
    if argv.first().is_some_and(|a| a == "--compress") {
        if argv.iter().any(|a| a == "--to") {
            attach_console();
            std::process::exit(compress_cli(&argv[1..]));
        }
        compress_paths = argv[1..].iter().map(|a| std::path::absolute(a).unwrap_or_else(|_| PathBuf::from(a))).collect();
        argv.clear();
    }
    if argv.first().is_some_and(|a| a == "--convert") {
        attach_console();
        std::process::exit(convert_cli(&argv[1..]));
    }
    if argv.first().is_some_and(|a| a == "--extract") {
        attach_console();
        std::process::exit(extract_cli(&argv[1..]));
    }
    let mut args = Args { file: None, bench: false, prestart: None, resident: None, tray: false, compress: Vec::new() };
    let mut bench_warm = false;
    for a in argv {
        match a.to_str() {
            Some("--bench") => args.bench = true,
            Some("--bench-warm") => bench_warm = true,
            Some("--tray") => args.tray = true,
            Some("--quit") => {
                attach_console();
                let req = resident::Request { path: None, bench_since: None, quit: true, compress: false };
                match resident::hand_off(&req, 1000) {
                    resident::HandOff::Done(_) => println!("the resident pry is quitting"),
                    resident::HandOff::NoServer => println!("no resident pry is running"),
                }
                return;
            }
            Some("--register") | Some("--unregister") => {
                attach_console();
                let res = if a == "--register" { system::register() } else { system::unregister() };
                match res {
                    Ok(()) => println!("done"),
                    Err(e) => {
                        eprintln!("failed: {e}");
                        std::process::exit(1);
                    }
                }
                return;
            }
            Some("--help") | Some("-h") => {
                attach_console();
                println!("{USAGE}");
                return;
            }
            _ => args.file = Some(PathBuf::from(a)),
        }
    }
    if args.bench {
        attach_console();
    }

    // Resident mode: hand the file to the pry already running, if there is
    // one, before anything heavy happens in this process.
    let request = |since: Option<u64>| resident::Request {
        path: args.file.as_ref().map(|f| std::path::absolute(f).unwrap_or_else(|_| f.clone())),
        bench_since: since,
        quit: false,
        compress: false,
    };
    if bench_warm {
        attach_console();
        match resident::hand_off(&request(Some(win::process_created_filetime())), 1000) {
            resident::HandOff::Done(json) => println!("{json}"),
            resident::HandOff::NoServer => {
                eprintln!("no resident pry is running; start one with `pry --tray`");
                std::process::exit(1);
            }
        }
        return;
    }
    // --bench always measures a cold start, and never stays resident.
    if !args.bench && resident::enabled() {
        let send = |r: &resident::Request, wait| matches!(resident::hand_off(r, wait), resident::HandOff::Done(_));
        match join_resident(&request(None), &mut compress_paths, send, resident::claim) {
            Joined::HandedOff => return,
            Joined::Resident(s) => args.resident = Some(s),
            Joined::Alone => {}
        }
    }
    if args.tray && args.resident.is_none() {
        // Started at sign-in, but pry is already resident or turned off.
        return;
    }
    args.compress = compress_paths;
    args.prestart = args.file.clone().map(prestart);

    let title = args
        .file
        .as_ref()
        .and_then(|f| f.file_name())
        .map(|n| format!("{} - pry", n.to_string_lossy()))
        .unwrap_or_else(|| "pry".into());
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([960.0, 600.0])
            .with_min_inner_size([320.0, 200.0])
            .with_drag_and_drop(true)
            // `--tray` (sign-in) starts hidden: window and GPU ready, nothing shown.
            .with_visible(!args.tray)
            .with_icon(Arc::new(icon())),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let res = eframe::run_native(
        "pry",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, args, started, started_ms)))),
    );
    if let Err(e) = res {
        attach_console();
        eprintln!("pry couldn't open a window: {e}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Explorer starts one pry per selected item. Those that lose the race
    /// must still hand their item over once the winner's pipe is up.
    #[test]
    fn compress_items_wait_for_a_starting_resident() {
        let open = resident::Request { path: None, bench_since: None, quit: false, compress: false };
        let mut items = vec![PathBuf::from("a"), PathBuf::from("b")];
        let mut taken = Vec::new();
        let send = |r: &resident::Request, wait: u32| {
            // The pipe isn't there yet for a launch that doesn't wait.
            if wait > 0 {
                taken.push((r.compress, r.path.clone()));
            }
            wait > 0
        };
        let joined = join_resident(&open, &mut items, send, || resident::Claim::Busy);
        assert!(matches!(joined, Joined::HandedOff));
        assert_eq!(taken, [(true, Some(PathBuf::from("a"))), (true, Some(PathBuf::from("b")))]);
    }
}
