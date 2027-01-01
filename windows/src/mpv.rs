// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! A small libmpv client, loaded at runtime.
//!
//! libmpv-2.dll is about 116 MB. Linking it the normal way makes Windows map
//! it before `main` runs, for every file, including text files. Loading it
//! with `LoadLibrary` only when a media file shows up keeps launch fast and
//! lets pry start even when the dll is missing.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::sync::{Arc, Mutex};

use libloading::Library;

const VO: &str = "gpu-next";
const HWDEC: &str = "auto-safe";
const FORMAT_FLAG: c_int = 3;
const FORMAT_DOUBLE: c_int = 5;

const EVENT_SHUTDOWN: c_int = 1;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_VIDEO_RECONFIG: c_int = 17;
const EVENT_PLAYBACK_RESTART: c_int = 21;
const EVENT_PROPERTY_CHANGE: c_int = 22;

const END_REASON_EOF: c_int = 0;
const END_REASON_ERROR: c_int = 4;

#[repr(C)]
struct Event {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct EventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct EventEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
}

type Handle = *mut c_void;

struct Api {
    _lib: Library,
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    set_option_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(Handle, *const *const c_char) -> c_int,
    observe_property: unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int,
    get_property_string: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    wait_event: unsafe extern "C" fn(Handle, f64) -> *mut Event,
    terminate_destroy: unsafe extern "C" fn(Handle),
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
}

impl Api {
    fn load(path: &Path) -> Result<Api, String> {
        unsafe {
            let lib = Library::new(path).map_err(|e| format!("couldn't load {}: {e}", path.display()))?;
            macro_rules! sym {
                ($name:literal) => {
                    *lib.get(concat!($name, "\0").as_bytes()).map_err(|e| format!("libmpv is missing {}: {e}", $name))?
                };
            }
            Ok(Api {
                create: sym!("mpv_create"),
                initialize: sym!("mpv_initialize"),
                set_option_string: sym!("mpv_set_option_string"),
                set_property_string: sym!("mpv_set_property_string"),
                command: sym!("mpv_command"),
                observe_property: sym!("mpv_observe_property"),
                get_property_string: sym!("mpv_get_property_string"),
                free: sym!("mpv_free"),
                wait_event: sym!("mpv_wait_event"),
                terminate_destroy: sym!("mpv_terminate_destroy"),
                error_string: sym!("mpv_error_string"),
                _lib: lib,
            })
        }
    }

    fn err(&self, code: c_int) -> String {
        unsafe { CStr::from_ptr((self.error_string)(code)).to_string_lossy().into_owned() }
    }
}

/// Playback state the UI reads every frame.
#[derive(Debug, Default, Clone)]
pub struct State {
    pub loaded: bool,
    pub has_video: bool,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub volume: f64,
    pub looping: bool,
    pub ended: bool,
    pub error: Option<String>,
    /// Set once on the first PLAYBACK_RESTART after a load (used by --bench).
    pub first_play: Option<std::time::Instant>,
    /// Set once when the video output is first configured (used by --bench).
    pub first_video: Option<std::time::Instant>,
}

