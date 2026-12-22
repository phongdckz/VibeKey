//! The word currently being typed and the transformations that can be applied
//! to it. All tone placement is derived when rendering, so no transformation
//! has to move a tone mark by hand.

use crate::engine::MAX_WORD;
use crate::glyph::glyph;
use crate::method::{HookKind, Op, classify};
use crate::ortho::{Check, check, segment, tone_index};
use crate::types::{Config, Letter, Mark, Tone};

/// How a stroke key acts on the last letter of a vowelless word.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stroke {
    None,
    Add,
    Undo,
}

/// Result of trying to apply a transformation key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Outcome {
    /// The word changed; the key itself is not a letter.
    Applied,
    /// The key undid an earlier transformation and must now be typed as a
    /// plain character (`ass` -> `as`).
    Undone,
    /// The key undid a letter it had created itself (`w` -> `ư` -> `w`). The
    /// restored letter already stands for the key, so nothing more is typed
    /// (`ww` -> `w`).
    Reverted,
    /// The key does not apply here; treat it as an ordinary character.
    NotApplicable,
}

#[derive(Default)]
pub(crate) struct Word {
    pub letters: Vec<Letter>,
    pub tone: Tone,
    /// Not Vietnamese (or undone): transformation keys are plain characters
    /// until the word ends or the offending letter is deleted.
    pub foreign: bool,
    /// Every key typed in this word, for restoring.
    pub raw: Vec<char>,
    /// A Backspace left a tone or mark in the word, so the raw keys no longer
    /// match the text and the word is not restored.
    pub edited: bool,
}

/// True for a character that ends the word being typed.
pub(crate) fn is_word_break(c: char) -> bool {
    c.is_ascii() && !c.is_ascii_alphanumeric()
}

impl Word {
    pub fn clear(&mut self) {
        self.letters.clear();
        self.raw.clear();
        self.tone = Tone::None;
        self.foreign = false;
        self.edited = false;
    }

    pub fn is_empty(&self) -> bool {
        self.letters.is_empty()
    }

    /// Make `self` a copy of `other`, reusing the buffers already allocated.
    pub fn copy_from(&mut self, other: &Word) {
        self.letters.clear();
        self.letters.extend_from_slice(&other.letters);
        self.raw.clear();
        self.raw.extend_from_slice(&other.raw);
        self.tone = other.tone;
        self.foreign = other.foreign;
        self.edited = other.edited;
    }

    /// Apply one typed key to the word without rendering anything. Returns
    /// `false`, leaving the word untouched, when the key ends the word. The
    /// caller has already started a new word if this one was full.
    pub fn feed(&mut self, c: char, vietnamese_keys: bool, cfg: &Config) -> bool {
        let op = if vietnamese_keys {
            classify(cfg.method, c)
        } else {
            Op::None
        };
        let outcome = match op {
            // `[[` -> `[`, also when the `ơ` it made left the word foreign.
            Op::Insert(l) if self.doubles_bracket(l, cfg) => {
                self.letters.pop();
                self.letters.push(Letter::plain(c));
                Outcome::Reverted
            }
            // Abbreviations (QĐND, HĐND) are not syllables, so the word is
            // foreign by now, yet `dd` inside them still means `đ`.
            Op::Stroke if self.foreign && self.abbreviation_stroke() != Stroke::None => self.apply_stroke(cfg),
            _ if self.foreign => Outcome::NotApplicable,
            Op::Tone(t) => self.apply_tone(t, cfg),
            Op::Roof(t) => self.apply_roof(t, cfg),
            Op::Hook(k) => self.apply_hook(k, c, cfg),
            Op::Stroke => self.apply_stroke(cfg),
            Op::Insert(l) => self.insert(l, cfg),
            Op::None => Outcome::NotApplicable,
        };
        match outcome {
            Outcome::Applied => self.raw.push(c),
            Outcome::Undone => {
                self.raw.push(c);
                self.push_literal(c, cfg);
                self.foreign = true;
            }
            Outcome::Reverted => {
                self.raw.push(c);
                self.foreign = true;
            }
            Outcome::NotApplicable => {
                if is_word_break(c) {
                    return false;
                }
                self.raw.push(c);
                self.push_literal(c, cfg);
            }
        }
        true
    }

