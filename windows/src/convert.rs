// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! The converter (v0.3): audio and video to a handful of common formats,
//! through the bundled ffmpeg. Spec: docs/converter.md.
//!
//! - ffmpeg runs as its own process with an argument array, never a shell
//!   string, and with no console window.
//! - The new file goes next to the source and never replaces anything:
//!   `song.mp3`, then `song (1).mp3`, and so on. ffmpeg writes to a hidden
//!   temporary name first, which is renamed only when it finished cleanly,
//!   so a cancelled or failed run leaves nothing behind.
//! - A clip (the scrubber's chop tool) is a stream copy: nothing is
//!   re-encoded unless "exact" is picked. The source is never touched.
//! - H.264 goes through Windows' own Media Foundation encoder (`h264_mf`),
//!   not OpenH264, so pry doesn't ship an H.264 encoder of its own.

use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What a file can become.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Mp4,
    Webm,
    Mp3,
    M4a,
    Opus,
    Flac,
    Wav,
    Png,
    Jpg,
    Webp,
}

pub const VIDEO_TARGETS: &[Target] = &[Target::Mp4, Target::Webm];
pub const AUDIO_TARGETS: &[Target] = &[Target::Mp3, Target::M4a, Target::Opus, Target::Flac, Target::Wav];
/// Images (v0.4): decoded like the viewer does, encoded by the image crate.
pub const IMAGE_TARGETS: &[Target] = &[Target::Png, Target::Jpg, Target::Webp];

impl Target {
    pub fn ext(self) -> &'static str {
        match self {
            Target::Mp4 => "mp4",
            Target::Webm => "webm",
            Target::Mp3 => "mp3",
            Target::M4a => "m4a",
            Target::Opus => "opus",
            Target::Flac => "flac",
            Target::Wav => "wav",
            Target::Png => "png",
            Target::Jpg => "jpg",
            Target::Webp => "webp",
        }
    }

    pub fn is_image(self) -> bool {
        matches!(self, Target::Png | Target::Jpg | Target::Webp)
    }

    pub fn is_video(self) -> bool {
        matches!(self, Target::Mp4 | Target::Webm)
    }

    pub fn parse(s: &str) -> Option<Target> {
        let s = s.trim_start_matches('.').to_ascii_lowercase();
        let s = if s == "jpeg" { "jpg".to_string() } else { s };
        VIDEO_TARGETS.iter().chain(AUDIO_TARGETS).chain(IMAGE_TARGETS).copied().find(|t| t.ext() == s)
    }

    /// One line for the spec table and `--help`.
    pub fn describe(self) -> &'static str {
        match self {
            Target::Mp4 => "H.264 (Windows' encoder) + AAC 160k, plays almost anywhere",
            Target::Webm => "VP9 (CRF 32) + Opus 128k",
            Target::Mp3 => "LAME VBR ~190k (-q:a 2)",
            Target::M4a => "AAC 192k",
            Target::Opus => "Opus 160k",
            Target::Flac => "lossless",
            Target::Wav => "16-bit PCM",
            Target::Png => "lossless, keeps transparency",
            Target::Jpg => "quality 90, transparency onto white",
            Target::Webp => "lossless, keeps transparency",
        }
    }
}

/// What ffprobe says about the source.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Probe {
    pub duration: Option<f64>,
    pub has_audio: bool,
    /// The first real video stream (cover art doesn't count).
    pub video: Option<VideoInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

/// Parses `ffprobe -of default=nw=1` output from [`probe_args`]: one
/// `key=value` per line, streams in order, then the format's duration.
pub fn parse_probe(out: &str) -> Probe {
    let mut p = Probe::default();
    let (mut kind, mut w, mut h, mut fps, mut pic) = (String::new(), 0u32, 0u32, 0.0f64, false);
    let flush = |kind: &str, w: u32, h: u32, fps: f64, pic: bool, p: &mut Probe| match kind {
        "audio" => p.has_audio = true,
        "video" if !pic && p.video.is_none() && w > 0 && h > 0 => p.video = Some(VideoInfo { width: w, height: h, fps }),
        _ => {}
    };
    for line in out.lines() {
        let Some((k, v)) = line.trim().split_once('=') else { continue };
        match k {
            "codec_type" => {
                if !kind.is_empty() {
                    flush(&kind, w, h, fps, pic, &mut p);
                }
                (kind, w, h, fps, pic) = (v.to_string(), 0, 0, 0.0, false);
            }
            "width" => w = v.parse().unwrap_or(0),
            "height" => h = v.parse().unwrap_or(0),
            "avg_frame_rate" => fps = parse_rate(v),
            "DISPOSITION:attached_pic" => pic = v == "1",
            "duration" => {
                if let Ok(d) = v.parse::<f64>() {
                    if d > 0.0 {
                        p.duration = Some(d);
                    }
                }
            }
            _ => {}
        }
    }
    if !kind.is_empty() {
        flush(&kind, w, h, fps, pic, &mut p);
    }
    p
}

