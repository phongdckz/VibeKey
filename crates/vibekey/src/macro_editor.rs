//! The macro editor: a window to add, change and delete abbreviations, in
//! place of opening `macros.txt` in a text editor.
//!
//! It uses native controls (a list view and two edit boxes) so text input,
//! clipboard, IME and keyboard use come from Windows, and follows the system
//! light or dark mode like the settings window. Changes stay in memory until
//! Save; the list is a virtual list view that reads rows straight from the
//! [`MacroFile`], so thousands of macros cost nothing.
//!
//! Keys: Tab moves between controls, Enter in a text box adds or updates,
//! Delete removes the selected macro, Ctrl+S saves, Esc closes.
//!
//! State sits in `Cell` and `RefCell` fields and is only borrowed in short
//! steps, never across a call into Windows, because Windows calls back into
//! the window procedure from inside those calls.

use crate::app::app;
use crate::config::{MAX_FILE_BYTES, write_atomic};
use crate::i18n::{MacroStrings, Strings};
use crate::macro_file::{MacroFile, Saved, UpsertError};
use crate::ui::{self, Theme};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::SystemTime;
use vibekey_engine::{EntryError, MAX_ENTRIES, MAX_KEY_CHARS, MAX_TEXT_CHARS};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static WINDOW: AtomicIsize = AtomicIsize::new(0);

const CLASS: &str = "VibeKeyMacros";
const STYLE: u32 = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;

// Static control styles (not in windows-sys).
const SS_LEFT: u32 = 0;
const SS_NOPREFIX: u32 = 0x80;
const SS_ENDELLIPSIS: u32 = 0x4000;

const ID_LIST: usize = 101;
const ID_KEY: usize = 102;
const ID_TEXT: usize = 103;
const ID_ADD: usize = 104;
const ID_DELETE: usize = 105;
const ID_SAVE: usize = 106;
const ID_CLOSE: usize = 107;