    /// Type one key of a recorded word again, exactly as `Engine::key` would
    /// (including starting over when the word is full). `raw` can hold a key
    /// that ends a word: Telex `[` is a letter while the word is Vietnamese
    /// but plain punctuation once an earlier dropped key has made the word
    /// foreign. As in `Engine::key`, such a key ends the word, so a new one
    /// starts.
    pub fn replay(&mut self, c: char, cfg: &Config) {
        if self.letters.len() >= MAX_WORD {
            self.clear();
        }
        if !self.feed(c, true, cfg) || self.ends_in_bracket() {
            self.clear();
        }
    }

    /// True right after a doubled bracket key typed the bracket itself. It is
    /// punctuation, so the word ends with it already on screen.
    pub fn ends_in_bracket(&self) -> bool {
        self.letters.last().is_some_and(|l| matches!(l.base, '[' | ']' | '{' | '}'))
    }

    /// True when the previous key was the same bracket key as the one that
    /// types `l`, with or without Shift (`{[` doubles like `[[`).
    fn doubles_bracket(&self, l: Letter, cfg: &Config) -> bool {
        let previous = self.raw.last().map(|&k| classify(cfg.method, k));
        matches!(previous, Some(Op::Insert(p)) if p.base == l.base && self.letters.last() == Some(&p))
    }

    fn insert(&mut self, l: Letter, cfg: &Config) -> Outcome {
        self.letters.push(l);
        if !self.acceptable(cfg) {
            self.foreign = true;
        }
        Outcome::Applied
    }

    pub fn render_into(&self, out: &mut String, cfg: &Config) {
        out.clear();
        let ti = if self.tone != Tone::None {
            tone_index(&self.letters, cfg.tone_style)
        } else {
            None
        };
        for (i, l) in self.letters.iter().enumerate() {
            let t = if Some(i) == ti { self.tone } else { Tone::None };
            out.push(glyph(l, t));
        }
    }

    pub fn validity(&self) -> Check {
        check(&self.letters, self.tone)
    }

    fn acceptable(&self, cfg: &Config) -> bool {
        !cfg.spell_check || self.validity() != Check::Invalid
    }

    /// True when the word has a vowel letter (a syllable nucleus).
    pub fn has_vowel(&self) -> bool {
        self.letters.iter().any(Letter::is_vowel)
    }

    /// True when the text on screen differs from the keys typed because of
    /// Vietnamese marks.
    pub fn has_marks(&self) -> bool {
        self.tone != Tone::None || self.letters.iter().any(|l| l.mark != Mark::None)
    }

    pub fn push_literal(&mut self, c: char, cfg: &Config) {
        // "uơ" is only a word on its own (thuở). With a final consonant it must
        // be "ươ" (thương), so widen the horn.
        if c.is_ascii_alphabetic() && !Letter::plain(c).is_vowel() {
            let seg = segment(&self.letters);
            if seg.nuc.len() == 2 && seg.fin.is_empty() {
                let i = seg.nuc.start;
                let (u, o) = (self.letters[i], self.letters[i + 1]);
                if u.base == 'u' && u.mark == Mark::None && o.base == 'o' && o.mark == Mark::Horn {
                    self.letters[i].mark = Mark::Horn;
                }
            }
        }
        self.letters.push(Letter::plain(c));
        if !c.is_ascii_alphabetic() || !self.acceptable(cfg) {
            self.foreign = true;
        }
    }

    pub fn backspace(&mut self, cfg: &Config) {
        self.letters.pop();
        if self.letters.is_empty() || segment(&self.letters).nuc.is_empty() {
            self.tone = Tone::None;
        }
        self.foreign = self.letters.iter().any(|l| !l.base.is_ascii_alphabetic()) || !self.acceptable(cfg);
        self.resync_raw();
    }

    /// After a Backspace, make `raw` match the letters again when that can be
    /// done exactly: with no tone and no mark left, every letter came from one
    /// key, so the keys are the letters spelled back (a lone Telex `w` that
    /// became `u` + horn is `w` again). If a mark survived, the keys behind it
    /// are not known, so `raw` is left alone and `edited` stops restoring.
    fn resync_raw(&mut self) {
        let spellable = self.tone == Tone::None
            && self
                .letters
                .iter()
                .all(|l| l.mark == Mark::None || (l.synth && l.mark == Mark::Horn));
        if !spellable {
            self.edited = true;
            return;
        }
        self.raw.clear();
        for l in &self.letters {
            let c = if l.synth {
                if l.upper { 'W' } else { 'w' }
            } else {
                glyph(l, Tone::None)
            };
            self.raw.push(c);
        }
        self.edited = false;
    }