fn parse_rate(v: &str) -> f64 {
    match v.split_once('/') {
        Some((n, d)) => {
            let (n, d) = (n.parse::<f64>().unwrap_or(0.0), d.parse::<f64>().unwrap_or(0.0));
            if d > 0.0 {
                n / d
            } else {
                0.0
            }
        }
        None => v.parse().unwrap_or(0.0),
    }
}

pub fn probe_args(input: &Path) -> Vec<String> {
    vec![
        "-v".into(),
        "error".into(),
        "-show_entries".into(),
        "stream=codec_type,width,height,avg_frame_rate:stream_disposition=attached_pic:format=duration".into(),
        "-of".into(),
        "default=nw=1".into(),
        abs(input),
    ]
}

/// H.264 bitrate from picture size and frame rate: about 0.1 bit per pixel
/// per frame (6 Mbps at 1080p30), between 0.5 and 20 Mbps.
pub fn video_bitrate(v: Option<VideoInfo>) -> u32 {
    let Some(v) = v else { return 5_000_000 };
    let fps = if v.fps > 0.0 && v.fps < 240.0 { v.fps } else { 30.0 };
    let bps = v.width as f64 * v.height as f64 * fps * 0.1;
    bps.clamp(500_000.0, 20_000_000.0) as u32
}

/// An absolute path as a string. ffmpeg would read a relative name that
/// starts with `-` as an option; an absolute one never does.
fn abs(p: &Path) -> String {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().into_owned()
}

