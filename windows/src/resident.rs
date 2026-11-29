// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! Resident mode: one pry per user session stays alive in the tray, with its
//! window, GPU context and (once warmed) libmpv ready, so opening a file
//! later costs a pipe message instead of a cold start. Spec: docs/resident.md.
//!
//! - The first launch claims a per-session mutex and listens on a named
//!   pipe. Its ACL lets only the same user connect.
//! - A later launch connects, checks that the server really runs as the
//!   same user (so another account can't squat the name and collect file
//!   paths), lets it take the foreground, sends the path, waits for "ok"
//!   and exits.
//! - Settings live in HKCU\Software\pry (`Resident`, default on) and the
//!   HKCU Run key (autostart, default off). Nothing outside HKCU.

use std::ffi::c_void;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW};
use windows_sys::Win32::Security::{EqualSid, GetLengthSid, GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FlushFileBuffers, ReadFile, WriteFile, OPEN_EXISTING, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

// ---------------------------------------------------------------------------
// Settings (HKCU only)

const KEY: &str = r"Software\pry";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "pry";

fn hkcu() -> winreg::RegKey {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
}

/// Resident mode is on unless turned off (`Resident` = 0). `PRY_NO_RESIDENT`,
/// for development and tests, keeps a launch on its own: it neither hands
/// off to a running pry nor becomes resident.
pub fn enabled() -> bool {
    if std::env::var_os("PRY_NO_RESIDENT").is_some() {
        return false;
    }
    hkcu().open_subkey(KEY).and_then(|k| k.get_value::<u32, _>("Resident")).map(|v| v != 0).unwrap_or(true)
}

pub fn set_enabled(on: bool) -> std::io::Result<()> {
    let (k, _) = hkcu().create_subkey(KEY)?;
    k.set_value("Resident", &(on as u32))
}

/// The Run value pry writes: start hidden in the tray.
fn run_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" --tray", exe.display()))
}

/// Starts with Windows only if the Run value is there and is pry's own.
pub fn autostart() -> bool {
    let v: Option<String> = hkcu().open_subkey(RUN).and_then(|k| k.get_value(RUN_VALUE)).ok();
    v.is_some() && v == run_command()
}

pub fn set_autostart(on: bool) -> std::io::Result<()> {
    let (k, _) = hkcu().create_subkey(RUN)?;
    if on {
        k.set_value(RUN_VALUE, &run_command().ok_or_else(|| std::io::Error::other("no exe path"))?)
    } else {
        match k.delete_value(RUN_VALUE) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }
}

/// Removes pry's settings and autostart entry (`--unregister`).
pub fn forget() {
    let _ = set_autostart(false);
    let _ = hkcu().delete_subkey_all(KEY);
}

// ---------------------------------------------------------------------------
// The message

/// What a launch asks the resident instance to do.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// Absolute path, or none to just show the window.
    pub path: Option<PathBuf>,
    /// `--bench-warm`: the client's process creation time (FILETIME), so the
    /// resident can time from the moment Windows created the new process.
    pub bench_since: Option<u64>,
    /// `pry --quit`: the resident pry should exit (used when reinstalling,
    /// so the new build takes over).
    pub quit: bool,
    /// `Compress with pry`: add path to a compress session instead of
    /// opening it.
    pub compress: bool,
}

/// One line: `open<TAB>bench_filetime<TAB>path<LF>`. Windows paths can't hold
/// tabs or newlines, so no escaping is needed.
pub fn encode(r: &Request) -> String {
    let path = r.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    format!("{}\t{}\t{}\n", if r.quit { "quit" } else if r.compress { "compress" } else { "open" }, r.bench_since.unwrap_or(0), path)
}

pub fn decode(line: &str) -> Option<Request> {
    let mut f = line.trim_end_matches(['\r', '\n']).splitn(3, '\t');
    let (quit, compress) = match f.next()? {
        "open" => (false, false),
        "quit" => (true, false),
        "compress" => (false, true),
        _ => return None,
    };
    let ft: u64 = f.next()?.parse().ok()?;
    let path = f.next().unwrap_or("");
    if path.contains(['\t', '\n', '\0']) {
        return None;
    }
    Some(Request { path: (!path.is_empty()).then(|| PathBuf::from(path)), bench_since: (ft != 0).then_some(ft), quit, compress })
}

