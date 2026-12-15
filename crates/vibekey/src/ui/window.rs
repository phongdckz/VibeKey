//! The Win32 side: window class, creation, sizing and the message loop.

use super::theme::{Theme, apply_frame_theme, strings_for, system_is_dark};
use super::{Id, TAB_GENERAL, TABS, Ui, WIDTH, WM_OPEN_MENU, WM_UPDATE_ACTION, wide};
use crate::app::app;
use crate::autostart;
use crate::gfx::*;
use crate::hook;
use crate::update::UpdateState;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static WINDOW: AtomicIsize = AtomicIsize::new(0);

const CLASS: &str = "VibeKeySettings";
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_STATE: usize = 1;

/// Window and title-bar icons follow the current mode; free the ones they replace.
unsafe fn set_icons(hwnd: HWND, gfx: &Gfx, vietnamese: bool) {
    unsafe {
        for (kind, size) in [(ICON_BIG, 32), (ICON_SMALL, 16)] {
            let icon = make_icon(size, vietnamese, gfx);
            let old = SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
            if old != 0 {
                DestroyIcon(old as HICON);
            }
        }
    }
}

/// Show a native popup menu under the control and return the chosen item.
unsafe fn popup(hwnd: HWND, items: &[&str], current: usize, x: i32, y: i32) -> Option<usize> {
    unsafe {
        let menu = CreatePopupMenu();
        for (i, item) in items.iter().enumerate() {
            let flags = if i == current { MF_STRING | MF_CHECKED } else { MF_STRING };
            AppendMenuW(menu, flags, i + 1, wide(item).as_ptr());
        }
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN, x, y, 0, hwnd, std::ptr::null());
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        (cmd > 0).then(|| cmd as usize - 1)
    }
}

/// Show the settings window on the General tab (where the update switch is).
pub fn show_general() {
    show();
    unsafe {
        let w = WINDOW.load(Ordering::Relaxed) as HWND;
        if w.is_null() {
            return;
        }
        if let Some(ui) = ui_of(w) {
            ui.set_tab(TAB_GENERAL);
            InvalidateRect(w, std::ptr::null(), 0);
        }
    }
}

/// Show the settings window, or bring it to the front if it is already open.
pub fn show() {
    unsafe {
        let existing = WINDOW.load(Ordering::Relaxed) as HWND;
        if !existing.is_null() {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
            return;
        }
        let hinst = GetModuleHandleW(std::ptr::null());
        let class = wide(CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);

        let settings = app().settings();
        let ui = Box::new(Ui {
            hwnd: std::ptr::null_mut(),
            gfx: Gfx::new(),
            strs: strings_for(&settings),
            s: settings,
            theme: Theme::new(system_is_dark()),
            autostart: autostart::is_enabled(),
            tab: 0,
            menu_field: None,
            shown_vi: hook::is_vietnamese(),
            hits: Vec::new(),
            hover: None,
            pressed: None,
            focus: None,
            kb_nav: false,
            scroll: 0.0,
            content_h: 0.0,
            tracking: false,
            update_tag: u32::MAX,
        });
        let title = wide(&format!("VibeKey - {}", ui.strs.menu_settings.trim_end_matches('.')));
        let ptr = Box::into_raw(ui);

        // Size: logical client width, height from the layout, capped to the work area.
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            400,
            400,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            ptr as *const _,
        );
        if hwnd.is_null() {
            drop(Box::from_raw(ptr));
            return;
        }
        WINDOW.store(hwnd as isize, Ordering::Relaxed);
        {
            let ui = &*ptr;
            set_icons(hwnd, &ui.gfx, hook::is_vietnamese());
        }
        fit_window(hwnd, true);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

/// Resize so the client area fits the tallest tab at the current DPI, so the
/// window keeps one size when the tab changes.
unsafe fn fit_window(hwnd: HWND, center: bool) {
    unsafe {
        let ui = &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Ui);
        let dpi = GetDpiForWindow(hwnd).max(96);
        let s = dpi as f32 / 96.0;
        let tallest = (0..TABS).map(|t| ui.layout(None, s, t).0).fold(0.0f32, f32::max);
        let (_, hits) = ui.layout(None, s, ui.tab);
        ui.content_h = tallest;
        ui.hits = hits;
        let mut work: RECT = std::mem::zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as *mut _, 0);
        let max_client = ((work.bottom - work.top) as f32 * 0.88) as i32;
        let want_h = (ui.content_h * s) as i32;
        let client_h = want_h.min(max_client - 40);
        let mut r = RECT { left: 0, top: 0, right: (WIDTH * s) as i32, bottom: client_h };
        AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX, 0, 0, dpi);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if center {
            let x = work.left + ((work.right - work.left) - w) / 2;
            let y = work.top + ((work.bottom - work.top) - h) / 2;
            SetWindowPos(hwnd, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        } else {
            SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, w, h, SWP_NOZORDER | SWP_NOMOVE | SWP_NOACTIVATE);
        }
    }
}