/// A running mpv instance. Dropping it shuts mpv down.
pub struct Player {
    api: Arc<Api>,
    current: Mutex<Option<std::path::PathBuf>>,
    wid_set: std::sync::atomic::AtomicBool,
    early: std::sync::atomic::AtomicBool,
    handle: SendPtr,
    pub state: Arc<Mutex<State>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[derive(Clone, Copy)]
struct SendPtr(Handle);
unsafe impl Send for SendPtr {}
unsafe impl Sync for SendPtr {}

const OBS_POS: u64 = 1;
const OBS_DUR: u64 = 2;
const OBS_PAUSE: u64 = 3;
const OBS_VOLUME: u64 = 4;

impl Player {
    /// Loads libmpv and starts an idle player. `wid` is the HWND mpv draws
    /// video into. `on_change` is called from mpv's event thread.
    /// `wid` can be left out and set later with [`Player::set_wid`], as long
    /// as that happens before the first video is loaded.
    pub fn start(dll: &Path, wid: Option<isize>, on_change: impl Fn() + Send + 'static) -> Result<Player, String> {
        let api = Arc::new(Api::load(dll)?);
        let h = unsafe { (api.create)() };
        if h.is_null() {
            return Err("mpv_create failed".into());
        }
        let opt = |k: &str, v: &str| {
            let (k, v) = (CString::new(k).unwrap(), CString::new(v).unwrap());
            unsafe { (api.set_option_string)(h, k.as_ptr(), v.as_ptr()) }
        };
        if let Some(wid) = wid {
            opt("wid", &wid.to_string());
        }
        opt("idle", "yes");
        opt("keep-open", "yes");
        opt("audio-display", "no");
        opt("osc", "no");
        opt("osd-level", "0");
        opt("input-default-bindings", "no");
        opt("input-vo-keyboard", "no");
        opt("input-cursor", "no");
        opt("cursor-autohide", "no");
        opt("config", "no");
        opt("terminal", "no");
        opt("background-color", "#000000");
        opt("hwdec", HWDEC);
        opt("vo", VO);
        // Compiled shaders persist between runs: ~820 ms -> ~545 ms to the
        // first video frame on the test laptop.
        if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
            let dir = std::path::PathBuf::from(dir).join("pry").join("mpv-shaders");
            opt("gpu-shader-cache-dir", &dir.to_string_lossy());
        }
        opt("ytdl", "no");
        opt("load-scripts", "no");
        opt("sub-auto", "fuzzy");
        // Only local files: never follow a playlist or other reference found
        // inside a file, which could point anywhere on the network.
        opt("access-references", "no");
        opt("network-timeout", "1");
        // Dev and CI hook: extra mpv options, "key=value;key=value".
        if let Ok(extra) = std::env::var("PRY_MPV_OPTS") {
            for kv in extra.split(';').filter(|s| !s.is_empty()) {
                if let Some((k, v)) = kv.split_once('=') {
                    opt(k.trim(), v.trim());
                }
            }
        }
        let rc = unsafe { (api.initialize)(h) };
        if rc < 0 {
            unsafe { (api.terminate_destroy)(h) };
            return Err(format!("mpv_initialize failed: {}", api.err(rc)));
        }
        for (id, name, fmt) in [
            (OBS_POS, "time-pos", FORMAT_DOUBLE),
            (OBS_DUR, "duration", FORMAT_DOUBLE),
            (OBS_PAUSE, "pause", FORMAT_FLAG),
            (OBS_VOLUME, "volume", FORMAT_DOUBLE),
        ] {
            let n = CString::new(name).unwrap();
            unsafe { (api.observe_property)(h, id, n.as_ptr(), fmt) };
        }

