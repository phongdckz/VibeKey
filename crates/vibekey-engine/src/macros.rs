//! Text-expansion macros ("vn" -> "Việt Nam").

use std::collections::HashMap;

pub const MAX_KEY_CHARS: usize = 32;
pub const MAX_TEXT_CHARS: usize = 1024;
pub const MAX_ENTRIES: usize = 4096;

#[derive(Default, Clone, Debug)]
pub struct MacroTable {
    map: HashMap<String, String>,
    /// Number of lines that were rejected while parsing.
    pub skipped: usize,
}

impl MacroTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Parse one macro per line: `key:expansion` (or `key<TAB>expansion`).
    /// Blank lines and lines starting with `;` or `#` are ignored. Over-long
    /// keys or texts and entries beyond [`MAX_ENTRIES`] are skipped, so a
    /// hostile or corrupt file cannot make the typing path misbehave.
    pub fn parse(text: &str) -> Self {
        let mut t = MacroTable::new();
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}').trim_end();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            let Some(at) = line.find([':', '\t']) else {
                t.skipped += 1;
                continue;
            };
            let key = line[..at].trim();
            let val = line[at + 1..].trim_start_matches([' ', '\t']);
            let key_len = key.chars().count();
            if key_len == 0
                || key_len > MAX_KEY_CHARS
                || val.is_empty()
                || val.chars().count() > MAX_TEXT_CHARS
                || key.chars().any(|c| c.is_control() || c.is_whitespace())
                || val.chars().any(|c| c.is_control())
                || (t.map.len() >= MAX_ENTRIES && !t.map.contains_key(key))
            {
                t.skipped += 1;
                continue;
            }
            t.map.insert(key.to_string(), val.to_string());
        }
        t
    }

    /// Expansion for a typed word, or `None`.
    pub fn expand(&self, typed: &str, auto_case: bool) -> Option<String> {
        if self.map.is_empty() || typed.is_empty() {
            return None;
        }
        if let Some(v) = self.map.get(typed) {
            return Some(v.clone());
        }
        if !auto_case {
            return None;
        }
        let lower = typed.to_lowercase();
        let v = self.map.get(&lower)?;
        let letters = typed.chars().filter(|c| c.is_alphabetic()).count();
        let all_upper = letters >= 2 && typed.chars().all(|c| !c.is_lowercase());
        if all_upper {
            return Some(v.to_uppercase());
        }
        if typed.chars().next().is_some_and(|c| c.is_uppercase()) {
            let mut it = v.chars();
            let first: String = it.next()?.to_uppercase().collect();
            return Some(first + it.as_str());
        }
        Some(v.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_expand() {
        let t = MacroTable::parse("; comment\nvn:Việt Nam\ntp\tthành phố\nbad line\n:x\n");
        assert_eq!(t.len(), 2);
        assert_eq!(t.skipped, 2);
        assert_eq!(t.expand("vn", true).as_deref(), Some("Việt Nam"));
        assert_eq!(t.expand("VN", true).as_deref(), Some("VIỆT NAM"));
        assert_eq!(t.expand("Tp", true).as_deref(), Some("Thành phố"));
        assert_eq!(t.expand("VN", false), None);
        assert_eq!(t.expand("xx", true), None);
    }

    #[test]
    fn limits() {
        let long = "k".repeat(40);
        let t = MacroTable::parse(&format!("{long}:a\nok:{}\n", "z".repeat(2000)));
        assert!(t.is_empty());
        assert_eq!(t.skipped, 2);
    }
}