// ---------------------------------------------------------------------------
// Identity

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

struct Owned(HANDLE);
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// The user SID of a process, as raw bytes.
fn process_sid(process: HANDLE) -> Option<Vec<u8>> {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let token = Owned(token);
        let mut buf = vec![0u8; 256];
        let mut need = 0u32;
        if GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), buf.len() as u32, &mut need) == 0 {
            buf.resize(need as usize, 0);
            if GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), buf.len() as u32, &mut need) == 0 {
                return None;
            }
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let sid = user.User.Sid;
        let len = GetLengthSid(sid) as usize;
        Some(std::slice::from_raw_parts(sid as *const u8, len).to_vec())
    }
}

fn sid_string(sid: &[u8]) -> Option<String> {
    unsafe {
        let mut out: windows_sys::core::PWSTR = std::ptr::null_mut();
        if ConvertSidToStringSidW(sid.as_ptr() as *mut c_void, &mut out) == 0 {
            return None;
        }
        let len = (0..).take_while(|&i| *out.add(i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(out, len));
        LocalFree(out.cast());
        Some(s)
    }
}

struct Me {
    sid: Vec<u8>,
    sid_str: String,
    session: u32,
}

fn me() -> Option<Me> {
    let sid = process_sid(unsafe { GetCurrentProcess() })?;
    let sid_str = sid_string(&sid)?;
    let mut session = 0u32;
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    Some(Me { sid, sid_str, session })
}

/// Per user and per session: two people on one PC, or one person on the
/// console and over Remote Desktop, each get their own resident pry.
pub fn pipe_name(sid: &str, session: u32) -> String {
    format!(r"\\.\pipe\pry-{session}-{sid}")
}

pub fn mutex_name(sid: &str) -> String {
    // "Local\" is already per session.
    format!(r"Local\pry-resident-{sid}")
}

// ---------------------------------------------------------------------------
// Client

pub enum HandOff {
    /// The resident instance took it. Holds its reply ("ok", or the warm
    /// bench JSON).
    Done(String),
    NoServer,
}

/// Tries to give `req` to a running resident pry. `wait_ms` is how long to
/// wait for a pipe that exists but is busy or still starting.
pub fn hand_off(req: &Request, wait_ms: u32) -> HandOff {
    let Some(me) = me() else { return HandOff::NoServer };
    let name = wide(&pipe_name(&me.sid_str, me.session));
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait_ms as u64);
    let pipe = loop {
        let h = unsafe {
            CreateFileW(name.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut())
        };
        if h != INVALID_HANDLE_VALUE {
            break Owned(h);
        }
        let err = unsafe { GetLastError() };
        if std::time::Instant::now() >= deadline {
            return HandOff::NoServer;
        }
        if err == ERROR_PIPE_BUSY {
            unsafe { WaitNamedPipeW(name.as_ptr(), 200) };
        } else {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    // Only talk to a server running as this same user.
    let mut pid = 0u32;
    if unsafe { GetNamedPipeServerProcessId(pipe.0, &mut pid) } == 0 {
        return HandOff::NoServer;
    }
    let proc = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
    if proc.0.is_null() {
        return HandOff::NoServer;
    }
    match process_sid(proc.0) {
        Some(s) if s.len() == me.sid.len() && unsafe { EqualSid(s.as_ptr() as *mut c_void, me.sid.as_ptr() as *mut c_void) } != 0 => {}
        _ => return HandOff::NoServer,
    }
    // This launch came from a click, so it may bring windows forward; pass
    // that right on to the resident instance.
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid) };
    if !write_all(pipe.0, encode(req).as_bytes()) {
        return HandOff::NoServer;
    }
    match read_line(pipe.0) {
        Some(reply) => HandOff::Done(reply),
        None => HandOff::NoServer,
    }
}

