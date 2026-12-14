//! Letter + tone -> Unicode code point (precomposed, NFC).

use crate::types::{Letter, Mark, Tone};

/// Rows are (base, mark). Columns are tones in `Tone` order:
/// none, acute, grave, hook, tilde, dot.
const VOWELS: [(char, Mark, [char; 6]); 12] = [
    ('a', Mark::None, ['a', 'á', 'à', 'ả', 'ã', 'ạ']),
    ('a', Mark::Breve, ['ă', 'ắ', 'ằ', 'ẳ', 'ẵ', 'ặ']),
    ('a', Mark::Circumflex, ['â', 'ấ', 'ầ', 'ẩ', 'ẫ', 'ậ']),
    ('e', Mark::None, ['e', 'é', 'è', 'ẻ', 'ẽ', 'ẹ']),
    ('e', Mark::Circumflex, ['ê', 'ế', 'ề', 'ể', 'ễ', 'ệ']),
    ('i', Mark::None, ['i', 'í', 'ì', 'ỉ', 'ĩ', 'ị']),
    ('o', Mark::None, ['o', 'ó', 'ò', 'ỏ', 'õ', 'ọ']),
    ('o', Mark::Circumflex, ['ô', 'ố', 'ồ', 'ổ', 'ỗ', 'ộ']),
    ('o', Mark::Horn, ['ơ', 'ớ', 'ờ', 'ở', 'ỡ', 'ợ']),
    ('u', Mark::None, ['u', 'ú', 'ù', 'ủ', 'ũ', 'ụ']),
    ('u', Mark::Horn, ['ư', 'ứ', 'ừ', 'ử', 'ữ', 'ự']),
    ('y', Mark::None, ['y', 'ý', 'ỳ', 'ỷ', 'ỹ', 'ỵ']),
];

fn tone_col(t: Tone) -> usize {
    match t {
        Tone::None => 0,
        Tone::Acute => 1,
        Tone::Grave => 2,
        Tone::Hook => 3,
        Tone::Tilde => 4,
        Tone::Dot => 5,
    }
}

/// Render one letter. `tone` is only meaningful for vowels.
pub fn glyph(l: &Letter, tone: Tone) -> char {
    let lower = if l.base == 'd' && l.mark == Mark::Stroke {
        'đ'
    } else {
        let mut found = None;
        for (b, m, row) in VOWELS.iter() {
            if *b == l.base && *m == l.mark {
                found = Some(row[tone_col(tone)]);
                break;
            }
        }
        match found {
            Some(c) => c,
            None => l.base,
        }
    };
    if l.upper {
        // Every Vietnamese letter has a single-code-point upper case form.
        lower.to_uppercase().next().unwrap_or(lower)
    } else {
        lower
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_precomposed() {
        for (_, _, row) in VOWELS.iter() {
            for c in row {
                assert_eq!(c.to_string().chars().count(), 1);
                assert!((*c as u32) < 0x1EFA && (*c as u32) >= 0x61, "{c}");
            }
        }
    }

    #[test]
    fn upper_case() {
        let l = Letter {
            base: 'o',
            mark: Mark::Horn,
            upper: true,
            synth: false,
        };
        assert_eq!(glyph(&l, Tone::Dot), 'Ợ');
        let d = Letter {
            base: 'd',
            mark: Mark::Stroke,
            upper: true,
            synth: false,
        };
        assert_eq!(glyph(&d, Tone::None), 'Đ');
    }
}