    /// Replace up to two letters and optionally the tone; keep the change only
    /// if the word is still acceptable.
    fn try_edit(&mut self, cfg: &Config, edits: &[(usize, Letter)], tone: Option<Tone>) -> bool {
        let mut saved = [(0usize, Letter::plain('a')); 2];
        for (k, (i, l)) in edits.iter().enumerate() {
            saved[k] = (*i, self.letters[*i]);
            self.letters[*i] = *l;
        }
        let old_tone = self.tone;
        if let Some(t) = tone {
            self.tone = t;
        }
        if self.acceptable(cfg) {
            return true;
        }
        for (i, l) in saved.iter().take(edits.len()) {
            self.letters[*i] = *l;
        }
        self.tone = old_tone;
        false
    }

    pub fn apply_tone(&mut self, t: Tone, cfg: &Config) -> Outcome {
        if segment(&self.letters).nuc.is_empty() {
            return Outcome::NotApplicable;
        }
        if t == Tone::None {
            if self.tone == Tone::None {
                return Outcome::NotApplicable;
            }
            self.tone = Tone::None;
            return Outcome::Applied;
        }
        if self.tone == t {
            self.tone = Tone::None;
            return Outcome::Undone;
        }
        if self.try_edit(cfg, &[], Some(t)) {
            Outcome::Applied
        } else {
            Outcome::NotApplicable
        }
    }

    /// What a stroke key does to the end of a word that has no vowel yet and
    /// is longer than one letter (an abbreviation such as `qdnd`). Only a
    /// `d` right before the key counts, and not one that is the second of two
    /// plain `d` (that pair was just undone: `qddd` -> `qdd`). English words
    /// with `dd` (add, odd, middle) always have a vowel before it.
    fn abbreviation_stroke(&self) -> Stroke {
        let n = self.letters.len();
        if n < 2 || self.letters.iter().any(Letter::is_vowel) {
            return Stroke::None;
        }
        let last = self.letters[n - 1];
        if last.base != 'd' {
            return Stroke::None;
        }
        match last.mark {
            Mark::None if !(self.letters[n - 2].base == 'd' && self.letters[n - 2].mark == Mark::None) => Stroke::Add,
            Mark::Stroke => Stroke::Undo,
            _ => Stroke::None,
        }
    }

    /// `dd` -> đ. In a syllable only the first letter can take the bar. Typed
    /// right after it, the key always applies. Typed later (`dud` -> đu,
    /// `duowcjd` -> được) it applies only with `free_marking`, and only when
    /// the word is still a valid syllable (so `dead` stays `dead`). Vietnamese
    /// has no final `d`, so the key cannot be a plain letter there anyway.
    ///
    /// Undoing is only done right after the letter: a later key after `đ...`
    /// is a plain character, otherwise `ddud` would silently drop the bar.
    /// The one exception is a vowelless abbreviation, see `abbreviation_stroke`.
    pub fn apply_stroke(&mut self, cfg: &Config) -> Outcome {
        match self.abbreviation_stroke() {
            Stroke::Add => {
                let last = self.letters.len() - 1;
                self.letters[last].mark = Mark::Stroke;
                return Outcome::Applied;
            }
            Stroke::Undo => {
                let last = self.letters.len() - 1;
                self.letters[last].mark = Mark::None;
                return Outcome::Undone;
            }
            Stroke::None => {}
        }
        let adjacent = self.letters.len() == 1;
        let Some(first) = self.letters.first().copied() else {
            return Outcome::NotApplicable;
        };
        if first.base != 'd' || (!adjacent && !cfg.free_marking) {
            return Outcome::NotApplicable;
        }
        match first.mark {
            Mark::None if adjacent => {
                self.letters[0].mark = Mark::Stroke;
                Outcome::Applied
            }
            Mark::None => {
                if self.try_edit(cfg, &[(0, Letter { mark: Mark::Stroke, ..first })], None) {
                    Outcome::Applied
                } else {
                    Outcome::NotApplicable
                }
            }
            Mark::Stroke if adjacent => {
                self.letters[0].mark = Mark::None;
                Outcome::Undone
            }
            _ => Outcome::NotApplicable,
        }
    }

