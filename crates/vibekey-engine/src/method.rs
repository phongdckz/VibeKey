//! Key maps: what each typed character means under each input method.

use crate::types::{InputMethod, Letter, Mark, Tone};

/// How a `w`-like key behaves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HookKind {
    /// Telex `w`: horn or breve, whichever fits; becomes "ư" on its own.
    StandaloneW,
    /// Simple Telex `w`: horn or breve, never a letter on its own.
    AnyW,
    /// VNI 7: horn on o / u.
    Horn,
    /// VNI 8: breve on a.
    Breve,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Op {
    /// An ordinary character.
    None,
    Tone(Tone),
    /// Circumflex. `Some(c)` targets one vowel (Telex `aa`, `ee`, `oo`);
    /// `None` targets any of a, e, o (VNI 6).
    Roof(Option<char>),
    Hook(HookKind),
    Stroke,
    /// Type a ready-made letter (Telex `[` and `]`).
    Insert(Letter),
}

fn horn(base: char, upper: bool) -> Letter {
    Letter {
        base,
        mark: Mark::Horn,
        upper,
        synth: false,
    }
}

pub(crate) fn classify(method: InputMethod, c: char) -> Op {
    match method {
        InputMethod::Telex | InputMethod::SimpleTelex => {
            let lc = c.to_ascii_lowercase();
            match lc {
                's' => Op::Tone(Tone::Acute),
                'f' => Op::Tone(Tone::Grave),
                'r' => Op::Tone(Tone::Hook),
                'x' => Op::Tone(Tone::Tilde),
                'j' => Op::Tone(Tone::Dot),
                'z' => Op::Tone(Tone::None),
                'a' | 'e' | 'o' => Op::Roof(Some(lc)),
                'd' => Op::Stroke,
                'w' => Op::Hook(if method == InputMethod::Telex {
                    HookKind::StandaloneW
                } else {
                    HookKind::AnyW
                }),
                _ if method == InputMethod::Telex => match c {
                    '[' => Op::Insert(horn('o', false)),
                    ']' => Op::Insert(horn('u', false)),
                    '{' => Op::Insert(horn('o', true)),
                    '}' => Op::Insert(horn('u', true)),
                    _ => Op::None,
                },
                _ => Op::None,
            }
        }
        InputMethod::Vni => match c {
            '0' => Op::Tone(Tone::None),
            '1' => Op::Tone(Tone::Acute),
            '2' => Op::Tone(Tone::Grave),
            '3' => Op::Tone(Tone::Hook),
            '4' => Op::Tone(Tone::Tilde),
            '5' => Op::Tone(Tone::Dot),
            '6' => Op::Roof(None),
            '7' => Op::Hook(HookKind::Horn),
            '8' => Op::Hook(HookKind::Breve),
            '9' => Op::Stroke,
            _ => Op::None,
        },
    }
}