/// The full ffmpeg argument list for one conversion.
pub fn ffmpeg_args(target: Target, input: &Path, output: &Path, probe: &Probe) -> Vec<String> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let mut a = s(&["-nostdin", "-hide_banner", "-v", "error", "-nostats", "-progress", "pipe:1", "-n", "-i"]);
    a.push(abs(input));
    a.extend(match target {
        // `0:V` is video that isn't cover art; `0:a:0?` is the first audio
        // track if there is one.
        Target::Mp4 => {
            let mut v = s(&["-map", "0:V:0", "-map", "0:a:0?", "-c:v", "h264_mf", "-b:v"]);
            v.push(video_bitrate(probe.video).to_string());
            v.extend(s(&["-pix_fmt", "nv12", "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart", "-f", "mp4"]));
            v
        }
        Target::Webm => s(&[
            "-map", "0:V:0", "-map", "0:a:0?", "-c:v", "libvpx-vp9", "-crf", "32", "-b:v", "0", "-row-mt", "1", "-deadline", "good",
            "-cpu-used", "4", "-c:a", "libopus", "-b:a", "128k", "-f", "webm",
        ]),
        Target::Mp3 => s(&["-map", "0:a:0", "-vn", "-c:a", "libmp3lame", "-q:a", "2", "-f", "mp3"]),
        Target::M4a => s(&["-map", "0:a:0", "-vn", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", "-f", "ipod"]),
        Target::Opus => s(&["-map", "0:a:0", "-vn", "-c:a", "libopus", "-b:a", "160k", "-f", "opus"]),
        Target::Flac => s(&["-map", "0:a:0", "-vn", "-c:a", "flac", "-f", "flac"]),
        Target::Wav => s(&["-map", "0:a:0", "-vn", "-c:a", "pcm_s16le", "-f", "wav"]),
        // Images never go through ffmpeg; see `run_image`.
        Target::Png | Target::Jpg | Target::Webp => Vec::new(),
    });
    a.push(abs(output));
    a
}

/// `dir/stem.ext`, or `dir/stem (1).ext`, `(2)`... whichever doesn't exist.
pub fn unique_output(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    (1..)
        .map(|n| dir.join(format!("{stem} ({n}).{ext}")))
        .find(|p| !p.exists())
        .expect("an unused name exists")
}

/// The hidden name ffmpeg writes to before the rename.
pub fn temp_output(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    dir.join(format!(".{stem}.{ext}.pry-{}.part", std::process::id()))
}

/// Reads `out_time_us=` from ffmpeg's `-progress` output. ffmpeg also
/// writes `out_time_ms`, which is microseconds too, despite the name.
pub fn progress_seconds(line: &str) -> Option<f64> {
    let (k, v) = line.trim().split_once('=')?;
    match k {
        "out_time_us" | "out_time_ms" => v.parse::<i64>().ok().filter(|&us| us >= 0).map(|us| us as f64 / 1e6),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Probing,
    Running { done: f64, total: Option<f64> },
    Finished(PathBuf),
    Failed(String),
    Cancelled,
}

impl State {
    pub fn is_over(&self) -> bool {
        matches!(self, State::Finished(_) | State::Failed(_) | State::Cancelled)
    }

    /// 0 to 1 while running, when the length is known.
    pub fn fraction(&self) -> Option<f32> {
        match self {
            State::Running { done, total: Some(t) } if *t > 0.0 => Some((done / t).clamp(0.0, 1.0) as f32),
            _ => None,
        }
    }
}

/// One conversion, running on its own thread.
pub struct Job {
    /// What it makes, for the result row: ".mp3", "folder", ".7z".
    pub label: String,
    pub source: PathBuf,
    pub state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Job {
    pub fn start(source: &Path, target: Target, ffmpeg: Option<PathBuf>, ffprobe: Option<PathBuf>, on_change: impl Fn() + Send + 'static) -> Job {
        Job::spawn(source, format!(".{}", target.ext()), on_change, move |src, st, ca, ch, cb| run(src, target, ffmpeg, ffprobe, st, ca, ch, cb))
    }

    /// Runs any long task (convert, extract, compress) with the same
    /// progress, cancel and result handling. `run` gets the source, the
    /// state to update, the cancel flag, a slot for a child process to kill
    /// on cancel, and the repaint callback.
    pub fn spawn(
        source: &Path,
        label: String,
        on_change: impl Fn() + Send + 'static,
        run: impl FnOnce(&Path, &Mutex<State>, &AtomicBool, &Mutex<Option<Child>>, &dyn Fn()) -> Result<PathBuf, String> + Send + 'static,
    ) -> Job {
        let state = Arc::new(Mutex::new(State::Probing));
        let cancel = Arc::new(AtomicBool::new(false));
        let child = Arc::new(Mutex::new(None));
        let (st, ca, ch, src) = (state.clone(), cancel.clone(), child.clone(), source.to_path_buf());
        let worker = std::thread::Builder::new()
            .name("convert".into())
            .spawn(move || {
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&src, &st, &ca, &ch, &on_change)))
                    .unwrap_or_else(|_| Err("something went wrong reading the file".into()));
                let end = match done {
                    Ok(p) => State::Finished(p),
                    Err(_) if ca.load(Ordering::Relaxed) => State::Cancelled,
                    Err(e) => State::Failed(e),
                };
                *st.lock().unwrap() = end;
                on_change();
            })
            .ok();
        Job { label, source: source.to_path_buf(), state, cancel, child, worker }
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(c) = self.child.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }
}

