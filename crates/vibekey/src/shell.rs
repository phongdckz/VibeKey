//! The always-present, invisible window that owns the tray icon and menu.

use crate::app::app;
use crate::gfx::{Gfx, make_icon};
use crate::hook;
use crate::macro_editor;
use crate::ui;
use std::cell::Cell;
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "VibeKeyShell";
const WM_TRAY: u32 = WM_APP + 2;
/// Posted by the settings window after it changed something.
pub const WM_REFRESH: u32 = WM_APP + 4;
/// Posted by a second instance: open the settings window.
pub const WM_SHOW_SETTINGS: u32 = WM_APP + 3;
const TIMER_MACROS: usize = 1;
/// Fires once, `SAVE_DELAY_MS` after the last mode change, to save the state.
const TIMER_SAVE: usize = 2;
const SAVE_DELAY_MS: u32 = 2000;
const ID_TOGGLE: usize = 1;
const ID_SETTINGS: usize = 2;
const ID_MACROS: usize = 3;
const ID_EXIT: usize = 4;
const ID_RESTART: usize = 5;

static SHELL: AtomicIsize = AtomicIsize::new(0);
/// Set by the tray menu's Restart item. `main` checks it after the normal
/// shutdown and starts a new copy of the exe.
static RESTART: AtomicBool = AtomicBool::new(false);

/// True when the shell window was closed through the Restart menu item.
pub fn restart_requested() -> bool {
    RESTART.load(Ordering::Relaxed)
}

pub fn window() -> HWND {
    SHELL.load(Ordering::Relaxed) as HWND
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Shell {
    /// When the last double-click happened; the click-up that follows it is ignored.
    dbl_at: Cell<Option<Instant>>,
    icon_vn: HICON,
    icon_en: HICON,
    taskbar_created: u32,
}

/// Create the shell window and put the icon in the tray.
pub fn create() -> Option<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let class = wide(CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);
        let gfx = Gfx::new();
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        let shell = Box::new(Shell {
            dbl_at: Cell::new(None),
            icon_vn: make_icon(size, true, &gfx),
            icon_en: make_icon(size, false, &gfx),
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("VibeKey").as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            Box::into_raw(shell) as *const _,
        );
        if hwnd.is_null() {
            return None;
        }
        SHELL.store(hwnd as isize, Ordering::Relaxed);
        Some(hwnd)
    }
}

fn shell_of<'a>(hwnd: HWND) -> Option<&'a Shell> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Shell;
    if p.is_null() { None } else { Some(unsafe { &*p }) }
}

fn tip_text() -> &'static str {
    let t = ui::strings_for(&app().settings());
    if hook::is_vietnamese() { t.tray_vi } else { t.tray_en }
}

fn nid(hwnd: HWND, sh: &Shell) -> NOTIFYICONDATAW {
    let mut n: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    n.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = hwnd;
    n.uID = 1;
    n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    n.uCallbackMessage = WM_TRAY;
    n.hIcon = if hook::is_vietnamese() { sh.icon_vn } else { sh.icon_en };
    for (i, c) in tip_text().encode_utf16().take(n.szTip.len() - 1).enumerate() {
        n.szTip[i] = c;
    }
    n
}

fn tray_add(hwnd: HWND, sh: &Shell) {
    unsafe {
        let mut n = nid(hwnd, sh);
        Shell_NotifyIconW(NIM_ADD, &n);
        n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &n);
    }
}

fn tray_update(hwnd: HWND, sh: &Shell) {
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &nid(hwnd, sh));
    }
}

fn tray_remove(hwnd: HWND, sh: &Shell) {
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid(hwnd, sh));
    }
}