// Logical sizes (96 dpi).
const CLIENT_W: f32 = 600.0;
const CLIENT_H: f32 = 480.0;
const MIN_W: f32 = 480.0;
const MIN_H: f32 = 360.0;
const MARGIN: f32 = 16.0;
const GAP: f32 = 8.0;
const KEY_W: f32 = 150.0;
const ADD_W: f32 = 110.0;
const BTN_W: f32 = 96.0;
const BTN_H: f32 = 32.0;
const EDIT_H: f32 = 28.0;
const LABEL_H: f32 = 18.0;
const STATUS_H: f32 = 20.0;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 0xAARRGGBB to a GDI COLORREF (0x00BBGGRR).
fn colorref(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

#[derive(Clone, Copy)]
struct Controls {
    list: HWND,
    key: HWND,
    text: HWND,
    add: HWND,
    delete: HWND,
    save: HWND,
    close: HWND,
    label_key: HWND,
    label_text: HWND,
    status: HWND,
}

impl Controls {
    fn none() -> Controls {
        let n = null_mut();
        Controls { list: n, key: n, text: n, add: n, delete: n, save: n, close: n, label_key: n, label_text: n, status: n }
    }

    fn all(&self) -> [HWND; 10] {
        [
            self.list,
            self.key,
            self.text,
            self.add,
            self.delete,
            self.save,
            self.close,
            self.label_key,
            self.label_text,
            self.status,
        ]
    }
}

struct Editor {
    hwnd: Cell<HWND>,
    strs: &'static Strings,
    theme: Cell<Theme>,
    c: Cell<Controls>,
    file: RefCell<MacroFile>,
    /// Modified time of `macros.txt` when it was read or last written.
    stamp: Cell<Option<SystemTime>>,
    dirty: Cell<bool>,
    /// A message for the status line and whether it is an error.
    msg: RefCell<Option<(String, bool)>>,
    /// Set while the program fills the edit boxes or the selection itself.
    quiet: Cell<bool>,
    /// The Add button currently reads "Update".
    is_update: Cell<bool>,
    font: Cell<HFONT>,
    bg_brush: Cell<HBRUSH>,
    edit_brush: Cell<HBRUSH>,
    /// The control that had the focus when the window was deactivated.
    last_focus: Cell<HWND>,
}

fn macros_modified() -> Option<SystemTime> {
    std::fs::metadata(&app().paths.macros).and_then(|m| m.modified()).ok()
}

fn window_title(strs: &Strings, dirty: bool) -> String {
    format!("VibeKey - {}{}", strs.mac.title, if dirty { " *" } else { "" })
}

/// Close the editor before the program restarts, through the editor's own
/// close path, so unsaved changes are offered for saving. Returns false when
/// the user cancelled (the editor stays open and the restart must not happen).
pub fn close_for_restart() -> bool {
    unsafe {
        let w = WINDOW.load(Ordering::Relaxed) as HWND;
        if w.is_null() {
            return true;
        }
        SetForegroundWindow(w);
        // WM_CLOSE asks "save changes?" when dirty and destroys the window unless cancelled.
        SendMessageW(w, WM_CLOSE, 0, 0);
        WINDOW.load(Ordering::Relaxed) == 0
    }
}

/// Open the editor, or bring it to the front if it is already open.
pub fn show() {
    unsafe {
        let existing = WINDOW.load(Ordering::Relaxed) as HWND;
        if !existing.is_null() {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
            return;
        }
        let strs = ui::strings_for(&app().settings());
        let text = match app().paths.read_macros_for_edit() {
            Ok(t) => t,
            Err(e) => {
                let body = format!("{}\n\n{}\n{e}", strs.mac.err_open, app().paths.macros.display());
                MessageBoxW(null_mut(), wide(&body).as_ptr(), wide(&window_title(strs, false)).as_ptr(), MB_OK | MB_ICONERROR);
                return;
            }
        };

        let icc = INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES };
        InitCommonControlsEx(&icc);

        let hinst = GetModuleHandleW(null());
        let class = wide(CLASS);
        // MAKEINTRESOURCE(1): the application icon from vibekey.rc, not a pointer.
        #[allow(clippy::manual_dangling_ptr)]
        let icon = LoadIconW(hinst, 1 as *const u16);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
            hIconSm: icon,
        };
        RegisterClassExW(&wc);

        let ed = Box::new(Editor {
            hwnd: Cell::new(null_mut()),
            strs,
            theme: Cell::new(Theme::new(ui::system_is_dark())),
            c: Cell::new(Controls::none()),
            file: RefCell::new(MacroFile::parse(&text)),
            stamp: Cell::new(macros_modified()),
            dirty: Cell::new(false),
            msg: RefCell::new(None),
            quiet: Cell::new(false),
            is_update: Cell::new(false),
            font: Cell::new(null_mut()),
            bg_brush: Cell::new(null_mut()),
            edit_brush: Cell::new(null_mut()),
            last_focus: Cell::new(null_mut()),
        });
        let title = wide(&window_title(strs, false));
        let ptr = Box::into_raw(ed);
        let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), STYLE, CW_USEDEFAULT, CW_USEDEFAULT, 400, 400, null_mut(), null_mut(), hinst, ptr as *const _);
        if hwnd.is_null() {
            drop(Box::from_raw(ptr));
            return;
        }
        WINDOW.store(hwnd as isize, Ordering::Relaxed);
        fit_window(&*ptr, true);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