    /// Circumflex on a, e, o.
    pub fn apply_roof(&mut self, target: Option<char>, cfg: &Config) -> Outcome {
        let nuc = segment(&self.letters).nuc;
        let last = self.letters.len().wrapping_sub(1);
        for i in nuc.rev() {
            let l = self.letters[i];
            if !matches!(l.base, 'a' | 'e' | 'o') || target.is_some_and(|t| t != l.base) {
                continue;
            }
            if !cfg.free_marking && i != last {
                continue;
            }
            if l.mark == Mark::Circumflex {
                self.letters[i].mark = Mark::None;
                return Outcome::Undone;
            }
            let mut with_roof = l;
            with_roof.mark = Mark::Circumflex;
            // "ươ" + o -> "uô"
            let after_uo = l.base == 'o'
                && l.mark == Mark::Horn
                && i > 0
                && self.letters[i - 1].base == 'u'
                && self.letters[i - 1].mark == Mark::Horn;
            let ok = if after_uo {
                let mut u = self.letters[i - 1];
                u.mark = Mark::None;
                self.try_edit(cfg, &[(i - 1, u), (i, with_roof)], None)
            } else {
                self.try_edit(cfg, &[(i, with_roof)], None)
            };
            if ok {
                return Outcome::Applied;
            }
        }
        Outcome::NotApplicable
    }

    /// Horn (ơ ư) and breve (ă).
    pub fn apply_hook(&mut self, kind: HookKind, key: char, cfg: &Config) -> Outcome {
        let seg = segment(&self.letters);
        let nuc = seg.nuc.clone();
        let last = self.letters.len().wrapping_sub(1);

        if nuc.is_empty() {
            if kind == HookKind::StandaloneW {
                self.letters.push(Letter {
                    base: 'u',
                    mark: Mark::Horn,
                    upper: key.is_uppercase(),
                    synth: true,
                });
                if self.acceptable(cfg) {
                    return Outcome::Applied;
                }
                self.letters.pop();
            }
            return Outcome::NotApplicable;
        }

        // "uo" -> "ươ" (or "uơ" after "th" with nothing following: thuở).
        if kind != HookKind::Breve && nuc.len() >= 2 {
            let pair = (nuc.start..nuc.end - 1).find(|&i| {
                let (u, o) = (self.letters[i], self.letters[i + 1]);
                u.base == 'u'
                    && matches!(u.mark, Mark::None | Mark::Horn)
                    && o.base == 'o'
                    && matches!(o.mark, Mark::None | Mark::Horn | Mark::Circumflex)
            });
            if let Some(i) = pair {
                if !cfg.free_marking && i + 1 != last {
                    return Outcome::NotApplicable;
                }
                let (mut u, mut o) = (self.letters[i], self.letters[i + 1]);
                let th = seg.fin.is_empty()
                    && nuc.len() == 2
                    && self.letters.len() == 4
                    && self.letters[0].base == 't'
                    && self.letters[1].base == 'h';
                if th {
                    if o.mark == Mark::Horn && u.mark == Mark::None {
                        self.letters[i + 1].mark = Mark::None;
                        return Outcome::Undone;
                    }
                    u.mark = Mark::None;
                    o.mark = Mark::Horn;
                } else {
                    if u.mark == Mark::Horn && o.mark == Mark::Horn {
                        self.letters[i].mark = Mark::None;
                        self.letters[i + 1].mark = Mark::None;
                        return Outcome::Undone;
                    }
                    u.mark = Mark::Horn;
                    o.mark = Mark::Horn;
                }
                return if self.try_edit(cfg, &[(i, u), (i + 1, o)], None) {
                    Outcome::Applied
                } else {
                    Outcome::NotApplicable
                };
            }
        }

        for i in nuc.rev() {
            let l = self.letters[i];
            let target = match (kind, l.base) {
                (HookKind::Breve | HookKind::StandaloneW | HookKind::AnyW, 'a') => Mark::Breve,
                (HookKind::Horn | HookKind::StandaloneW | HookKind::AnyW, 'o' | 'u') => Mark::Horn,
                _ => continue,
            };
            if !cfg.free_marking && i != last {
                continue;
            }
            if l.mark == target {
                if l.synth {
                    self.letters[i] = Letter {
                        base: 'w',
                        mark: Mark::None,
                        upper: l.upper,
                        synth: false,
                    };
                    return Outcome::Reverted;
                }
                self.letters[i] = Letter { mark: Mark::None, ..l };
                return Outcome::Undone;
            }
            if self.try_edit(cfg, &[(i, Letter { mark: target, ..l })], None) {
                return Outcome::Applied;
            }
        }
        Outcome::NotApplicable
    }
}
