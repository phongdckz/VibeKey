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
    /// A second engine used to check which typed keys produce a given text
    /// (built on first use).
    probe: Option<Box<Engine>>,
}

/// Most typed keys a Backspace repair will search through, and the most keys
/// it will try to drop at once. The search tries every combination, so these
/// keep the work per Backspace small.
const REPAIR_MAX_KEYS: usize = 16;
const REPAIR_MAX_DROPS: usize = 3;

/// True when typing `keys` into a fresh word shows exactly `want`.
fn replays_to(probe: &mut Option<Box<Engine>>, cfg: &Config, keys: &[char], want: &str) -> bool {
    let mut p = probe.take().unwrap_or_else(|| Box::new(Engine::new(cfg.clone())));
    p.cfg = Config {
        macros_enabled: false,
        ..cfg.clone()
    };
    p.reset();
    for &c in keys {
        p.process(c, true);
    }
    let ok = p.shown == want;
    *probe = Some(p);
    ok
}

/// `keys` without the entries at `drop` (indices, any order).
fn without(keys: &[char], drop: &[usize]) -> Vec<char> {
    keys.iter()
        .enumerate()
        .filter(|(i, _)| !drop.contains(i))
        .map(|(_, c)| *c)
        .collect()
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
            probe: None,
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
        let was_edited = self.word.edited;
        self.word.backspace(&self.cfg);
        self.word.render_into(&mut self.scratch, &self.cfg);
        if self.word.edited && !was_edited {
            self.repair_raw();
        }
        // What the screen shows once the plain Backspace has been applied:
        // `shown` without its last character.
        let keep = self.shown.char_indices().next_back().map_or(0, |(i, _)| i);
        if self.shown[..keep] == *self.scratch {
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

    /// After a Backspace that left a tone or mark in the word, find which of
    /// the typed keys the deleted letters came from. Drops up to
    /// `REPAIR_MAX_DROPS` keys, latest first, and accepts a list only if typing
    /// it again shows exactly what is on screen, so a wrong guess is never
    /// kept. If nothing fits, the word stays marked `edited` (no restore).
    fn repair_raw(&mut self) {
        let keys = &self.word.raw;
        let n = keys.len();
        if n == 0 || n > REPAIR_MAX_KEYS {
            return;
        }
        let mut found = None;
        let mut try_drop = |probe: &mut Option<Box<Engine>>, drop: &[usize]| {
            let trial = without(keys, drop);
            if replays_to(probe, &self.cfg, &trial, &self.scratch) {
                found = Some(trial);
                return true;
            }
            false
        };
        'search: {
            for a in (0..n).rev() {
                if try_drop(&mut self.probe, &[a]) {
                    break 'search;
                }
            }
            if REPAIR_MAX_DROPS < 2 {
                break 'search;
            }
            for a in (1..n).rev() {
                for b in (0..a).rev() {
                    if try_drop(&mut self.probe, &[a, b]) {
                        break 'search;
                    }
                }
            }
            if REPAIR_MAX_DROPS < 3 {
                break 'search;
            }
            for a in (2..n).rev() {
                for b in (1..a).rev() {
                    for c in (0..b).rev() {
                        if try_drop(&mut self.probe, &[a, b, c]) {
                            break 'search;
                        }
                    }
                }
            }
        }
        if let Some(trial) = found {
            self.word.raw = trial;
            self.word.edited = false;
        }
    }

    /// The keys to put back when a non-Vietnamese word ends: everything typed,
    /// except tone keys that a later key replaced (typing `j` then `s` leaves
    /// only the `s` on screen). A key is dropped only if typing the rest still
    /// shows the same text.
    fn restore_keys(&mut self) -> String {
        let mut keys = self.word.raw.clone();
        let mut i = 0;
        while i < keys.len() && keys.len() <= MAX_WORD {
            if matches!(classify(self.cfg.method, keys[i]), Op::Tone(_)) {
                let trial = without(&keys, &[i]);
                if replays_to(&mut self.probe, &self.cfg, &trial, &self.shown) {
                    keys = trial;
                    continue;
                }
            }
            i += 1;
        }
        keys.into_iter().collect()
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
                let raw = self.restore_keys();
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
