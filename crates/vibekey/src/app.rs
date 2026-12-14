//! Process-wide state shared by the shell, the settings window and the hook.

use crate::config::{Paths, Settings};
use crate::hook::HookHandle;
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

pub struct App {
    pub paths: Paths,
    settings: Mutex<Settings>,
    hook: Mutex<Option<HookHandle>>,
    macros_stamp: Mutex<Option<SystemTime>>,
}

static APP: OnceLock<App> = OnceLock::new();

pub fn init(paths: Paths, settings: Settings) -> &'static App {
    APP.get_or_init(|| App {
        paths,
        settings: Mutex::new(settings),
        hook: Mutex::new(None),
        macros_stamp: Mutex::new(None),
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
