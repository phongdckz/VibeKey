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
use crate::state::ModeMemory;
use crate::trace::trace;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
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

/// Posted to the UI window when the Vietnamese/English state changes, or when
/// the per-program modes do (the shell then saves them).
pub const WM_APP_STATE: u32 = WM_APP + 1;
const WM_HOOK_RELOAD: u32 = WM_APP + 10;
const WM_HOOK_QUIT: u32 = WM_APP + 11;
/// The UI thread changed the mode: drop the word being typed, remember it.
const WM_HOOK_MODE: u32 = WM_APP + 12;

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
    post_thread(WM_HOOK_MODE);
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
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
        {
            let mut g = lock(&self.shared);
            g.settings = settings;
            g.macros = macros;
        }
        post_thread(WM_HOOK_RELOAD);
    }

    /// True while the hook thread is running (it ends only on shutdown or a failure).
    pub fn alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    pub fn shutdown(mut self) {
        post_thread(WM_HOOK_QUIT);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Start the hook thread in the given mode. `ui` receives [`WM_APP_STATE`]
/// when the mode flips or `memory` (the per-program modes) changes.
pub fn start(
    settings: Settings,
    macros: MacroTable,
    ui: HWND,
    vietnamese: bool,
    memory: Arc<Mutex<ModeMemory>>,
) -> std::io::Result<HookHandle> {
    UI_WINDOW.store(ui as isize, Ordering::Relaxed);
    VIETNAMESE.store(vietnamese, Ordering::Relaxed);
    let shared = Arc::new(Mutex::new(Shared { settings, macros }));
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let sh = shared.clone();
    let thread = std::thread::Builder::new()
        .name("vibekey-hook".into())
        .spawn(move || hook_thread(sh, memory, tx))?;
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
    /// Each program keeps its own Vietnamese / English mode (a setting).
    per_app: bool,
    /// Programs that need paced corrections, and the two pauses (see `Settings`).
    paced_apps: Vec<String>,
    pace: Duration,
    settle: Duration,
    /// The focused program is one of `paced_apps`.
    paced_now: bool,
    /// When the last correction was handed to Windows (paced programs only).
    last_send: Option<Instant>,
    /// Modes by program, shared with the UI thread, which saves them.
    memory: Arc<Mutex<ModeMemory>>,
    /// The program the mode belongs to: the last one in focus that is a real
    /// program (not VibeKey itself, the taskbar, or a window we cannot inspect).
    target: Option<String>,
    out: Outbox,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn is_down(vk: u16) -> bool {
    (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
}

fn hook_thread(shared: Arc<Mutex<Shared>>, memory: Arc<Mutex<ModeMemory>>, ready: std::sync::mpsc::Sender<Result<(), String>>) {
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

        // `new_state` also inspects the focused window.
        STATE.with(|s| {
            *s.borrow_mut() = Some(new_state(&shared, memory));
        });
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
                WM_HOOK_MODE => STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        st.mode_changed();
                    }
                }),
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

fn new_state(shared: &Arc<Mutex<Shared>>, memory: Arc<Mutex<ModeMemory>>) -> State {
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
        per_app: false,
        paced_apps: Vec::new(),
        pace: Duration::ZERO,
        settle: Duration::ZERO,
        paced_now: false,
        last_send: None,
        memory,
        target: None,
        out: Outbox::default(),
    };
    apply_shared(&mut st, shared);
    st
}

