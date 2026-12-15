//! Process-wide state shared by the shell, the settings window and the hook.

use crate::config::{Paths, Settings, write_atomic};
use crate::hook::{self, HookHandle};
use crate::state::ModeMemory;
use crate::update::{MARKER_NAME, UpdateState, Version};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

pub struct App {
    pub paths: Paths,
    /// Full path of the running exe, taken once at start. After an update the
    /// file has been renamed, and Windows may report either name afterwards.
    exe_path: PathBuf,
    update: Mutex<UpdateState>,
    /// True while a check or an install runs, so two never overlap.
    update_busy: AtomicBool,
    /// This run is the first one after an update and has not proven itself yet.
    post_update: AtomicBool,
    /// The restart in progress is an update: the old process must watch the new one.
    watch_restart: AtomicBool,
    /// Version a balloon was already shown for in this run.
    notified: Mutex<Option<Version>>,
    /// A version that died at start and was rolled back; not offered again in this run.
    rolled_back: Mutex<Option<Version>>,
    settings: Mutex<Settings>,
    hook: Mutex<Option<HookHandle>>,
    macros_stamp: Mutex<Option<SystemTime>>,
    /// Per-program typing modes. The hook thread changes them; this side saves them.
    memory: Arc<Mutex<ModeMemory>>,
    /// The state file text last written, so an unchanged state is not rewritten.
    state_written: Mutex<String>,
}

static APP: OnceLock<App> = OnceLock::new();

pub fn init(paths: Paths, exe_path: PathBuf, settings: Settings, memory: ModeMemory) -> &'static App {
    APP.get_or_init(|| App {
        paths,
        exe_path,
        update: Mutex::new(UpdateState::Idle),
        update_busy: AtomicBool::new(false),
        post_update: AtomicBool::new(false),
        watch_restart: AtomicBool::new(false),
        notified: Mutex::new(None),
        rolled_back: Mutex::new(None),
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

    pub fn exe_path(&self) -> &Path {
        &self.exe_path
    }

    pub fn marker_path(&self) -> PathBuf {
        self.paths.dir.join(MARKER_NAME)
    }

    pub fn update_state(&self) -> UpdateState {
        lock(&self.update).clone()
    }

    pub fn set_update_state(&self, s: UpdateState) {
        *lock(&self.update) = s;
    }

    /// Claim the single update slot. False when a check or install already runs.
    pub fn try_begin_update(&self) -> bool {
        !self.update_busy.swap(true, Ordering::AcqRel)
    }

    pub fn end_update(&self) {
        self.update_busy.store(false, Ordering::Release);
    }

    pub fn post_update(&self) -> bool {
        self.post_update.load(Ordering::Relaxed)
    }

    pub fn set_post_update(&self, on: bool) {
        self.post_update.store(on, Ordering::Relaxed);
    }

    pub fn watch_restart(&self) -> bool {
        self.watch_restart.load(Ordering::Relaxed)
    }

    pub fn set_watch_restart(&self, on: bool) {
        self.watch_restart.store(on, Ordering::Relaxed);
    }

    /// True the first time it is called for `v` in this run (to show one balloon per version).
    pub fn first_notice_of(&self, v: Version) -> bool {
        let mut n = lock(&self.notified);
        if *n == Some(v) {
            return false;
        }
        *n = Some(v);
        true
    }

    pub fn rolled_back(&self) -> Option<Version> {
        *lock(&self.rolled_back)
    }

    /// Remember that `v` failed to start; the About tab says so and no balloon is shown for it.
    pub fn set_rolled_back(&self, v: Version) {
        *lock(&self.rolled_back) = Some(v);
        self.set_update_state(UpdateState::RolledBack(v));
    }

    pub fn hook_alive(&self) -> bool {
        lock(&self.hook).as_ref().is_some_and(|h| h.alive())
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