fn write_all(h: HANDLE, mut b: &[u8]) -> bool {
    while !b.is_empty() {
        let mut n = 0u32;
        if unsafe { WriteFile(h, b.as_ptr(), b.len() as u32, &mut n, std::ptr::null_mut()) } == 0 || n == 0 {
            return false;
        }
        b = &b[n as usize..];
    }
    true
}

/// Reads up to a newline (at most 64 KB).
fn read_line(h: HANDLE) -> Option<String> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut n = 0u32;
        if unsafe { ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut()) } == 0 || n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n as usize]);
        if out.contains(&b'\n') || out.len() > 64 * 1024 {
            break;
        }
    }
    let s = String::from_utf8(out).ok()?;
    let line = s.split('\n').next()?.trim_end_matches('\r').to_string();
    (!line.is_empty()).then_some(line)
}

// ---------------------------------------------------------------------------
// Server

pub enum Claim {
    Server(Server),
    /// Another pry in this session holds the mutex: it is resident, or about
    /// to be.
    Busy,
    Unavailable,
}

/// Holds the mutex for the life of the process.
pub struct Server {
    _mutex: Owned,
    pipe: String,
    sid: String,
}

unsafe impl Send for Owned {}

pub fn claim() -> Claim {
    let Some(me) = me() else { return Claim::Unavailable };
    let name = wide(&mutex_name(&me.sid_str));
    let m = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if m.is_null() {
        return Claim::Unavailable;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(m) };
        return Claim::Busy;
    }
    Claim::Server(Server { _mutex: Owned(m), pipe: pipe_name(&me.sid_str, me.session), sid: me.sid_str })
}

/// The answer to one launch. Dropping it without [`Reply::send`] answers
/// "ok", so the launching process never hangs.
pub struct Reply {
    pipe: Option<Owned>,
}

impl Reply {
    pub fn send(mut self, text: &str) {
        self.finish(text);
    }

    fn finish(&mut self, text: &str) {
        if let Some(p) = self.pipe.take() {
            let mut line = text.replace('\n', " ");
            line.push('\n');
            write_all(p.0, line.as_bytes());
            unsafe {
                FlushFileBuffers(p.0);
                DisconnectNamedPipe(p.0);
            }
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.finish("ok");
    }
}

impl Server {
    /// Listens on its own thread. `on_request` runs on a short-lived thread
    /// per launch. Returns false if the pipe name is already taken by
    /// someone else (then this pry just runs on its own).
    pub fn listen(self, on_request: impl Fn(Request, Reply) + Send + Sync + 'static) -> bool {
        // Only this user (by SID) gets any access. "P" blocks inherited ACEs.
        let sddl = wide(&format!("D:P(A;;GA;;;{})", self.sid));
        let mut sd: *mut c_void = std::ptr::null_mut();
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut sd, std::ptr::null_mut()) } == 0 {
            return false;
        }
        let name = wide(&self.pipe);
        let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 };
        let make = |first: bool| unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | if first { windows_sys::Win32::Storage::FileSystem::FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 },
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                4096,
                4096,
                0,
                &sa,
            )
        };
        // The first instance proves the name is ours.
        let first = make(true);
        if first == INVALID_HANDLE_VALUE {
            unsafe { LocalFree(sd) };
            return false;
        }
        let first = Owned(first);
        let on_request = std::sync::Arc::new(on_request);
        let sd_addr = sd as usize;
        std::thread::Builder::new()
            .name("resident-pipe".into())
            .spawn(move || {
                let _server = self;
                let sa = SECURITY_ATTRIBUTES {
                    nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: sd_addr as *mut c_void,
                    bInheritHandle: 0,
                };
                let mut next = Some(first);
                loop {
                    let pipe = match next.take() {
                        Some(p) => p,
                        None => {
                            let h = unsafe {
                                CreateNamedPipeW(
                                    name.as_ptr(),
                                    PIPE_ACCESS_DUPLEX,
                                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                                    PIPE_UNLIMITED_INSTANCES,
                                    4096,
                                    4096,
                                    0,
                                    &sa,
                                )
                            };
                            if h == INVALID_HANDLE_VALUE {
                                std::thread::sleep(std::time::Duration::from_millis(50));
                                continue;
                            }
                            Owned(h)
                        }
                    };
                    let ok = unsafe { ConnectNamedPipe(pipe.0, std::ptr::null_mut()) } != 0
                        || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
                    if !ok {
                        continue;
                    }
                    let cb = on_request.clone();
                    std::thread::spawn(move || {
                        let Some(req) = read_line(pipe.0).and_then(|l| decode(&l)) else { return };
                        cb(req, Reply { pipe: Some(pipe) });
                    });
                }
            })
            .is_ok()
    }
}

