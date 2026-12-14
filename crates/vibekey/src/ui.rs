//! The settings window: flat, Windows 11 look, light and dark, per-monitor DPI.
//!
//! Controls are drawn by hand with GDI+ so they match Fluent styling (toggle
//! switches, segmented buttons, rounded cards) without any UI framework.
//! Keyboard use is supported: Tab / Shift+Tab move focus, Space or Enter
//! activate, Left / Right change a segmented choice, Esc closes.

use crate::app::app;
use crate::autostart;
use crate::config::{Hotkey, Language, Settings};
use crate::gfx::*;
use crate::i18n::{self, Strings};
use std::sync::atomic::{AtomicIsize, Ordering};
use vibekey_engine::{InputMethod, ToneStyle};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static WINDOW: AtomicIsize = AtomicIsize::new(0);

const CLASS: &str = "VibeKeySettings";
const WM_MOUSELEAVE: u32 = 0x02A3;
const WIDTH: f32 = 580.0;
const CARD_X: f32 = 20.0;
const CARD_W: f32 = 540.0;
const PAD: f32 = 16.0;
const ROW_H: f32 = 48.0;
const ROW_HINT_H: f32 = 58.0;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// Theme

#[derive(Clone, Copy)]
struct Theme {
    dark: bool,
    bg: Color,
    card: Color,
    border: Color,
    text: Color,
    sub: Color,
    accent: Color,
    on_accent: Color,
    off_line: Color,
    seg_bg: Color,
    seg_sel: Color,
    hover: Color,
}

impl Theme {
    fn new(dark: bool) -> Theme {
        if dark {
            Theme {
                dark,
                bg: rgb(0x20, 0x20, 0x20),
                card: rgb(0x2B, 0x2B, 0x2B),
                border: rgb(0x3D, 0x3D, 0x3D),
                text: rgb(0xFF, 0xFF, 0xFF),
                sub: rgb(0xC5, 0xC5, 0xC5),
                accent: rgb(0x4C, 0xC2, 0xFF),
                on_accent: rgb(0x00, 0x00, 0x00),
                off_line: rgb(0x9D, 0x9D, 0x9D),
                seg_bg: rgb(0x1F, 0x1F, 0x1F),
                seg_sel: rgb(0x4A, 0x4A, 0x4A),
                hover: with_alpha(rgb(0xFF, 0xFF, 0xFF), 0x10),
            }
        } else {
            Theme {
                dark,
                bg: rgb(0xF3, 0xF3, 0xF3),
                card: rgb(0xFF, 0xFF, 0xFF),
                border: rgb(0xE5, 0xE5, 0xE5),
                text: rgb(0x1A, 0x1A, 0x1A),
                sub: rgb(0x60, 0x60, 0x60),
                accent: rgb(0x00, 0x67, 0xC0),
                on_accent: rgb(0xFF, 0xFF, 0xFF),
                off_line: rgb(0x8A, 0x8A, 0x8A),
                seg_bg: rgb(0xEE, 0xEE, 0xEE),
                seg_sel: rgb(0xFF, 0xFF, 0xFF),
                hover: with_alpha(rgb(0x00, 0x00, 0x00), 0x0A),
            }
        }
    }
}

pub fn system_is_dark() -> bool {
    let key = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let val = wide("AppsUseLightTheme");
    let mut data = 1u32;
    let mut size = 4u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut u32 as *mut _,
            &mut size,
        )
    };
    rc == 0 && data == 0
}

pub fn strings_for(s: &Settings) -> &'static Strings {
    i18n::pick(s.language, unsafe { GetUserDefaultUILanguage() })
}