fn toggle_mode(hwnd: HWND, sh: &Shell) {
    hook::set_vietnamese(!hook::is_vietnamese());
    tray_update(hwnd, sh);
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let t = ui::strings_for(&app().settings());
        let menu = CreatePopupMenu();
        let toggle = if hook::is_vietnamese() { t.menu_toggle_vi } else { t.menu_toggle_en };
        AppendMenuW(menu, MF_STRING, ID_TOGGLE, wide(toggle).as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, ID_SETTINGS, wide(t.menu_settings).as_ptr());
        AppendMenuW(menu, MF_STRING, ID_MACROS, wide(t.menu_macros).as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, ID_RESTART, wide(t.menu_restart).as_ptr());
        AppendMenuW(menu, MF_STRING, ID_EXIT, wide(t.menu_exit).as_ptr());
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd); // required so the menu closes when clicking elsewhere
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, std::ptr::null());
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        match cmd as usize {
            ID_TOGGLE => {
                if let Some(sh) = shell_of(hwnd) {
                    toggle_mode(hwnd, sh);
                }
            }
            ID_SETTINGS => ui::show(),
            ID_MACROS => macro_editor::show(),
            ID_RESTART => {
                RESTART.store(true, Ordering::Relaxed);
                DestroyWindow(hwnd);
            }
            ID_EXIT => {
                DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

/// Let the tray menu follow the system dark/light mode (undocumented but
/// widely used uxtheme ordinals; silently skipped if unavailable).
pub fn allow_dark_menus() {
    unsafe {
        let lib = LoadLibraryExW(wide("uxtheme.dll").as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if lib.is_null() {
            return;
        }
        // Ordinal 135: SetPreferredAppMode(AllowDark = 1); 136: FlushMenuThemes.
        let set_mode = GetProcAddress(lib, 135usize as *const u8);
        let flush = GetProcAddress(lib, 136usize as *const u8);
        if let (Some(set_mode), Some(flush)) = (set_mode, flush) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            set_mode(1);
            flush();
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let cs = &*(lp as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let Some(sh) = shell_of(hwnd) else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        if msg == sh.taskbar_created && msg != 0 {
            tray_add(hwnd, sh);
            return 0;
        }
        match msg {
            WM_CREATE => {
                tray_add(hwnd, sh);
                SetTimer(hwnd, TIMER_MACROS, 3000, None);
                0
            }
            WM_TRAY => {
                match (lp & 0xFFFF) as u32 {
                    // A double-click arrives as click, double-click, click. The
                    // first click already switched the mode, so switch it back,
                    // open the settings and skip the trailing click-up.
                    WM_LBUTTONUP => {
                        let window = Duration::from_millis(GetDoubleClickTime() as u64);
                        let after_double = sh.dbl_at.take().is_some_and(|t| t.elapsed() <= window);
                        if !after_double {
                            toggle_mode(hwnd, sh);
                        }
                    }
                    WM_LBUTTONDBLCLK => {
                        toggle_mode(hwnd, sh);
                        sh.dbl_at.set(Some(Instant::now()));
                        ui::show();
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                    _ => {}
                }
                0
            }
            hook::WM_APP_STATE | WM_REFRESH => {
                tray_update(hwnd, sh);
                if msg == hook::WM_APP_STATE {
                    // Restarting the timer on every change saves once things settle.
                    SetTimer(hwnd, TIMER_SAVE, SAVE_DELAY_MS, None);
                }
                0
            }
            WM_SHOW_SETTINGS => {
                ui::show();
                0
            }
            // Logoff or shutdown ends the process without a normal exit, so
            // save the mode now (the last 2 s of changes would be lost).
            WM_ENDSESSION => {
                if wp != 0 {
                    app().save_state();
                }
                0
            }
            WM_TIMER => {
                match wp {
                    TIMER_MACROS => app().refresh_macros_if_changed(),
                    TIMER_SAVE => {
                        KillTimer(hwnd, TIMER_SAVE);
                        app().save_state();
                    }
                    _ => {}
                }
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, TIMER_MACROS);
                KillTimer(hwnd, TIMER_SAVE);
                tray_remove(hwnd, sh);
                PostQuitMessage(0);
                0
            }
            WM_NCDESTROY => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Shell;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                SHELL.store(0, Ordering::Relaxed);
                if !p.is_null() {
                    let b = Box::from_raw(p);
                    DestroyIcon(b.icon_vn);
                    DestroyIcon(b.icon_en);
                    drop(b);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