impl Drop for Job {
    /// Closing pry stops a running conversion and waits for the worker,
    /// which removes the temp file once ffmpeg has exited.
    fn drop(&mut self) {
        if !self.state().is_over() {
            self.cancel();
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run(
    src: &Path,
    target: Target,
    ffmpeg: Option<PathBuf>,
    ffprobe: Option<PathBuf>,
    state: &Mutex<State>,
    cancel: &AtomicBool,
    child_slot: &Mutex<Option<Child>>,
    on_change: &dyn Fn(),
) -> Result<PathBuf, String> {
    if target.is_image() {
        return run_image(src, target, state, cancel, on_change);
    }
    let ffmpeg = ffmpeg.ok_or("ffmpeg.exe not found next to pry.exe")?;
    let probe = match ffprobe {
        Some(fp) => Command::new(fp)
            .args(probe_args(src))
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| parse_probe(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default(),
        None => Probe::default(),
    };
    if target.is_video() && probe.video.is_none() {
        return Err(format!("this file has no video to put in a .{}", target.ext()));
    }
    if !target.is_video() && !probe.has_audio && ffprobe_ran(&probe) {
        return Err("this file has no audio track".into());
    }
    let dir = src.parent().ok_or("the file has no folder")?;
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "converted".into());
    let tmp = temp_output(dir, &stem, target.ext());
    run_ffmpeg(&ffmpeg, ffmpeg_args(target, src, &tmp, &probe), &tmp, probe.duration, state, cancel, child_slot, on_change)?;
    finish(&tmp, dir, &stem, target.ext())
}

/// Picks the final name only now, so a file made meanwhile isn't replaced.
fn finish(tmp: &Path, dir: &Path, stem: &str, ext: &str) -> Result<PathBuf, String> {
    let fin = unique_output(dir, stem, ext);
    std::fs::rename(tmp, &fin).map_err(|e| {
        let _ = std::fs::remove_file(tmp);
        format!("couldn't save {}: {e}", fin.display())
    })?;
    Ok(fin)
}

/// Runs ffmpeg into `tmp`, reporting progress. A failed or cancelled run
/// leaves no file behind.
#[allow(clippy::too_many_arguments)]
fn run_ffmpeg(
    ffmpeg: &Path,
    args: Vec<String>,
    tmp: &Path,
    total: Option<f64>,
    state: &Mutex<State>,
    cancel: &AtomicBool,
    child_slot: &Mutex<Option<Child>>,
    on_change: &dyn Fn(),
) -> Result<(), String> {
    let _ = std::fs::remove_file(tmp);
    let mut child = Command::new(ffmpeg)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("couldn't start ffmpeg: {e}"))?;
    let out = child.stdout.take();
    let err = child.stderr.take();
    *child_slot.lock().unwrap() = Some(child);
    if cancel.load(Ordering::Relaxed) {
        if let Some(c) = child_slot.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }
    // Keep the last few error lines for the message.
    let errors = std::thread::spawn(move || {
        let mut last: Vec<String> = Vec::new();
        if let Some(e) = err {
            for line in BufReader::new(e).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    last.push(line);
                    if last.len() > 8 {
                        last.remove(0);
                    }
                }
            }
        }
        last
    });
    *state.lock().unwrap() = State::Running { done: 0.0, total };
    on_change();
    if let Some(o) = out {
        let mut last_ui = std::time::Instant::now();
        for line in BufReader::new(o).lines().map_while(Result::ok) {
            if let Some(t) = progress_seconds(&line) {
                *state.lock().unwrap() = State::Running { done: t, total };
                if last_ui.elapsed().as_millis() >= 100 {
                    on_change();
                    last_ui = std::time::Instant::now();
                }
            }
        }
    }
    let status = child_slot.lock().unwrap().take().map(|mut c| c.wait());
    let errors = errors.join().unwrap_or_default();
    let ok = matches!(status, Some(Ok(s)) if s.success());
    if ok && !cancel.load(Ordering::Relaxed) {
        let done = match &*state.lock().unwrap() {
            State::Running { done, .. } => *done,
            _ => 0.0,
        };
        let Some(total) = total.filter(|&t| cut_short(done, t, &errors)) else { return Ok(()) };
        let _ = std::fs::remove_file(tmp);
        return Err(format!("only {done:.0} of {total:.0} seconds could be read (is the file damaged or incomplete?), so nothing was saved"));
    }
    let _ = std::fs::remove_file(tmp);
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    Err(errors.last().cloned().unwrap_or_else(|| match status {
        Some(Ok(s)) => format!("ffmpeg stopped with {s}"),
        _ => "ffmpeg stopped".into(),
    }))
}

/// True when the output is well short of what was asked for and ffmpeg
/// reported damage. Either alone is normal: audio often ends before the video
/// does, and harmless errors are common.
fn cut_short(done: f64, total: f64, errors: &[String]) -> bool {
    const DAMAGE: [&str; 5] = ["partial file", "invalid data found", "ended prematurely", "truncat", "corrupt"];
    done < total - (total * 0.1).max(2.0) && errors.iter().any(|e| DAMAGE.iter().any(|d| e.to_ascii_lowercase().contains(d)))
}

// ---------------------------------------------------------------------------
// Clips (the chop tool)

