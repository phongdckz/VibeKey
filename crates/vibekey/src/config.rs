//! User settings: a small `key=value` file next to the program (portable) or
//! in `%APPDATA%\VibeKey` when the program folder is read-only.
//!
//! Parsing is deliberately forgiving and validating: unknown keys are ignored
//! and every value is checked against a fixed set, so a damaged file can never
//! put the program in an undefined state.

use crate::state::ModeMemory;
use std::path::{Path, PathBuf};
use vibekey_engine::{Config as EngineConfig, InputMethod, ToneStyle};

pub const INI_NAME: &str = "vibekey.ini";
pub const MACROS_NAME: &str = "macros.txt";
pub const STATE_NAME: &str = "vibekey.state";
/// Largest settings or macro file the program reads (and the macro editor writes).
pub const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_EXCLUDED: usize = 64;
/// Upper limits for the pacing settings: the hook must return in well under
/// the 300 ms Windows allows, or Windows removes it.
pub const MAX_PACE_MS: u32 = 20;
pub const MAX_SETTLE_MS: u32 = 60;

/// Key combination that switches Vietnamese on and off.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hotkey {
    CtrlShift,
    AltZ,
    CtrlSpace,
    None,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    Auto,
    Vietnamese,
    English,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub engine: EngineConfig,
    pub hotkey: Hotkey,
    pub language: Language,
    /// Keep a separate Vietnamese / English mode for each program.
    pub remember_app_mode: bool,
    /// Lower-case executable names that need slower, paced corrections (experimental).
    pub paced_apps: Vec<String>,
    /// Pause between the Backspaces and the new text, in ms (0 to MAX_PACE_MS).
    pub pace_ms: u32,
    /// Wait after a correction before handling the next key, in ms (0 to MAX_SETTLE_MS).
    pub settle_ms: u32,
    /// Write `vibekey-trace.log` next to the settings (diagnostics, off by default).
    pub trace: bool,
    /// Lower-case executable names where VibeKey stays out of the way.
    pub excluded_apps: Vec<String>,
    /// Look for a new release on GitHub about once a day. Off until the user turns it on.
    pub check_updates: bool,
    /// The user has been told about the update check once (or touched the switch).
    pub update_prompted: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            engine: EngineConfig {
                macros_enabled: true,
                ..EngineConfig::default()
            },
            hotkey: Hotkey::CtrlShift,
            language: Language::Auto,
            remember_app_mode: true,
            paced_apps: vec!["notepad.exe".to_string()],
            pace_ms: 5,
            settle_ms: 30,
            trace: false,
            excluded_apps: Vec::new(),
            check_updates: false,
            update_prompted: false,
        }
    }
}

/// `a.exe;b.exe` -> lower-case names; drops empty, over-long and path-like items.
fn exe_list(v: &str) -> Vec<String> {
    v.split(';')
        .map(|x| x.trim().to_ascii_lowercase())
        .filter(|x| !x.is_empty() && x.len() <= 64 && !x.contains(['\\', '/']))
        .take(MAX_EXCLUDED)
        .collect()
}

