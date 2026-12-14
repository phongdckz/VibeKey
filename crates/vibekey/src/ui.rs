//! The settings window: a status header, three tabs and one aligned control
//! column. Light and dark, per-monitor DPI.
//!
//! Controls are drawn by hand with GDI+ (toggle switches, segmented choices,
//! dropdown fields, rounded cards) without any UI framework. Dropdowns open a
//! native popup menu. Keyboard use is supported: Tab / Shift+Tab move focus,
//! Space or Enter activate, Left / Right change a choice or a tab, Esc closes.

use crate::app::app;
use crate::autostart;
use crate::config::{Hotkey, Language, Settings};
use crate::gfx::*;
use crate::hook;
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
/// Posted to open a dropdown after the click handler has returned.
const WM_OPEN_MENU: u32 = WM_APP + 20;
const TIMER_STATE: usize = 1;

// Logical sizes (96 dpi).
const WIDTH: f32 = 500.0;
const CARD_X: f32 = 16.0;
const CARD_W: f32 = 468.0;
const PAD: f32 = 18.0;
const ROW_H: f32 = 52.0;
const ROW_HINT_H: f32 = 60.0;
const CTRL_W: f32 = 176.0;
const CTRL_H: f32 = 34.0;
const HEADER_H: f32 = 80.0;
const TAB_H: f32 = 40.0;
const TAB_W: f32 = 100.0;
const TABS: usize = 4;
const TAB_GENERAL: usize = 2;
const TAB_ABOUT: usize = 3;
/// Height of the logo block at the top of the About card.
const ABOUT_HERO_H: f32 = 120.0;
const ABOUT_ROW_H: f32 = 48.0;
const ABOUT_ROWS: usize = 3;
/// Height of the About card, and of the copyright line under it.
const ABOUT_CARD_H: f32 = ABOUT_HERO_H + ABOUT_ROW_H * ABOUT_ROWS as f32;
const ABOUT_FOOT_H: f32 = 14.0 + 18.0;
/// Shown in the About tab. Version, author and license come from `Cargo.toml`.
const COPYRIGHT_YEAR: &str = "2026";
const CONTRIBUTOR: &str = "Claude (Anthropic)";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// Theme

#[derive(Clone, Copy)]
pub(crate) struct Theme {
    pub(crate) dark: bool,
    pub(crate) bg: Color,
    pub(crate) card: Color,
    /// Hairlines: card edge and row dividers.
    pub(crate) hair: Color,
    /// Outline of dropdown fields and buttons.
    pub(crate) field: Color,
    pub(crate) text: Color,
    pub(crate) sub: Color,
    pub(crate) accent: Color,
    pub(crate) on_accent: Color,
    pub(crate) off_track: Color,
    pub(crate) knob_off: Color,
    pub(crate) seg_bg: Color,
    pub(crate) hover: Color,
}