/// Called by the main message loop before a message is dispatched. Gives the
/// editor dialog-style keys (Tab, Enter, Esc, Ctrl+S) and returns true when
/// it handled the message.
pub fn pre_translate(msg: &MSG) -> bool {
    let w = WINDOW.load(Ordering::Relaxed) as HWND;
    if w.is_null() {
        return false;
    }
    unsafe {
        if msg.hwnd != w && IsChild(w, msg.hwnd) == 0 {
            return false;
        }
        if msg.message == WM_KEYDOWN {
            let vk = msg.wParam as u16;
            let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
            if vk == VK_ESCAPE {
                PostMessageW(w, WM_CLOSE, 0, 0);
                return true;
            }
            if ctrl && vk == b'S' as u16 {
                SendMessageW(w, WM_COMMAND, ID_SAVE, 0);
                return true;
            }
            // Enter in either edit box adds or updates (the box the key goes to).
            if vk == VK_RETURN && (msg.hwnd == GetDlgItem(w, ID_KEY as i32) || msg.hwnd == GetDlgItem(w, ID_TEXT as i32)) {
                SendMessageW(w, WM_COMMAND, ID_ADD, 0);
                return true;
            }
        }
        IsDialogMessageW(w, msg) != 0
    }
}

// ---------------------------------------------------------------------------
// Window plumbing

unsafe fn ed_of<'a>(hwnd: HWND) -> Option<&'a Editor> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Editor;
    if p.is_null() { None } else { Some(unsafe { &*p }) }
}

unsafe fn scale_of(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd).max(96) as f32 / 96.0 }
}

unsafe fn make_font(dpi: u32) -> HFONT {
    // 9 pt at the window's DPI.
    let height = -(((9 * dpi) as i32 + 36) / 72);
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            FW_NORMAL as _,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            OUT_DEFAULT_PRECIS as _,
            CLIP_DEFAULT_PRECIS as _,
            CLEARTYPE_QUALITY as _,
            (DEFAULT_PITCH | FF_DONTCARE) as _,
            wide("Segoe UI").as_ptr(),
        )
    }
}

unsafe fn apply_font(ed: &Editor) {
    unsafe {
        let font = make_font(GetDpiForWindow(ed.hwnd.get()).max(96));
        for h in ed.c.get().all() {
            SendMessageW(h, WM_SETFONT, font as usize, 1);
        }
        let old = ed.font.replace(font);
        if !old.is_null() {
            DeleteObject(old);
        }
    }
}

unsafe fn child(class: &str, text: &str, ex: u32, style: u32, id: usize, parent: HWND, hinst: HINSTANCE) -> HWND {
    unsafe {
        CreateWindowExW(ex, wide(class).as_ptr(), wide(text).as_ptr(), WS_CHILD | WS_VISIBLE | style, 0, 0, 0, 0, parent, id as HMENU, hinst, null())
    }
}

unsafe fn create_controls(ed: &Editor, hwnd: HWND) {
    unsafe {
        let hinst = GetModuleHandleW(null());
        let m = &ed.strs.mac;
        let tab = WS_TABSTOP;
        let list = child("SysListView32", "", WS_EX_CLIENTEDGE, tab | (LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOCOLUMNHEADER | LVS_OWNERDATA), ID_LIST, hwnd, hinst);
        let label_key = child("STATIC", m.abbreviation, 0, SS_LEFT | SS_NOPREFIX, 0, hwnd, hinst);
        let label_text = child("STATIC", m.expands_to, 0, SS_LEFT | SS_NOPREFIX, 0, hwnd, hinst);
        let key = child("EDIT", "", WS_EX_CLIENTEDGE, tab | ES_AUTOHSCROLL as u32, ID_KEY, hwnd, hinst);
        let text = child("EDIT", "", WS_EX_CLIENTEDGE, tab | ES_AUTOHSCROLL as u32, ID_TEXT, hwnd, hinst);
        let add = child("BUTTON", m.add, 0, tab | BS_PUSHBUTTON as u32, ID_ADD, hwnd, hinst);
        let status = child("STATIC", "", 0, SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS, 0, hwnd, hinst);
        let delete = child("BUTTON", m.delete, 0, tab | BS_PUSHBUTTON as u32, ID_DELETE, hwnd, hinst);
        let save = child("BUTTON", m.save, 0, tab | BS_PUSHBUTTON as u32, ID_SAVE, hwnd, hinst);
        let close = child("BUTTON", m.close, 0, tab | BS_PUSHBUTTON as u32, ID_CLOSE, hwnd, hinst);
        ed.c.set(Controls { list, key, text, add, delete, save, close, label_key, label_text, status });

        SendMessageW(key, EM_SETLIMITTEXT, MAX_KEY_CHARS, 0);
        SendMessageW(text, EM_SETLIMITTEXT, MAX_TEXT_CHARS, 0);
        EnableWindow(delete, 0);

        SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP) as isize);
        for i in 0..2 {
            let mut col: LVCOLUMNW = std::mem::zeroed();
            col.mask = LVCF_WIDTH;
            col.cx = 100;
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &col as *const LVCOLUMNW as isize);
        }
        refresh_list(ed);
    }
}

