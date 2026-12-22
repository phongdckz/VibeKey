//! Golden tests: type keys into a simulated text box and compare the result.

use vibekey_engine::{Action, Config, Engine, InputMethod, MacroTable, ToneStyle};

/// `\u{8}` in the input is the Backspace key.
fn run(cfg: Config, input: &str) -> String {
    let mut e = Engine::new(cfg);
    simulate(&mut e, input)
}

fn simulate(e: &mut Engine, input: &str) -> String {
    let mut screen = String::new();
    for c in input.chars() {
        if c == '\u{8}' {
            match e.backspace() {
                Action::Pass => {
                    screen.pop();
                }
                Action::Replace { backspaces, text, .. } => {
                    for _ in 0..backspaces {
                        screen.pop();
                    }
                    screen.push_str(text);
                }
            }
            continue;
        }
        match e.key(c) {
            Action::Pass => screen.push(c),
            Action::Replace { backspaces, text, resend } => {
                for _ in 0..backspaces {
                    screen.pop();
                }
                screen.push_str(text);
                if resend {
                    screen.push(c);
                }
            }
        }
    }
    screen
}

fn telex() -> Config {
    Config::default()
}

fn vni_cfg() -> Config {
    Config {
        method: InputMethod::Vni,
        ..Config::default()
    }
}

