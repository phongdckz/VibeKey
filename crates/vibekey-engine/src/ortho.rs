//! Vietnamese orthography: which letter combinations form a syllable, and
//! where the tone mark sits.
//!
//! A syllable is `[initial consonant] [vowel nucleus] [final consonant]`.
//! The tables below list the legal combinations as plain data so they are easy
//! to audit and extend. Marks in nucleus specs: `^` circumflex, `(` breve,
//! `+` horn (for example `u+o+` is "ươ", `ie^` is "iê").

use crate::types::{Letter, Mark, Tone, ToneStyle};
use core::ops::Range;

// Final consonant bit flags.
const C: u8 = 1;
const CH: u8 = 2;
const M: u8 = 4;
const N: u8 = 8;
const NG: u8 = 16;
const NH: u8 = 32;
const P: u8 = 64;
const T: u8 = 128;

const FINALS: [(&[u8], u8); 8] = [
    (b"c", C),
    (b"ch", CH),
    (b"m", M),
    (b"n", N),
    (b"ng", NG),
    (b"nh", NH),
    (b"p", P),
    (b"t", T),
];

/// Initial consonants. `D` stands for "đ".
const INITIALS: [&[u8]; 27] = [
    b"b", b"c", b"ch", b"d", b"D", b"g", b"gh", b"gi", b"h", b"k", b"kh", b"l", b"m", b"n", b"ng",
    b"ngh", b"nh", b"p", b"ph", b"qu", b"r", b"s", b"t", b"th", b"tr", b"v", b"x",
];

struct Nucleus {
    spec: &'static [u8],
    finals: u8,
    /// `false` for shapes that are only a stop on the way to a longer one
    /// (for example "ie" while the user still has to type the circumflex).
    complete: bool,
}

const fn nu(spec: &'static str, finals: u8, complete: bool) -> Nucleus {
    Nucleus {
        spec: spec.as_bytes(),
        finals,
        complete,
    }
}

const NUCLEI: &[Nucleus] = &[
    // Single vowels.
    nu("a", 0xFF, true),
    nu("a(", C | M | N | NG | P | T, true),
    nu("a^", C | M | N | NG | P | T, true),
    nu("e", 0xFF, true),
    nu("e^", C | CH | M | N | NH | P | T, true),
    nu("i", C | CH | M | N | NH | P | T, true),
    nu("o", C | M | N | NG | P | T, true),
    nu("o^", C | M | N | NG | P | T, true),
    nu("o+", M | N | P | T, true),
    nu("u", C | M | N | NG | P | T, true),
    nu("u+", C | M | N | NG | T, true),
    nu("y", 0, true),
    // Two vowels, open.
    nu("ai", 0, true),
    nu("ao", 0, true),
    nu("au", 0, true),
    nu("ay", 0, true),
    nu("a^u", 0, true),
    nu("a^y", 0, true),
    nu("eo", 0, true),
    nu("e^u", 0, true),
    nu("eu", 0, false),
    nu("ia", 0, true),
    nu("iu", 0, true),
    nu("oi", 0, true),
    nu("o^i", 0, true),
    nu("o+i", 0, true),
    nu("ui", 0, true),
    nu("u+i", 0, true),
    nu("u+a", 0, true),
    nu("u+u", 0, true),
    nu("uu", 0, false),
    nu("uo+", 0, true),
    // Two vowels, may take a final consonant.
    nu("ie", C | M | N | NG | P | T, false),
    nu("ie^", C | M | N | NG | P | T, true),
    nu("ye", M | N | NG | T, false),
    nu("ye^", M | N | NG | T, true),
    nu("oa", 0xFF, true),
    nu("oa(", C | M | N | NG | T, true),
    nu("oe", N | T, true),
    nu("ua", N | NG | T, true),
    nu("ua^", N | NG | T, true),
    nu("ue", CH | N | NH, false),
    nu("ue^", CH | N | NH, true),
    nu("uo", C | M | N | NG | T, false),
    nu("uo^", C | M | N | NG | T, true),
    nu("u+o", C | M | N | NG | P | T, false),
    nu("u+o+", C | M | N | NG | P | T, true),
    nu("uy", CH | N | NH | P | T, true),
    // Three vowels.
    nu("ieu", 0, false),
    nu("ie^u", 0, true),
    nu("yeu", 0, false),
    nu("ye^u", 0, true),
    nu("oai", 0, true),
    nu("oay", 0, true),
    nu("oeo", 0, true),
    nu("uay", 0, false),
    nu("ua^y", 0, true),
    nu("uoi", 0, false),
    nu("uou", 0, false),
    nu("uo^i", 0, true),
    nu("u+oi", 0, false),
    nu("u+o+i", 0, true),
    nu("u+ou", 0, false),
    nu("u+o+u", 0, true),
    nu("uya", 0, true),
    nu("uye", N | T, false),
    nu("uye^", N | T, true),
    nu("uyu", 0, true),
];