/// Place the controls for a client area of `cw` x `ch` pixels.
unsafe fn layout(ed: &Editor, cw: i32, ch: i32, s: f32) {
    let u = |v: f32| (v * s).round() as i32;
    let c = ed.c.get();
    let mv = |h: HWND, x: i32, y: i32, w: i32, hh: i32| unsafe {
        MoveWindow(h, x, y, w.max(0), hh.max(0), 1);
    };
    let (m, gap) = (u(MARGIN), u(GAP));
    let inner = cw - 2 * m;

    // From the bottom up: buttons, status line, edit row, labels; the list takes the rest.
    let by = ch - m - u(BTN_H);
    mv(c.delete, m, by, u(BTN_W), u(BTN_H));
    mv(c.close, cw - m - u(BTN_W), by, u(BTN_W), u(BTN_H));
    mv(c.save, cw - m - 2 * u(BTN_W) - gap, by, u(BTN_W), u(BTN_H));

    let sy = by - u(10.0) - u(STATUS_H);
    mv(c.status, m, sy, inner, u(STATUS_H));

    let ey = sy - u(6.0) - u(EDIT_H);
    let text_x = m + u(KEY_W) + gap;
    mv(c.key, m, ey, u(KEY_W), u(EDIT_H));
    mv(c.add, cw - m - u(ADD_W), ey, u(ADD_W), u(EDIT_H));
    mv(c.text, text_x, ey, cw - m - u(ADD_W) - gap - text_x, u(EDIT_H));

    let ly = ey - u(2.0) - u(LABEL_H);
    mv(c.label_key, m, ly, u(KEY_W), u(LABEL_H));
    mv(c.label_text, text_x, ly, inner - u(KEY_W) - gap, u(LABEL_H));

    mv(c.list, m, m, inner, ly - gap - m);
    unsafe {
        SendMessageW(c.list, LVM_SETCOLUMNWIDTH, 0, u(KEY_W) as isize);
        SendMessageW(c.list, LVM_SETCOLUMNWIDTH, 1, LVSCW_AUTOSIZE_USEHEADER as isize);
    }
}

/// Size to the default client area at the window's DPI and centre on screen.
unsafe fn fit_window(ed: &Editor, center: bool) {
    unsafe {
        let hwnd = ed.hwnd.get();
        let dpi = GetDpiForWindow(hwnd).max(96);
        let s = dpi as f32 / 96.0;
        let mut work: RECT = std::mem::zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as *mut _, 0);
        let mut r = RECT { left: 0, top: 0, right: (CLIENT_W * s) as i32, bottom: (CLIENT_H * s) as i32 };
        AdjustWindowRectExForDpi(&mut r, STYLE, 0, 0, dpi);
        let w = (r.right - r.left).min(work.right - work.left);
        let h = (r.bottom - r.top).min(work.bottom - work.top);
        if center {
            let x = work.left + ((work.right - work.left) - w) / 2;
            let y = work.top + ((work.bottom - work.top) - h) / 2;
            SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        } else {
            SetWindowPos(hwnd, null_mut(), 0, 0, w, h, SWP_NOZORDER | SWP_NOMOVE | SWP_NOACTIVATE);
        }
    }
}

