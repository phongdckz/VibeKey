//! Colours, dark-mode detection, interface strings and the window frame theme.

use super::wide;
use crate::config::Settings;
use crate::gfx::*;
use crate::i18n::{self, Strings};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::System::Registry::*;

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
