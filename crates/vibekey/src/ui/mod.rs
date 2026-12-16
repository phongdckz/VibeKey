//! The settings window: a status header, four tabs and one aligned control
//! column. Light and dark, per-monitor DPI.
//!
//! Controls are drawn by hand with GDI+ (toggle switches, segmented choices,
//! dropdown fields, rounded cards) without any UI framework. Dropdowns open a
//! native popup menu. Keyboard use is supported: Tab / Shift+Tab move focus,
//! Space or Enter activate, Left / Right change a choice or a tab, Esc closes.
//!
//! Modules:
//! - `theme`: colours, dark-mode detection, interface strings, frame theme.
//! - `model`: what the controls are and what they change (no drawing).
//! - `paint`: layout and painting, one code path for measuring and drawing.
//! - `window`: the Win32 window, its message loop and the popup menu.

mod model;
mod paint;
mod theme;
mod window;

pub use window::{show, show_general};
pub(crate) use theme::{Theme, apply_frame_theme, strings_for, system_is_dark};

use crate::config::Settings;
use crate::gfx::Gfx;
use crate::i18n::Strings;
use crate::util::wide;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_APP;

/// Posted to open a dropdown after the click handler has returned.
const WM_OPEN_MENU: u32 = WM_APP + 20;
/// Posted by the About tab button; handled after the click handler has returned,
/// because the confirm box runs its own message loop.
const WM_UPDATE_ACTION: u32 = WM_APP + 21;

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
/// The Updates row under them is taller: label, a status line and a button.
const ABOUT_UPDATE_H: f32 = 64.0;
/// Height of the About card, and of the copyright line under it.
const ABOUT_CARD_H: f32 = ABOUT_HERO_H + ABOUT_ROW_H * ABOUT_ROWS as f32 + ABOUT_UPDATE_H;
const ABOUT_FOOT_H: f32 = 14.0 + 18.0;
/// Shown in the About tab. Version, author and license come from `Cargo.toml`.
const COPYRIGHT_YEAR: &str = "2026";
const CONTRIBUTOR: &str = "Claude (Anthropic)";

// ---------------------------------------------------------------------------
// Model types

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Field {
    Method,
    ToneStyle,
    FreeMarking,
    SpellCheck,
    AutoRestore,
    Macros,
    Hotkey,
    AppMode,
    Autostart,
    Language,
    UpdateCheck,
    Trace,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Btn {
    EditMacros,
    OpenFolder,
    /// About tab: check now, or install the update that was found.
    Update,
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

impl Hit {
    /// A hit rectangle given in logical units, stored in device pixels.
    fn scaled(s: f32, x: f32, y: f32, w: f32, h: f32, id: Id, seg: Option<usize>) -> Hit {
        Hit { x: x * s, y: y * s, w: w * s, h: h * s, id, seg }
    }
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
    /// `UpdateState::tag` and the check cooldown last drawn, to repaint when either changes.
    update_tag: (u32, bool),
}