/// Colours for the window, the native controls and the title bar.
unsafe fn apply_theme(ed: &Editor) {
    unsafe {
        let th = ed.theme.get();
        let c = ed.c.get();
        let hwnd = ed.hwnd.get();
        ui::apply_frame_theme(hwnd, &th);

        let dark_explorer = wide("DarkMode_Explorer");
        let dark_edit = wide("DarkMode_CFD");
        let explorer = wide("Explorer");
        let pick = |dark: &Vec<u16>, light: *const u16| if th.dark { dark.as_ptr() } else { light };
        SetWindowTheme(c.list, pick(&dark_explorer, explorer.as_ptr()), null());
        for b in [c.add, c.delete, c.save, c.close] {
            SetWindowTheme(b, pick(&dark_explorer, null()), null());
        }
        for e in [c.key, c.text] {
            SetWindowTheme(e, pick(&dark_edit, null()), null());
        }
        SendMessageW(c.list, LVM_SETBKCOLOR, 0, colorref(th.card) as isize);
        SendMessageW(c.list, LVM_SETTEXTBKCOLOR, 0, colorref(th.card) as isize);
        SendMessageW(c.list, LVM_SETTEXTCOLOR, 0, colorref(th.text) as isize);

        let old_bg = ed.bg_brush.replace(CreateSolidBrush(colorref(th.bg)));
        let old_edit = ed.edit_brush.replace(CreateSolidBrush(colorref(th.card)));
        for old in [old_bg, old_edit] {
            if !old.is_null() {
                DeleteObject(old);
            }
        }
        InvalidateRect(hwnd, null(), 1);
    }
}

// ---------------------------------------------------------------------------
// Reading and writing what the user sees

unsafe fn get_text(h: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(h);
        if n <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..got.max(0) as usize])
    }
}

/// Put text in an edit box without the change being taken as the user's.
unsafe fn set_fields(ed: &Editor, key: &str, text: &str) {
    unsafe {
        let c = ed.c.get();
        let was = ed.quiet.replace(true);
        SetWindowTextW(c.key, wide(key).as_ptr());
        SetWindowTextW(c.text, wide(text).as_ptr());
        ed.quiet.set(was);
        update_add_label(ed);
    }
}

/// The Add button reads "Update" while the key box holds an existing key.
unsafe fn update_add_label(ed: &Editor) {
    unsafe {
        let c = ed.c.get();
        let exists = ed.file.borrow().find(get_text(c.key).trim()).is_some();
        if exists != ed.is_update.replace(exists) || get_text(c.add).is_empty() {
            let m = &ed.strs.mac;
            SetWindowTextW(c.add, wide(if exists { m.update } else { m.add }).as_ptr());
        }
    }
}

unsafe fn refresh_status(ed: &Editor) {
    unsafe {
        let m = &ed.strs.mac;
        let text = match &*ed.msg.borrow() {
            Some((t, _)) => t.clone(),
            None => {
                let mut t = m.count.replace("{}", &ed.file.borrow().len().to_string());
                if ed.dirty.get() {
                    t.push_str(" - ");
                    t.push_str(m.unsaved);
                }
                t
            }
        };
        SetWindowTextW(ed.c.get().status, wide(&text).as_ptr());
    }
}

unsafe fn set_msg(ed: &Editor, msg: Option<(String, bool)>) {
    unsafe {
        if msg.is_none() && ed.msg.borrow().is_none() {
            return;
        }
        *ed.msg.borrow_mut() = msg;
        refresh_status(ed);
    }
}

unsafe fn set_dirty(ed: &Editor, dirty: bool) {
    unsafe {
        let changed = ed.dirty.replace(dirty) != dirty;
        if changed {
            SetWindowTextW(ed.hwnd.get(), wide(&window_title(ed.strs, dirty)).as_ptr());
        }
        refresh_status(ed);
    }
}

unsafe fn refresh_list(ed: &Editor) {
    unsafe {
        let list = ed.c.get().list;
        let n = ed.file.borrow().len();
        SendMessageW(list, LVM_SETITEMCOUNT, n, LVSICF_NOSCROLL as isize);
        InvalidateRect(list, null(), 0);
    }
}