/// Result of validating the letters typed so far.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Check {
    /// A complete Vietnamese syllable (or an initial still being typed).
    Valid,
    /// Could still become Vietnamese (for example "ie" waiting for its circumflex).
    Pending,
    /// Cannot be Vietnamese.
    Invalid,
}

/// How a word splits into syllable parts, as index ranges into the letters.
pub(crate) struct Seg {
    pub init: Range<usize>,
    pub nuc: Range<usize>,
    pub fin: Range<usize>,
}

fn is_plain(l: &Letter, base: char) -> bool {
    l.base == base && l.mark == Mark::None
}

/// Split letters into initial, nucleus and final. Never fails; whether the
/// parts are legal is decided by [`check`].
pub(crate) fn segment(l: &[Letter]) -> Seg {
    let n = l.len();
    let mut i = 0;
    if n >= 2 && is_plain(&l[0], 'q') && is_plain(&l[1], 'u') {
        i = 2; // "qu" is one consonant
    } else if n >= 3 && is_plain(&l[0], 'g') && is_plain(&l[1], 'i') && l[2].is_vowel() {
        i = 2; // "gi" is one consonant when a vowel follows
    } else {
        while i < n && !l[i].is_vowel() {
            i += 1;
        }
    }
    let mut j = i;
    while j < n && l[j].is_vowel() {
        j += 1;
    }
    Seg {
        init: 0..i,
        nuc: i..j,
        fin: j..n,
    }
}

/// Small stack buffer used to build lookup keys without allocating.
struct Key {
    buf: [u8; 12],
    len: usize,
}

impl Key {
    fn new() -> Self {
        Key {
            buf: [0; 12],
            len: 0,
        }
    }
    fn push(&mut self, b: u8) -> bool {
        if self.len == self.buf.len() {
            return false;
        }
        self.buf[self.len] = b;
        self.len += 1;
        true
    }
    fn bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

fn consonant_key(ls: &[Letter]) -> Option<Key> {
    let mut k = Key::new();
    for l in ls {
        if !l.base.is_ascii_lowercase() {
            return None;
        }
        let b = match (l.base, l.mark) {
            ('d', Mark::Stroke) => b'D',
            (c, Mark::None) => c as u8,
            _ => return None,
        };
        if !k.push(b) {
            return None;
        }
    }
    Some(k)
}

fn nucleus_key(prefix: Option<u8>, ls: &[Letter]) -> Option<Key> {
    let mut k = Key::new();
    if let Some(p) = prefix {
        k.push(p);
    }
    for l in ls {
        if !l.base.is_ascii_lowercase() {
            return None;
        }
        if !k.push(l.base as u8) {
            return None;
        }
        match l.mark {
            Mark::None => {}
            Mark::Stroke => return None,
            m => {
                if !k.push(m.code()) {
                    return None;
                }
            }
        }
    }
    Some(k)
}

fn lookup_nucleus(key: &[u8]) -> Option<&'static Nucleus> {
    NUCLEI.iter().find(|n| n.spec == key)
}