fn check(cfg: &Config, cases: &[(&str, &str)]) {
    let mut bad = Vec::new();
    for (input, want) in cases {
        let got = run(cfg.clone(), input);
        if got != *want {
            bad.push(format!("{input:?}: got {got:?}, want {want:?}"));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn telex_basic() {
    check(
        &telex(),
        &[
            ("tieengs", "tiếng"),
            ("Vieetj", "Việt"),
            ("dduwowcj", "được"),
            ("dduocwj", "được"),
            ("nguwowif", "người"),
            ("nguoiwf", "người"),
            ("thuow", "thuơ"),
            ("thuowr", "thuở"),
            ("thuongw", "thương"),
            ("quyeen", "quyên"),
            ("quyeens", "quyến"),
            ("gif", "gì"),
            ("gias", "giá"),
            ("giuwowngf", "giường"),
            ("toans", "toán"),
            ("hoaf", "hòa"),
            ("hoafn", "hoàn"),
            ("khoer", "khỏe"),
            ("thuys", "thúy"),
            ("muaf", "mùa"),
            ("chaof", "chào"),
            ("xin", "xin"),
            ("chuc", "chuc"),
            ("xinchaof", "xinchaof"),
            ("aa", "â"),
            ("aw", "ă"),
            ("ow", "ơ"),
            ("uw", "ư"),
            ("ee", "ê"),
            ("oo", "ô"),
            ("dd", "đ"),
            ("DD", "Đ"),
            ("Dd", "Đ"),
            ("VIEETJ", "VIỆT"),
            ("Nam", "Nam"),
            ("hocj", "học"),
            ("hoacj", "hoạc"),
            ("hoawcj", "hoặc"),
            ("tuongw", "tương"),
            ("duongw", "dương"),
            ("muaw", "mưa"),
            ("thuowng", "thương"),
            ("mootj", "một"),
            ("nhaaps", "nhấp"),
            ("bangf", "bàng"),
            ("tuaanf", "tuần"),
            ("cuoocj", "cuộc"),
            ("quoocs", "quốc"),
            ("ngoaif", "ngoài"),
            ("thuyeenf", "thuyền"),
            ("yeeus", "yếu"),
            ("tieeus", "tiếu"),
            ("ruouwj", "rượu"),
            ("ruwowuj", "rượu"),
        ],
    );
}

#[test]
fn telex_free_marking_and_order() {
    check(
        &telex(),
        &[
            ("tiengs", "tiéng"),
            ("tienges", "tiếng"),
            ("tieng", "tieng"),
            ("toansx", "toãn"),
            ("tosan", "toán"),
            ("viete", "viêt"),
            ("vietej", "việt"),
            ("tuoong", "tuông"),
            ("huonw", "hươn"),
        ],
    );
}

#[test]
fn telex_distant_stroke() {
    check(
        &telex(),
        &[
            // The stroke key can come after the rest of the word.
            ("ddu", "đu"),
            ("dud", "đu"),
            ("dduowcj", "được"),
            ("duowcjd", "được"),
            ("duwowcjd", "được"),
            ("duocwjd", "được"),
            ("dungd", "đung"),
            ("Dud", "Đu"),
            ("DUD", "ĐU"),
            ("Duowcjd", "Được"),
            // Undo works right after the letter, not at a distance.
            ("dudd", "đud"),
            ("ddd", "dd"),
            // The word is not Vietnamese with a stroke: the key stays a letter.
            ("dead ", "dead "),
            ("bad ", "bad "),
            ("band ", "band "),
            // Only a leading d takes the bar.
            ("udd", "udd"),
        ],
    );
    let strict = Config {
        free_marking: false,
        ..Config::default()
    };
    check(&strict, &[("ddu", "đu"), ("dud ", "dud "), ("duowcjd ", "duowcjd ")]);
}

#[test]
fn telex_undo() {
    check(
        &telex(),
        &[
            ("ass", "as"),
            ("aaa", "aa"),
            ("ddd", "dd"),
            ("tesst", "test"),
            ("tooo", "too"),
            ("aww", "aw"),
            ("www", "ww"),
            ("ww", "w"),
            ("WW", "W"),
            ("tww", "tw"),
            ("wwa", "wa"),
            ("hoaaa", "hoaaa"),
        ],
    );
}

#[test]
fn telex_standalone_w() {
    check(&telex(), &[("w", "ư"), ("tw", "tư"), ("W", "Ư"), ("kw", "kw")]);
}

#[test]
fn telex_brackets() {
    check(&telex(), &[("[", "ơ"), ("]", "ư"), ("t[", "tơ"), ("{", "Ơ")]);
    // The same bracket twice types the bracket, which ends the word.
    check(
        &telex(),
        &[
            ("[[", "["),
            ("]]", "]"),
            ("{{", "{"),
            ("}}", "}"),
            ("[[[", "[ơ"),
            ("[[[[", "[["),
            ("t[[", "t["),
            ("a[[", "a["),
            ("cos[[ ", "có[ "),
            ("[[as ", "[á "),
            ("][[", "ư["),
            ("[]", "ơư"),
            // Shift may differ; the second key decides the character.
            ("{[", "["),
            ("[{", "{"),
            ("}]", "]"),
            ("]}", "}"),
            ("t{[", "t["),
            ("{]", "Ơư"),
            ("ow[", "ơơ"),
            ("[a\u{8}[", "["),
            ("[[\u{8}[", "ơ"),
        ],
    );
    let simple = Config {
        method: InputMethod::SimpleTelex,
        ..Config::default()
    };
    check(&simple, &[("[", "["), ("w", "w"), ("uw", "ư"), ("tieengs", "tiếng")]);
}

#[test]
fn tone_style() {
    let modern = Config {
        tone_style: ToneStyle::Modern,
        ..Config::default()
    };
    check(
        &modern,
        &[("hoaf", "hoà"), ("khoer", "khoẻ"), ("thuys", "thuý"), ("hoafn", "hoàn"), ("muaf", "mùa")],
    );
}

#[test]
fn auto_restore_non_vietnamese() {
    check(
        &telex(),
        &[
            ("windows ", "windows "),
            ("very ", "very "),
            ("text ", "text "),
            ("for ", "for "),
            ("swim ", "swim "),
            ("tieng ", "tieng "),
            ("xin chaof ", "xin chào "),
            ("Viet Nam", "Viet Nam"),
            ("tieengs Vieetj ", "tiếng Việt "),
            ("ass ", "as "),
            ("view ", "view "),
        ],
    );
    let off = Config {
        auto_restore: false,
        ..Config::default()
    };
    // Without restore the half-converted word is left alone.
    assert_ne!(run(off, "windows "), "windows ");
}

#[test]
fn spell_check_off_allows_anything() {
    let free = Config {
        spell_check: false,
        auto_restore: false,
        ..Config::default()
    };
    check(&free, &[("tieengs", "tiếng"), ("hoaf", "hòa"), ("tacf", "tàc")]);
}

#[test]
fn stop_final_tones_are_refused() {
    // ` ? ~ cannot follow c, ch, p, t: the key stays a letter.
    check(&telex(), &[("tacf", "tacf"), ("tacr", "tacr"), ("tacs", "tác"), ("tacj", "tạc")]);
}

#[test]
fn strict_marking() {
    let strict = Config {
        free_marking: false,
        ..Config::default()
    };
    check(&strict, &[("tuongw", "tuongw"), ("tuwowng", "tương"), ("toans", "toán")]);
}

#[test]
fn vni() {
    check(
        &vni_cfg(),
        &[
            ("tie6ng1", "tiếng"),
            ("Vie6t5", "Việt"),
            ("d9uo7c5", "được"),
            ("ngu7o7i2", "người"),
            ("nguoi72", "người"),
            ("a8", "ă"),
            ("a6", "â"),
            ("o7", "ơ"),
            ("u7", "ư"),
            ("d9", "đ"),
            ("du9", "đu"),
            ("duo7c59", "được"),
            ("a9", "a9"),
            ("hoa2", "hòa"),
            ("toa1n", "toán"),
            ("a11", "a1"),
            ("2005", "2005"),
            ("thuo7", "thuơ"),
            ("quye6n", "quyên"),
        ],
    );
}

#[test]
fn backspace_keeps_state_in_sync() {
    // Delete the last letter, keep typing.
    check(&telex(), &[("tieengs\u{8}n", "tiếnn"), ("tieengs\u{8}\u{8}ng", "tiếng")]);
}

#[test]
fn backspace_moves_tone() {
    // "hoán" -> delete n -> open syllable: classic style moves the mark to "o".
    let got = run(telex(), "hoasn\u{8}");
    assert_eq!(got, "hóa");
    // Delete everything, start again.
    assert_eq!(run(telex(), "toans\u{8}\u{8}\u{8}\u{8}vieetj"), "việt");
    // Delete a transformed vowel, retype.
    assert_eq!(run(telex(), "taas\u{8}o"), "to");
    // Restore still works after a Backspace when no tone or mark is left in
    // the word (the keys are then the letters). "windo" + s was kept as
    // "ưindos" before; it is now put back to what was typed.
    assert_eq!(run(telex(), "windows\u{8}\u{8}s "), "windos ");
    assert_eq!(run(telex(), "windows "), "windows ");
}

#[test]
fn word_boundaries() {
    check(
        &telex(),
        &[
            ("xin chaof", "xin chào"),
            ("hoaf, nuwowcs", "hòa, nước"),
            ("(Vieetj)", "(Việt)"),
            ("a.b", "a.b"),
            ("tieengs\n", "tiếng\n"),
        ],
    );
}

#[test]
fn long_word_does_not_panic() {
    let long = "a".repeat(500);
    let s = run(telex(), &long);
    assert!(s.chars().count() >= 400);
    let mixed = "tieengs ".repeat(200);
    assert!(run(telex(), &mixed).starts_with("tiếng tiếng"));
}

#[test]
fn non_ascii_and_digits() {
    check(&telex(), &[("café ", "café "), ("abc123 ", "abc123 "), ("A1 ", "A1 "), ("ÉS", "ÉS")]);
}

#[test]
fn macros() {
    let mut cfg = telex();
    cfg.macros_enabled = true;
    let mut e = Engine::new(cfg);
    e.set_macros(MacroTable::parse("vn:Việt Nam\nbtw:by the way\n"));
    assert_eq!(simulate(&mut e, "vn "), "Việt Nam ");
    assert_eq!(simulate(&mut e, "VN "), "VIỆT NAM ");
    assert_eq!(simulate(&mut e, "Btw,"), "By the way,");
    assert_eq!(simulate(&mut e, "vnx "), "vnx ");
}

/// Vowelless abbreviations take `dd` -> `đ` anywhere and keep it when the word
/// ends (QĐND, HĐND, ĐHQG); words with a vowel before the `dd` are untouched.
#[test]
fn stroke_in_abbreviations() {
    check(
        &telex(),
        &[
            ("QDDND ", "QĐND "),
            ("qddnd ", "qđnd "),
            ("Qddnd ", "Qđnd "),
            ("HDDND ", "HĐND "),
            ("ddhqg ", "đhqg "),
            ("ddnd ", "đnd "),
            ("sddt ", "sđt "),
            // The third `d` undoes it, like `ddd` -> `dd`; later ones are plain.
            ("qddd ", "qdd "),
            ("qdddd ", "qddd "),
            ("hddnddd ", "hđndd "),
            // A vowel before the `dd` keeps English words as they are.
            ("add ", "add "),
            ("odd ", "odd "),
            ("middle ", "middle "),
            ("address ", "address "),
            ("Eddie ", "Eddie "),
            ("sudden ", "sudden "),
            ("dd ", "đ "),
        ],
    );
    check(&vni_cfg(), &[("qd9nd ", "qđnd "), ("QD9ND ", "QĐND "), ("qd99 ", "qd9 ")]);
    let mut cfg = telex();
    cfg.spell_check = false;
    check(&cfg, &[("qddnd ", "qđnd "), ("qddd ", "qdd ")]);
    // Backspace inside the word and typing on.
    assert_eq!(run(telex(), "qddn\u{8}nd "), "qđnd ");
    assert_eq!(run(telex(), "qddnd\u{8}\u{8}\u{8}dd "), "qđ ");
}

/// A macro keyed with the stroke matches the abbreviation as it shows.
#[test]
fn macro_key_with_stroke_matches_abbreviation() {
    let mut cfg = telex();
    cfg.macros_enabled = true;
    let mut e = Engine::new(cfg);
    e.set_macros(MacroTable::parse("qđnd:quân đội nhân dân\n"));
    assert_eq!(simulate(&mut e, "qddnd "), "quân đội nhân dân ");
    assert_eq!(simulate(&mut e, "QDDND "), "QUÂN ĐỘI NHÂN DÂN ");
}

/// Random key soup: the engine must never panic, and the word it believes is
/// on screen must always be the tail of the simulated screen.
#[test]
fn engine_and_screen_stay_in_sync() {
    let alphabet: Vec<char> = "abcdeghiklmnopqrstuvxyzfjwADEOWS0123456789 .,[]\u{8}\u{8}"
        .chars()
        .collect();
    let configs = [
        telex(),
        vni_cfg(),
        Config { tone_style: ToneStyle::Modern, ..telex() },
        Config { spell_check: false, ..telex() },
        Config { free_marking: false, ..telex() },
        Config { method: InputMethod::SimpleTelex, ..telex() },
    ];
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for cfg in configs {
        for _ in 0..3000 {
            let mut e = Engine::new(cfg.clone());
            let len = (next() % 24) as usize + 1;
            let input: String = (0..len)
                .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
                .collect();
            let mut screen = String::new();
            for c in input.chars() {
                let one = c.to_string();
                let before = screen.clone();
                screen = simulate_on(&mut e, screen, &one);
                assert!(
                    screen.ends_with(e.shown()),
                    "input {input:?} at {c:?}: screen {screen:?} (was {before:?}) shown {:?}",
                    e.shown()
                );
            }
        }
    }
}

fn simulate_on(e: &mut Engine, mut screen: String, input: &str) -> String {
    for c in input.chars() {
        let act = if c == '\u{8}' { e.backspace() } else { e.key(c) };
        match act {
            Action::Pass => {
                if c == '\u{8}' {
                    screen.pop();
                } else {
                    screen.push(c);
                }
            }
            Action::Replace { backspaces, text, resend } => {
                for _ in 0..backspaces {
                    screen.pop();
                }
                screen.push_str(text);
                if resend {
                    screen.push(c);
                }
            }
        }
    }
    screen
}

#[test]
fn backspace_keeps_auto_restore_when_no_mark_is_left() {
    // The typed keys still match the text once the deleted letters are gone.
    check(
        &telex(),
        &[
            ("inte\u{8}\u{8}jection ", "injection "),
            ("Inte\u{8}\u{8}jection ", "Injection "),
            ("insx\u{8}\u{8}instead ", "instead "),
            // A Backspace that empties a marked word starts the next one clean.
            ("toans\u{8}\u{8}\u{8}\u{8}instead ", "instead "),
            // Telex `w` on its own, then a typo fixed.
            ("wik\u{8}ndows ", "windows "),
            ("Wik\u{8}ndows ", "Windows "),
        ],
    );
}

#[test]
fn replayed_keys_may_end_a_word() {
    // Telex `[` is the letter "ơ" while the word is Vietnamese, but plain
    // punctuation once the word is foreign. Dropping an earlier key while
    // restoring or repairing can flip that, so a replay meets a key that ends
    // the word. Expected texts are what the engine did before the replays were
    // made cheaper.
    check(
        &telex(),
        &[
            ("asz[ ", "asz[ "),
            ("tasz[ ", "tasz[ "),
            ("vasz{ ", "vasz{ "),
            ("uwz[ ", "uwz[ "),
            ("ofz[ ", "ofz[ "),
            ("asz] x", "asz] x"),
            ("az[ x", "az[ x"),
            ("ass[ ", "as[ "),
            ("ujz[ ", "uơ "),
            ("asz[", "aơ"),
            // The same words with a Backspace before the word ends.
            ("asz[\u{8} ", "a "),
            ("asz[\u{8}\u{8} ", " "),
        ],
    );
}

#[test]
fn backspace_with_a_surviving_mark_restores_the_known_keys() {
    check(
        &telex(),
        &[
            // The trace from Notepad: tones typed twice, junk deleted, tone again.
            ("injfhghg\u{8}\u{8}\u{8}\u{8}stead ", "instead "),
            ("Injfhghg\u{8}\u{8}\u{8}\u{8}stead ", "Instead "),
            // A mark survives and the word is not Vietnamese: typed keys come back.
            ("tieengs\u{8}k ", "tieensk "),
            // A Vietnamese word edited with Backspace stays as it is.
            ("tieengs\u{8}\u{8}ng ", "tiếng "),
            ("vieetx\u{8}j ", "việt "),
        ],
    );
}

#[test]
fn backspace_on_the_space_resumes_the_word() {
    check(
        &telex(),
        &[
            // The reported cases: a valid word ends at Space, Backspace brings
            // it back, so the next key undoes its tone or mark like `thiss`.
            ("this \u{8}s", "this"),
            ("kee \u{8}en", "keen"),
            ("kee \u{8}e", "kee"),
            // The word carries on as if the Space had not been typed.
            ("thi \u{8}s", "thí"),
            ("tieeng \u{8}s ", "tiếng "),
            ("tieeng \u{8}s", "tiếng"),
            ("this \u{8}s ", "this "),
            ("xin chaof \u{8}f", "xin chaof"),
            // Backspace again keeps editing the resumed word.
            ("tieengs \u{8}\u{8}n", "tiếnn"),
            // Same with a word typed earlier in the line.
            ("a this \u{8}s", "a this"),
        ],
    );
    check(&vni_cfg(), &[("a1 \u{8}1", "a1"), ("tie6ng1 \u{8}1", "tiêng1")]);
}

#[test]
fn backspace_resumes_only_a_word_that_ends_right_before_the_caret() {
    let mut cfg = telex();
    cfg.macros_enabled = true;
    let mut e = Engine::new(cfg);
    e.set_macros(MacroTable::parse("vn:Việt Nam\n"));
    // A macro was expanded: the old word is gone, `x` starts a new one.
    assert_eq!(simulate(&mut e, "vn \u{8}x"), "Việt Namx");
    let tests: &[(&str, &str)] = &[
        // An auto-restored word is not brought back as a Vietnamese word.
        ("tieensk \u{8}s", "tieensks"),
        // Two Spaces: the word is not next to the caret after one Backspace.
        ("this  \u{8}s", "thí s"),
        // Another letter in between: the second Backspace removes the Space itself.
        ("this x\u{8}\u{8}s", "thís"),
        // Punctuation and Enter end the word for good (the Space is the only key that hands it back).
        ("this,\u{8}s", "thís"),
        ("this\n\u{8}s", "thís"),
        // Two Backspaces eat the Space and the resumed word's last letter.
        ("this \u{8}\u{8}s", "ths"),
    ];
    check(&telex(), tests);
}

#[test]
fn reset_forgets_the_held_word() {
    let mut e = Engine::new(telex());
    let mut screen = simulate(&mut e, "this ");
    e.reset();
    screen = simulate_on(&mut e, screen, "\u{8}s");
    assert_eq!(screen, "thís");
}
