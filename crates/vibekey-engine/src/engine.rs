//! The typing engine: feed it characters, get back what to change on screen.

use crate::macros::MacroTable;
use crate::method::{Op, classify};
use crate::ortho::Check;
use crate::types::Config;
use crate::word::Word;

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
    /// Work space for the replay searches (`repair_raw`, `restore_keys`):
    /// a word to type trial key lists into, the state of the keys already
    /// agreed on, and the text a trial shows. Kept so no search allocates.
    trial: Word,
    prefix: Word,
    trial_text: String,
    /// `snaps[k]` is the word after typing the first `k` keys of the word
    /// being repaired.
    snaps: Vec<Word>,
    /// The word a Space just ended, kept as it was (and what it showed) while
    /// `held` is set. A Backspace that deletes that Space hands it back, so
    /// the user can carry on with the unfinished word (`this` + Space +
    /// Backspace + `s` undoes the tone like `thiss` does).
    prev: Word,
    prev_shown: String,
    held: bool,
}

/// Most typed keys a Backspace repair will search through, and the most keys
/// it will try to drop at once. The search tries every combination, so these
/// keep the work per Backspace small.
const REPAIR_MAX_KEYS: usize = 16;
const REPAIR_MAX_DROPS: usize = 3;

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
            trial: Word::default(),
            prefix: Word::default(),
            trial_text: String::with_capacity(64),
            snaps: Vec::new(),
            prev: Word::default(),
            prev_shown: String::with_capacity(64),
            held: false,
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
        self.held = false;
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
    ///
    /// When the key deletes the Space that has just ended a word, the word
    /// becomes the current one again: what is on screen before the caret is
    /// exactly what the engine showed for it.
    pub fn backspace(&mut self) -> Action<'_> {
        if self.word.is_empty() {
            if self.held {
                self.held = false;
                std::mem::swap(&mut self.word, &mut self.prev);
                std::mem::swap(&mut self.shown, &mut self.prev_shown);
            }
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
        self.show_scratch()
    }

    /// Make `scratch` the text on screen: swap it into `shown` and return the
    /// edit that turns the old text into it.
    fn show_scratch(&mut self) -> Action<'_> {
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
        let n = self.word.raw.len();
        if n == 0 || n > REPAIR_MAX_KEYS {
            return;
        }
        let mut keys = std::mem::take(&mut self.word.raw);
        self.snapshot_prefixes(&keys);
        if self.drop_lost_keys(&mut keys) {
            self.word.edited = false;
        }
        self.word.raw = keys;
    }

    /// Fill `snaps` with the word after each prefix of `keys` (the last key is
    /// never the start of a trial, so `keys.len()` states cover them all).
    fn snapshot_prefixes(&mut self, keys: &[char]) {
        let n = keys.len();
        while self.snaps.len() < n {
            self.snaps.push(Word::default());
        }
        self.snaps[0].clear();
        for k in 1..n {
            let (done, rest) = self.snaps.split_at_mut(k);
            rest[0].copy_from(&done[k - 1]);
            rest[0].replay(keys[k - 1], &self.cfg);
        }
    }

    /// Remove the fewest keys, latest first, whose removal makes `keys` type
    /// what `scratch` shows. Returns `false`, leaving `keys` alone, if no set
    /// of up to `REPAIR_MAX_DROPS` keys fits.
    fn drop_lost_keys(&mut self, keys: &mut Vec<char>) -> bool {
        let n = keys.len();
        for a in (0..n).rev() {
            if self.try_drop(keys, &[a]) {
                return true;
            }
        }
        if REPAIR_MAX_DROPS < 2 {
            return false;
        }
        for a in (1..n).rev() {
            for b in (0..a).rev() {
                if self.try_drop(keys, &[a, b]) {
                    return true;
                }
            }
        }
        if REPAIR_MAX_DROPS < 3 {
            return false;
        }
        for a in (2..n).rev() {
            for b in (1..a).rev() {
                for c in (0..b).rev() {
                    if self.try_drop(keys, &[a, b, c]) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Remove the keys at `drop` (descending) if typing the rest shows `scratch`.
    fn try_drop(&mut self, keys: &mut Vec<char>, drop: &[usize]) -> bool {
        if !self.replays_to(keys, drop) {
            return false;
        }
        // Descending order: each removal leaves the later indices valid.
        for &i in drop {
            keys.remove(i);
        }
        true
    }

    /// True when typing `keys` without the entries at `drop` into a fresh word
    /// shows exactly `scratch`. `drop` is in descending order, so its last
    /// entry is the first key that differs: the trial starts from
    /// `snaps[that index]` (the word after the keys before it) and types only
    /// the rest. Nothing is sent anywhere, so the word is only rendered once,
    /// at the end.
    fn replays_to(&mut self, keys: &[char], drop: &[usize]) -> bool {
        let first = drop[drop.len() - 1];
        self.trial.copy_from(&self.snaps[first]);
        for (i, &c) in keys.iter().enumerate().skip(first) {
            if !drop.contains(&i) {
                self.trial.replay(c, &self.cfg);
            }
        }
        self.trial.render_into(&mut self.trial_text, &self.cfg);
        self.trial_text == self.scratch
    }

    /// The keys to put back when a non-Vietnamese word ends: everything typed,
    /// except tone keys that a later key replaced (typing `j` then `s` leaves
    /// only the `s` on screen). A key is dropped only if typing the rest still
    /// shows the same text.
    fn restore_keys(&mut self) -> String {
        let mut keys = self.word.raw.clone();
        // `prefix` holds the word after typing `keys[..i]`. Dropping `keys[i]`
        // only changes what comes after it, so each trial starts from there.
        self.prefix.clear();
        let mut i = 0;
        while i < keys.len() && keys.len() <= MAX_WORD {
            if matches!(classify(self.cfg.method, keys[i]), Op::Tone(_)) {
                self.trial.copy_from(&self.prefix);
                for &c in &keys[i + 1..] {
                    self.trial.replay(c, &self.cfg);
                }
                self.trial.render_into(&mut self.trial_text, &self.cfg);
                if self.trial_text == self.shown {
                    keys.remove(i);
                    continue;
                }
            }
            self.prefix.replay(keys[i], &self.cfg);
            i += 1;
        }
        keys.into_iter().collect()
    }

    fn process(&mut self, c: char, vietnamese_keys: bool) -> Action<'_> {
        // Any key typed after the Space (a second Space included) means the
        // old word is no longer right before the caret.
        self.held = false;
        if self.word.letters.len() >= MAX_WORD {
            self.reset();
        }
        if !self.word.feed(c, vietnamese_keys, &self.cfg) {
            return self.word_break(c);
        }

        self.word.render_into(&mut self.scratch, &self.cfg);
        if self.word.ends_in_bracket() {
            let (backspaces, at) = diff(&self.shown, &self.scratch);
            self.reset();
            return Action::Replace {
                backspaces,
                text: &self.scratch[at..],
                resend: false,
            };
        }
        // The plain key is enough when the word only grew by the key itself.
        let mut buf = [0u8; 4];
        let typed: &str = c.encode_utf8(&mut buf);
        if self.scratch.strip_prefix(self.shown.as_str()) == Some(typed) {
            std::mem::swap(&mut self.shown, &mut self.scratch);
            return Action::Pass;
        }
        self.show_scratch()
    }

    /// A character that ends the word: expand a macro, restore the typed keys
    /// of a non-Vietnamese word, or just start over. `c` is the key that ends
    /// the word.
    ///
    /// A word that a Space ends and that stays as it is on screen is held, so
    /// a Backspace on that Space can bring it back. It is not held after a
    /// macro or a restore (the screen no longer matches the word's state), nor
    /// for Enter, Tab or punctuation.
    fn word_break(&mut self, c: char) -> Action<'_> {
        let replacement = self.replacement();
        let backspaces = self.shown.chars().count();
        let hold = c == ' ' && replacement.is_none() && !self.word.is_empty();
        if hold {
            std::mem::swap(&mut self.word, &mut self.prev);
            std::mem::swap(&mut self.shown, &mut self.prev_shown);
        }
        self.reset();
        self.held = hold;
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

    /// The text that takes the place of the ending word: a macro expansion,
    /// or the typed keys of a word that is not Vietnamese. `None` keeps it.
    fn replacement(&mut self) -> Option<String> {
        if self.word.is_empty() {
            return None;
        }
        if self.cfg.macros_enabled {
            if let Some(text) = self.macros.expand(&self.shown, self.cfg.macro_auto_case) {
                return Some(text);
            }
        }
        // A word with no vowel (QĐND, HĐND) is an abbreviation: the stroke in
        // it was typed on purpose, so it is not put back.
        let restore = self.cfg.auto_restore
            && !self.word.edited
            && self.word.has_vowel()
            && self.word.has_marks()
            && (self.word.foreign || self.word.validity() != Check::Valid);
        if !restore {
            return None;
        }
        let raw = self.restore_keys();
        (raw != self.shown).then_some(raw)
    }
}