/// ffmpeg's arguments for cutting `start..start + len` out of `input`.
/// `exact` re-encodes to mp4 so the cut lands on the frame; otherwise the
/// streams are copied, which is lossless and starts on a keyframe.
pub fn clip_args(input: &Path, output: &Path, start: f64, len: f64, exact: bool, probe: &Probe) -> Vec<String> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let mut a = s(&["-nostdin", "-hide_banner", "-v", "error", "-nostats", "-progress", "pipe:1", "-n", "-ss"]);
    a.push(format!("{start:.3}"));
    a.push("-i".into());
    a.push(abs(input));
    a.push("-t".into());
    a.push(format!("{len:.3}"));
    if exact {
        a.extend(s(&["-map", "0:V:0", "-map", "0:a:0?", "-c:v", "h264_mf", "-b:v"]));
        a.push(video_bitrate(probe.video).to_string());
        a.extend(s(&["-pix_fmt", "nv12", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"]));
    } else {
        a.extend(s(&["-map", "0", "-dn", "-ignore_unknown", "-c", "copy"]));
        // A copied FLAC keeps the whole song's length in its header, so its
        // audio is re-encoded, which is still lossless.
        if output.extension().is_some_and(|e| e.eq_ignore_ascii_case("flac")) {
            a.extend(s(&["-c:a", "flac"]));
        }
        a.extend(s(&["-avoid_negative_ts", "make_zero"]));
    }
    a.push(abs(output));
    a
}

/// Saves `start..end` of `source` as "name clip.ext" next to it. The source
/// is only read. If its container can't take a copy, the clip goes into mkv.
pub fn clip(source: &Path, start: f64, end: f64, exact: bool, ffmpeg: Option<PathBuf>, ffprobe: Option<PathBuf>, on_change: impl Fn() + Send + 'static) -> Job {
    Job::spawn(source, "clip".into(), on_change, move |src, state, cancel, child, changed| {
        let ffmpeg = ffmpeg.ok_or("ffmpeg.exe not found next to pry.exe")?;
        let len = end - start;
        if !(len > 0.0 && start >= 0.0) {
            return Err("the end has to be after the start".into());
        }
        let probe = match ffprobe {
            Some(fp) if exact => Command::new(fp)
                .args(probe_args(src))
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map(|o| parse_probe(&String::from_utf8_lossy(&o.stdout)))
                .unwrap_or_default(),
            _ => Probe::default(),
        };
        let dir = src.parent().ok_or("the file has no folder")?;
        let stem = format!("{} clip", src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "video".into()));
        let ext = if exact { "mp4".to_string() } else { src.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_else(|| "mkv".into()) };
        // The temp name ends in the real extension: that's how ffmpeg picks
        // the container.
        let cut = |ext: &str| {
            let tmp = dir.join(format!(".{stem}.pry-{}.part.{ext}", std::process::id()));
            run_ffmpeg(&ffmpeg, clip_args(src, &tmp, start, len, exact, &probe), &tmp, Some(len), state, cancel, child, changed)?;
            finish(&tmp, dir, &stem, ext)
        };
        match cut(&ext) {
            Err(e) if !exact && !ext.eq_ignore_ascii_case("mkv") && !cancel.load(Ordering::Relaxed) => cut("mkv").map_err(|_| e),
            done => done,
        }
    })
}

/// Image targets: decode exactly as the viewer does (WIC, then the image
/// crate, EXIF orientation applied), encode, then the same temp-and-rename.
/// Metadata (EXIF, colour profile) isn't carried over.
fn run_image(src: &Path, target: Target, state: &Mutex<State>, cancel: &AtomicBool, on_change: &dyn Fn()) -> Result<PathBuf, String> {
    *state.lock().unwrap() = State::Running { done: 0.0, total: None };
    on_change();
    let (decoded, animated) = decode_for_convert(src)?;
    if decoded.width != decoded.full_width || decoded.height != decoded.full_height {
        // The viewer's size cap would silently shrink the output.
        return Err(format!("this image is {} x {}, bigger than pry converts (8192 px a side, 40 MP)", decoded.full_width, decoded.full_height));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let dir = src.parent().ok_or("the file has no folder")?;
    let mut stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "converted".into());
    if animated {
        // Say so in the name: the other frames aren't in it.
        stem.push_str(" first frame");
    }
    let tmp = temp_output(dir, &stem, target.ext());
    if let Err(e) = crate::picture::encode(&decoded, target.ext(), &tmp) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if cancel.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(&tmp);
        return Err("cancelled".into());
    }
    let fin = unique_output(dir, &stem, target.ext());
    std::fs::rename(&tmp, &fin).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("couldn't save {}: {e}", fin.display())
    })?;
    Ok(fin)
}