/// Load the shared settings and macros into the hook's own state, then look at
/// the focused window again (the settings may change how it is treated).
fn apply_shared(st: &mut State, shared: &Arc<Mutex<Shared>>) {
    {
        let g = lock(shared);
        st.engine.set_config(g.settings.engine.clone());
        st.engine.set_macros(g.macros.clone());
        st.macros_wanted = g.settings.engine.macros_enabled;
        st.hotkey = g.settings.hotkey;
        st.excluded = g.settings.excluded_apps.clone();
        st.per_app = g.settings.remember_app_mode;
        st.paced_apps = g.settings.paced_apps.clone();
        st.pace = Duration::from_millis(g.settings.pace_ms as u64);
        st.settle = Duration::from_millis(g.settings.settle_ms as u64);
    }
    if !st.per_app {
        st.target = None;
    }
    st.swallowed = [false; 256];
    st.combo = false;
    // Called on this state directly: `refresh_focus` cannot borrow it again.
    st.update_focus(unsafe { GetForegroundWindow() });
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
    /// Recompute the per-window flags for `hwnd`, drop any half-typed word and
    /// switch to the mode remembered for the program.
    fn update_focus(&mut self, hwnd: HWND) {
        let (can, exe) = unsafe { inspect_window(hwnd) };
        self.fg = hwnd as isize;
        self.engine.reset();
        self.own_window = unsafe { is_own_window(hwnd) };
        self.sync_macros();
        self.can_inject = can;
        self.excluded_now = exe.as_ref().is_some_and(|e| self.excluded.contains(e));
        self.browser_now = exe.as_deref().is_some_and(is_browser);
        self.paced_now = exe.as_ref().is_some_and(|e| self.paced_apps.contains(e));
        trace!(
            "F focus exe={:?} inject_ok={} excluded={} paced={} browser={}",
            exe,
            can,
            self.excluded_now,
            self.paced_now,
            self.browser_now
        );
        if let Some(exe) = exe {
            if !unsafe { is_shell_surface(hwnd) } {
                self.enter_app(exe);
            }
        }
    }

    /// A program came into focus. Remember the mode the previous one was left
    /// in, then switch to the mode this one had. A program seen for the first
    /// time keeps the current mode.
    fn enter_app(&mut self, exe: String) {
        if !self.per_app {
            return;
        }
        let now = VIETNAMESE.load(Ordering::Relaxed);
        let (mut changed, mode) = {
            let mut m = lock(&self.memory);
            let left = self.target.as_ref().is_some_and(|prev| m.set(prev, now));
            (left, m.get(&exe).unwrap_or(now))
        };
        self.target = Some(exe);
        if mode != now {
            VIETNAMESE.store(mode, Ordering::Relaxed);
            changed = true;
        }
        if changed {
            notify_ui();
        }
    }

    /// The mode was switched (hotkey, tray, settings window): drop the word in
    /// progress and remember the mode for the program in focus.
    fn mode_changed(&mut self) {
        self.engine.reset();
        self.combo = false;
        if self.per_app {
            if let Some(exe) = &self.target {
                lock(&self.memory).set(exe, VIETNAMESE.load(Ordering::Relaxed));
            }
        }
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

/// The taskbar and the tray overflow. Clicking the tray icon moves focus
/// there, but they are not programs the user types into, so they must not
/// count as leaving the program that had focus.
unsafe fn is_shell_surface(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 0 {
        return false;
    }
    matches!(
        String::from_utf16_lossy(&buf[..n as usize]).as_str(),
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow" | "TopLevelWindowForOverflowXamlIsland"
    )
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
        trace!(
            "K {} vk={:02X} sc={:04X} flags={:02X}{}",
            match msg {
                WM_KEYDOWN | WM_SYSKEYDOWN => "down",
                WM_KEYUP | WM_SYSKEYUP => "up  ",
                _ => "??  ",
            },
            k.vkCode,
            k.scanCode,
            k.flags,
            if k.dwExtraInfo == MAGIC { " OURS" } else { "" }
        );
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

        // Paced programs: give the program time to finish the previous
        // correction before this key is handled, and pause inside the next one.
        let pace = self.paced_now.then_some(self.pace);
        if self.paced_now {
            if let Some(left) = self.last_send.and_then(|t| self.settle.checked_sub(t.elapsed())) {
                std::thread::sleep(left);
            }
        }

        // `send` takes the pieces it needs instead of `&mut self`, so the text
        // can stay borrowed from the engine and no copy of it is made.
        if vk == VK_BACK as u32 {
            return match self.engine.backspace() {
                Action::Pass => {
                    trace!("E backspace -> pass");
                    false
                }
                Action::Replace { backspaces, text, .. } => {
                    self.swallowed[vk as usize] = true;
                    send(&mut self.out, self.browser_now, pace, backspaces, text, None);
                    self.sent();
                    true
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
            Action::Pass => {
                trace!("E key={:?} -> pass", c);
                false
            }
            Action::Replace { backspaces, text, resend } => {
                self.swallowed[vk as usize] = true;
                send(&mut self.out, self.browser_now, pace, backspaces, text, resend.then_some(c));
                self.sent();
                true
            }
        }
    }

    /// Note the time of a correction, so the next key can wait for it to settle.
    fn sent(&mut self) {
        if self.paced_now {
            self.last_send = Some(Instant::now());
        }
    }

    fn toggle(&mut self) {
        VIETNAMESE.fetch_xor(true, Ordering::Relaxed);
        self.mode_changed();
        notify_ui();
    }
}

/// The events of one correction, and where each step ends. A program that
/// cannot cope with a whole batch (see `paced_apps`) gets one step at a time.
#[derive(Default)]
struct Outbox {
    inputs: Vec<INPUT>,
    ends: Vec<usize>,
}

impl Outbox {
    fn clear(&mut self) {
        self.inputs.clear();
        self.ends.clear();
    }

    /// Close the step being built (nothing happens if it is empty).
    fn step(&mut self) {
        if self.inputs.len() > self.ends.last().copied().unwrap_or(0) {
            self.ends.push(self.inputs.len());
        }
    }
}

/// How to type characters with real key events, for the focused window.
/// Unicode key events share one "current character" slot per thread, which a
/// slow program reads late, after a newer one has overwritten it (`instead`
/// became `ddddddd` in Windows Notepad). Real key events do not have that
/// problem, so ASCII letters, digits and the space bar use them.
struct RealKeys {
    layout: HKL,
    caps: bool,
    shift_down: bool,
}

impl RealKeys {
    fn now() -> RealKeys {
        unsafe {
            let tid = GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
            RealKeys {
                layout: GetKeyboardLayout(tid),
                caps: GetKeyState(VK_CAPITAL as i32) & 1 != 0,
                shift_down: is_down(VK_SHIFT),
            }
        }
    }

    /// (virtual key, wrap it in Shift) for `c`, or `None` when it must be sent
    /// as a Unicode character instead.
    fn plan(&self, c: char) -> Option<(u16, bool)> {
        if c == ' ' {
            return (!self.shift_down).then_some((VK_SPACE, false));
        }
        if !c.is_ascii_alphanumeric() {
            return None;
        }
        let r = unsafe { VkKeyScanExW(c as u16, self.layout) };
        // -1: no such key. Ctrl, Alt and AltGr need modifiers we do not send.
        if r == -1 || (r >> 8) & 0x0E != 0 {
            return None;
        }
        let mut shift = (r >> 8) & 1 != 0;
        if c.is_ascii_alphabetic() && self.caps {
            shift = !shift;
        }
        // Shift already held by the user: fine when it is wanted, and we must
        // not inject a Shift release; when it is not wanted, fall back.
        match (shift, self.shift_down) {
            (true, true) => Some(((r & 0xFF) as u16, false)),
            (false, true) => None,
            (s, false) => Some(((r & 0xFF) as u16, s)),
        }
    }

    fn push(&self, out: &mut Outbox, vk: u16, shift: bool) {
        let scan = scan_code(vk);
        if shift {
            push_vk(&mut out.inputs, VK_LSHIFT, scan_code(VK_LSHIFT), false);
        }
        push_vk(&mut out.inputs, vk, scan, false);
        push_vk(&mut out.inputs, vk, scan, true);
        if shift {
            push_vk(&mut out.inputs, VK_LSHIFT, scan_code(VK_LSHIFT), true);
        }
    }
}

/// Type `c`: with real key events when `keys` allows it, else as Unicode.
/// A Unicode character is a step of its own, a run of real keys is one step.
fn type_char(out: &mut Outbox, keys: Option<&RealKeys>, c: char) {
    if let Some(k) = keys {
        if let Some((vk, shift)) = k.plan(c) {
            k.push(out, vk, shift);
            return;
        }
    }
    out.step();
    let mut b = [0u16; 2];
    for u in c.encode_utf16(&mut b) {
        push_unit(&mut out.inputs, *u, false);
        push_unit(&mut out.inputs, *u, true);
    }
    out.step();
}

/// Delete `backspaces` characters, type `text`, then optionally `after`.
/// `browser` says the focused program is a web browser. With `pace` the
/// program is a paced one: real keys for ASCII, and a pause between steps.
fn send(out: &mut Outbox, browser: bool, pace: Option<Duration>, backspaces: usize, text: &str, after: Option<char>) {
    out.clear();
    // Browser address bars and search boxes select an inline suggestion
    // after the typed text, and Backspace then deletes only that
    // selection. Typing a throwaway character replaces the selection (or
    // just appends when there is none); one extra Backspace removes it.
    let eater = browser && backspaces > 0;
    if eater {
        push_unit(&mut out.inputs, SUGGESTION_EATER, false);
        push_unit(&mut out.inputs, SUGGESTION_EATER, true);
    }
    let erase = backspaces + eater as usize;
    if erase > 0 {
        let scan = scan_code(VK_BACK);
        for _ in 0..erase {
            push_vk(&mut out.inputs, VK_BACK, scan, false);
            push_vk(&mut out.inputs, VK_BACK, scan, true);
        }
    }
    out.step();
    let keys = pace.map(|_| RealKeys::now());
    for c in text.chars() {
        type_char(out, keys.as_ref(), c);
    }
    if let Some(c) = after {
        match c {
            '\r' | '\n' | '\t' => {
                let vk = if c == '\t' { VK_TAB } else { VK_RETURN };
                let scan = scan_code(vk);
                push_vk(&mut out.inputs, vk, scan, false);
                push_vk(&mut out.inputs, vk, scan, true);
            }
            _ => type_char(out, keys.as_ref(), c),
        }
    }
    out.step();
    trace!(
        "E send bs={} text={:?} after={:?} browser={} pace={:?} events={} steps={}",
        backspaces,
        text,
        after,
        browser,
        pace,
        out.inputs.len(),
        out.ends.len()
    );
    match pace {
        Some(gap) if !gap.is_zero() => {
            // Keep the whole correction inside MAX_PACED_TOTAL.
            let gap = gap.min(MAX_PACED_TOTAL / out.ends.len().max(1) as u32);
            let mut from = 0;
            for (i, &to) in out.ends.iter().enumerate() {
                if i > 0 {
                    pause(gap);
                }
                post_inputs(&out.inputs[from..to]);
                from = to;
            }
        }
        _ => post_inputs(&out.inputs),
    }
}

/// Longest the paced steps of one correction may take in all.
const MAX_PACED_TOTAL: Duration = Duration::from_millis(150);

/// Wait for `d` without giving up the processor: `Sleep` rounds a few
/// milliseconds up to a whole timer tick (about 15 ms).
fn pause(d: Duration) {
    let end = Instant::now() + d;
    while Instant::now() < end {
        std::hint::spin_loop();
    }
}

fn post_inputs(inputs: &[INPUT]) {
    if inputs.is_empty() {
        return;
    }
    let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    if crate::trace::enabled() {
        let keys: Vec<String> = inputs
            .iter()
            .filter(|i| unsafe { i.Anonymous.ki.dwFlags } & KEYEVENTF_KEYUP == 0)
            .map(|i| unsafe {
                let ki = i.Anonymous.ki;
                if ki.dwFlags & KEYEVENTF_UNICODE != 0 { format!("U+{:04X}", ki.wScan) } else { format!("vk{:02X}", ki.wVk) }
            })
            .collect();
        let err = if (sent as usize) < inputs.len() { unsafe { GetLastError() } } else { 0 };
        trace!("S post {}/{} accepted keys={} err={}", sent, inputs.len(), keys.join(" "), err);
    }
}

fn scan_code(vk: u16) -> u16 {
    unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 }
}

fn push_vk(v: &mut Vec<INPUT>, vk: u16, scan: u16, up: bool) {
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