impl Theme {
    pub(crate) fn new(dark: bool) -> Theme {
        if dark {
            Theme {
                dark,
                bg: rgb(0x16, 0x18, 0x1D),
                card: rgb(0x1F, 0x22, 0x29),
                hair: with_alpha(rgb(0xFF, 0xFF, 0xFF), 0x14),
                field: rgb(0x3A, 0x3E, 0x48),
                text: rgb(0xF2, 0xF4, 0xF7),
                sub: rgb(0xA3, 0xA9, 0xB5),
                accent: rgb(0x4C, 0xA6, 0xF0),
                on_accent: rgb(0x0B, 0x16, 0x20),
                off_track: rgb(0x4A, 0x4F, 0x5B),
                knob_off: rgb(0xD5, 0xD9, 0xE0),
                seg_bg: rgb(0x2A, 0x2D, 0x35),
                hover: with_alpha(rgb(0xFF, 0xFF, 0xFF), 0x12),
            }
        } else {
            Theme {
                dark,
                bg: rgb(0xF4, 0xF5, 0xF7),
                card: rgb(0xFF, 0xFF, 0xFF),
                hair: with_alpha(rgb(0x00, 0x00, 0x00), 0x14),
                field: rgb(0xD2, 0xD6, 0xDD),
                text: rgb(0x16, 0x18, 0x1D),
                sub: rgb(0x5B, 0x62, 0x70),
                accent: rgb(0x0F, 0x6C, 0xBD),
                on_accent: rgb(0xFF, 0xFF, 0xFF),
                off_track: rgb(0x98, 0xA0, 0xAE),
                knob_off: rgb(0xFF, 0xFF, 0xFF),
                seg_bg: rgb(0xE9, 0xEB, 0xEF),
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
    /// A tab of the tab strip.
    T(usize),
    /// The Vi / En switch in the header.
    Mode,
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
    tab: usize,
    /// The dropdown waiting to be opened by `WM_OPEN_MENU`.
    menu_field: Option<Field>,
    /// Vietnamese state last drawn, to notice changes made by hotkey or tray.
    shown_vi: bool,
    hits: Vec<Hit>,
    hover: Option<usize>,
    pressed: Option<usize>,
    focus: Option<Id>,
    kb_nav: bool,
    scroll: f32,
    content_h: f32,
    tracking: bool,
}

/// Focus ring around a control, drawn outside its box.
fn ring(cv: &Canvas, th: &Theme, x: f32, y: f32, w: f32, h: f32, r: f32) {
    cv.stroke_round(x - 2.0, y - 2.0, w + 4.0, h + 4.0, r + 2.0, 2.0, th.accent);
}

impl Ui {
    fn segments(&self, f: Field) -> Vec<&'static str> {
        let t = self.strs;
        match f {
            Field::Method => vec![t.method_telex, t.method_simple, t.method_vni],
            Field::ToneStyle => vec!["hòa", "hoà"],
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

    /// Fields shown as a dropdown field that opens a menu.
    fn is_dropdown(f: Field) -> bool {
        matches!(f, Field::Method | Field::Hotkey | Field::Language)
    }

    /// Fields shown as a two-way segmented control.
    fn is_segmented(f: Field) -> bool {
        matches!(f, Field::ToneStyle)
    }

    /// Fields with a list of values (dropdown or segmented).
    fn is_choice(f: Field) -> bool {
        Self::is_dropdown(f) || Self::is_segmented(f)
    }

    fn tab_labels(&self) -> [&'static str; TABS] {
        [self.strs.sec_typing, self.strs.tab_shortcuts, self.strs.sec_general, self.strs.tab_about]
    }

    /// Rows of one tab: field, label, hint.
    fn rows_for(&self, tab: usize) -> Vec<(Field, &'static str, &'static str)> {
        let t = self.strs;
        match tab {
            0 => vec![
                (Field::Method, t.input_method, ""),
                (Field::ToneStyle, t.tone_style, t.tone_hint),
                (Field::FreeMarking, t.free_marking, t.free_marking_hint),
                (Field::SpellCheck, t.spell_check, t.spell_check_hint),
                (Field::AutoRestore, t.auto_restore, t.auto_restore_hint),
            ],
            1 => vec![(Field::Hotkey, t.hotkey, ""), (Field::Macros, t.macros, t.macros_hint)],
            TAB_GENERAL => vec![
                (Field::StartVn, t.start_vietnamese, ""),
                (Field::Autostart, t.start_with_windows, t.start_with_windows_hint),
                (Field::Language, t.language, ""),
            ],
            _ => vec![],
        }
    }

    /// The About card: logo, name, tagline, then version, author and license
    /// read from the build (`Cargo.toml`), so they cannot drift from the binary.
    fn draw_about(&self, cv: Option<&Canvas>, s: f32, y: f32, scroll: f32) {
        let Some(cv) = cv else { return };
        let th = self.theme;
        let t = self.strs;
        let sy = |v: f32| (v - scroll / s) * s;
        cv.fill_round(CARD_X * s, sy(y), CARD_W * s, ABOUT_CARD_H * s, 12.0 * s, th.card);
        cv.stroke_round(CARD_X * s, sy(y), CARD_W * s, ABOUT_CARD_H * s, 12.0 * s, 1.0, th.hair);

        let logo = 52.0;
        cv.logo((WIDTH - logo) / 2.0 * s, sy(y + 12.0), logo * s, true);
        cv.text("VibeKey", CARD_X * s, sy(y + 68.0), CARD_W * s, 26.0 * s, 20.0 * s, Face::Semibold, th.text, Align::Center);
        cv.text(t.about_tagline, CARD_X * s, sy(y + 94.0), CARD_W * s, 18.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Center);

        let authors = env!("CARGO_PKG_AUTHORS").replace(':', ", ");
        let rows: [(&str, &str); ABOUT_ROWS] = [
            (t.about_version, env!("CARGO_PKG_VERSION")),
            (t.about_author, authors.as_str()),
            (t.about_contributor, CONTRIBUTOR),
        ];
        let (left, right) = (CARD_X + PAD, CARD_X + CARD_W - PAD);
        for (i, (label, value)) in rows.iter().enumerate() {
            let ry = y + ABOUT_HERO_H + ABOUT_ROW_H * i as f32;
            cv.line(left * s, sy(ry), right * s, sy(ry), 1.0, th.hair);
            cv.text(label, left * s, sy(ry), 140.0 * s, ABOUT_ROW_H * s, 14.0 * s, Face::Regular, th.text, Align::Left);
            cv.text(value, (left + 150.0) * s, sy(ry), (right - left - 150.0) * s, ABOUT_ROW_H * s, 14.0 * s, Face::Regular, th.sub, Align::Right);
        }

        let copyright = format!("\u{a9} {COPYRIGHT_YEAR} {authors}. {} License.", env!("CARGO_PKG_LICENSE"));
        cv.text(&copyright, CARD_X * s, sy(y + ABOUT_CARD_H + 14.0), CARD_W * s, 18.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Center);
    }

    fn commit(&mut self) {
        app().commit(self.s.clone());
        unsafe {
            PostMessageW(shell_window(), crate::shell::WM_REFRESH, 0, 0);
        }
    }

    fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.hwnd).max(96) as f32 / 96.0 }
    }

    fn set_tab(&mut self, i: usize) {
        self.tab = i.min(TABS - 1);
        self.scroll = 0.0;
        self.hover = None;
        let s = self.scale();
        let (h, hits) = self.layout(None, s, self.tab);
        self.content_h = h;
        self.hits = hits;
        // Keep the focus on something that exists on the new tab.
        if !self.focus.is_some_and(|f| self.focus_order().contains(&f)) {
            self.focus = Some(Id::T(self.tab));
        }
    }

    fn activate(&mut self, id: Id, seg: Option<usize>) {
        match id {
            Id::F(f) if Self::is_dropdown(f) => {
                self.menu_field = Some(f);
                unsafe { PostMessageW(self.hwnd, WM_OPEN_MENU, 0, 0) };
            }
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
            Id::B(Btn::EditMacros) => crate::macro_editor::show(),
            Id::B(Btn::OpenFolder) => {
                let dir = wide(&app().paths.dir.display().to_string());
                unsafe {
                    ShellExecuteW(self.hwnd, wide("open").as_ptr(), dir.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
                }
            }
            Id::T(i) => self.set_tab(i),
            Id::Mode => {
                let want = match seg {
                    Some(0) => true,
                    Some(_) => false,
                    None => !hook::is_vietnamese(),
                };
                hook::set_vietnamese(want);
            }
        }
        unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 0) };
    }