        let state = Arc::new(Mutex::new(State { volume: 100.0, ..Default::default() }));
        let handle = SendPtr(h);
        let thread = {
            let (api, state) = (api.clone(), state.clone());
            std::thread::Builder::new()
                .name("mpv-events".into())
                .spawn(move || event_loop(&api, handle, &state, on_change))
                .map_err(|e| e.to_string())?
        };
        Ok(Player { api, current: Mutex::new(None), wid_set: Default::default(), early: Default::default(), handle, state, thread: Some(thread) })
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| CString::new(*a).unwrap_or_default()).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = unsafe { (self.api.command)(self.handle.0, ptrs.as_ptr()) };
        if rc < 0 {
            Err(self.api.err(rc))
        } else {
            Ok(())
        }
    }

    pub fn set(&self, name: &str, value: &str) {
        let (n, v) = (CString::new(name).unwrap(), CString::new(value).unwrap_or_default());
        unsafe { (self.api.set_property_string)(self.handle.0, n.as_ptr(), v.as_ptr()) };
    }

    /// Gives mpv the video window and turns video back on if a file was
    /// started early with [`Player::load_audio_first`].
    pub fn set_wid(&self, wid: isize) {
        self.set("wid", &wid.to_string());
        // Swapping the video output at runtime makes mpv rebuild it inside
        // `wid`. A no-op when no video output was ever created.
        if self.early.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.set("vo", VO);
            self.set("hwdec", HWDEC);
        }
        self.mark_wid_set();
    }

    pub fn mark_wid_set(&self) {
        self.wid_set.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn wid_set(&self) -> bool {
        self.wid_set.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Starts a file before the window exists: audio and demuxing run now,
    /// video joins in when [`Player::set_wid`] is called.
    pub fn load_audio_first(&self, path: &Path) -> Result<(), String> {
        // Video decodes into mpv's null output until the window exists, so
        // the video track stays selected and video-only files still play.
        if !self.wid_set() {
            self.set("vo", "null");
            // Hardware decoding needs the real renderer's device; probing
            // it against the null output stalls VP8/VP9 by ~600 ms.
            self.set("hwdec", "no");
            self.early.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.load(path)
    }

    /// True if `path` is what mpv is already playing (started early by main).
    pub fn is_current(&self, path: &Path) -> bool {
        self.current.lock().unwrap().as_deref() == Some(path)
    }

    pub fn load(&self, path: &Path) -> Result<(), String> {
        *self.current.lock().unwrap() = Some(path.to_path_buf());
        {
            let mut s = self.state.lock().unwrap();
            let (volume, looping) = (s.volume, s.looping);
            *s = State { volume, looping, ..Default::default() };
        }
        self.set("pause", "no");
        self.command(&["loadfile", &path.to_string_lossy(), "replace"])
    }

    pub fn toggle_pause(&self) {
        // At the end mpv holds the last frame (keep-open) and unpausing does
        // nothing, so Play starts over.
        if get_string(&self.api, self.handle, "eof-reached").as_deref() == Some("yes") {
            self.seek_absolute(0.0);
            self.set("pause", "no");
            return;
        }
        let _ = self.command(&["cycle", "pause"]);
    }

    pub fn seek_relative(&self, secs: f64) {
        let _ = self.command(&["seek", &format!("{secs}"), "relative+exact"]);
    }

    pub fn seek_absolute(&self, secs: f64) {
        let _ = self.command(&["seek", &format!("{secs}"), "absolute"]);
    }

    pub fn add_volume(&self, delta: f64) {
        let _ = self.command(&["add", "volume", &format!("{delta}")]);
    }

    pub fn set_loop(&self, on: bool) {
        self.set("loop-file", if on { "inf" } else { "no" });
        self.state.lock().unwrap().looping = on;
    }

    /// Playback speed. mpv keeps it across files, like `loop-file`.
    pub fn set_speed(&self, speed: f64) {
        self.set("speed", &crate::actions::speed_arg(speed));
    }

    pub fn stop(&self) {
        *self.current.lock().unwrap() = None;
        let _ = self.command(&["stop"]);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // The event thread sees SHUTDOWN, then destroys the handle itself,
        // so no API call races with destruction.
        let _ = self.command(&["quit"]);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn get_string(api: &Api, h: SendPtr, name: &str) -> Option<String> {
    let n = CString::new(name).ok()?;
    let p = unsafe { (api.get_property_string)(h.0, n.as_ptr()) };
    if p.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(p).to_string_lossy().into_owned() };
    unsafe { (api.free)(p.cast()) };
    Some(s)
}

fn event_loop(api: &Api, h: SendPtr, state: &Mutex<State>, on_change: impl Fn()) {
    loop {
        let ev = unsafe { &*(api.wait_event)(h.0, -1.0) };
        match ev.event_id {
            EVENT_SHUTDOWN => break,
            EVENT_FILE_LOADED => {
                // Look at the track list, not the selected track: video may be
                // switched off while the window is still starting. Cover art
                // counts as a video track in mpv; treat it as audio.
                let count: usize = get_string(api, h, "track-list/count").and_then(|c| c.parse().ok()).unwrap_or(0);
                let video = (0..count).any(|i| {
                    get_string(api, h, &format!("track-list/{i}/type")).as_deref() == Some("video")
                        && get_string(api, h, &format!("track-list/{i}/albumart")).as_deref() != Some("yes")
                });
                let mut s = state.lock().unwrap();
                s.loaded = true;
                s.has_video = video;
                s.ended = false;
            }
            EVENT_VIDEO_RECONFIG => {
                // Only count frames from the real renderer, not the null
                // output used while the window is starting.
                let configured = get_string(api, h, "video-params/w").is_some()
                    && get_string(api, h, "current-vo").is_some_and(|vo| vo != "null");
                if configured {
                    state.lock().unwrap().first_video.get_or_insert_with(std::time::Instant::now);
                }
            }
            EVENT_PLAYBACK_RESTART => {
                let mut s = state.lock().unwrap();
                s.first_play.get_or_insert_with(std::time::Instant::now);
            }
            EVENT_END_FILE if !ev.data.is_null() => {
                let end = unsafe { &*(ev.data as *const EventEndFile) };
                let mut s = state.lock().unwrap();
                match end.reason {
                    END_REASON_EOF => s.ended = true,
                    END_REASON_ERROR => s.error = Some(api.err(end.error)),
                    _ => {}
                }
            }
            EVENT_PROPERTY_CHANGE if !ev.data.is_null() => {
                let p = unsafe { &*(ev.data as *const EventProperty) };
                if p.data.is_null() {
                    continue;
                }
                let mut s = state.lock().unwrap();
                match (ev.reply_userdata, p.format) {
                    (OBS_POS, FORMAT_DOUBLE) => s.position = unsafe { *(p.data as *const f64) },
                    (OBS_DUR, FORMAT_DOUBLE) => s.duration = unsafe { *(p.data as *const f64) },
                    (OBS_VOLUME, FORMAT_DOUBLE) => s.volume = unsafe { *(p.data as *const f64) },
                    (OBS_PAUSE, FORMAT_FLAG) => s.paused = unsafe { *(p.data as *const c_int) } != 0,
                    _ => continue,
                }
            }
            _ => continue,
        }
        on_change();
    }
    unsafe { (api.terminate_destroy)(h.0) };
}
