//! Keyboard capture and text injection.
//!
//! One dedicated thread installs a low-level keyboard hook (and a mouse hook
//! that only watches button presses). Nothing is injected into other
//! processes. Corrections are sent with `SendInput`: Backspace for each
//! character to remove, then the new text as Unicode key events. Every event
//! we send carries [`MAGIC`] so the hook ignores it.
//!
//! The hook callback must return quickly (Windows removes slow hooks), so it
//! only runs the engine and builds one `SendInput` batch. All blocking work
//! (settings, macro files) happens on other threads.

use crate::config::{Hotkey, Settings};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use vibekey_engine::{Action, Engine, MacroTable};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::TOKEN_QUERY;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Marks input we generated ("VIBE"). The hook skips events carrying it.
pub const MAGIC: usize = 0x5649_4245;

/// Posted to the UI window when the Vietnamese/English state changes.
pub const WM_APP_STATE: u32 = WM_APP + 1;
const WM_HOOK_RELOAD: u32 = WM_APP + 10;
const WM_HOOK_QUIT: u32 = WM_APP + 11;
const WM_HOOK_RESET: u32 = WM_APP + 12;

/// Vietnamese typing is active.
static VIETNAMESE: AtomicBool = AtomicBool::new(true);
static UI_WINDOW: AtomicIsize = AtomicIsize::new(0);
static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);

pub fn is_vietnamese() -> bool {
    VIETNAMESE.load(Ordering::Relaxed)
}

pub fn set_vietnamese(on: bool) {
    VIETNAMESE.store(on, Ordering::Relaxed);
    notify_ui();
    post_thread(WM_HOOK_RESET);
}

fn notify_ui() {
    let h = UI_WINDOW.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, WM_APP_STATE, 0, 0) };
    }
}

fn post_thread(msg: u32) {
    let t = HOOK_THREAD.load(Ordering::Relaxed);
    if t != 0 {
        unsafe { PostThreadMessageW(t, msg, 0, 0) };
    }
}

/// Settings and macros shared with the hook thread.
pub struct Shared {
    pub settings: Settings,
    pub macros: MacroTable,
}

