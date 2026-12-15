//! The typing mode VibeKey remembers between runs: the mode it was in when it
//! last ran, and the mode of each program the user switched in.
//!
//! The file is `vibekey.state`, next to `vibekey.ini`. It is rewritten by the
//! program, so it is kept apart from the settings the user edits. Parsing is
//! forgiving: a damaged or unknown line is skipped and never stops the load.

use std::fmt::Write;

/// Most programs remembered. When full, the one changed longest ago is dropped.
pub const MAX_APPS: usize = 256;
const MAX_EXE_LEN: usize = 64;

/// Vietnamese (`true`) or English (`false`) per program, least recently
/// changed first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModeMemory {
    apps: Vec<(String, bool)>,
}

fn valid_exe(exe: &str) -> bool {
    !exe.is_empty() && exe.len() <= MAX_EXE_LEN && !exe.contains(['\\', '/', ';', '=', '\n', '\r'])
}

fn mode_word(vietnamese: bool) -> &'static str {
    if vietnamese { "vi" } else { "en" }
}

fn parse_mode(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "vi" => Some(true),
        "en" => Some(false),
        _ => None,
    }
}

impl ModeMemory {
    /// Read the file text. Returns the mode of the last run (when the file has
    /// one) and the per-program modes.
    pub fn parse(text: &str) -> (Option<bool>, ModeMemory) {
        let mut last = None;
        let mut mem = ModeMemory::default();
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}').trim();
            let Some((k, v)) = line.split_once('=') else { continue };
            match k.trim().to_ascii_lowercase().as_str() {
                "mode" => last = parse_mode(v).or(last),
                "app" => {
                    if let Some((exe, mode)) = v.split_once(';') {
                        let exe = exe.trim().to_ascii_lowercase();
                        if let (true, Some(m)) = (valid_exe(&exe), parse_mode(mode)) {
                            mem.set(&exe, m);
                        }
                    }
                }
                _ => {}
            }
        }
        (last, mem)
    }

    /// The file text for `vietnamese`, the mode right now.
    pub fn to_text(&self, vietnamese: bool) -> String {
        let mut s = format!(
            "; VibeKey remembers the typing mode here. The program rewrites this file.\nmode={}\n",
            mode_word(vietnamese)
        );
        for (exe, m) in &self.apps {
            let _ = writeln!(s, "app={exe};{}", mode_word(*m));
        }
        s
    }

    pub fn get(&self, exe: &str) -> Option<bool> {
        self.apps.iter().find(|(e, _)| e == exe).map(|(_, m)| *m)
    }

    /// Remember `vietnamese` for `exe`. Returns true when that changed anything.
    pub fn set(&mut self, exe: &str, vietnamese: bool) -> bool {
        if !valid_exe(exe) {
            return false;
        }
        match self.apps.iter().position(|(e, _)| e == exe) {
            Some(i) if self.apps[i].1 == vietnamese => return false,
            Some(i) => {
                self.apps.remove(i);
            }
            None => {}
        }
        if self.apps.len() >= MAX_APPS {
            self.apps.remove(0);
        }
        self.apps.push((exe.to_string(), vietnamese));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut m = ModeMemory::default();
        assert!(m.set("chrome.exe", false));
        assert!(m.set("code.exe", true));
        let (last, back) = ModeMemory::parse(&m.to_text(false));
        assert_eq!(last, Some(false));
        assert_eq!(back, m);
        assert_eq!(back.get("chrome.exe"), Some(false));
        assert_eq!(back.get("code.exe"), Some(true));
        assert_eq!(back.get("other.exe"), None);
    }

    #[test]
    fn set_reports_changes_only() {
        let mut m = ModeMemory::default();
        assert!(m.set("a.exe", true));
        assert!(!m.set("a.exe", true));
        assert!(m.set("a.exe", false));
        assert_eq!(m.apps.len(), 1);
    }

    #[test]
    fn garbage_is_harmless() {
        let text = "\u{feff}mode=klingon\nmode=en\napp=;vi\napp=a\\b.exe;vi\napp=ok.exe;maybe\napp=Fine.EXE; VI \nnonsense\n=\napp\n";
        let (last, m) = ModeMemory::parse(text);
        assert_eq!(last, Some(false));
        assert_eq!(m.apps.len(), 1);
        assert_eq!(m.get("fine.exe"), Some(true));
        assert_eq!(ModeMemory::parse("").0, None);
    }

    #[test]
    fn oldest_entry_is_dropped_when_full() {
        let mut m = ModeMemory::default();
        for i in 0..MAX_APPS + 5 {
            assert!(m.set(&format!("app{i}.exe"), true));
        }
        assert_eq!(m.apps.len(), MAX_APPS);
        assert_eq!(m.get("app0.exe"), None);
        assert_eq!(m.get("app4.exe"), None);
        assert_eq!(m.get("app5.exe"), Some(true));
        // A change moves the entry to the "recent" end, so it outlives older ones.
        assert!(m.set("app5.exe", false));
        for i in 0..MAX_APPS - 1 {
            m.set(&format!("new{i}.exe"), true);
        }
        assert_eq!(m.get("app5.exe"), Some(false));
        assert_eq!(m.get("app6.exe"), None);
    }

    #[test]
    fn invalid_names_are_refused() {
        let mut m = ModeMemory::default();
        for bad in ["", "a;b.exe", "a=b.exe", "dir\\x.exe", "dir/x.exe", &"x".repeat(65)] {
            assert!(!m.set(bad, true), "{bad:?}");
        }
        assert_eq!(m.apps.len(), 0);
    }
}