unsafe fn selected(ed: &Editor) -> Option<usize> {
    unsafe {
        let r = SendMessageW(ed.c.get().list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
        (r >= 0).then_some(r as usize)
    }
}

/// Select one row (or none) and scroll it into view, without loading it
/// into the edit boxes.
unsafe fn select_row(ed: &Editor, row: Option<usize>) {
    unsafe {
        let c = ed.c.get();
        let was = ed.quiet.replace(true);
        let mut item: LVITEMW = std::mem::zeroed();
        item.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
        SendMessageW(c.list, LVM_SETITEMSTATE, usize::MAX, &item as *const LVITEMW as isize);
        if let Some(i) = row {
            item.state = LVIS_SELECTED | LVIS_FOCUSED;
            SendMessageW(c.list, LVM_SETITEMSTATE, i, &item as *const LVITEMW as isize);
            SendMessageW(c.list, LVM_ENSUREVISIBLE, i, 0);
        }
        ed.quiet.set(was);
        EnableWindow(c.delete, row.is_some() as i32);
    }
}

fn error_text(m: &MacroStrings, e: UpsertError) -> String {
    match e {
        UpsertError::Invalid(EntryError::EmptyKey) => m.err_key_empty.to_string(),
        UpsertError::Invalid(EntryError::KeyTooLong) => m.err_key_long.replace("{}", &MAX_KEY_CHARS.to_string()),
        UpsertError::Invalid(EntryError::KeyInvalidChar) => m.err_key_chars.to_string(),
        UpsertError::Invalid(EntryError::KeyStartsWithMark) => m.err_key_mark.to_string(),
        UpsertError::Invalid(EntryError::EmptyText) => m.err_text_empty.to_string(),
        UpsertError::Invalid(EntryError::TextTooLong) => m.err_text_long.replace("{}", &MAX_TEXT_CHARS.to_string()),
        UpsertError::Invalid(EntryError::TextHasControl) => m.err_text_chars.to_string(),
        UpsertError::Full => m.err_full.replace("{}", &MAX_ENTRIES.to_string()),
    }
}

unsafe fn focus_and_select_all(h: HWND) {
    unsafe {
        SetFocus(h);
        SendMessageW(h, EM_SETSEL, 0, -1);
    }
}

// ---------------------------------------------------------------------------
// Commands

/// Add the macro in the edit boxes, or change the one with the same key.
unsafe fn add_or_update(ed: &Editor) {
    unsafe {
        let c = ed.c.get();
        let (key, text) = (get_text(c.key), get_text(c.text));
        let result = ed.file.borrow_mut().upsert(&key, &text);
        match result {
            Ok(saved) => {
                let row = match saved {
                    Saved::Added(i) | Saved::Updated(i) => i,
                };
                refresh_list(ed);
                select_row(ed, Some(row));
                set_fields(ed, "", "");
                *ed.msg.borrow_mut() = None;
                set_dirty(ed, true);
                SetFocus(c.key);
            }
            Err(e) => {
                set_msg(ed, Some((error_text(&ed.strs.mac, e), true)));
                match e {
                    UpsertError::Invalid(EntryError::EmptyText | EntryError::TextTooLong | EntryError::TextHasControl) => {
                        focus_and_select_all(c.text)
                    }
                    UpsertError::Full => {}
                    UpsertError::Invalid(_) => focus_and_select_all(c.key),
                }
            }
        }
    }
}

unsafe fn delete_selected(ed: &Editor) {
    unsafe {
        let Some(i) = selected(ed) else { return };
        ed.file.borrow_mut().remove(i);
        let left = ed.file.borrow().len();
        refresh_list(ed);
        select_row(ed, (left > 0).then(|| i.min(left - 1)));
        set_fields(ed, "", "");
        *ed.msg.borrow_mut() = None;
        set_dirty(ed, true);
        if left == 0 {
            SetFocus(ed.c.get().key);
        }
    }
}

/// Write the file. Returns false when nothing was written.
unsafe fn save(ed: &Editor) -> bool {
    unsafe {
        let m = &ed.strs.mac;
        let hwnd = ed.hwnd.get();
        let text = ed.file.borrow().to_text();
        // The program refuses a larger file on the next load, which would
        // switch every macro off.
        if text.len() as u64 > MAX_FILE_BYTES {
            set_msg(ed, Some((m.err_too_big.to_string(), true)));
            return false;
        }
        let path = &app().paths.macros;
        if macros_modified() != ed.stamp.get() {
            let answer = MessageBoxW(hwnd, wide(m.ask_overwrite).as_ptr(), wide(&window_title(ed.strs, true)).as_ptr(), MB_YESNO | MB_ICONWARNING);
            if answer != IDYES {
                return false;
            }
        }
        if write_atomic(path, &text).is_err() {
            set_msg(ed, Some((m.err_save.to_string(), true)));
            return false;
        }
        ed.stamp.set(macros_modified());
        set_dirty(ed, false);
        set_msg(ed, Some((m.saved.to_string(), false)));
        // Apply now instead of at the next timer tick.
        app().refresh_macros_if_changed();
        true
    }
}

unsafe fn on_command(ed: &Editor, id: usize, code: u32) {
    unsafe {
        match id {
            ID_ADD if code == BN_CLICKED => add_or_update(ed),
            ID_DELETE if code == BN_CLICKED => delete_selected(ed),
            ID_SAVE if code == BN_CLICKED => {
                save(ed);
            }
            ID_CLOSE if code == BN_CLICKED => {
                PostMessageW(ed.hwnd.get(), WM_CLOSE, 0, 0);
            }
            ID_KEY | ID_TEXT if code == EN_CHANGE && !ed.quiet.get() => {
                set_msg(ed, None);
                if id == ID_KEY {
                    update_add_label(ed);
                }
            }
            _ => {}
        }
    }
}

unsafe fn on_notify(ed: &Editor, lp: LPARAM) {
    unsafe {
        let hdr = &*(lp as *const NMHDR);
        if hdr.idFrom != ID_LIST {
            return;
        }
        match hdr.code {
            LVN_GETDISPINFOW => {
                let info = &mut *(lp as *mut NMLVDISPINFOW);
                if info.item.mask & LVIF_TEXT == 0 || info.item.iItem < 0 || info.item.pszText.is_null() || info.item.cchTextMax <= 0 {
                    return;
                }
                let file = ed.file.borrow();
                let Some((key, text)) = file.entry(info.item.iItem as usize) else { return };
                let value = if info.item.iSubItem == 0 { key } else { text };
                let out = std::slice::from_raw_parts_mut(info.item.pszText, info.item.cchTextMax as usize);
                let mut n = 0;
                for unit in value.encode_utf16().take(out.len() - 1) {
                    out[n] = unit;
                    n += 1;
                }
                out[n] = 0;
            }
            LVN_ITEMCHANGED => {
                let nm = &*(lp as *const NMLISTVIEW);
                let changed = nm.uChanged & LVIF_STATE != 0 && (nm.uNewState ^ nm.uOldState) & LVIS_SELECTED != 0;
                if !changed || ed.quiet.get() {
                    return;
                }
                let row = selected(ed);
                EnableWindow(ed.c.get().delete, row.is_some() as i32);
                if let Some(i) = row {
                    let entry = ed.file.borrow().entry(i).map(|(k, t)| (k.to_string(), t.to_string()));
                    if let Some((k, t)) = entry {
                        set_fields(ed, &k, &t);
                        set_msg(ed, None);
                    }
                }
            }
            LVN_KEYDOWN => {
                let nm = &*(lp as *const NMLVKEYDOWN);
                let vk = nm.wVKey;
                if vk == VK_DELETE {
                    delete_selected(ed);
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let cs = &*(lp as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            if let Some(ed) = ed_of(hwnd) {
                ed.hwnd.set(hwnd);
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let Some(ed) = ed_of(hwnd) else {
            return DefWindowProcW(hwnd, msg, wp, lp);
        };
        match msg {
            WM_CREATE => {
                create_controls(ed, hwnd);
                apply_font(ed);
                apply_theme(ed);
                update_add_label(ed);
                refresh_status(ed);
                0
            }
            WM_ERASEBKGND => {
                let mut r: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut r);
                FillRect(wp as HDC, &r, ed.bg_brush.get());
                1
            }
            WM_SIZE => {
                if wp as u32 != SIZE_MINIMIZED {
                    layout(ed, (lp & 0xFFFF) as i32, ((lp >> 16) & 0xFFFF) as i32, scale_of(hwnd));
                }
                0
            }
            WM_GETMINMAXINFO => {
                let s = scale_of(hwnd);
                let dpi = GetDpiForWindow(hwnd).max(96);
                let mut r = RECT { left: 0, top: 0, right: (MIN_W * s) as i32, bottom: (MIN_H * s) as i32 };
                AdjustWindowRectExForDpi(&mut r, STYLE, 0, 0, dpi);
                let mmi = &mut *(lp as *mut MINMAXINFO);
                mmi.ptMinTrackSize = POINT { x: r.right - r.left, y: r.bottom - r.top };
                0
            }
            WM_CTLCOLOREDIT => {
                let th = ed.theme.get();
                SetTextColor(wp as HDC, colorref(th.text));
                SetBkColor(wp as HDC, colorref(th.card));
                ed.edit_brush.get() as LRESULT
            }
            WM_CTLCOLORSTATIC => {
                let th = ed.theme.get();
                let is_error = lp as HWND == ed.c.get().status && ed.msg.borrow().as_ref().is_some_and(|m| m.1);
                let color = if is_error {
                    if th.dark { 0xFF6B6B } else { 0xC42B1C }
                } else {
                    th.sub
                };
                SetTextColor(wp as HDC, colorref(color));
                SetBkColor(wp as HDC, colorref(th.bg));
                ed.bg_brush.get() as LRESULT
            }
            WM_COMMAND => {
                on_command(ed, wp & 0xFFFF, ((wp >> 16) & 0xFFFF) as u32);
                0
            }
            WM_NOTIFY => {
                on_notify(ed, lp);
                0
            }
            WM_ACTIVATE => {
                let c = ed.c.get();
                if (wp & 0xFFFF) as u32 == WA_INACTIVE {
                    ed.last_focus.set(GetFocus());
                } else {
                    let back = ed.last_focus.get();
                    SetFocus(if back.is_null() { c.key } else { back });
                }
                0
            }
            WM_SETTINGCHANGE => {
                let dark = ui::system_is_dark();
                if dark != ed.theme.get().dark {
                    ed.theme.set(Theme::new(dark));
                    apply_theme(ed);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_DPICHANGED => {
                let r = &*(lp as *const RECT);
                SetWindowPos(hwnd, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                apply_font(ed);
                0
            }
            WM_CLOSE => {
                if ed.dirty.get() {
                    let m = &ed.strs.mac;
                    match MessageBoxW(hwnd, wide(m.ask_save).as_ptr(), wide(&window_title(ed.strs, true)).as_ptr(), MB_YESNOCANCEL | MB_ICONQUESTION) {
                        IDYES => {
                            if !save(ed) {
                                return 0;
                            }
                        }
                        IDNO => {}
                        _ => return 0,
                    }
                }
                // The window state is freed while this runs; touch nothing after.
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                WINDOW.store(0, Ordering::Relaxed);
                0
            }
            WM_NCDESTROY => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Editor;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                if !p.is_null() {
                    let ed = Box::from_raw(p);
                    for h in [ed.font.get(), ed.bg_brush.get(), ed.edit_brush.get()] {
                        if !h.is_null() {
                            DeleteObject(h);
                        }
                    }
                    drop(ed);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
