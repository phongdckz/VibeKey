//! The contents of `macros.txt` as the macro editor sees them.
//!
//! Every line of the file is kept, in order. Comments, blank lines and lines
//! the parser would skip stay as they are, so saving from the editor never
//! removes something the user wrote by hand. Only the macro lines are edited.

use vibekey_engine::{EntryError, MAX_ENTRIES, check_entry};

#[derive(Clone, PartialEq, Eq, Debug)]
enum Line {
    /// A comment, a blank line or a line the parser skips, kept verbatim.
    Raw(String),
    Entry { key: String, text: String },
}

/// What [`MacroFile::upsert`] did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Saved {
    Added(usize),
    Updated(usize),
}

/// Why [`MacroFile::upsert`] refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UpsertError {
    Invalid(EntryError),
    /// [`MAX_ENTRIES`] macros exist already.
    Full,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct MacroFile {
    lines: Vec<Line>,
}

impl MacroFile {
    /// Read the file with the same rules as the typing engine: the first
    /// `:` or tab splits key and text, and a later line with the same key
    /// replaces the earlier one.
    pub fn parse(text: &str) -> MacroFile {
        let mut f = MacroFile::default();
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}').trim_end();
            let entry = (!line.starts_with([';', '#']))
                .then(|| line.find([':', '\t']))
                .flatten()
                .map(|at| (line[..at].trim(), line[at + 1..].trim_start_matches([' ', '\t'])))
                .filter(|(k, v)| check_entry(k, v).is_ok());
            match entry {
                Some((key, text)) => match f.find(key) {
                    Some(i) => f.set_text(i, text),
                    None if f.len() < MAX_ENTRIES => f.lines.push(Line::Entry { key: key.into(), text: text.into() }),
                    None => f.lines.push(Line::Raw(line.into())),
                },
                None => f.lines.push(Line::Raw(line.into())),
            }
        }
        f
    }

    /// The text to write: one `key:text` line per macro.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for l in &self.lines {
            match l {
                Line::Raw(s) => out.push_str(s),
                Line::Entry { key, text } => {
                    out.push_str(key);
                    out.push(':');
                    out.push_str(text);
                }
            }
            out.push('\n');
        }
        out
    }

    /// Number of macros.
    pub fn len(&self) -> usize {
        self.lines.iter().filter(|l| matches!(l, Line::Entry { .. })).count()
    }

    /// The macros in file order.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.lines.iter().filter_map(|l| match l {
            Line::Entry { key, text } => Some((key.as_str(), text.as_str())),
            Line::Raw(_) => None,
        })
    }

    /// The `n`-th macro.
    pub fn entry(&self, n: usize) -> Option<(&str, &str)> {
        self.entries().nth(n)
    }

    /// Position of a macro among the macros.
    pub fn find(&self, key: &str) -> Option<usize> {
        self.entries().position(|(k, _)| k == key)
    }

    /// Add a macro, or change the text of the one with this key. Input is
    /// trimmed first, the way the parser trims it on the next load.
    pub fn upsert(&mut self, key: &str, text: &str) -> Result<Saved, UpsertError> {
        let (key, text) = (key.trim(), text.trim());
        check_entry(key, text).map_err(UpsertError::Invalid)?;
        if let Some(i) = self.find(key) {
            self.set_text(i, text);
            return Ok(Saved::Updated(i));
        }
        if self.len() >= MAX_ENTRIES {
            return Err(UpsertError::Full);
        }
        self.lines.push(Line::Entry { key: key.into(), text: text.into() });
        Ok(Saved::Added(self.len() - 1))
    }

    /// Remove the `n`-th macro.
    pub fn remove(&mut self, n: usize) -> bool {
        let at = self
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| matches!(l, Line::Entry { .. }))
            .nth(n)
            .map(|(i, _)| i);
        match at {
            Some(i) => {
                self.lines.remove(i);
                true
            }
            None => false,
        }
    }

    fn set_text(&mut self, n: usize, new_text: &str) {
        let mut seen = 0;
        for l in &mut self.lines {
            if let Line::Entry { text, .. } = l {
                if seen == n {
                    *text = new_text.to_string();
                    return;
                }
                seen += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vibekey_engine::MacroTable;

    const SAMPLE: &str = "; header\nvn:Việt Nam\n\n# note\nbad line\ntp\tthành phố\nvn:Vietnam\n";

    #[test]
    fn keeps_comments_and_unreadable_lines() {
        let f = MacroFile::parse(SAMPLE);
        assert_eq!(f.len(), 2);
        // A later duplicate wins, in the position of the first one.
        assert_eq!(f.entry(0), Some(("vn", "Vietnam")));
        assert_eq!(f.entry(1), Some(("tp", "thành phố")));
        assert_eq!(f.to_text(), "; header\nvn:Vietnam\n\n# note\nbad line\ntp:thành phố\n");
    }

    #[test]
    fn edit_add_remove() {
        let mut f = MacroFile::parse(SAMPLE);
        assert_eq!(f.upsert(" tp ", " thành phố Hồ Chí Minh "), Ok(Saved::Updated(1)));
        assert_eq!(f.upsert("btw", "by the way"), Ok(Saved::Added(2)));
        assert!(f.remove(0));
        assert!(!f.remove(5));
        assert_eq!(f.to_text(), "; header\n\n# note\nbad line\ntp:thành phố Hồ Chí Minh\nbtw:by the way\n");
    }

    #[test]
    fn refuses_what_the_parser_would_drop() {
        let mut f = MacroFile::default();
        assert_eq!(f.upsert("a:b", "x"), Err(UpsertError::Invalid(EntryError::KeyInvalidChar)));
        assert_eq!(f.upsert("#a", "x"), Err(UpsertError::Invalid(EntryError::KeyStartsWithMark)));
        assert_eq!(f.upsert("a", "  "), Err(UpsertError::Invalid(EntryError::EmptyText)));
        assert_eq!(f.len(), 0);
    }

    #[test]
    fn full_table() {
        let mut f = MacroFile::default();
        for i in 0..MAX_ENTRIES {
            f.upsert(&format!("k{i}"), "x").unwrap();
        }
        assert_eq!(f.upsert("extra", "x"), Err(UpsertError::Full));
        assert_eq!(f.upsert("k0", "y"), Ok(Saved::Updated(0)));
    }

    #[test]
    fn written_text_reads_back_the_same() {
        let mut f = MacroFile::parse(SAMPLE);
        f.upsert("time", "10:30 sáng").unwrap();
        let text = f.to_text();
        assert_eq!(MacroFile::parse(&text), f);
        let t = MacroTable::parse(&text);
        assert_eq!(t.len(), 3);
        assert_eq!(t.skipped, 1);
        assert_eq!(t.expand("time", false).as_deref(), Some("10:30 sáng"));
    }
}