    // -- layout and painting (one code path; `cv` is None when only measuring)

    fn layout(&self, cv: Option<&Canvas>, s: f32, tab: usize) -> (f32, Vec<Hit>) {
        let th = self.theme;
        let t = self.strs;
        let mut hits: Vec<Hit> = Vec::new();
        let scroll = self.scroll;
        let hover_id = self.hover.and_then(|i| self.hits.get(i)).map(|h| (h.id, h.seg));
        let sy = |v: f32| (v - scroll / s) * s;
        let kb = |id: Id| self.kb_nav && self.focus == Some(id);
        let hit = |hits: &mut Vec<Hit>, x: f32, y: f32, w: f32, h: f32, id: Id, seg: Option<usize>| {
            hits.push(Hit { x: x * s, y: y * s, w: w * s, h: h * s, id, seg });
        };

        // -- header: logo, title, status line, Vi / En switch
        let vi = hook::is_vietnamese();
        if let Some(cv) = cv {
            cv.logo(20.0 * s, sy(17.0), 46.0 * s, vi);
            cv.text("VibeKey", 80.0 * s, sy(16.0), 280.0 * s, 26.0 * s, 18.0 * s, Face::Semibold, th.text, Align::Left);
            let state = if vi { t.state_vi } else { t.state_en };
            let method = self.segments(Field::Method)[self.seg_get(Field::Method)];
            let line = if self.s.hotkey == Hotkey::None {
                format!("{state}, {method}")
            } else {
                format!("{state}, {method}, {}", self.segments(Field::Hotkey)[self.seg_get(Field::Hotkey)])
            };
            cv.text(&line, 80.0 * s, sy(42.0), 280.0 * s, 20.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Left);
        }
        {
            let (sw, sh) = (56.0f32, 34.0f32);
            let x0 = WIDTH - 20.0 - sw * 2.0;
            let y0 = 23.0;
            if let Some(cv) = cv {
                cv.fill_round(x0 * s, sy(y0), sw * 2.0 * s, sh * s, sh / 2.0 * s, th.seg_bg);
                for (i, label) in ["Vi", "En"].iter().enumerate() {
                    let on = (i == 0) == vi;
                    let sx = x0 + sw * i as f32;
                    if on {
                        cv.fill_round((sx + 3.0) * s, sy(y0 + 3.0), (sw - 6.0) * s, (sh - 6.0) * s, (sh - 6.0) / 2.0 * s, th.accent);
                    } else if hover_id == Some((Id::Mode, Some(i))) {
                        cv.fill_round((sx + 3.0) * s, sy(y0 + 3.0), (sw - 6.0) * s, (sh - 6.0) * s, (sh - 6.0) / 2.0 * s, th.hover);
                    }
                    let (color, face) = if on { (th.on_accent, Face::Semibold) } else { (th.sub, Face::Regular) };
                    cv.text(label, sx * s, sy(y0), sw * s, sh * s, 13.0 * s, face, color, Align::Center);
                }
                if kb(Id::Mode) {
                    ring(cv, &th, x0 * s, sy(y0), sw * 2.0 * s, sh * s, sh / 2.0 * s);
                }
            }
            for i in 0..2 {
                hit(&mut hits, x0 + sw * i as f32, y0, sw, sh, Id::Mode, Some(i));
            }
        }

        // -- tab strip
        let tab_top = HEADER_H;
        if let Some(cv) = cv {
            cv.line(0.0, sy(tab_top + TAB_H), WIDTH * s, sy(tab_top + TAB_H), 1.0, th.hair);
        }
        for (i, label) in self.tab_labels().iter().enumerate() {
            let x = CARD_X + TAB_W * i as f32;
            if let Some(cv) = cv {
                let on = i == tab;
                let hov = hover_id.is_some_and(|(id, _)| id == Id::T(i));
                let (color, face) = if on {
                    (th.text, Face::Semibold)
                } else if hov {
                    (th.text, Face::Regular)
                } else {
                    (th.sub, Face::Regular)
                };
                cv.text(label, x * s, sy(tab_top), TAB_W * s, (TAB_H - 2.0) * s, 14.0 * s, face, color, Align::Center);
                if on {
                    cv.fill_round((x + 14.0) * s, sy(tab_top + TAB_H - 2.0), (TAB_W - 28.0) * s, 2.0 * s, 1.0 * s, th.accent);
                }
                if kb(Id::T(i)) {
                    ring(cv, &th, (x + 4.0) * s, sy(tab_top + 4.0), (TAB_W - 8.0) * s, (TAB_H - 8.0) * s, 6.0 * s);
                }
            }
            hit(&mut hits, x, tab_top, TAB_W, TAB_H, Id::T(i), None);
        }

        // -- card with the rows of this tab
        let mut y = tab_top + TAB_H + 16.0;
        if tab == TAB_ABOUT {
            self.draw_about(cv, s, y, scroll);
            return (y + ABOUT_CARD_H + ABOUT_FOOT_H + 16.0, hits);
        }
        let rows = self.rows_for(tab);
        let total: f32 = rows.iter().map(|r| if r.2.is_empty() { ROW_H } else { ROW_HINT_H }).sum();
        if let Some(cv) = cv {
            cv.fill_round(CARD_X * s, sy(y), CARD_W * s, total * s, 12.0 * s, th.card);
            cv.stroke_round(CARD_X * s, sy(y), CARD_W * s, total * s, 12.0 * s, 1.0, th.hair);
        }
        for (i, (field, label, hint)) in rows.iter().enumerate() {
            let rh = if hint.is_empty() { ROW_H } else { ROW_HINT_H };
            if i > 0 {
                if let Some(cv) = cv {
                    cv.line((CARD_X + PAD) * s, sy(y), (CARD_X + CARD_W - PAD) * s, sy(y), 1.0, th.hair);
                }
            }
            self.draw_row(cv, &mut hits, s, y, rh, *field, label, hint, hover_id, scroll);
            y += rh;
        }
        y += 16.0;

        // -- footer (General tab): where the files live, and a button to open them
        if tab == TAB_GENERAL {
            if let Some(cv) = cv {
                let note = if app().paths.portable { t.footer_portable } else { t.footer_appdata };
                cv.text(note, (CARD_X + 4.0) * s, sy(y), 330.0 * s, 32.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Left);
            }
            self.draw_button(cv, &mut hits, s, CARD_X + CARD_W - 120.0, y + 1.0, 120.0, 30.0, t.open_folder, Btn::OpenFolder, hover_id, scroll);
            y += 32.0 + 16.0;
        }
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
        let is_toggle = !Self::is_choice(field);

        if let Some(cv) = cv {
            // Text may run up to the control; toggles are narrow so they allow more room.
            let max_w = if !is_toggle {
                right - CTRL_W - 12.0 - left
            } else if field == Field::Macros {
                right - 40.0 - 12.0 - 72.0 - 12.0 - left
            } else {
                right - 40.0 - 12.0 - left
            };
            let (ly, lh) = if hint.is_empty() { (y, rh) } else { (y + 9.0, 22.0) };
            cv.text(label, left * s, sy(ly), max_w * s, lh * s, 14.0 * s, Face::Regular, th.text, Align::Left);
            if !hint.is_empty() {
                cv.text(hint, left * s, sy(y + 31.0), max_w * s, 18.0 * s, 12.0 * s, Face::Regular, th.sub, Align::Left);
            }
        }

        if Self::is_dropdown(field) {
            let x0 = right - CTRL_W;
            let cy = y + (rh - CTRL_H) / 2.0;
            let id = Id::F(field);
            if let Some(cv) = cv {
                let hov = hover_id.is_some_and(|(i, _)| i == id);
                cv.fill_round(x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, th.card);
                if hov {
                    cv.fill_round(x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, th.hover);
                }
                cv.stroke_round(x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, 1.0, th.field);
                let cur = self.segments(field)[self.seg_get(field)];
                cv.text(cur, (x0 + 12.0) * s, sy(cy), (CTRL_W - 40.0) * s, CTRL_H * s, 14.0 * s, Face::Regular, th.text, Align::Left);
                let (ax, ay) = (x0 + CTRL_W - 20.0, cy + CTRL_H / 2.0);
                cv.polyline(&[((ax - 4.0) * s, sy(ay - 2.0)), (ax * s, sy(ay + 2.0)), ((ax + 4.0) * s, sy(ay - 2.0))], 1.6 * s, th.sub);
                if self.kb_nav && self.focus == Some(id) {
                    ring(cv, &th, x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s);
                }
            }
            hits.push(Hit { x: x0 * s, y: cy * s, w: CTRL_W * s, h: CTRL_H * s, id, seg: None });
        } else if Self::is_segmented(field) {
            let labels = self.segments(field);
            let n = labels.len();
            let seg_w = CTRL_W / n as f32;
            let x0 = right - CTRL_W;
            let cy = y + (rh - CTRL_H) / 2.0;
            let cur = self.seg_get(field);
            if let Some(cv) = cv {
                cv.fill_round(x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s, th.seg_bg);
            }
            for (i, label) in labels.iter().enumerate() {
                let sx = x0 + seg_w * i as f32;
                if let Some(cv) = cv {
                    let hov = hover_id == Some((Id::F(field), Some(i)));
                    if i == cur {
                        cv.fill_round((sx + 3.0) * s, sy(cy + 3.0), (seg_w - 6.0) * s, (CTRL_H - 6.0) * s, 6.0 * s, th.accent);
                    } else if hov {
                        cv.fill_round((sx + 3.0) * s, sy(cy + 3.0), (seg_w - 6.0) * s, (CTRL_H - 6.0) * s, 6.0 * s, th.hover);
                    }
                    let (color, face) = if i == cur { (th.on_accent, Face::Semibold) } else { (th.sub, Face::Regular) };
                    cv.text(label, sx * s, sy(cy), seg_w * s, CTRL_H * s, 14.0 * s, face, color, Align::Center);
                }
                hits.push(Hit { x: sx * s, y: cy * s, w: seg_w * s, h: CTRL_H * s, id: Id::F(field), seg: Some(i) });
            }
            if let Some(cv) = cv {
                if self.kb_nav && self.focus == Some(Id::F(field)) {
                    ring(cv, &th, x0 * s, sy(cy), CTRL_W * s, CTRL_H * s, 8.0 * s);
                }
            }
        } else {
            // Toggle switch, 40 x 22.
            let (tw, tht) = (40.0f32, 22.0f32);
            let tx = right - tw;
            let ty = y + (rh - tht) / 2.0;
            let on = self.toggle_get(field);
            if let Some(cv) = cv {
                let hov = hover_id.is_some_and(|(id, _)| id == Id::F(field));
                cv.fill_round(tx * s, sy(ty), tw * s, tht * s, tht / 2.0 * s, if on { th.accent } else { th.off_track });
                let kr = if hov { 8.0 } else { 7.0 };
                let kx = if on { tx + tw - 11.0 } else { tx + 11.0 };
                cv.fill_circle(kx * s, sy(ty + tht / 2.0), kr * s, if on { th.on_accent } else { th.knob_off });
                if self.kb_nav && self.focus == Some(Id::F(field)) {
                    ring(cv, &th, tx * s, sy(ty), tw * s, tht * s, tht / 2.0 * s);
                }
            }
            hits.push(Hit { x: tx * s, y: ty * s, w: tw * s, h: tht * s, id: Id::F(field), seg: None });
            // The whole row label area also toggles.
            hits.push(Hit { x: left * s, y: y * s, w: (tx - left - 8.0) * s, h: rh * s, id: Id::F(field), seg: None });
            if field == Field::Macros {
                self.draw_button(cv, hits, s, tx - 12.0 - 72.0, y + (rh - 30.0) / 2.0, 72.0, 30.0, self.strs.edit_macros, Btn::EditMacros, hover_id, scroll);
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
            cv.fill_round(x * s, sy(y), w * s, h * s, 8.0 * s, th.card);
            if hov {
                cv.fill_round(x * s, sy(y), w * s, h * s, 8.0 * s, th.hover);
            }
            cv.stroke_round(x * s, sy(y), w * s, h * s, 8.0 * s, 1.0, th.field);
            cv.text(label, x * s, sy(y), w * s, h * s, 13.0 * s, Face::Regular, th.text, Align::Center);
            if self.kb_nav && self.focus == Some(Id::B(id)) {
                ring(cv, &th, x * s, sy(y), w * s, h * s, 8.0 * s);
            }
        }
        hits.push(Hit { x: x * s, y: y * s, w: w * s, h: h * s, id: Id::B(id), seg: None });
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

pub(crate) unsafe fn apply_frame_theme(hwnd: HWND, th: &Theme) {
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