pub struct HookHandle {
    shared: Arc<Mutex<Shared>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl HookHandle {
    pub fn update(&self, settings: Settings, macros: MacroTable) {
        if let Ok(mut g) = self.shared.lock() {
            g.settings = settings;
            g.macros = macros;
        }
        post_thread(WM_HOOK_RELOAD);
    }

    pub fn shutdown(mut self) {
        post_thread(WM_HOOK_QUIT);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Start the hook thread. `ui` receives [`WM_APP_STATE`] when the hotkey
/// flips the mode.
pub fn start(settings: Settings, macros: MacroTable, ui: HWND) -> std::io::Result<HookHandle> {
    UI_WINDOW.store(ui as isize, Ordering::Relaxed);
    VIETNAMESE.store(settings.start_vietnamese, Ordering::Relaxed);
    let shared = Arc::new(Mutex::new(Shared { settings, macros }));
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let sh = shared.clone();
    let thread = std::thread::Builder::new()
        .name("vibekey-hook".into())
        .spawn(move || hook_thread(sh, tx))?;
    match rx.recv() {
        Ok(Ok(())) => Ok(HookHandle {
            shared,
            thread: Some(thread),
        }),
        Ok(Err(e)) => Err(std::io::Error::other(e)),
        Err(_) => Err(std::io::Error::other("hook thread ended early")),
    }
}

// ---------------------------------------------------------------------------

struct State {
    engine: Engine,
    hotkey: Hotkey,
    excluded: Vec<String>,
    /// Ctrl+Shift pressed together and nothing else since.
    combo: bool,
    /// Keys whose key-down we consumed; their key-up is consumed too.
    swallowed: [bool; 256],
    /// The focused window accepts our injected input (not an elevated process).
    can_inject: bool,
    /// The focused program is on the exclusion list.
    excluded_now: bool,
    /// The foreground window the focus flags below were computed for.
    fg: isize,
    /// The focused program is a web browser.
    browser_now: bool,
    /// The focused window belongs to VibeKey itself (the macro editor).
    own_window: bool,
    /// Macros are switched on in the settings.
    macros_wanted: bool,
    inputs: Vec<INPUT>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn is_down(vk: u16) -> bool {
    (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
}

fn hook_thread(shared: Arc<Mutex<Shared>>, ready: std::sync::mpsc::Sender<Result<(), String>>) {
    unsafe {
        // Force creation of this thread's message queue before announcing the id.
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, std::ptr::null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
        HOOK_THREAD.store(GetCurrentThreadId(), Ordering::Relaxed);

        let hmod = GetModuleHandleW(std::ptr::null());
        let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hmod, 0);
        if kb.is_null() {
            let _ = ready.send(Err(format!("SetWindowsHookEx failed: {}", GetLastError())));
            return;
        }
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hmod, 0);
        let fg: HWINEVENTHOOK = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            std::ptr::null_mut(),
            Some(foreground_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );

        STATE.with(|s| {
            *s.borrow_mut() = Some(new_state(&shared));
        });
        refresh_focus();
        let _ = ready.send(Ok(()));

        loop {
            let r = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
            if r <= 0 {
                break;
            }
            match msg.message {
                WM_HOOK_RELOAD => STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        apply_shared(st, &shared);
                    }
                }),
                WM_HOOK_RESET => reset_engine(),
                WM_HOOK_QUIT => break,
                _ => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }

        if !fg.is_null() {
            UnhookWinEvent(fg);
        }
        if !mouse.is_null() {
            UnhookWindowsHookEx(mouse);
        }
        UnhookWindowsHookEx(kb);
        HOOK_THREAD.store(0, Ordering::Relaxed);
        STATE.with(|s| *s.borrow_mut() = None);
    }
}

fn new_state(shared: &Arc<Mutex<Shared>>) -> State {
    let mut st = State {
        engine: Engine::new(Default::default()),
        hotkey: Hotkey::CtrlShift,
        excluded: Vec::new(),
        combo: false,
        swallowed: [false; 256],
        can_inject: true,
        excluded_now: false,
        fg: 0,
        browser_now: false,
        own_window: false,
        macros_wanted: false,
        inputs: Vec::with_capacity(128),
    };
    apply_shared(&mut st, shared);
    st
}

fn apply_shared(st: &mut State, shared: &Arc<Mutex<Shared>>) {
    if let Ok(g) = shared.lock() {
        st.engine.set_config(g.settings.engine.clone());
        st.engine.set_macros(g.macros.clone());
        st.macros_wanted = g.settings.engine.macros_enabled;
        st.hotkey = g.settings.hotkey;
        st.excluded = g.settings.excluded_apps.clone();
    }
    st.sync_macros();
    st.swallowed = [false; 256];
    st.combo = false;
    refresh_focus();
}

fn reset_engine() {
    STATE.with(|s| {
        if let Ok(mut b) = s.try_borrow_mut() {
            if let Some(st) = b.as_mut() {
                st.engine.reset();
                st.combo = false;
            }
        }
    });
}

/// Work out whether we can type into, and should act on, the focused window.
fn refresh_focus() {
    STATE.with(|s| {
        if let Ok(mut b) = s.try_borrow_mut() {
            if let Some(st) = b.as_mut() {
                st.update_focus(unsafe { GetForegroundWindow() });
            }
        }
    });
}

impl State {
    /// Recompute the per-window flags for `hwnd` and drop any half-typed word.
    fn update_focus(&mut self, hwnd: HWND) {
        let (can, exe) = unsafe { inspect_window(hwnd) };
        self.fg = hwnd as isize;
        self.engine.reset();
        self.own_window = unsafe { is_own_window(hwnd) };
        self.sync_macros();
        self.can_inject = can;
        self.excluded_now = exe.as_ref().is_some_and(|e| self.excluded.contains(e));
        self.browser_now = exe.as_deref().is_some_and(is_browser);
    }

