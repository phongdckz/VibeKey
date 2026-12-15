//! The always-present, invisible window that owns the tray icon and menu.

use crate::app::app;
use crate::gfx::{Gfx, make_icon};
use crate::hook;
use crate::i18n::with_version;
use crate::macro_editor;
use crate::ui;
use crate::update::{self, UpdateError, UpdateState};
use crate::update_net;
use crate::util::wide;
use std::cell::Cell;
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Window class of the tray window; a second instance and the updater look for it.
pub const CLASS: &str = "VibeKeyShell";
const WM_TRAY: u32 = WM_APP + 2;
/// Posted by the settings window after it changed something.
pub const WM_REFRESH: u32 = WM_APP + 4;
/// Posted by a second instance: open the settings window.
pub const WM_SHOW_SETTINGS: u32 = WM_APP + 3;
/// Posted by the update worker when its result changed. `wParam` is 1 when an install (not a check) failed.
pub const WM_APP_UPDATE: u32 = WM_APP + 5;
const TIMER_MACROS: usize = 1;
/// Fires once, `SAVE_DELAY_MS` after the last mode change, to save the state.
const TIMER_SAVE: usize = 2;
const SAVE_DELAY_MS: u32 = 2000;
/// First update check 30 s after start (the start-up burst is over), then once a day.
const TIMER_UPDATE: usize = 3;
const UPDATE_FIRST_MS: u32 = 30_000;
const UPDATE_EVERY_MS: u32 = 86_400_000;
/// Fires once in the first run after an update: if the hook is still alive the
/// new version "runs normally" and the old exe can go.
const TIMER_HEALTHY: usize = 4;
const HEALTHY_MS: u32 = if cfg!(debug_assertions) { 5_000 } else { 60_000 };
const ID_TOGGLE: usize = 1;
const ID_SETTINGS: usize = 2;
const ID_MACROS: usize = 3;
const ID_EXIT: usize = 4;
const ID_RESTART: usize = 5;
const ID_UPDATE: usize = 6;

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