// ---------------------------------------------------------------------------
// Tray icon

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrayCmd {
    Open,
    ToggleResident,
    ToggleAutostart,
    Quit,
}

pub struct Tray {
    hwnd: usize,
    thread: Option<std::thread::JoinHandle<()>>,
}

const WM_TRAY: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 1;

thread_local! {
    static TRAY_CB: std::cell::RefCell<Option<Box<dyn Fn(TrayCmd)>>> = const { std::cell::RefCell::new(None) };
    static TASKBAR_CREATED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl Tray {
    /// Adds pry's icon to the notification area. Left click opens pry,
    /// right click shows the menu.
    pub fn start(on_cmd: impl Fn(TrayCmd) + Send + 'static) -> Option<Tray> {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("tray".into())
            .spawn(move || unsafe { tray_thread(Box::new(on_cmd), tx) })
            .ok()?;
        let hwnd = rx.recv().ok().flatten()?;
        Some(Tray { hwnd, thread: Some(thread) })
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        unsafe { PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

unsafe fn notify_data(hwnd: HWND) -> windows_sys::Win32::UI::Shell::NOTIFYICONDATAW {
    use windows_sys::Win32::UI::Shell::*;
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid
}

unsafe fn add_icon(hwnd: HWND, icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON) {
    use windows_sys::Win32::UI::Shell::*;
    let mut nid = notify_data(hwnd);
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon;
    let tip = wide("pry");
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn tray_thread(on_cmd: Box<dyn Fn(TrayCmd)>, ready: std::sync::mpsc::Sender<Option<usize>>) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let inst = GetModuleHandleW(std::ptr::null());
    let class = wide("pry-tray");
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(tray_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: inst,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class.as_ptr(),
    };
    RegisterClassW(&wc);
    // A hidden top-level window, not message-only: Explorer's
    // "TaskbarCreated" broadcast only reaches top-level windows.
    let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null());
    if hwnd.is_null() {
        let _ = ready.send(None);
        return;
    }
    TRAY_CB.with(|c| *c.borrow_mut() = Some(on_cmd));
    TASKBAR_CREATED.with(|c| c.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())));
    let icon = ring_icon();
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, icon as isize);
    add_icon(hwnd, icon);
    let _ = ready.send(Some(hwnd as usize));
    let mut msg: MSG = std::mem::zeroed();
    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    if !icon.is_null() {
        DestroyIcon(icon);
    }
}

unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIM_DELETE};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let call = |cmd| TRAY_CB.with(|c| if let Some(f) = c.borrow().as_ref() { f(cmd) });
    if msg != 0 && msg == TASKBAR_CREATED.with(|c| c.get()) {
        // Explorer restarted: put the icon back.
        add_icon(hwnd, GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HICON);
        return 0;
    }
    match msg {
        WM_TRAY => {
            match (l as u32) & 0xFFFF {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => call(TrayCmd::Open),
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    if let Some(cmd) = tray_menu(hwnd) {
                        call(cmd);
                    }
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            let nid = notify_data(hwnd);
            Shell_NotifyIconW(NIM_DELETE, &nid);
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

unsafe fn tray_menu(hwnd: HWND) -> Option<TrayCmd> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let menu = CreatePopupMenu();
    let add = |id: usize, label: &str, checked: bool| {
        let t = wide(label);
        AppendMenuW(menu, MF_STRING | if checked { MF_CHECKED } else { 0 }, id, t.as_ptr());
    };
    add(1, "Open pry", false);
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    add(2, "Keep pry in the tray", enabled());
    add(3, "Start pry when I sign in", autostart());
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    add(4, "Quit pry", false);
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    // Without this the menu doesn't close when you click elsewhere.
    SetForegroundWindow(hwnd);
    let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, std::ptr::null());
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
    match picked {
        1 => Some(TrayCmd::Open),
        2 => Some(TrayCmd::ToggleResident),
        3 => Some(TrayCmd::ToggleAutostart),
        4 => Some(TrayCmd::Quit),
        _ => None,
    }
}

/// Placeholder tray icon until the real one is designed: the same ring as
/// the window icon, white with a dark edge so it reads on light and dark
/// taskbars.
unsafe fn ring_icon() -> windows_sys::Win32::UI::WindowsAndMessaging::HICON {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let n = GetSystemMetrics(SM_CXSMICON).clamp(16, 64) as usize;
    let c = (n as f32 - 1.0) / 2.0;
    let (r_out, r_in) = (n as f32 * 0.44, n as f32 * 0.26);
    let mut bgra = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            let inside = (1.0 - (d - r_out).max(r_in - d).max(0.0)).clamp(0.0, 1.0);
            let edge = (1.0 - (d - r_out - 1.0).max(r_in - 1.0 - d).max(0.0)).clamp(0.0, 1.0);
            let (v, a) = if inside > 0.0 { (255.0 * inside + 20.0 * (1.0 - inside), edge) } else { (20.0, edge) };
            let i = (y * n + x) * 4;
            let a8 = (a * 255.0) as u8;
            let v8 = (v * a) as u8; // premultiplied
            bgra[i..i + 4].copy_from_slice(&[v8, v8, v8, a8]);
        }
    }
    let and_row = n.div_ceil(16) * 2;
    let and = vec![0u8; and_row * n];
    CreateIcon(GetModuleHandleW(std::ptr::null()), n as i32, n as i32, 1, 32, and.as_ptr(), bgra.as_ptr())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip() {
        let r = Request { path: Some(PathBuf::from(r"C:\Music\a song (1).ogg")), bench_since: Some(133_000_000_000_000_000), quit: false, compress: false };
        let line = encode(&r);
        assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
        assert_eq!(decode(&line), Some(r));
        let empty = Request { path: None, bench_since: None, quit: false, compress: false };
        assert_eq!(encode(&empty), "open\t0\t\n");
        assert_eq!(decode("open\t0\t\r\n"), Some(empty));
    }

    #[test]
    fn bad_requests_are_dropped() {
        assert_eq!(decode("stop\t0\tC:\\x"), None);
        let c = Request { path: Some(PathBuf::from(r"C:\a\folder")), bench_since: None, quit: false, compress: true };
        assert_eq!(decode(&encode(&c)), Some(c));
        let q = Request { path: None, bench_since: None, quit: true, compress: false };
        assert_eq!(decode(&encode(&q)), Some(q));
        assert_eq!(decode("open\tnope\tC:\\x"), None);
        assert_eq!(decode("open"), None);
        assert_eq!(decode("open\t0\tC:\\a\tb"), None);
    }

    #[test]
    fn names_are_per_user_and_session() {
        let sid = "S-1-5-21-1-2-3-1001";
        assert_eq!(pipe_name(sid, 1), r"\\.\pipe\pry-1-S-1-5-21-1-2-3-1001");
        assert_ne!(pipe_name(sid, 1), pipe_name(sid, 2));
        assert_eq!(mutex_name(sid), r"Local\pry-resident-S-1-5-21-1-2-3-1001");
    }

    #[test]
    fn own_identity_is_readable() {
        let me = me().expect("token readable");
        assert!(me.sid_str.starts_with("S-1-"), "{}", me.sid_str);
        assert!(!me.sid.is_empty());
    }
}