/// `v` is already lower-case (`Settings::parse` folds every value once).
fn parse_bool(v: &str) -> Option<bool> {
    match v {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase());
            let v = v.as_str();
            match k.as_str() {
                "method" => match v {
                    "telex" => s.engine.method = InputMethod::Telex,
                    "simple_telex" | "simpletelex" => s.engine.method = InputMethod::SimpleTelex,
                    "vni" => s.engine.method = InputMethod::Vni,
                    _ => {}
                },
                "tone_style" => match v {
                    "classic" => s.engine.tone_style = ToneStyle::Classic,
                    "modern" => s.engine.tone_style = ToneStyle::Modern,
                    _ => {}
                },
                "free_marking" => set(&mut s.engine.free_marking, v),
                "spell_check" => set(&mut s.engine.spell_check, v),
                "auto_restore" => set(&mut s.engine.auto_restore, v),
                "macros" => set(&mut s.engine.macros_enabled, v),
                "macro_auto_case" => set(&mut s.engine.macro_auto_case, v),
                "remember_app_mode" => set(&mut s.remember_app_mode, v),
                "hotkey" => match v {
                    "ctrl+shift" => s.hotkey = Hotkey::CtrlShift,
                    "alt+z" => s.hotkey = Hotkey::AltZ,
                    "ctrl+space" => s.hotkey = Hotkey::CtrlSpace,
                    "none" => s.hotkey = Hotkey::None,
                    _ => {}
                },
                "language" => match v {
                    "auto" => s.language = Language::Auto,
                    "vi" | "vietnamese" => s.language = Language::Vietnamese,
                    "en" | "english" => s.language = Language::English,
                    _ => {}
                },
                "excluded_apps" => s.excluded_apps = exe_list(v),
                "paced_apps" => s.paced_apps = exe_list(v),
                "pace_ms" => set_ms(&mut s.pace_ms, v, MAX_PACE_MS),
                "settle_ms" => set_ms(&mut s.settle_ms, v, MAX_SETTLE_MS),
                "trace" => set(&mut s.trace, v),
                "check_updates" => set(&mut s.check_updates, v),
                "update_prompted" => set(&mut s.update_prompted, v),
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        let e = &self.engine;
        let b = |v: bool| if v { "true" } else { "false" };
        format!(
            "; VibeKey settings. Edit here or in the Settings window.\n\
             [VibeKey]\n\
             method={}\n\
             tone_style={}\n\
             free_marking={}\n\
             spell_check={}\n\
             auto_restore={}\n\
             macros={}\n\
             macro_auto_case={}\n\
             hotkey={}\n\
             language={}\n\
             remember_app_mode={}\n\
             ; Programs (executable names, separated by ;) where VibeKey does nothing.\n\
             excluded_apps={}\n\
             ; Programs that drop or reorder corrections (Windows Notepad). Empty turns this off.\n\
             ; VibeKey pauses pace_ms between the Backspaces and the new text, and waits\n\
             ; settle_ms after a correction before the next key. Default: paced_apps=notepad.exe\n\
             paced_apps={}\n\
             pace_ms={}\n\
             settle_ms={}\n\
             ; Diagnostics: log every key and correction to vibekey-trace.log (also the Diagnostic log switch in Settings).\n\
             trace={}\n\
             ; Updates: contact github.com about once a day to look for a new release (off by default).\n\
             ; The Check now button in the About tab works whatever this is set to.\n\
             check_updates={}\n\
             ; Set to true once the program has asked you about update checks.\n\
             update_prompted={}\n",
            match e.method {
                InputMethod::Telex => "telex",
                InputMethod::SimpleTelex => "simple_telex",
                InputMethod::Vni => "vni",
            },
            match e.tone_style {
                ToneStyle::Classic => "classic",
                ToneStyle::Modern => "modern",
            },
            b(e.free_marking),
            b(e.spell_check),
            b(e.auto_restore),
            b(e.macros_enabled),
            b(e.macro_auto_case),
            match self.hotkey {
                Hotkey::CtrlShift => "ctrl+shift",
                Hotkey::AltZ => "alt+z",
                Hotkey::CtrlSpace => "ctrl+space",
                Hotkey::None => "none",
            },
            match self.language {
                Language::Auto => "auto",
                Language::Vietnamese => "vi",
                Language::English => "en",
            },
            b(self.remember_app_mode),
            self.excluded_apps.join(";"),
            self.paced_apps.join(";"),
            self.pace_ms,
            self.settle_ms,
            b(self.trace),
            b(self.check_updates),
            b(self.update_prompted),
        )
    }
}

/// A whole number of milliseconds, capped at `max`; anything else is ignored.
fn set_ms(slot: &mut u32, v: &str, max: u32) {
    if let Ok(n) = v.parse::<u32>() {
        *slot = n.min(max);
    }
}

fn set(slot: &mut bool, v: &str) {
    if let Some(b) = parse_bool(v) {
        *slot = b;
    }
}

/// Where the settings and macro files live.
#[derive(Clone, Debug)]
pub struct Paths {
    pub dir: PathBuf,
    pub ini: PathBuf,
    pub macros: PathBuf,
    /// The remembered typing mode (see `state.rs`).
    pub state: PathBuf,
    /// Running from a folder the program can write to (USB stick, unzip folder).
    pub portable: bool,
}

pub(crate) fn dir_is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".vibekey-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

impl Paths {
    pub fn locate(exe_dir: &Path, appdata: Option<PathBuf>) -> Paths {
        let portable = exe_dir.join(INI_NAME).exists() || dir_is_writable(exe_dir);
        let dir = if portable {
            exe_dir.to_path_buf()
        } else {
            appdata.map(|a| a.join("VibeKey")).unwrap_or_else(|| exe_dir.to_path_buf())
        };
        Paths {
            ini: dir.join(INI_NAME),
            macros: dir.join(MACROS_NAME),
            state: dir.join(STATE_NAME),
            dir,
            portable,
        }
    }

    pub fn load_settings(&self) -> Settings {
        match read_limited(&self.ini) {
            Some(t) => Settings::parse(&t),
            None => Settings::default(),
        }
    }

    pub fn save_settings(&self, s: &Settings) -> std::io::Result<()> {
        write_atomic(&self.ini, &s.to_text())
    }

    pub fn load_macros(&self) -> vibekey_engine::MacroTable {
        match read_limited(&self.macros) {
            Some(t) => vibekey_engine::MacroTable::parse(&t),
            None => vibekey_engine::MacroTable::new(),
        }
    }

    /// The mode of the last run (`None` on the first start) and the modes
    /// remembered per program.
    pub fn load_mode_memory(&self) -> (Option<bool>, ModeMemory) {
        match read_limited(&self.state) {
            Some(t) => ModeMemory::parse(&t),
            None => (None, ModeMemory::default()),
        }
    }

    /// The macro file as text for the editor: the template when there is no
    /// file yet. A file the program would not load (too large, not a regular
    /// file, unreadable) is an error, so saving can never replace it with an
    /// empty list.
    pub fn read_macros_for_edit(&self) -> std::io::Result<String> {
        match std::fs::metadata(&self.macros) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(MACROS_TEMPLATE.to_string()),
            Err(e) => Err(e),
            Ok(m) if !m.is_file() || m.len() > MAX_FILE_BYTES => {
                Err(std::io::Error::other("the macros file is too large or is not a regular file"))
            }
            Ok(_) => Ok(String::from_utf8_lossy(&std::fs::read(&self.macros)?).into_owned()),
        }
    }
}