    /// Macros are off in VibeKey's own windows: typing `vn` in the macro
    /// editor must not expand it before the macro is saved. Vietnamese typing
    /// still works there.
    fn sync_macros(&mut self) {
        let on = self.macros_wanted && !self.own_window;
        if self.engine.config().macros_enabled != on {
            let mut cfg = self.engine.config().clone();
            cfg.macros_enabled = on;
            self.engine.set_config(cfg);
        }
    }
}

unsafe fn is_own_window(hwnd: HWND) -> bool {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid != 0 && pid == unsafe { GetCurrentProcessId() }
}

/// (can we inject input into it, lower-case executable name)
unsafe fn inspect_window(hwnd: HWND) -> (bool, Option<String>) {
    unsafe {
        if hwnd.is_null() {
            return (true, None);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == GetCurrentProcessId() {
            return (true, None);
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return (false, None);
        }
        // A process we cannot open the token of is more privileged than we
        // are (UIPI would drop our input), so stay out of its way.
        let mut tok: HANDLE = std::ptr::null_mut();
        let can = OpenProcessToken(h, TOKEN_QUERY, &mut tok) != 0;
        if can {
            CloseHandle(tok);
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let exe = if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            full.rsplit('\\').next().map(|s| s.to_ascii_lowercase())
        } else {
            None
        };
        CloseHandle(h);
        (can, exe)
    }
}

/// Web browsers whose address bar and search boxes complete text inline.
fn is_browser(exe: &str) -> bool {
    matches!(
        exe,
        "chrome.exe"
            | "msedge.exe"
            | "firefox.exe"
            | "brave.exe"
            | "opera.exe"
            | "vivaldi.exe"
            | "chromium.exe"
            | "arc.exe"
            | "librewolf.exe"
            | "waterfox.exe"
            | "iexplore.exe"
    )
}

/// Replaces the selected inline suggestion, so the Backspaces that follow
/// remove the letters we mean to remove. Narrow no-break space (U+202F).
const SUGGESTION_EATER: u16 = 0x202F;

unsafe extern "system" fn foreground_proc(
    _h: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    refresh_focus();
}

unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && matches!(
            wp as u32,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
        )
    {
        reset_engine();
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wp, lp) }
}

unsafe extern "system" fn keyboard_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let info = unsafe { &*(lp as *const KBDLLHOOKSTRUCT) };
        let swallow = STATE.with(|s| match s.try_borrow_mut() {
            Ok(mut b) => b.as_mut().is_some_and(|st| st.on_key(wp as u32, info)),
            Err(_) => false,
        });
        if swallow {
            return 1;
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wp, lp) }
}

fn is_ctrl(vk: u32) -> bool {
    matches!(vk, 0x11 | 0xA2 | 0xA3)
}
fn is_shift(vk: u32) -> bool {
    matches!(vk, 0x10 | 0xA0 | 0xA1)
}
fn is_alt(vk: u32) -> bool {
    matches!(vk, 0x12 | 0xA4 | 0xA5)
}
fn is_win(vk: u32) -> bool {
    matches!(vk, 0x5B | 0x5C)
}

impl State {
    /// Returns true when the key event must be swallowed.
    fn on_key(&mut self, msg: u32, k: &KBDLLHOOKSTRUCT) -> bool {
        // Skip our own output and Unicode packets (another IME's text). Other
        // injected keys (remote desktop, on-screen keyboards) are processed
        // like real ones so Vietnamese typing works through them too.
        if k.dwExtraInfo == MAGIC || k.vkCode == VK_PACKET as u32 {
            return false;
        }
        let vk = k.vkCode;
        let up = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
        let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
        if !(up || down) || vk > 255 {
            return false;
        }

        // The foreground WinEvent can arrive late or not at all (focus taken
        // by another process), so confirm the window on every key press. This
        // is one cheap call, and the full inspection runs only on a change.
        if down {
            let fg = unsafe { GetForegroundWindow() };
            if fg as isize != self.fg {
                self.update_focus(fg);
            }
        }

        if up {
            if std::mem::take(&mut self.swallowed[vk as usize]) {
                return true;
            }
            if (is_ctrl(vk) || is_shift(vk)) && self.combo {
                self.combo = false;
                if self.hotkey == Hotkey::CtrlShift {
                    self.toggle();
                }
            }
            return false;
        }

        // Hotkey tracking.
        if is_ctrl(vk) || is_shift(vk) {
            self.combo = (is_ctrl(vk) || is_down(VK_CONTROL)) && (is_shift(vk) || is_down(VK_SHIFT)) && !is_down(VK_MENU);
            return false;
        }
        self.combo = false;
        if is_alt(vk) || is_win(vk) || vk == VK_CAPITAL as u32 {
            return false;
        }
        let ctrl = is_down(VK_CONTROL);
        let alt = is_down(VK_MENU);
        let win = is_down(VK_LWIN) || is_down(VK_RWIN);
        match self.hotkey {
            Hotkey::AltZ if alt && !ctrl && vk == b'Z' as u32 => {
                self.swallowed[vk as usize] = true;
                self.toggle();
                return true;
            }
            Hotkey::CtrlSpace if ctrl && !alt && vk == VK_SPACE as u32 => {
                self.swallowed[vk as usize] = true;
                self.toggle();
                return true;
            }
            _ => {}
        }

        if !VIETNAMESE.load(Ordering::Relaxed) || !self.can_inject || self.excluded_now {
            return false;
        }
        if ctrl || alt || win {
            self.engine.reset();
            return false;
        }

        if vk == VK_BACK as u32 {
            return match self.engine.backspace() {
                Action::Pass => false,
                Action::Replace { backspaces, text, .. } => {
                    let (b, t) = (backspaces, text.to_owned());
                    self.swallowed[vk as usize] = true;
                    self.send(b, &t, None)
                }
            };
        }

        let Some(c) = char_for_key(k) else {
            self.engine.reset();
            return false;
        };
        let numpad = (VK_NUMPAD0 as u32..=VK_DIVIDE as u32).contains(&vk);
        let action = if numpad { self.engine.literal(c) } else { self.engine.key(c) };
        match action {
            Action::Pass => false,
            Action::Replace { backspaces, text, resend } => {
                let t = text.to_owned();
                self.swallowed[vk as usize] = true;
                self.send(backspaces, &t, resend.then_some(c))
            }
        }
    }