/// First letter of a nucleus spec including its mark (for example `e^`).
fn first_letter(spec: &[u8]) -> &[u8] {
    if spec.len() > 1 && matches!(spec[1], b'^' | b'(' | b'+') {
        &spec[..2]
    } else {
        &spec[..1]
    }
}

fn initial_goes_with(init: &[u8], first: &[u8]) -> bool {
    let front = matches!(first, b"e" | b"e^" | b"i");
    match init {
        b"gh" | b"ngh" => front,
        b"k" => front || first == b"y",
        b"c" | b"ng" => !(front || first == b"y"),
        b"g" => !matches!(first, b"e" | b"e^"),
        _ => true,
    }
}

/// Validate the letters (and tone) typed so far as a Vietnamese syllable.
pub fn check(l: &[Letter], tone: Tone) -> Check {
    let s = segment(l);

    let Some(ik) = consonant_key(&l[s.init.clone()]) else {
        return Check::Invalid;
    };
    let init = ik.bytes();

    if s.nuc.is_empty() {
        if !s.fin.is_empty() {
            return Check::Invalid;
        }
        let ok = init.is_empty() || INITIALS.iter().any(|i| i.starts_with(init));
        return if ok { Check::Valid } else { Check::Invalid };
    }
    if !init.is_empty() && !INITIALS.contains(&init) {
        return Check::Invalid;
    }

    // "qu" + y really is the nucleus "uy"; "gi" + e really is "ie".
    let first = l[s.nuc.start];
    let prefix = match init {
        b"qu" => match first.base {
            'u' => return Check::Invalid,
            'y' if first.mark == Mark::None => Some(b'u'),
            _ => None,
        },
        b"gi" => match first.base {
            'i' => return Check::Invalid,
            'e' => Some(b'i'),
            _ => None,
        },
        _ => None,
    };
    let Some(nk) = nucleus_key(prefix, &l[s.nuc.clone()]) else {
        return Check::Invalid;
    };
    let Some(nucleus) = lookup_nucleus(nk.bytes()) else {
        return Check::Invalid;
    };
    if !initial_goes_with(init, first_letter(nk.bytes())) {
        return Check::Invalid;
    }

    let mut final_bit = 0u8;
    let mut final_stop = false;
    if !s.fin.is_empty() {
        let Some(fk) = consonant_key(&l[s.fin.clone()]) else {
            return Check::Invalid;
        };
        match FINALS.iter().find(|(name, _)| *name == fk.bytes()) {
            Some((name, bit)) => {
                final_bit = *bit;
                final_stop = matches!(*name, b"c" | b"ch" | b"p" | b"t");
            }
            None => return Check::Invalid,
        }
        if nucleus.finals & final_bit == 0 {
            return Check::Invalid;
        }
    }
    // Syllables ending in c, ch, p, t only carry acute or dot-below.
    if final_stop && matches!(tone, Tone::Grave | Tone::Hook | Tone::Tilde) {
        return Check::Invalid;
    }
    let _ = final_bit;

    if nucleus.complete {
        Check::Valid
    } else {
        Check::Pending
    }
}