/// The picture to convert, the way the viewer reads it, and whether the file
/// holds more frames than that.
fn decode_for_convert(src: &Path) -> Result<(crate::picture::Decoded, bool), String> {
    use crate::art::Art;
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(src).and_then(|f| f.take(crate::detect::HEAD_LEN as u64).read_to_end(&mut head)).map_err(|e| e.to_string())?;
    let ext = src.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let first = |f: crate::picture::Frames| {
        let (width, height, more) = (f.width, f.height, f.frames.len() > 1);
        let (rgba, _) = f.frames.into_iter().next().ok_or("no picture inside")?;
        Ok((crate::picture::Decoded { rgba, width, height, full_width: width, full_height: height, frames: 1, via: "pry" }, more))
    };
    match crate::art::open(src, crate::detect::detect(&head, &ext).name, &ext, &head) {
        Some(Ok(Art::Still(d, _))) => Ok((d, false)),
        Some(Ok(Art::Anim(f, _))) => first(f),
        Some(Ok(Art::Svg(_))) => Err("pry can't convert svg yet".into()),
        Some(Err(e)) => Err(e),
        None => match crate::picture::decode_animation(src) {
            Some(Ok(f)) if f.frames.len() > 1 => Ok((crate::picture::decode(src)?, true)),
            _ => Ok((crate::picture::decode(src)?, false)),
        },
    }
}

/// A probe with nothing in it means ffprobe failed; let ffmpeg decide then.
fn ffprobe_ran(p: &Probe) -> bool {
    p.duration.is_some() || p.has_audio || p.video.is_some()
}