    fn toggle(&mut self) {
        let now = !VIETNAMESE.load(Ordering::Relaxed);
        VIETNAMESE.store(now, Ordering::Relaxed);
        self.engine.reset();
        notify_ui();
    }

    /// Delete `backspaces` characters, type `text`, then optionally `after`.
    /// Returns true (the original key is swallowed).
    fn send(&mut self, backspaces: usize, text: &str, after: Option<char>) -> bool {
        self.inputs.clear();
        // Browser address bars and search boxes select an inline suggestion
        // after the typed text, and Backspace then deletes only that
        // selection. Typing a throwaway character replaces the selection (or
        // just appends when there is none); one extra Backspace removes it.
        let eater = self.browser_now && backspaces > 0;
        if eater {
            push_unit(&mut self.inputs, SUGGESTION_EATER, false);
            push_unit(&mut self.inputs, SUGGESTION_EATER, true);
        }
        for _ in 0..backspaces + eater as usize {
            push_vk(&mut self.inputs, VK_BACK, false);
            push_vk(&mut self.inputs, VK_BACK, true);
        }
        for u in text.encode_utf16() {
            push_unit(&mut self.inputs, u, false);
            push_unit(&mut self.inputs, u, true);
        }
        if let Some(c) = after {
            match c {
                '\r' | '\n' => {
                    push_vk(&mut self.inputs, VK_RETURN, false);
                    push_vk(&mut self.inputs, VK_RETURN, true);
                }
                '\t' => {
                    push_vk(&mut self.inputs, VK_TAB, false);
                    push_vk(&mut self.inputs, VK_TAB, true);
                }
                _ => {
                    let mut b = [0u16; 2];
                    for u in c.encode_utf16(&mut b) {
                        push_unit(&mut self.inputs, *u, false);
                        push_unit(&mut self.inputs, *u, true);
                    }
                }
            }
        }
        if !self.inputs.is_empty() {
            unsafe {
                SendInput(
                    self.inputs.len() as u32,
                    self.inputs.as_ptr(),
                    std::mem::size_of::<INPUT>() as i32,
                );
            }
        }
        true
    }
}

fn push_vk(v: &mut Vec<INPUT>, vk: u16, up: bool) {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    v.push(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: MAGIC,
            },
        },
    });
}

fn push_unit(v: &mut Vec<INPUT>, unit: u16, up: bool) {
    v.push(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: MAGIC,
            },
        },
    });
}

/// The character this key press produces on the focused window's layout.
/// Uses flag 4 so dead-key state in the target application is not disturbed.
fn char_for_key(k: &KBDLLHOOKSTRUCT) -> Option<char> {
    unsafe {
        let mut state = [0u8; 256];
        if is_down(VK_SHIFT) {
            state[VK_SHIFT as usize] = 0x80;
        }
        if GetKeyState(VK_CAPITAL as i32) & 1 != 0 {
            state[VK_CAPITAL as usize] = 1;
        }
        let fg = GetForegroundWindow();
        let tid = GetWindowThreadProcessId(fg, std::ptr::null_mut());
        let layout = GetKeyboardLayout(tid);
        let mut buf = [0u16; 8];
        let n = ToUnicodeEx(
            k.vkCode,
            k.scanCode,
            state.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as i32,
            4,
            layout,
        );
        if n != 1 {
            return None;
        }
        let c = char::from_u32(buf[0] as u32)?;
        if c.is_control() && !matches!(c, '\r' | '\t') {
            return None;
        }
        Some(c)
    }
}