struct Shell {
    /// When the last double-click happened; the click-up that follows it is ignored.
    dbl_at: Cell<Option<Instant>>,
    icon_vn: HICON,
    icon_en: HICON,
    taskbar_created: u32,
    /// What the balloon on screen is about, so a click goes to the right place.
    balloon: Cell<Balloon>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Balloon {
    None,
    /// "Version X is available."
    Update,
    /// "VibeKey can check for updates." (asked once)
    Ask,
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
            balloon: Cell::new(Balloon::None),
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

fn tip_text() -> String {
    let t = ui::strings_for(&app().settings());
    let mut tip = String::from(if hook::is_vietnamese() { t.tray_vi } else { t.tray_en });
    if matches!(app().update_state(), UpdateState::Available(_)) {
        tip.push_str(t.tip_update);
    }
    tip
}

fn nid(hwnd: HWND, sh: &Shell) -> NOTIFYICONDATAW {
    let mut n: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    n.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = hwnd;
    n.uID = 1;
    n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    n.uCallbackMessage = WM_TRAY;
    n.hIcon = if hook::is_vietnamese() { sh.icon_vn } else { sh.icon_en };
    copy_wide(&mut n.szTip, &tip_text());
    n
}

/// Copy `s` into a fixed, zeroed UTF-16 field, cut so the closing 0 still fits.
fn copy_wide(dst: &mut [u16], s: &str) {
    let room = dst.len() - 1;
    for (d, c) in dst[..room].iter_mut().zip(s.encode_utf16()) {
        *d = c;
    }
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

/// Show a balloon notification next to the tray icon. A click on it arrives as
/// `NIN_BALLOONUSERCLICK` and is routed by `sh.balloon`.
fn show_balloon(hwnd: HWND, sh: &Shell, kind: Balloon, text: &str) {
    let mut n = nid(hwnd, sh);
    n.uFlags |= NIF_INFO;
    n.dwInfoFlags = NIIF_INFO;
    copy_wide(&mut n.szInfo, text);
    copy_wide(&mut n.szInfoTitle, "VibeKey");
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &n);
    }
    sh.balloon.set(kind);
}

/// `MessageBoxW` with `MB_SETFOREGROUND`, so the box does not open behind other windows.
fn message_box(owner: HWND, text: &str, title: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let (text, title) = (wide(text), wide(title));
    unsafe { MessageBoxW(owner, text.as_ptr(), title.as_ptr(), style | MB_SETFOREGROUND) }
}

/// Ask the user, then start the install. Used by the tray menu, the balloon and the About tab.
pub fn confirm_update(owner: HWND) {
    let UpdateState::Available(m) = app().update_state() else { return };
    let t = ui::strings_for(&app().settings());
    if message_box(owner, &with_version(t.ask_install, m.version), t.ask_install_title, MB_YESNO | MB_ICONQUESTION) == IDYES {
        update_net::spawn_install(m);
    }
}

/// Quit and start the exe again, unless the macro editor holds unsaved work the user wants to keep.
fn restart_now(hwnd: HWND) {
    if macro_editor::close_for_restart() {
        RESTART.store(true, Ordering::Relaxed);
        unsafe {
            DestroyWindow(hwnd);
        }
    }
}

fn open_release_page(hwnd: HWND) {
    unsafe {
        ShellExecuteW(hwnd, wide("open").as_ptr(), wide(update::RELEASE_PAGE).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
    }
}

/// The update worker reported something.
fn on_update(hwnd: HWND, sh: &Shell, install_failed: bool) {
    tray_update(hwnd, sh);
    let t = ui::strings_for(&app().settings());
    let state = app().update_state();
    match &state {
        UpdateState::Available(m) => {
            if app().first_notice_of(m.version) {
                show_balloon(hwnd, sh, Balloon::Update, &with_version(t.balloon_update, m.version));
            }
        }
        UpdateState::ReadyToRestart(_) => restart_now(hwnd),
        UpdateState::Failed(e) if install_failed => {
            let none = std::ptr::null_mut();
            if matches!(e, UpdateError::ReadOnlyFolder | UpdateError::Replace) {
                if message_box(none, t.ask_open_page, t.ask_install_title, MB_YESNO | MB_ICONQUESTION) == IDYES {
                    open_release_page(hwnd);
                }
            } else {
                message_box(none, &t.update_status(&state), t.ask_install_title, MB_OK | MB_ICONERROR);
            }
        }
        _ => {}
    }
}

/// Daily timer: check when the user allowed it; otherwise ask once.
fn on_update_timer(hwnd: HWND, sh: &Shell) {
    let s = app().settings();
    if s.check_updates {
        update_net::spawn_check();
    } else if !s.update_prompted {
        let t = ui::strings_for(&s);
        show_balloon(hwnd, sh, Balloon::Ask, t.balloon_ask);
        let mut asked = s;
        asked.update_prompted = true;
        app().commit(asked);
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
        if let UpdateState::Available(m) = app().update_state() {
            AppendMenuW(menu, MF_STRING, ID_UPDATE, wide(&with_version(t.menu_update, m.version)).as_ptr());
        }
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
            ID_UPDATE => confirm_update(hwnd),
            ID_RESTART => restart_now(hwnd),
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
                SetTimer(hwnd, TIMER_UPDATE, UPDATE_FIRST_MS, None);
                if app().post_update() {
                    SetTimer(hwnd, TIMER_HEALTHY, HEALTHY_MS, None);
                }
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
                    NIN_BALLOONUSERCLICK => match sh.balloon.replace(Balloon::None) {
                        Balloon::Update => confirm_update(hwnd),
                        Balloon::Ask => ui::show_general(),
                        Balloon::None => {}
                    },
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
            WM_APP_UPDATE => {
                on_update(hwnd, sh, wp == 1);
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
                    TIMER_UPDATE => {
                        SetTimer(hwnd, TIMER_UPDATE, UPDATE_EVERY_MS, None);
                        on_update_timer(hwnd, sh);
                    }
                    TIMER_HEALTHY => {
                        KillTimer(hwnd, TIMER_HEALTHY);
                        // Up for a while with the keyboard hook still running: the update is good.
                        if app().hook_alive() {
                            update::confirm_healthy(app().exe_path(), &app().marker_path());
                            app().set_post_update(false);
                        }
                    }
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
                KillTimer(hwnd, TIMER_UPDATE);
                KillTimer(hwnd, TIMER_HEALTHY);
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
