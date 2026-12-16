//! Process-wide state shared by the shell, the settings window and the hook.

use crate::config::{Paths, Settings, write_atomic};
use crate::hook::{self, HookHandle};
use crate::state::ModeMemory;
use crate::trace;
use crate::update::{MARKER_NAME, UpdateState, Version};
use crate::util::lock;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime};

pub struct App {
    pub paths: Paths,
    /// Full path of the running exe, taken once at start. After an update the
    /// file has been renamed, and Windows may report either name afterwards.
    exe_path: PathBuf,
    update: Mutex<UpdateState>,
    /// True while a check or an install runs, so two never overlap.
    update_busy: AtomicBool,
    /// When the last check ended, with any result (starts the check cooldown).
    check_done_at: Mutex<Option<Instant>>,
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
        check_done_at: Mutex::new(None),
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

    /// Start the check cooldown: a check just ended, with any result.
    pub fn note_check_done(&self) {
        *lock(&self.check_done_at) = Some(Instant::now());
    }

    /// True while a new check is refused because the last one ended a moment ago.
    pub fn check_cooling_down(&self) -> bool {
        crate::update::cooling_down(*lock(&self.check_done_at), Instant::now())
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
        lock(&self.notified).replace(v) != Some(v)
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
        self.sync_trace(&s);
        self.reload_hook(s);
    }

    /// Start or stop the diagnostic log so it matches `s.trace`. Safe to call
    /// often; it does nothing when the log is already in the wanted state. A log
    /// that stopped at its size limit stays stopped while `s.trace` stays true
    /// (the Diagnostic log switch shows it as off; see `Ui::toggle_get`).
    /// Not for the hook thread (stopping waits for the writer thread).
    pub fn sync_trace(&self, s: &Settings) {
        if s.trace == (trace::enabled() || trace::capped()) {
            return;
        }
        if s.trace {
            trace::start(
                &self.paths.dir.join("vibekey-trace.log"),
                &format!(
                    "; VibeKey trace. It contains the keys typed in the focused program: do not share it unless you are sure.\n; version {} paced_apps={:?} pace_ms={} settle_ms={}\n; columns: ms since this trace started, event\n",
                    env!("CARGO_PKG_VERSION"),
                    s.paced_apps,
                    s.pace_ms,
                    s.settle_ms
                ),
            );
        } else {
            trace::stop();
        }
    }

    /// Hand `s` and a fresh read of the macro file to the hook thread, if it runs.
    fn reload_hook(&self, s: Settings) {
        if let Some(h) = lock(&self.hook).as_ref() {
            h.update(s, self.paths.load_macros());
        }
    }

    /// When the macro file was last written, `None` when it cannot be read.
    pub fn macros_modified(&self) -> Option<SystemTime> {
        std::fs::metadata(&self.paths.macros).and_then(|m| m.modified()).ok()
    }

    /// Reload the macro file if it changed on disk. Cheap; called from a timer.
    pub fn refresh_macros_if_changed(&self) {
        let now = self.macros_modified();
        let mut stamp = lock(&self.macros_stamp);
        if *stamp != now {
            *stamp = now;
            drop(stamp);
            self.reload_hook(self.settings());
        }
    }
}