/// Opens Explorer with the file selected.
pub fn show_in_folder(path: &Path) {
    let _ = Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_off_source_is_not_called_saved() {
        let damaged = ["[mov @ 0x1] stream 1, offset 0x2: partial file".to_string()];
        assert!(cut_short(6.0, 20.0, &damaged));
        assert!(!cut_short(19.0, 20.0, &damaged));
        // Audio that ends early, with nothing wrong reported.
        assert!(!cut_short(6.0, 20.0, &[]));
    }

    #[test]
    fn a_flac_clip_re_encodes_its_audio() {
        let args = |out: &str| clip_args(Path::new("in.flac"), Path::new(out), 1.0, 2.0, false, &Probe::default()).join(" ");
        assert!(args("out.flac").contains("-c copy -c:a flac"));
        assert!(!args("out.mp3").contains("-c:a flac"));
    }

    #[test]
    fn targets_parse_and_describe() {
        assert_eq!(Target::parse("MP3"), Some(Target::Mp3));
        assert_eq!(Target::parse(".webm"), Some(Target::Webm));
        assert_eq!(Target::parse("avi"), None);
        assert_eq!(Target::parse("JPEG"), Some(Target::Jpg));
        for t in VIDEO_TARGETS.iter().chain(AUDIO_TARGETS).chain(IMAGE_TARGETS) {
            assert_eq!(Target::parse(t.ext()), Some(*t));
            assert!(!t.describe().is_empty());
        }
    }

    #[test]
    fn probe_output_is_read() {
        let out = "codec_type=video\nwidth=1920\nheight=1080\navg_frame_rate=30000/1001\nDISPOSITION:attached_pic=0\n\
                   codec_type=audio\nwidth=N/A\nheight=N/A\navg_frame_rate=0/0\nDISPOSITION:attached_pic=0\nduration=12.500000\n";
        let p = parse_probe(out);
        assert_eq!(p.duration, Some(12.5));
        assert!(p.has_audio);
        let v = p.video.unwrap();
        assert_eq!((v.width, v.height), (1920, 1080));
        assert!((v.fps - 29.97).abs() < 0.01);
    }

    #[test]
    fn cover_art_is_not_video() {
        let out = "codec_type=audio\nDISPOSITION:attached_pic=0\ncodec_type=video\nwidth=600\nheight=600\navg_frame_rate=0/0\nDISPOSITION:attached_pic=1\nduration=180.0\n";
        let p = parse_probe(out);
        assert!(p.has_audio);
        assert_eq!(p.video, None);
    }

    #[test]
    fn bitrate_scales_and_clamps() {
        let v = |w, h, fps| Some(VideoInfo { width: w, height: h, fps });
        assert_eq!(video_bitrate(v(1920, 1080, 30.0)), 6_220_800);
        assert_eq!(video_bitrate(v(160, 120, 30.0)), 500_000);
        assert_eq!(video_bitrate(v(7680, 4320, 60.0)), 20_000_000);
        assert_eq!(video_bitrate(v(1280, 720, 0.0)), 2_764_800); // unknown fps -> 30
        assert_eq!(video_bitrate(None), 5_000_000);
    }

    #[test]
    fn args_are_an_array_with_absolute_paths() {
        let probe = Probe { duration: Some(1.0), has_audio: true, video: Some(VideoInfo { width: 640, height: 360, fps: 25.0 }) };
        let a = ffmpeg_args(Target::Mp4, Path::new(r"C:\in\-weird name.mkv"), Path::new(r"C:\in\.x.part"), &probe);
        assert_eq!(a[a.iter().position(|x| x == "-i").unwrap() + 1], r"C:\in\-weird name.mkv");
        assert_eq!(a.last().unwrap(), r"C:\in\.x.part");
        assert!(a.contains(&"-n".to_string()), "never overwrite");
        assert!(a.windows(2).any(|w| w == ["-c:v", "h264_mf"]));
        assert!(a.windows(2).any(|w| w == ["-f", "mp4"]));
        assert!(a.windows(2).any(|w| w == ["-b:v", "576000"]));
        let mp3 = ffmpeg_args(Target::Mp3, Path::new(r"C:\a.flac"), Path::new(r"C:\t"), &Probe::default());
        assert!(mp3.windows(2).any(|w| w == ["-c:a", "libmp3lame"]) && mp3.contains(&"-vn".to_string()));
        for t in VIDEO_TARGETS.iter().chain(AUDIO_TARGETS) {
            let a = ffmpeg_args(*t, Path::new(r"C:\a"), Path::new(r"C:\b"), &Probe::default());
            assert!(a.windows(2).any(|w| w[0] == "-f"), "{t:?} names its muxer, since the temp name has no extension");
        }
    }

    #[test]
    fn output_names_never_collide() {
        let dir = std::env::temp_dir().join(format!("pry-convert-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_output(&dir, "song", "mp3"), dir.join("song.mp3"));
        std::fs::write(dir.join("song.mp3"), b"").unwrap();
        assert_eq!(unique_output(&dir, "song", "mp3"), dir.join("song (1).mp3"));
        std::fs::write(dir.join("song (1).mp3"), b"").unwrap();
        assert_eq!(unique_output(&dir, "song", "mp3"), dir.join("song (2).mp3"));
        let tmp = temp_output(&dir, "song", "mp3");
        assert!(tmp.file_name().unwrap().to_string_lossy().starts_with(".song.mp3.pry-"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_clip_is_a_copy_that_never_overwrites() {
        let a = clip_args(Path::new(r"C:\v\a.mkv"), Path::new(r"C:\v\out.mkv"), 5.0, 2.5, false, &Probe::default());
        assert!(a.windows(2).any(|w| w == ["-c", "copy"]));
        assert!(a.windows(2).any(|w| w == ["-ss", "5.000"]));
        assert!(a.windows(2).any(|w| w == ["-t", "2.500"]));
        assert!(a.contains(&"-n".to_string()));
        let ss = a.iter().position(|x| x == "-ss").unwrap();
        assert!(ss < a.iter().position(|x| x == "-i").unwrap(), "seek before the input");
        let exact = clip_args(Path::new(r"C:\v\a.mkv"), Path::new(r"C:\v\out.mp4"), 0.0, 1.0, true, &Probe::default());
        assert!(exact.windows(2).any(|w| w == ["-c:v", "h264_mf"]) && !exact.contains(&"copy".to_string()));
    }

    #[test]
    fn progress_lines() {
        assert_eq!(progress_seconds("out_time_us=1500000"), Some(1.5));
        assert_eq!(progress_seconds("out_time_ms=2000000"), Some(2.0));
        assert_eq!(progress_seconds("out_time_us=N/A"), None);
        assert_eq!(progress_seconds("out_time_us=-9223372036854775807"), None);
        assert_eq!(progress_seconds("progress=end"), None);
        let s = State::Running { done: 5.0, total: Some(10.0) };
        assert_eq!(s.fraction(), Some(0.5));
        assert_eq!(State::Running { done: 5.0, total: None }.fraction(), None);
    }
}
