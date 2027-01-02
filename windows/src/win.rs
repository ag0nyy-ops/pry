// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! The few raw Win32 bits egui doesn't cover: the video child window, a dark
//! title bar, the native popup menu, and process start time for --bench.

use std::sync::Once;

use windows_sys::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, ScreenToClient};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Dark title bar and black caption on Windows 11, so the native controls
/// sit on black like the rest of the window.
pub fn style_main_window(hwnd: isize) {
    let hwnd = hwnd as HWND;
    unsafe {
        let dark: u32 = 1;
        DwmSetWindowAttribute(hwnd, 20, (&dark as *const u32).cast(), 4); // DWMWA_USE_IMMERSIVE_DARK_MODE
        let black: u32 = 0x0000_0000;
        DwmSetWindowAttribute(hwnd, 35, (&black as *const u32).cast(), 4); // DWMWA_CAPTION_COLOR
        // Keep the GL surface from painting over the video child window.
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_CLIPCHILDREN as isize);
    }
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, w, l)
}

/// A black child window mpv renders into. It is created disabled: Windows
/// then routes clicks, wheel and drops on it (and on mpv's own child of it)
/// to the main window, so egui keeps all input and keyboard focus.
pub struct VideoHost {
    hwnd: HWND,
    last: (i32, i32, i32, i32, bool),
}

impl VideoHost {
    pub fn new(parent: isize) -> Option<VideoHost> {
        static REGISTER: Once = Once::new();
        let class = wide("pry-video");
        unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            REGISTER.call_once(|| {
                let wc = WNDCLASSW {
                    style: 0,
                    lpfnWndProc: Some(host_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: inst,
                    hIcon: std::ptr::null_mut(),
                    hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                    hbrBackground: CreateSolidBrush(0),
                    lpszMenuName: std::ptr::null(),
                    lpszClassName: class.as_ptr(),
                };
                RegisterClassW(&wc);
            });
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_CHILD | WS_DISABLED | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                0,
                0,
                1,
                1,
                parent as HWND,
                std::ptr::null_mut(),
                inst,
                std::ptr::null(),
            );
            (!hwnd.is_null()).then(|| VideoHost { hwnd, last: (0, 0, 0, 0, false) })
        }
    }

    pub fn id(&self) -> isize {
        self.hwnd as isize
    }

    /// Place the window in physical pixels, relative to the parent client area.
    pub fn place(&mut self, x: i32, y: i32, w: i32, h: i32, visible: bool) {
        let next = (x, y, w.max(1), h.max(1), visible);
        if next == self.last {
            return;
        }
        self.last = next;
        unsafe {
            let flags = SWP_NOZORDER | SWP_NOACTIVATE | if visible { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
            SetWindowPos(self.hwnd, std::ptr::null_mut(), x, y, next.2, next.3, flags);
        }
    }
}

impl Drop for VideoHost {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.hwnd) };
    }
}

/// One entry in the native popup menu.
pub enum MenuItem<'a> {
    Item { id: u32, label: &'a str, checked: bool, enabled: bool },
    Separator,
}

/// Shows a native popup menu at the cursor and returns the chosen id.
/// Blocks inside TrackPopupMenu while the menu is open, which is what the
/// native menu does anyway.
pub fn popup_menu(parent: isize, items: &[MenuItem]) -> Option<u32> {
    unsafe {
        let menu = CreatePopupMenu();
        for item in items {
            match item {
                MenuItem::Separator => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                }
                MenuItem::Item { id, label, checked, enabled } => {
                    let text = wide(label);
                    let mut flags = MF_STRING;
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    if !*enabled {
                        flags |= MF_GRAYED;
                    }
                    AppendMenuW(menu, flags, *id as usize, text.as_ptr());
                }
            }
        }
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        let hwnd = parent as HWND;
        SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, std::ptr::null());
        DestroyMenu(menu);
        (picked > 0).then_some(picked as u32)
    }
}

