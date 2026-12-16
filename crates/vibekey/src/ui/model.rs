//! What the controls are and what they change. No drawing happens here.

use super::{Btn, Field, Id, Ui, WM_OPEN_MENU, WM_UPDATE_ACTION, strings_for, wide};
use super::{TABS, TAB_GENERAL};
use crate::app::app;
use crate::autostart;
use crate::config::{Hotkey, Language};
use crate::hook;
use crate::trace;
use vibekey_engine::{InputMethod, ToneStyle};
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

impl Ui {
    pub(super) fn segments(&self, f: Field) -> Vec<&'static str> {
        let t = self.strs;
        match f {
            Field::Method => vec![t.method_telex, t.method_simple, t.method_vni],
            Field::ToneStyle => vec!["hòa", "hoà"],
            Field::Hotkey => vec!["Ctrl+Shift", "Alt+Z", "Ctrl+Space", t.hotkey_none],
            Field::Language => vec![t.lang_auto, "Tiếng Việt", "English"],
            _ => vec![],
        }
    }

    pub(super) fn seg_get(&self, f: Field) -> usize {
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

    /// Text of the current value of a choice field.
    pub(super) fn seg_label(&self, f: Field) -> &'static str {
        self.segments(f)[self.seg_get(f)]
    }

    pub(super) fn seg_set(&mut self, f: Field, i: usize) {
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

    pub(super) fn toggle_get(&self, f: Field) -> bool {
        match f {
            Field::FreeMarking => self.s.engine.free_marking,
            Field::SpellCheck => self.s.engine.spell_check,
            Field::AutoRestore => self.s.engine.auto_restore,
            Field::Macros => self.s.engine.macros_enabled,
            Field::AppMode => self.s.remember_app_mode,
            Field::Autostart => self.autostart,
            Field::UpdateCheck => self.s.check_updates,
            // A log that stopped at its size limit shows as off; one click starts a fresh log.
            Field::Trace => self.s.trace && !trace::capped(),
            _ => false,
        }
    }

    pub(super) fn toggle_flip(&mut self, f: Field) {
        match f {
            Field::FreeMarking => self.s.engine.free_marking ^= true,
            Field::SpellCheck => self.s.engine.spell_check ^= true,
            Field::AutoRestore => self.s.engine.auto_restore ^= true,
            Field::Macros => self.s.engine.macros_enabled ^= true,
            Field::AppMode => self.s.remember_app_mode ^= true,
            Field::UpdateCheck => {
                self.s.check_updates ^= true;
                self.s.update_prompted = true;
            }
            Field::Trace => {
                if trace::capped() {
                    // Clear the limit; the commit that follows starts a fresh log.
                    trace::stop();
                    self.s.trace = true;
                } else {
                    self.s.trace ^= true;
                }
            }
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
    pub(super) fn is_dropdown(f: Field) -> bool {
        matches!(f, Field::Method | Field::Hotkey | Field::Language)
    }

    /// Fields shown as a two-way segmented control.
    pub(super) fn is_segmented(f: Field) -> bool {
        matches!(f, Field::ToneStyle)
    }

    /// Fields with a list of values (dropdown or segmented).
    pub(super) fn is_choice(f: Field) -> bool {
        Self::is_dropdown(f) || Self::is_segmented(f)
    }

    pub(super) fn tab_labels(&self) -> [&'static str; TABS] {
        [self.strs.sec_typing, self.strs.tab_shortcuts, self.strs.sec_general, self.strs.tab_about]
    }

    /// Rows of one tab: field, label, hint.
    pub(super) fn rows_for(&self, tab: usize) -> Vec<(Field, &'static str, &'static str)> {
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
                (Field::AppMode, t.remember_app_mode, t.remember_app_mode_hint),
                (Field::Autostart, t.start_with_windows, t.start_with_windows_hint),
                (Field::Language, t.language, ""),
                (Field::UpdateCheck, t.update_check, t.update_check_hint),
                (Field::Trace, t.trace, t.trace_hint),
            ],
            _ => vec![],
        }
    }

    pub(super) fn commit(&mut self) {
        // The program may have set `update_prompted` since this window opened; never undo that.
        self.s.update_prompted |= app().settings().update_prompted;
        app().commit(self.s.clone());
        unsafe {
            PostMessageW(crate::shell::window(), crate::shell::WM_REFRESH, 0, 0);
        }
    }

    pub(super) fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.hwnd).max(96) as f32 / 96.0 }
    }

    pub(super) fn set_tab(&mut self, i: usize) {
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

    pub(super) fn activate(&mut self, id: Id, seg: Option<usize>) {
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
            Id::B(Btn::Update) => unsafe {
                PostMessageW(self.hwnd, WM_UPDATE_ACTION, 0, 0);
            },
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

    pub(super) fn hit_test(&self, px: i32, py: i32) -> Option<usize> {
        let (px, py) = (px as f32, py as f32 + self.scroll);
        // Later hits are drawn on top (buttons over the row label area).
        self.hits
            .iter()
            .enumerate()
            .rev()
            .find(|(_, h)| px >= h.x && px < h.x + h.w && py >= h.y && py < h.y + h.h)
            .map(|(i, _)| i)
    }

    /// True when `id` has the keyboard focus ring (mouse use hides it).
    pub(super) fn focused(&self, id: Id) -> bool {
        self.kb_nav && self.focus == Some(id)
    }

    pub(super) fn focus_order(&self) -> Vec<Id> {
        let mut v: Vec<Id> = Vec::new();
        for h in &self.hits {
            if !v.contains(&h.id) {
                v.push(h.id);
            }
        }
        v
    }
}