/// Index (into `l`) of the vowel that carries the tone mark.
pub(crate) fn tone_index(l: &[Letter], style: ToneStyle) -> Option<usize> {
    let s = segment(l);
    if s.nuc.is_empty() {
        return None;
    }
    let nuc = &l[s.nuc.clone()];
    // A vowel with its own diacritic (â ê ô ơ ư ă) takes the tone; with two
    // of them (ươ) the last one does.
    if let Some(p) = nuc.iter().rposition(|x| x.mark != Mark::None) {
        return Some(s.nuc.start + p);
    }
    let off = match nuc.len() {
        1 => 0,
        2 => {
            let pair = (nuc[0].base, nuc[1].base);
            let modern_second = style == ToneStyle::Modern
                && matches!(pair, ('o', 'a') | ('o', 'e') | ('u', 'y'));
            if !s.fin.is_empty() || modern_second { 1 } else { 0 }
        }
        _ => 1,
    };
    Some(s.nuc.start + off)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(s: &str) -> Vec<Letter> {
        // Mini notation: "a^" circumflex, "a(" breve, "o+" horn, "d-" stroke.
        let b: Vec<char> = s.chars().collect();
        let mut v = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let mut l = Letter::plain(b[i]);
            if i + 1 < b.len() {
                let m = match b[i + 1] {
                    '^' => Some(Mark::Circumflex),
                    '(' => Some(Mark::Breve),
                    '+' => Some(Mark::Horn),
                    '-' => Some(Mark::Stroke),
                    _ => None,
                };
                if let Some(m) = m {
                    l.mark = m;
                    i += 1;
                }
            }
            v.push(l);
            i += 1;
        }
        v
    }

    fn ck(s: &str) -> Check {
        check(&word(s), Tone::None)
    }

    #[test]
    fn valid_words() {
        for w in [
            "tie^ng", "thu+o+ng", "ngu+o+i", "quy", "quye^n", "gia", "gi", "gin", "gie^ng",
            "d-u+o+c", "nghie^ng", "khoe", "hoa", "tuan", "tua^n", "kh", "ngh", "q", "d-",
            "xoan", "loe", "quynh", "ba", "bach", "anh", "oanh", "huynh", "thuo+", "yeu",
            "ye^u", "ie^u", "uye^n", "chi", "ghe",
        ] {
            let c = ck(w);
            assert!(c != Check::Invalid, "{w} => {c:?}");
        }
    }

    #[test]
    fn invalid_words() {
        for w in [
            "ci", "ka", "ngi", "ghu", "str", "fa", "quu", "gii", "taq", "bangh", "oo",
            "aie", "ya", "quyc",
        ] {
            assert_eq!(ck(w), Check::Invalid, "{w}");
        }
    }

    #[test]
    fn pending_words() {
        for w in ["tien", "ie", "ue", "uo", "uoi", "yeu", "eu"] {
            assert_eq!(ck(w), Check::Pending, "{w}");
        }
    }

    #[test]
    fn stop_finals_reject_some_tones() {
        let w = word("tac");
        assert_eq!(check(&w, Tone::Acute), Check::Valid);
        assert_eq!(check(&w, Tone::Dot), Check::Valid);
        assert_eq!(check(&w, Tone::Grave), Check::Invalid);
        assert_eq!(check(&w, Tone::Tilde), Check::Invalid);
        assert_eq!(check(&word("tan"), Tone::Tilde), Check::Valid);
    }

    #[test]
    fn tone_positions() {
        let pos = |s: &str, st| tone_index(&word(s), st);
        // h o a: classic puts it on o (index 1), modern on a (index 2)
        assert_eq!(pos("hoa", ToneStyle::Classic), Some(1));
        assert_eq!(pos("hoa", ToneStyle::Modern), Some(2));
        assert_eq!(pos("toan", ToneStyle::Classic), Some(2));
        assert_eq!(pos("tie^ng", ToneStyle::Classic), Some(2));
        assert_eq!(pos("thu+o+ng", ToneStyle::Classic), Some(3));
        assert_eq!(pos("oai", ToneStyle::Classic), Some(1));
        assert_eq!(pos("mua", ToneStyle::Classic), Some(1));
        assert_eq!(pos("quy", ToneStyle::Classic), Some(2));
        assert_eq!(pos("gia", ToneStyle::Classic), Some(2));
        assert_eq!(pos("gi", ToneStyle::Classic), Some(1));
        assert_eq!(pos("tuye^n", ToneStyle::Classic), Some(3));
        assert_eq!(pos("thuy", ToneStyle::Classic), Some(2));
        assert_eq!(pos("thuy", ToneStyle::Modern), Some(3));
    }
}