/// Cursor position in the parent's client area, physical pixels.
#[allow(dead_code)]
pub fn cursor_in(parent: isize) -> (i32, i32) {
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        ScreenToClient(parent as HWND, &mut pt);
        (pt.x, pt.y)
    }
}

/// Client rect size in physical pixels.
#[allow(dead_code)]
pub fn client_size(hwnd: isize) -> (i32, i32) {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe { GetClientRect(hwnd as HWND, &mut r) };
    (r.right - r.left, r.bottom - r.top)
}

/// Polls until `hwnd` is visible and returns the time, in ms since process
/// start. eframe keeps the window hidden until its first frame is drawn, so
/// this is when the user actually sees it.
pub fn is_visible(hwnd: isize) -> bool {
    unsafe { IsWindowVisible(hwnd as HWND) != 0 }
}

pub fn wait_visible(hwnd: isize) -> f64 {
    loop {
        if unsafe { IsWindowVisible(hwnd as HWND) } != 0 {
            return ms_since_process_start();
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Milliseconds since this process was created, measured by the kernel, so
/// `--bench` includes loader time and not just time since `main`.
pub fn ms_since_process_start() -> f64 {
    unsafe {
        let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut a, mut b, mut c) = (z, z, z, z);
        GetProcessTimes(GetCurrentProcess(), &mut created, &mut a, &mut b, &mut c);
        let mut now = z;
        windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime(&mut now);
        let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64;
        (t(now) - t(created)) / 10_000.0
    }
}


fn filetime_u64(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}

/// When Windows created this process, as a FILETIME (100 ns ticks).
pub fn process_created_filetime() -> u64 {
    let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut a, mut b, mut c) = (z, z, z, z);
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut a, &mut b, &mut c) };
    filetime_u64(created)
}

pub fn now_filetime() -> u64 {
    let mut now = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    unsafe { windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime(&mut now) };
    filetime_u64(now)
}

/// Shows the main window and brings it forward. Called from the resident
/// pipe thread: a hidden eframe window gets no frames, so it can't show
/// itself.
/// Set while there are unsaved edits, so signing out or restarting Windows
/// waits instead of dropping them.
static UNSAVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

unsafe extern "system" fn shutdown_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, _id: usize, _data: usize) -> LRESULT {
    if msg == WM_QUERYENDSESSION && UNSAVED.load(std::sync::atomic::Ordering::Relaxed) {
        return 0;
    }
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}

/// Call on the main window once, then `set_unsaved` as edits come and go.
pub fn guard_shutdown(hwnd: isize) {
    unsafe { SetWindowSubclass(hwnd as HWND, Some(shutdown_proc), 1, 0) };
}

pub fn set_unsaved(hwnd: isize, unsaved: bool) {
    if UNSAVED.swap(unsaved, std::sync::atomic::Ordering::Relaxed) == unsaved {
        return;
    }
    unsafe {
        if unsaved {
            // Windows shows this next to pry's name on its shutdown screen.
            let why: Vec<u16> = "Unsaved changes in pry".encode_utf16().chain(Some(0)).collect();
            ShutdownBlockReasonCreate(hwnd as HWND, why.as_ptr());
        } else {
            ShutdownBlockReasonDestroy(hwnd as HWND);
        }
    }
}

pub fn show_window(hwnd: isize) {
    let hwnd = hwnd as HWND;
    unsafe {
        ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(hwnd);
    }
}

pub fn hide_window(hwnd: isize) {
    unsafe { ShowWindow(hwnd as HWND, SW_HIDE) };
}
/// Fully transparent or back to normal. `--tray` starts transparent, since
/// eframe shows the window after its first paint whatever we ask, and pry
/// hides it again one frame later.
pub fn set_transparent(hwnd: isize, on: bool) {
    let hwnd = hwnd as HWND;
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if on {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED as isize);
            SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
        } else {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_LAYERED as isize));
        }
    }
}