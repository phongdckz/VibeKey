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

/// Index into `VOWELS` of the row for this letter, if it is one of them.
fn vowel_row(base: char, mark: Mark) -> Option<usize> {
    Some(match (base, mark) {
        ('a', Mark::None) => 0,
        ('a', Mark::Breve) => 1,
        ('a', Mark::Circumflex) => 2,
        ('e', Mark::None) => 3,
        ('e', Mark::Circumflex) => 4,
        ('i', Mark::None) => 5,
        ('o', Mark::None) => 6,
        ('o', Mark::Circumflex) => 7,
        ('o', Mark::Horn) => 8,
        ('u', Mark::None) => 9,
        ('u', Mark::Horn) => 10,
        ('y', Mark::None) => 11,
        _ => return None,
    })
}

/// Render one letter. `tone` is only meaningful for vowels.
pub fn glyph(l: &Letter, tone: Tone) -> char {
    let lower = if l.base == 'd' && l.mark == Mark::Stroke {
        'đ'
    } else {
        match vowel_row(l.base, l.mark) {
            Some(i) => VOWELS[i].2[tone_col(tone)],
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
    fn row_index_matches_the_table() {
        let marks = [
            Mark::None,
            Mark::Circumflex,
            Mark::Breve,
            Mark::Horn,
            Mark::Stroke,
        ];
        for (i, (b, m, _)) in VOWELS.iter().enumerate() {
            assert_eq!(vowel_row(*b, *m), Some(i));
        }
        // Everything else (no row in the table) is not a vowel row.
        for base in 'a'..='z' {
            for m in marks {
                let scan = VOWELS.iter().position(|(b, mk, _)| *b == base && *mk == m);
                assert_eq!(vowel_row(base, m), scan, "{base} {m:?}");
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
