//! The typing engine: feed it characters, get back what to change on screen.

use crate::macros::MacroTable;
use crate::method::{Op, classify};
use crate::ortho::Check;
use crate::types::{Config, Letter};
use crate::word::{Outcome, Word};

/// Longest word the engine tracks. A longer one is treated as if the user had
/// started a new word, so memory use is fixed.
pub const MAX_WORD: usize = 40;

/// What the caller must do with the key it just fed in.
#[derive(Debug, PartialEq, Eq)]
pub enum Action<'a> {
    /// Let the key through unchanged.
    Pass,
    /// Swallow the key. Delete `backspaces` characters before the caret, type
    /// `text`, and then, if `resend` is set, send the original key as well
    /// (used for space, Enter and punctuation that end a word).
    Replace {
        backspaces: usize,
        text: &'a str,
        resend: bool,
    },
}

pub struct Engine {
    cfg: Config,
    word: Word,
    /// What the current word looks like on screen.
    shown: String,
    scratch: String,
    macros: MacroTable,
}

fn is_word_break(c: char) -> bool {
    c.is_ascii() && !c.is_ascii_alphanumeric()
}

/// (characters to delete, byte offset in `new` where typing starts)
fn diff(old: &str, new: &str) -> (usize, usize) {
    let mut common_bytes = 0;
    let mut common_chars = 0;
    let mut a = old.chars();
    for (i, nc) in new.char_indices() {
        match a.next() {
            Some(oc) if oc == nc => {
                common_bytes = i + nc.len_utf8();
                common_chars += 1;
            }
            _ => break,
        }
    }
    (old.chars().count() - common_chars, common_bytes)
}

impl Engine {
    pub fn new(cfg: Config) -> Self {
        Engine {
            cfg,
            word: Word::default(),
            shown: String::with_capacity(64),
            scratch: String::with_capacity(64),
            macros: MacroTable::new(),
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn set_config(&mut self, cfg: Config) {
        self.cfg = cfg;
        self.reset();
    }

    pub fn set_macros(&mut self, m: MacroTable) {
        self.macros = m;
    }

    /// Forget the current word (caret moved, focus changed, Ctrl+key, ...).
    pub fn reset(&mut self) {
        self.word.clear();
        self.shown.clear();
    }

    /// The text the engine believes is on screen for the current word.
    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// A typed character that may be a Vietnamese key.
    pub fn key(&mut self, c: char) -> Action<'_> {
        self.process(c, true)
    }

    /// A typed character that must be taken literally (numeric keypad).
    pub fn literal(&mut self, c: char) -> Action<'_> {
        self.process(c, false)
    }

    /// The user pressed Backspace. Returns `Pass` when the plain key is
    /// enough, or a replacement when removing the letter moves a tone mark.
    pub fn backspace(&mut self) -> Action<'_> {
        if self.word.is_empty() {
            return Action::Pass;
        }
        self.word.backspace(&self.cfg);
        self.word.render_into(&mut self.scratch, &self.cfg);
        // What the screen shows once the plain Backspace has been applied.
        let mut expected = self.shown.clone();
        expected.pop();
        if expected == self.scratch {
            std::mem::swap(&mut self.shown, &mut self.scratch);
            return Action::Pass;
        }
        let (backspaces, at) = diff(&self.shown, &self.scratch);
        std::mem::swap(&mut self.shown, &mut self.scratch);
        Action::Replace {
            backspaces,
            text: &self.shown[at..],
            resend: false,
        }
    }

    fn process(&mut self, c: char, vietnamese_keys: bool) -> Action<'_> {
        if self.word.letters.len() >= MAX_WORD {
            self.reset();
        }
        let op = if vietnamese_keys {
            classify(self.cfg.method, c)
        } else {
            Op::None
        };

        let outcome = if op == Op::None || self.word.foreign {
            Outcome::NotApplicable
        } else {
            match op {
                Op::Tone(t) => self.word.apply_tone(t, &self.cfg),
                Op::Roof(t) => self.word.apply_roof(t, &self.cfg),
                Op::Hook(k) => self.word.apply_hook(k, c, &self.cfg),
                Op::Stroke => self.word.apply_stroke(),
                Op::Insert(l) => self.insert(l),
                Op::None => Outcome::NotApplicable,
            }
        };

        match outcome {
            Outcome::Applied => self.word.raw.push(c),
            Outcome::Undone => {
                self.word.raw.push(c);
                self.word.push_literal(c, &self.cfg);
                self.word.foreign = true;
            }
            Outcome::Reverted => {
                self.word.raw.push(c);
                self.word.foreign = true;
            }
            Outcome::NotApplicable => {
                if is_word_break(c) {
                    return self.word_break(c);
                }
                self.word.raw.push(c);
                self.word.push_literal(c, &self.cfg);
            }
        }

        self.word.render_into(&mut self.scratch, &self.cfg);
        let (backspaces, at) = diff(&self.shown, &self.scratch);
        let mut buf = [0u8; 4];
        let typed: &str = c.encode_utf8(&mut buf);
        let pass = backspaces == 0 && &self.scratch[at..] == typed;
        std::mem::swap(&mut self.shown, &mut self.scratch);
        if pass {
            Action::Pass
        } else {
            Action::Replace {
                backspaces,
                text: &self.shown[at..],
                resend: false,
            }
        }
    }

    fn insert(&mut self, l: Letter) -> Outcome {
        self.word.letters.push(l);
        if self.cfg.spell_check && self.word.validity() == Check::Invalid {
            self.word.foreign = true;
        }
        Outcome::Applied
    }

    /// A character that ends the word: expand a macro, restore the typed keys
    /// of a non-Vietnamese word, or just start over.
    fn word_break(&mut self, _c: char) -> Action<'_> {
        let backspaces = self.shown.chars().count();
        let mut replacement: Option<String> = None;

        if !self.word.is_empty() {
            if self.cfg.macros_enabled {
                replacement = self.macros.expand(&self.shown, self.cfg.macro_auto_case);
            }
            if replacement.is_none()
                && self.cfg.auto_restore
                && !self.word.edited
                && self.word.has_marks()
                && (self.word.foreign || self.word.validity() != Check::Valid)
            {
                let raw: String = self.word.raw.iter().collect();
                if raw != self.shown {
                    replacement = Some(raw);
                }
            }
        }

        self.reset();
        match replacement {
            Some(text) => {
                self.scratch = text;
                Action::Replace {
                    backspaces,
                    text: &self.scratch,
                    resend: true,
                }
            }
            None => Action::Pass,
        }
    }
}