unsafe fn ui_of<'a>(hwnd: HWND) -> Option<&'a mut Ui> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Ui;
    if p.is_null() { None } else { Some(unsafe { &mut *p }) }
}

fn max_scroll(ui: &Ui, hwnd: HWND, s: f32) -> f32 {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut r) };
    (ui.content_h * s - r.bottom as f32).max(0.0)
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let cs = &*(lp as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            if let Some(ui) = ui_of(hwnd) {
                ui.hwnd = hwnd;
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let Some(ui) = ui_of(hwnd) else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        let dpi = GetDpiForWindow(hwnd).max(96);
        let s = dpi as f32 / 96.0;

        match msg {
            WM_CREATE => {
                apply_frame_theme(hwnd, &ui.theme);
                // Notice mode changes made by the hotkey or the tray icon.
                SetTimer(hwnd, TIMER_STATE, 250, None);
                0
            }
            WM_TIMER => {
                if wp == TIMER_STATE {
                    let vi = hook::is_vietnamese();
                    if vi != ui.shown_vi {
                        ui.shown_vi = vi;
                        set_icons(hwnd, &ui.gfx, vi);
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    // The update worker changed something the About tab shows.
                    let tag = app().update_state().tag();
                    if tag != ui.update_tag {
                        ui.update_tag = tag;
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                }
                0
            }
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let (w, h) = (rc.right, rc.bottom);
                let mem = CreateCompatibleDC(hdc);
                let bmp = CreateCompatibleBitmap(hdc, w, h);
                let old = SelectObject(mem, bmp);
                if let Some(cv) = Canvas::from_hdc(mem, &ui.gfx) {
                    cv.clear(ui.theme.bg);
                    let (content, hits) = ui.layout(Some(&cv), s, ui.tab);
                    ui.content_h = content;
                    ui.hits = hits;
                    let ms = max_scroll(ui, hwnd, s);
                    if ms > 0.0 {
                        // Thin scroll indicator.
                        let track = h as f32;
                        let bar = (track * track / (ui.content_h * s)).max(24.0);
                        let by = ui.scroll / ms * (track - bar);
                        cv.fill_round((w - 6) as f32, by, 3.0 * s, bar, 1.5 * s, with_alpha(ui.theme.sub, 0x90));
                    }
                }
                BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
                SelectObject(mem, old);
                DeleteObject(bmp);
                DeleteDC(mem);
                EndPaint(hwnd, &ps);
                0
            }
            WM_MOUSEMOVE => {
                let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
                if !ui.tracking {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut t);
                    ui.tracking = true;
                }
                let hit = ui.hit_test(x, y);
                if hit != ui.hover {
                    ui.hover = hit;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_MOUSELEAVE => {
                ui.tracking = false;
                ui.hover = None;
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            WM_SETCURSOR => {
                if (lp & 0xFFFF) as u32 == HTCLIENT {
                    SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_ARROW));
                    return 1;
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_LBUTTONDOWN => {
                ui.kb_nav = false;
                ui.pressed = ui.hit_test(lp as i16 as i32, (lp >> 16) as i16 as i32);
                SetCapture(hwnd);
                0
            }
            WM_LBUTTONUP => {
                ReleaseCapture();
                let up = ui.hit_test(lp as i16 as i32, (lp >> 16) as i16 as i32);
                let down = ui.pressed.take();
                if let (Some(u), Some(d)) = (up, down) {
                    if u == d {
                        let (id, seg) = (ui.hits[u].id, ui.hits[u].seg);
                        ui.focus = Some(id);
                        ui.activate(id, seg);
                    }
                }
                0
            }
            WM_UPDATE_ACTION => {
                // Do not touch `ui` here: the confirm box pumps messages and this window repaints meanwhile.
                match app().update_state() {
                    UpdateState::Available(_) => crate::shell::confirm_update(hwnd),
                    UpdateState::ReadyToRestart(_) => {
                        PostMessageW(crate::shell::window(), crate::shell::WM_APP_UPDATE, 0, 0);
                    }
                    _ => crate::update_net::spawn_check(),
                }
                0
            }
            WM_OPEN_MENU => {
                // Gather what the menu needs, then release `ui` before the
                // menu's own message loop runs (it repaints this window).
                let Some(field) = ui.menu_field.take() else {
                    return 0;
                };
                let items = ui.segments(field);
                let cur = ui.seg_get(field);
                let scroll = ui.scroll;
                let anchor = ui.hits.iter().find(|h| h.id == Id::F(field)).map(|h| (h.x, h.y - scroll + h.h));
                let mut pt = POINT { x: anchor.map_or(0, |a| a.0 as i32), y: anchor.map_or(0, |a| a.1 as i32 + 4) };
                ClientToScreen(hwnd, &mut pt);
                let chosen = popup(hwnd, &items, cur, pt.x, pt.y);
                if let (Some(i), Some(ui)) = (chosen, ui_of(hwnd)) {
                    ui.seg_set(field, i);
                    ui.commit();
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_MOUSEWHEEL => {
                let delta = (wp >> 16) as i16 as f32 / 120.0;
                let ms = max_scroll(ui, hwnd, s);
                ui.scroll = (ui.scroll - delta * 56.0 * s).clamp(0.0, ms);
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            WM_KEYDOWN => {
                let vk = wp as u16;
                let shift = GetKeyState(VK_SHIFT as i32) < 0;
                match vk {
                    VK_ESCAPE => {
                        DestroyWindow(hwnd);
                    }
                    VK_TAB => {
                        ui.kb_nav = true;
                        let order = ui.focus_order();
                        if !order.is_empty() {
                            let pos = ui.focus.and_then(|f| order.iter().position(|x| *x == f));
                            let next = match (pos, shift) {
                                (None, false) => 0,
                                (None, true) => order.len() - 1,
                                (Some(p), false) => (p + 1) % order.len(),
                                (Some(p), true) => (p + order.len() - 1) % order.len(),
                            };
                            ui.focus = Some(order[next]);
                        }
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    VK_SPACE | VK_RETURN => {
                        if let Some(f) = ui.focus {
                            ui.kb_nav = true;
                            ui.activate(f, None);
                        }
                    }
                    VK_LEFT | VK_RIGHT => {
                        let right = vk == VK_RIGHT;
                        match ui.focus {
                            Some(Id::F(f)) if Ui::is_choice(f) => {
                                let n = ui.segments(f).len();
                                let cur = ui.seg_get(f);
                                let next = if right { (cur + 1).min(n - 1) } else { cur.saturating_sub(1) };
                                if next != cur {
                                    ui.seg_set(f, next);
                                    ui.commit();
                                    InvalidateRect(hwnd, std::ptr::null(), 0);
                                }
                            }
                            Some(Id::T(i)) => {
                                let next = if right { (i + 1).min(TABS - 1) } else { i.saturating_sub(1) };
                                if next != i {
                                    ui.kb_nav = true;
                                    ui.set_tab(next);
                                    ui.focus = Some(Id::T(next));
                                    InvalidateRect(hwnd, std::ptr::null(), 0);
                                }
                            }
                            Some(Id::Mode) => {
                                ui.kb_nav = true;
                                ui.activate(Id::Mode, Some(if right { 1 } else { 0 }));
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
                0
            }
            WM_ACTIVATE => {
                ui.autostart = autostart::is_enabled();
                // Default handling gives the window keyboard focus.
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_SETTINGCHANGE => {
                let dark = system_is_dark();
                if dark != ui.theme.dark {
                    ui.theme = Theme::new(dark);
                    apply_frame_theme(hwnd, &ui.theme);
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_DPICHANGED => {
                let r = &*(lp as *const RECT);
                SetWindowPos(hwnd, std::ptr::null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                fit_window(hwnd, false);
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            WM_GETMINMAXINFO => DefWindowProcW(hwnd, msg, wp, lp),
            WM_DESTROY => {
                KillTimer(hwnd, TIMER_STATE);
                WINDOW.store(0, Ordering::Relaxed);
                0
            }
            WM_NCDESTROY => {
                for kind in [ICON_BIG, ICON_SMALL] {
                    let icon = SendMessageW(hwnd, WM_GETICON, kind as usize, 0);
                    if icon != 0 {
                        DestroyIcon(icon as HICON);
                    }
                }
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Ui;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                if !p.is_null() {
                    drop(Box::from_raw(p));
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
