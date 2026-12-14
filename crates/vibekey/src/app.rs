//! Process-wide state shared by the shell, the settings window and the hook.

use crate::config::{Paths, Settings, write_atomic};
use crate::hook::{self, HookHandle};
use crate::state::ModeMemory;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

pub struct App {
    pub paths: Paths,
    settings: Mutex<Settings>,
    hook: Mutex<Option<HookHandle>>,
    macros_stamp: Mutex<Option<SystemTime>>,
    /// Per-program typing modes. The hook thread changes them; this side saves them.
    memory: Arc<Mutex<ModeMemory>>,
    /// The state file text last written, so an unchanged state is not rewritten.
    state_written: Mutex<String>,
}

static APP: OnceLock<App> = OnceLock::new();

pub fn init(paths: Paths, settings: Settings, memory: ModeMemory) -> &'static App {
    APP.get_or_init(|| App {
        paths,
        settings: Mutex::new(settings),
        hook: Mutex::new(None),
        macros_stamp: Mutex::new(None),
        memory: Arc::new(Mutex::new(memory)),
        state_written: Mutex::new(String::new()),
    })
}

pub fn app() -> &'static App {
    APP.get().expect("app initialised in main")
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    pub fn set_hook(&self, h: HookHandle) {
        *lock(&self.hook) = Some(h);
        *lock(&self.macros_stamp) = self.macros_modified();
    }

    pub fn take_hook(&self) -> Option<HookHandle> {
        lock(&self.hook).take()
    }

    /// The per-program modes, shared with the hook thread.
    pub fn memory(&self) -> Arc<Mutex<ModeMemory>> {
        self.memory.clone()
    }

    /// Write the current mode and the per-program modes to `vibekey.state`,
    /// unless nothing changed since the last write. Not for the hook thread.
    pub fn save_state(&self) {
        let text = lock(&self.memory).to_text(hook::is_vietnamese());
        let mut written = lock(&self.state_written);
        if *written != text && write_atomic(&self.paths.state, &text).is_ok() {
            *written = text;
        }
    }

    /// Store, save and apply new settings.
    pub fn commit(&self, s: Settings) {
        *lock(&self.settings) = s.clone();
        let _ = self.paths.save_settings(&s);
        if let Some(h) = lock(&self.hook).as_ref() {
            h.update(s, self.paths.load_macros());
        }
    }

    fn macros_modified(&self) -> Option<SystemTime> {
        std::fs::metadata(&self.paths.macros).and_then(|m| m.modified()).ok()
    }

    /// Reload the macro file if it changed on disk. Cheap; called from a timer.
    pub fn refresh_macros_if_changed(&self) {
        let now = self.macros_modified();
        let mut stamp = lock(&self.macros_stamp);
        if *stamp != now {
            *stamp = now;
            drop(stamp);
            let s = self.settings();
            if let Some(h) = lock(&self.hook).as_ref() {
                h.update(s, self.paths.load_macros());
            }
        }
    }
}