// ---------------------------------------------------------------------------
// Model

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Field {
    Method,
    ToneStyle,
    FreeMarking,
    SpellCheck,
    AutoRestore,
    Macros,
    Hotkey,
    StartVn,
    Autostart,
    Language,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Btn {
    EditMacros,
    OpenFolder,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Id {
    F(Field),
    B(Btn),
}

struct Hit {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    id: Id,
    seg: Option<usize>,
}

struct Ui {
    hwnd: HWND,
    gfx: Gfx,
    s: Settings,
    strs: &'static Strings,
    theme: Theme,
    autostart: bool,
    hits: Vec<Hit>,
    hover: Option<usize>,
    pressed: Option<usize>,
    focus: Option<Id>,
    kb_nav: bool,
    scroll: f32,
    content_h: f32,
    tracking: bool,
}

impl Ui {
    fn segments(&self, f: Field) -> Vec<&'static str> {
        let t = self.strs;
        match f {
            Field::Method => vec![t.method_telex, t.method_simple, t.method_vni],
            Field::ToneStyle => vec![t.tone_classic, t.tone_modern],
            Field::Hotkey => vec!["Ctrl+Shift", "Alt+Z", "Ctrl+Space", t.hotkey_none],
            Field::Language => vec![t.lang_auto, "Tiếng Việt", "English"],
            _ => vec![],
        }
    }

    fn seg_get(&self, f: Field) -> usize {
        match f {
            Field::Method => match self.s.engine.method {
                InputMethod::Telex => 0,
                InputMethod::SimpleTelex => 1,
                InputMethod::Vni => 2,
            },
            Field::ToneStyle => (self.s.engine.tone_style == ToneStyle::Modern) as usize,
            Field::Hotkey => match self.s.hotkey {
                Hotkey::CtrlShift => 0,
                Hotkey::AltZ => 1,
                Hotkey::CtrlSpace => 2,
                Hotkey::None => 3,
            },
            Field::Language => match self.s.language {
                Language::Auto => 0,
                Language::Vietnamese => 1,
                Language::English => 2,
            },
            _ => 0,
        }
    }

    fn seg_set(&mut self, f: Field, i: usize) {
        match f {
            Field::Method => {
                self.s.engine.method = [InputMethod::Telex, InputMethod::SimpleTelex, InputMethod::Vni][i.min(2)]
            }
            Field::ToneStyle => {
                self.s.engine.tone_style = if i == 1 { ToneStyle::Modern } else { ToneStyle::Classic }
            }
            Field::Hotkey => {
                self.s.hotkey = [Hotkey::CtrlShift, Hotkey::AltZ, Hotkey::CtrlSpace, Hotkey::None][i.min(3)]
            }
            Field::Language => {
                self.s.language = [Language::Auto, Language::Vietnamese, Language::English][i.min(2)];
                self.strs = strings_for(&self.s);
            }
            _ => {}
        }
    }

    fn toggle_get(&self, f: Field) -> bool {
        match f {
            Field::FreeMarking => self.s.engine.free_marking,
            Field::SpellCheck => self.s.engine.spell_check,
            Field::AutoRestore => self.s.engine.auto_restore,
            Field::Macros => self.s.engine.macros_enabled,
            Field::StartVn => self.s.start_vietnamese,
            Field::Autostart => self.autostart,
            _ => false,
        }
    }

    fn toggle_flip(&mut self, f: Field) {
        match f {
            Field::FreeMarking => self.s.engine.free_marking ^= true,
            Field::SpellCheck => self.s.engine.spell_check ^= true,
            Field::AutoRestore => self.s.engine.auto_restore ^= true,
            Field::Macros => self.s.engine.macros_enabled ^= true,
            Field::StartVn => self.s.start_vietnamese ^= true,
            Field::Autostart => {
                let want = !self.autostart;
                if autostart::set_enabled(want) {
                    self.autostart = want;
                }
            }
            _ => {}
        }
    }

    fn is_segmented(f: Field) -> bool {
        matches!(f, Field::Method | Field::ToneStyle | Field::Hotkey | Field::Language)
    }

    fn commit(&mut self) {
        app().commit(self.s.clone());
        unsafe {
            PostMessageW(shell_window(), crate::shell::WM_REFRESH, 0, 0);
        }
    }

    fn activate(&mut self, id: Id, seg: Option<usize>) {
        match id {
            Id::F(f) if Self::is_segmented(f) => {
                let n = self.segments(f).len();
                let cur = self.seg_get(f);
                self.seg_set(f, seg.unwrap_or((cur + 1) % n));
                self.commit();
            }
            Id::F(f) => {
                self.toggle_flip(f);
                self.commit();
            }
            Id::B(Btn::EditMacros) => crate::shell::open_macros_file(self.hwnd),
            Id::B(Btn::OpenFolder) => {
                let dir = wide(&app().paths.dir.display().to_string());
                unsafe {
                    ShellExecuteW(self.hwnd, wide("open").as_ptr(), dir.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
                }
            }
        }
        unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 0) };
    }

    // -- layout and painting (one code path; `cv` is None when only measuring)

    fn layout(&self, cv: Option<&Canvas>, s: f32) -> (f32, Vec<Hit>) {
        let th = self.theme;
        let mut hits: Vec<Hit> = Vec::new();
        let mut y = 8.0f32;
        let scroll = self.scroll;
        let hover_id = self.hover.and_then(|i| self.hits.get(i)).map(|h| (h.id, h.seg));
        let t = self.strs;

        macro_rules! sy {
            ($v:expr) => {
                ($v - scroll / s) * s
            };
        }

        // Section heading.
        let heading = |y: &mut f32, text: &str| {
            if let Some(cv) = cv {
                cv.text(text, (CARD_X + 4.0) * s, sy!(*y), CARD_W * s, 28.0 * s, 13.0 * s, Face::Semibold, th.text, Align::Left);
            }
            *y += 32.0;
        };

        // Card background.
        let card = |cv: Option<&Canvas>, top: f32, h: f32| {
            if let Some(cv) = cv {
                cv.fill_round(CARD_X * s, sy!(top), CARD_W * s, h * s, 8.0 * s, th.card);
                cv.stroke_round(CARD_X * s, sy!(top), CARD_W * s, h * s, 8.0 * s, 1.0, th.border);
            }
        };

        let rows_typing: [(Field, &str, &str); 6] = [
            (Field::Method, t.input_method, ""),
            (Field::ToneStyle, t.tone_style, ""),
            (Field::FreeMarking, t.free_marking, t.free_marking_hint),
            (Field::SpellCheck, t.spell_check, t.spell_check_hint),
            (Field::AutoRestore, t.auto_restore, t.auto_restore_hint),
            (Field::Macros, t.macros, t.macros_hint),
        ];
        let rows_general: [(Field, &str, &str); 4] = [
            (Field::Hotkey, t.hotkey, ""),
            (Field::StartVn, t.start_vietnamese, ""),
            (Field::Autostart, t.start_with_windows, t.start_with_windows_hint),
            (Field::Language, t.language, ""),
        ];

        for (title, rows) in [(t.sec_typing, &rows_typing[..]), (t.sec_general, &rows_general[..])] {
            heading(&mut y, title);
            let top = y;
            let total: f32 = rows.iter().map(|r| if r.2.is_empty() { ROW_H } else { ROW_HINT_H }).sum();
            card(cv, top, total);
            for (i, (field, label, hint)) in rows.iter().enumerate() {
                let rh = if hint.is_empty() { ROW_H } else { ROW_HINT_H };
                if i > 0 {
                    if let Some(cv) = cv {
                        cv.line((CARD_X + PAD) * s, sy!(y), (CARD_X + CARD_W - PAD) * s, sy!(y), 1.0, th.border);
                    }
                }
                self.draw_row(cv, &mut hits, s, y, rh, *field, label, hint, hover_id, scroll);
                y += rh;
            }
            y += 12.0;
        }

        // Footer.
        if let Some(cv) = cv {
            let note = if app().paths.portable { t.footer_portable } else { t.footer_appdata };
            cv.text(note, (CARD_X + 4.0) * s, sy!(y), 380.0 * s, 32.0 * s, 11.5 * s, Face::Regular, th.sub, Align::Left);
        }
        self.draw_button(cv, &mut hits, s, CARD_X + CARD_W - 120.0, y + 2.0, 120.0, 28.0, t.open_folder, Btn::OpenFolder, hover_id, scroll);
        y += 44.0;
        (y, hits)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row(
        &self,
        cv: Option<&Canvas>,
        hits: &mut Vec<Hit>,
        s: f32,
        y: f32,
        rh: f32,
        field: Field,
        label: &str,
        hint: &str,
        hover_id: Option<(Id, Option<usize>)>,
        scroll: f32,
    ) {
        let th = self.theme;
        let sy = |v: f32| (v - scroll / s) * s;
        let left = CARD_X + PAD;
        let right = CARD_X + CARD_W - PAD;

        if let Some(cv) = cv {
            let (ly, lh) = if hint.is_empty() { (y, rh) } else { (y + 8.0, 24.0) };
            cv.text(label, left * s, sy(ly), 300.0 * s, lh * s, 14.0 * s, Face::Regular, th.text, Align::Left);
            if !hint.is_empty() {
                cv.text(hint, left * s, sy(y + 30.0), 380.0 * s, 20.0 * s, 11.5 * s, Face::Regular, th.sub, Align::Left);
            }
        }

        if Self::is_segmented(field) {
            let labels = self.segments(field);
            let n = labels.len();
            let seg_w = if field == Field::ToneStyle { 130.0 } else if field == Field::Hotkey { 78.0 } else { 104.0 };
            let total = seg_w * n as f32;
            let x0 = right - total;
            let (cy, ch) = (y + (rh - 32.0) / 2.0, 32.0);
            let cur = self.seg_get(field);
            if let Some(cv) = cv {
                cv.fill_round(x0 * s, sy(cy), total * s, ch * s, 6.0 * s, th.seg_bg);
                cv.stroke_round(x0 * s, sy(cy), total * s, ch * s, 6.0 * s, 1.0, th.border);
            }
            for (i, label) in labels.iter().enumerate() {
                let sx = x0 + seg_w * i as f32;
                if let Some(cv) = cv {
                    let hov = hover_id == Some((Id::F(field), Some(i)));
                    if i == cur {
                        cv.fill_round((sx + 3.0) * s, sy(cy + 3.0), (seg_w - 6.0) * s, (ch - 6.0) * s, 4.0 * s, th.seg_sel);
                        cv.stroke_round((sx + 3.0) * s, sy(cy + 3.0), (seg_w - 6.0) * s, (ch - 6.0) * s, 4.0 * s, 1.0, th.border);
                    } else if hov {
                        cv.fill_round((sx + 3.0) * s, sy(cy + 3.0), (seg_w - 6.0) * s, (ch - 6.0) * s, 4.0 * s, th.hover);
                    }
                    let color = if i == cur { th.text } else { th.sub };
                    let face = if i == cur { Face::Semibold } else { Face::Regular };
                    cv.text(label, sx * s, sy(cy), seg_w * s, ch * s, 12.5 * s, face, color, Align::Center);
                }
                hits.push(Hit { x: sx * s, y: sy(cy) + scroll, w: seg_w * s, h: ch * s, id: Id::F(field), seg: Some(i) });
            }
            if let Some(cv) = cv {
                if self.kb_nav && self.focus == Some(Id::F(field)) {
                    cv.stroke_round(x0 * s - 2.0, sy(cy) - 2.0, total * s + 4.0, ch * s + 4.0, 8.0 * s, 2.0, th.accent);
                }
            }
        } else {
            // Toggle switch, 40 x 20.
            let (tw, th_) = (40.0f32, 20.0f32);
            let tx = right - tw;
            let ty = y + (rh - th_) / 2.0;
            let on = self.toggle_get(field);
            if let Some(cv) = cv {
                let hov = hover_id.is_some_and(|(id, _)| id == Id::F(field));
                if on {
                    cv.fill_round(tx * s, sy(ty), tw * s, th_ * s, 10.0 * s, th.accent);
                    let kr = if hov { 7.0 } else { 6.0 };
                    cv.fill_circle((tx + tw - 10.0) * s, sy(ty + 10.0), kr * s, th.on_accent);
                } else {
                    cv.stroke_round(tx * s, sy(ty), tw * s, th_ * s, 10.0 * s, 1.0, th.off_line);
                    if hov {
                        cv.fill_round(tx * s, sy(ty), tw * s, th_ * s, 10.0 * s, th.hover);
                    }
                    let kr = if hov { 7.0 } else { 6.0 };
                    cv.fill_circle((tx + 10.0) * s, sy(ty + 10.0), kr * s, th.sub);
                }
                if self.kb_nav && self.focus == Some(Id::F(field)) {
                    cv.stroke_round(tx * s - 2.0, sy(ty) - 2.0, tw * s + 4.0, th_ * s + 4.0, 12.0 * s, 2.0, th.accent);
                }
            }
            hits.push(Hit { x: tx * s, y: sy(ty) + scroll, w: tw * s, h: th_ * s, id: Id::F(field), seg: None });
            // The whole row label area also toggles.
            hits.push(Hit { x: left * s, y: sy(y) + scroll, w: (tx - left - 8.0) * s, h: rh * s, id: Id::F(field), seg: None });
            if field == Field::Macros {
                self.draw_button(cv, hits, s, tx - 12.0 - 72.0, y + (rh - 28.0) / 2.0, 72.0, 28.0, self.strs.edit_macros, Btn::EditMacros, hover_id, scroll);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_button(
        &self,
        cv: Option<&Canvas>,
        hits: &mut Vec<Hit>,
        s: f32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        id: Btn,
        hover_id: Option<(Id, Option<usize>)>,
        scroll: f32,
    ) {
        let th = self.theme;
        let sy = |v: f32| (v - scroll / s) * s;
        if let Some(cv) = cv {
            let hov = hover_id.is_some_and(|(i, _)| i == Id::B(id));
            let fill = if hov { th.seg_sel } else { th.card };
            cv.fill_round(x * s, sy(y), w * s, h * s, 4.0 * s, fill);
            cv.stroke_round(x * s, sy(y), w * s, h * s, 4.0 * s, 1.0, th.border);
            cv.text(label, x * s, sy(y), w * s, h * s, 12.5 * s, Face::Regular, th.text, Align::Center);
            if self.kb_nav && self.focus == Some(Id::B(id)) {
                cv.stroke_round(x * s - 2.0, sy(y) - 2.0, w * s + 4.0, h * s + 4.0, 6.0 * s, 2.0, th.accent);
            }
        }
        hits.push(Hit { x: x * s, y: sy(y) + scroll, w: w * s, h: h * s, id: Id::B(id), seg: None });
    }

    fn hit_test(&self, px: i32, py: i32) -> Option<usize> {
        let (px, py) = (px as f32, py as f32 + self.scroll);
        // Later hits are drawn on top (buttons over the row label area).
        self.hits
            .iter()
            .enumerate()
            .rev()
            .find(|(_, h)| px >= h.x && px < h.x + h.w && py >= h.y && py < h.y + h.h)
            .map(|(i, _)| i)
    }

    fn focus_order(&self) -> Vec<Id> {
        let mut v: Vec<Id> = Vec::new();
        for h in &self.hits {
            if !v.contains(&h.id) {
                v.push(h.id);
            }
        }
        v
    }
}

// ---------------------------------------------------------------------------
// Window plumbing

fn shell_window() -> HWND {
    crate::shell::window()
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
            hits: Vec::new(),
            hover: None,
            pressed: None,
            focus: None,
            kb_nav: false,
            scroll: 0.0,
            content_h: 0.0,
            tracking: false,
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
            let big = make_icon(32, crate::hook::is_vietnamese(), &ui.gfx);
            let small = make_icon(16, crate::hook::is_vietnamese(), &ui.gfx);
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big as isize);
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as isize);
        }
        fit_window(hwnd, true);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

/// Resize so the client area fits the content at the current DPI.
unsafe fn fit_window(hwnd: HWND, center: bool) {
    unsafe {
        let ui = &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Ui);
        let dpi = GetDpiForWindow(hwnd).max(96);
        let s = dpi as f32 / 96.0;
        let (h, hits) = ui.layout(None, s);
        ui.content_h = h;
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

unsafe fn apply_frame_theme(hwnd: HWND, th: &Theme) {
    unsafe {
        let dark = th.dark as u32;
        DwmSetWindowAttribute(hwnd, 20, &dark as *const u32 as *const _, 4); // immersive dark mode
        let bgr = |c: Color| ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF);
        let cap = bgr(th.bg);
        DwmSetWindowAttribute(hwnd, 35, &cap as *const u32 as *const _, 4); // caption colour
        let txt = bgr(th.text);
        DwmSetWindowAttribute(hwnd, 36, &txt as *const u32 as *const _, 4); // caption text
        let brd = bgr(th.bg);
        DwmSetWindowAttribute(hwnd, 34, &brd as *const u32 as *const _, 4); // border colour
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
                    let (content, hits) = ui.layout(Some(&cv), s);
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
                SetCursor(LoadCursorW(std::ptr::null_mut(), if hit.is_some() { IDC_HAND } else { IDC_ARROW }));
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
                    return 1; // set in WM_MOUSEMOVE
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
                        if let Some(Id::F(f)) = ui.focus {
                            if Ui::is_segmented(f) {
                                let n = ui.segments(f).len();
                                let cur = ui.seg_get(f);
                                let next = if vk == VK_RIGHT { (cur + 1).min(n - 1) } else { cur.saturating_sub(1) };
                                if next != cur {
                                    ui.seg_set(f, next);
                                    ui.commit();
                                    InvalidateRect(hwnd, std::ptr::null(), 0);
                                }
                            }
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
