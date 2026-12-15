//! Core value types shared by every engine module.

/// Diacritic attached to a base letter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    None,
    /// ^ on a, e, o (â ê ô)
    Circumflex,
    /// breve on a (ă)
    Breve,
    /// horn on o, u (ơ ư)
    Horn,
    /// bar through d (đ)
    Stroke,
}

impl Mark {
    /// Single ASCII code used when building lookup keys for the orthography tables.
    pub(crate) fn code(self) -> u8 {
        match self {
            Mark::None => 0,
            Mark::Circumflex => b'^',
            Mark::Breve => b'(',
            Mark::Horn => b'+',
            Mark::Stroke => b'-',
        }
    }
}

/// The five Vietnamese tone marks plus "no mark". The order is the column
/// order of the glyph table (`tone as usize` indexes it).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tone {
    #[default]
    None,
    /// sac
    Acute,
    /// huyen
    Grave,
    /// hoi
    Hook,
    /// nga
    Tilde,
    /// nang
    Dot,
}

/// One letter of the word being typed.
///
/// `base` is always lower case. Letters that are not part of Vietnamese
/// orthography (digits, `f`, `j`, `w`, `z`, symbols) are kept as-is so the word
/// can still be rendered and restored.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Letter {
    pub base: char,
    pub mark: Mark,
    pub upper: bool,
    /// The letter was synthesised from a key that is not itself a letter
    /// (Telex `w` typed on its own becomes `u` + horn). Undoing it restores `w`.
    pub synth: bool,
}

impl Letter {
    pub fn plain(c: char) -> Self {
        // Only ASCII is case-folded; any other character is kept untouched so
        // it round-trips exactly.
        let (base, upper) = if c.is_ascii_uppercase() {
            (c.to_ascii_lowercase(), true)
        } else {
            (c, false)
        };
        Letter {
            base,
            mark: Mark::None,
            upper,
            synth: false,
        }
    }

    pub fn is_vowel(&self) -> bool {
        matches!(self.base, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
    }
}

/// Typing method.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputMethod {
    /// Telex, including `w` on its own and the `[` `]` shortcuts.
    Telex,
    /// Telex without the stand-alone `w` and the bracket shortcuts.
    SimpleTelex,
    /// VNI (digits).
    Vni,
}

/// Where the tone mark goes in `oa`, `oe`, `uy` when nothing follows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToneStyle {
    /// hòa, hóe, thúy
    Classic,
    /// hoà, hoé, thuý
    Modern,
}

/// Engine behaviour switches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub method: InputMethod,
    pub tone_style: ToneStyle,
    /// Allow marks (^ ( + stroke) to be typed after the letters that follow the
    /// target (for example `tuongw` -> `tương`).
    pub free_marking: bool,
    /// Refuse transformations that would produce an impossible syllable.
    pub spell_check: bool,
    /// Put the typed keys back when a word that is not Vietnamese ends.
    pub auto_restore: bool,
    pub macros_enabled: bool,
    /// Adapt the macro expansion to the capitalisation of what was typed.
    pub macro_auto_case: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            method: InputMethod::Telex,
            tone_style: ToneStyle::Classic,
            free_marking: true,
            spell_check: true,
            auto_restore: true,
            macros_enabled: false,
            macro_auto_case: true,
        }
    }
}