/// Read a small text file; refuse anything unreasonably large.
fn read_limited(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Write to a temporary file in the same folder, then rename over the target,
/// so a crash never leaves a half-written file.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

pub const MACROS_TEMPLATE: &str = "; VibeKey macros: one per line, abbreviation:expansion\n\
; Type the abbreviation and press space (or Enter, or punctuation) to expand it.\n\
; Lines starting with ; or # are comments.\n\
vn:Việt Nam\n\
tphcm:Thành phố Hồ Chí Minh\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut s = Settings::default();
        s.engine.method = InputMethod::Vni;
        s.engine.tone_style = ToneStyle::Modern;
        s.engine.free_marking = false;
        s.hotkey = Hotkey::AltZ;
        s.language = Language::English;
        s.remember_app_mode = false;
        s.paced_apps = vec!["notepad.exe".into()];
        s.pace_ms = 12;
        s.settle_ms = 0;
        s.trace = true;
        s.excluded_apps = vec!["game.exe".into(), "code.exe".into()];
        s.check_updates = true;
        s.update_prompted = true;
        assert_eq!(Settings::parse(&s.to_text()), s);
    }

    #[test]
    fn pacing_values_are_capped() {
        let s = Settings::parse("pace_ms=9999\nsettle_ms=abc\npaced_apps=Notepad.EXE;a\\b\n");
        assert_eq!(s.pace_ms, MAX_PACE_MS);
        assert_eq!(s.settle_ms, Settings::default().settle_ms);
        assert_eq!(s.paced_apps, vec!["notepad.exe".to_string()]);
        // Windows Notepad is paced out of the box; an empty list turns that off.
        assert_eq!(Settings::default().paced_apps, vec!["notepad.exe".to_string()]);
        assert!(Settings::parse("paced_apps=\n").paced_apps.is_empty());
    }

    #[test]
    fn removed_start_setting_is_ignored() {
        // Files written by older versions still load; the key does nothing now.
        let s = Settings::parse("start_vietnamese=false\nmethod=vni\n");
        assert_eq!(s.engine.method, InputMethod::Vni);
        assert!(!s.to_text().contains("start_vietnamese"));
        assert!(s.remember_app_mode);
    }

    #[test]
    fn mode_memory_file() {
        let dir = std::env::temp_dir().join(format!("vibekey-state-test-{}", std::process::id()));
        let p = Paths::locate(&dir, None);
        // No file yet: first start.
        assert_eq!(p.load_mode_memory(), (None, ModeMemory::default()));
        let mut m = ModeMemory::default();
        m.set("chrome.exe", false);
        write_atomic(&p.state, &m.to_text(false)).unwrap();
        let (last, back) = p.load_mode_memory();
        assert_eq!(last, Some(false));
        assert_eq!(back.get("chrome.exe"), Some(false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keys_and_values_ignore_case() {
        let s = Settings::parse("METHOD=VNI\nTone_Style=Modern\nHotKey=Alt+Z\nlanguage=EN\nTRACE=On\nspell_check=FALSE\nexcluded_apps=Game.EXE\n");
        assert_eq!(s.engine.method, InputMethod::Vni);
        assert_eq!(s.engine.tone_style, ToneStyle::Modern);
        assert_eq!(s.hotkey, Hotkey::AltZ);
        assert_eq!(s.language, Language::English);
        assert!(s.trace && !s.engine.spell_check);
        assert_eq!(s.excluded_apps, vec!["game.exe".to_string()]);
    }

    #[test]
    fn garbage_is_harmless() {
        let s = Settings::parse("method=klingon\nhotkey=\x01\nfree_marking=maybe\n=\n[x]\nexcluded_apps=;;a\\b;ok.exe\n");
        let d = Settings { excluded_apps: vec!["ok.exe".into()], ..Settings::default() };
        assert_eq!(s, d);
    }

    #[test]
    fn atomic_write_and_limits() {
        let dir = std::env::temp_dir().join(format!("vibekey-test-{}", std::process::id()));
        let p = Paths::locate(&dir, None);
        assert!(p.dir == dir);
        write_atomic(&p.ini, "method=vni\n").unwrap();
        assert_eq!(p.load_settings().engine.method, InputMethod::Vni);
        std::fs::write(&p.macros, vec![b'a'; 300_000]).unwrap();
        assert!(p.load_macros().is_empty());
        // The editor must not treat a file the loader refuses as an empty list.
        assert!(p.read_macros_for_edit().is_err());
        std::fs::remove_file(&p.macros).unwrap();
        assert_eq!(p.read_macros_for_edit().unwrap(), MACROS_TEMPLATE);
        write_atomic(&p.macros, "vn:Việt Nam\n").unwrap();
        assert_eq!(p.read_macros_for_edit().unwrap(), "vn:Việt Nam\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
