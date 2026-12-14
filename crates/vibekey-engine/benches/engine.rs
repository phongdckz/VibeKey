//! Micro benchmark for the typing engine (std only, no dependencies).
//!
//! Run: `cargo bench -p vibekey-engine`
//!
//! It uses the `release` profile, which is tuned for size (`opt-level = "z"`),
//! so the numbers describe the exe that ships. Every case feeds the same key
//! sequence many times and reports the median time per key over several runs.
//! Set `BENCH_ROUNDS` to change the number of runs (default 15).

use std::hint::black_box;
use std::time::Instant;
use vibekey_engine::{Action, Config, Engine, InputMethod, MacroTable, ToneStyle};

/// One input event: a typed character or a Backspace.
#[derive(Clone, Copy)]
enum Ev {
    Key(char),
    Back,
}

fn keys(s: &str) -> Vec<Ev> {
    s.chars().map(Ev::Key).collect()
}

/// Run the events once and fold the result into a number the optimizer cannot drop.
fn feed(e: &mut Engine, evs: &[Ev]) -> usize {
    let mut sink = 0usize;
    for ev in evs {
        let act = match *ev {
            Ev::Key(c) => e.key(c),
            Ev::Back => e.backspace(),
        };
        if let Action::Replace {
            backspaces,
            text,
            resend,
        } = act
        {
            sink += backspaces + text.len() + resend as usize;
        }
    }
    sink
}

fn bench(name: &str, cfg: Config, macros: Option<MacroTable>, evs: &[Ev], reps: usize) {
    let rounds: usize = std::env::var("BENCH_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15);
    let mut e = Engine::new(cfg);
    if let Some(m) = macros {
        e.set_macros(m);
    }
    for _ in 0..(reps / 10).max(1) {
        black_box(feed(&mut e, evs)); // warm up
    }
    let mut per_key = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        let t = Instant::now();
        let mut sink = 0;
        for _ in 0..reps {
            sink += feed(&mut e, evs);
        }
        black_box(sink);
        per_key.push(t.elapsed().as_nanos() as f64 / (reps * evs.len()) as f64);
    }
    per_key.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "{name:<26} median {:>8.1} ns/key   min {:>8.1}   max {:>8.1}   ({} events)",
        per_key[per_key.len() / 2],
        per_key[0],
        per_key[per_key.len() - 1],
        evs.len()
    );
}

const TELEX_ALPHA: &[u8] = b"aaaeeiioouuyndtchgsfrxjwwbmlk";
const FP_TELEX_ALPHA: &[u8] = b"aaaeeiioouuyndtchgsfrxjwwbmlkzqpvAEOUWSDNT[]{}";
const FP_MARKS_ALPHA: &[u8] = b"aaeeoouuwwsfrxjzdd";
const FP_BRACKET_ALPHA: &[u8] = b"aaeozsw[]{}jfrxAUW";
const FP_VNI_ALPHA: &[u8] = b"aaaeeiioouuyndtchgsbmlkrxqpvAEOUD0123456789";
const FP_VNI_MARKS_ALPHA: &[u8] = b"aaeeoouuyd0123456789";

fn main() {
    if std::env::var_os("BENCH_FINGERPRINT").is_some() {
        fingerprint();
        return;
    }
    if std::env::var_os("BENCH_EXHAUSTIVE").is_some() {
        exhaustive();
        return;
    }
    let telex = Config::default();
    let vni = Config {
        method: InputMethod::Vni,
        ..Config::default()
    };

    // Vietnamese prose typed in Telex and VNI.
    let vi_telex = keys(
        "Vieetj Nam laf mootj quoocs gia nawmf owr Doong Nam Aas. Chungs toi ddang xaay dwjng \
         phaanf meemf goox tieengs Vieetj cho moij nguwowfi. Nguwowfi dungf cos theer gox \
         nhanh hown, chinhs xacs hown, vaf khoong lamf maats tapj trung cuar hojc sinh. ",
    );
    let vi_vni = keys(
        "Vie6t5 Nam la2 mo6t5 quo6c1 gia nam8 o73 d9o6ng Nam A1. Chu1ng toi d9ang xa6y du75ng \
         pha62n me62m go4 tie61ng Vie6t5 cho moi5 ngu7o7i2. ",
    );
    // English prose: many words end on a key that looks like a tone or a mark
    // (s f r x j w d), so auto-restore runs often.
    let en = keys(
        "The quick brown fox jumps over the lazy dog while windows research express tests \
         pass; users should focus on words, for example first, worst, forward, sorry, fix. ",
    );
    // Words that end in a Vietnamese syllable followed by a tone replaced later:
    // restore has to drop keys one by one.
    let restore_heavy = keys("jjjs ssssf xxxr rrrj ffffx ass ass ass this thiss yess  ");

    // Backspace after a marked letter forces the repair search. The first
    // group needs one dropped key, the second needs more.
    let mut back = Vec::new();
    for w in [
        "chuyeenj",
        "nguwowfi",
        "thuowngf",
        "quoocs",
        "hoaf",
        "dduowngf",
        "nghieengx",
    ] {
        back.extend(keys(w));
        back.push(Ev::Back);
        back.push(Ev::Back);
        back.extend(keys(" "));
    }
    let mut back_long = Vec::new();
    for w in ["nghieengxsfrjw", "khuyeenxsjfrw", "ttttuuuuoooonnnn"] {
        back_long.extend(keys(w));
        back_long.push(Ev::Back);
        back_long.extend(keys(" "));
    }

    // Macro table of 2000 entries; the typed text hits some of them.
    let mut table = String::new();
    for i in 0..2000 {
        table.push_str(&format!("m{i}:expansion number {i}\n"));
    }
    table.push_str("vn:Việt Nam\ntp:thành phố\n");
    let macros = MacroTable::parse(&table);
    let macro_text = keys("vn tp VN Tp m5 m1999 nope xin chao vn ");
    let macro_cfg = Config {
        macros_enabled: true,
        ..Config::default()
    };

    // Random words with Backspaces, fixed seed. Also reports the slowest single event.
    let random = random_events(60_000, TELEX_ALPHA);
    bench("random_with_backspace", telex.clone(), None, &random, 40);
    worst_event("worst_event_random", telex.clone(), &random);

    // Worst cases for the two replay searches.
    let repair_fail = repair_fail_events(4000);
    worst_event("worst_event_repair", telex.clone(), &repair_fail);
    let dense =
        keys("tasfrxjtasfrxjtasfrxjtasfrxjtasfrxjtasfrxj  txsjrfxsjrfxsjrfxsjrfxsjrfxsjrfxsjr ");
    worst_event("worst_event_restore_long", telex.clone(), &dense);

    time_word("backspace_typical", "chuyeenj");
    time_word("backspace_adversarial", "ruowsowowrjxrx");
    worst_backspace();

    bench("telex_vietnamese", telex.clone(), None, &vi_telex, 4000);
    bench("vni_vietnamese", vni.clone(), None, &vi_vni, 4000);
    bench("telex_english_restore", telex.clone(), None, &en, 4000);
    bench(
        "telex_restore_heavy",
        telex.clone(),
        None,
        &restore_heavy,
        4000,
    );
    bench("backspace_repair_short", telex.clone(), None, &back, 2000);
    bench(
        "backspace_repair_long",
        telex.clone(),
        None,
        &back_long,
        500,
    );
    bench(
        "macros_2000_entries",
        macro_cfg,
        Some(macros),
        &macro_text,
        4000,
    );
}

/// Deterministic pseudo-random typing: words of 2 to 17 keys from an alphabet
/// full of Telex keys, some Backspaces, then a space.
fn random_events(count: usize, alpha: &[u8]) -> Vec<Ev> {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let mut out = Vec::with_capacity(count + 32);
    while out.len() < count {
        let len = 2 + (next() % 16) as usize;
        for _ in 0..len {
            out.push(Ev::Key(
                alpha[(next() % alpha.len() as u64) as usize] as char,
            ));
        }
        for _ in 0..(next() % 3) {
            out.push(Ev::Back);
        }
        out.push(Ev::Key(' '));
    }
    out
}

/// Time every event separately over several passes, report the slowest one and
/// the 99.9th percentile (the tail matters because the hook must return fast).
fn worst_event(name: &str, cfg: Config, evs: &[Ev]) {
    let mut e = Engine::new(cfg);
    let mut best = vec![u128::MAX; evs.len()];
    for _ in 0..5 {
        e.reset();
        for (i, ev) in evs.iter().enumerate() {
            let t = Instant::now();
            let sink = feed(&mut e, std::slice::from_ref(ev));
            let ns = t.elapsed().as_nanos();
            black_box(sink);
            best[i] = best[i].min(ns);
        }
    }
    let worst = best.iter().copied().max().unwrap_or(0);
    let at = best.iter().position(|&n| n == worst).unwrap_or(0);
    let mut sorted = best.clone();
    sorted.sort_unstable();
    let p999 = sorted[sorted.len() * 999 / 1000];
    let ctx: String = evs[at.saturating_sub(18)..=at]
        .iter()
        .map(|ev| match ev {
            Ev::Key(c) => *c,
            Ev::Back => '<',
        })
        .collect();
    println!("{name:<26} worst {worst:>8} ns   p99.9 {p999:>8} ns   (at ...{ctx:?})");
}

/// Hash every action over a matrix of configs so a speed change can be proved
/// to leave the output untouched: `BENCH_FINGERPRINT=1 cargo bench -p vibekey-engine`
/// before and after must print the same lines.
fn fingerprint() {
    let mut cases = Vec::new();
    for method in [
        InputMethod::Telex,
        InputMethod::SimpleTelex,
        InputMethod::Vni,
    ] {
        for tone_style in [ToneStyle::Classic, ToneStyle::Modern] {
            for spell_check in [true, false] {
                for free_marking in [true, false] {
                    for auto_restore in [true, false] {
                        cases.push(Config {
                            method,
                            tone_style,
                            spell_check,
                            free_marking,
                            auto_restore,
                            macros_enabled: false,
                            macro_auto_case: true,
                        });
                    }
                }
            }
        }
    }
    // Streams for the fingerprint. They cover what the timing streams skip:
    // z (clears a tone), the brackets (a letter in a Vietnamese word, punctuation
    // in a foreign one), q p v, upper case, and a stream that is mostly marks.
    let telex = vec![
        random_events(40_000, FP_TELEX_ALPHA),
        random_events(40_000, FP_MARKS_ALPHA),
        random_events(40_000, FP_BRACKET_ALPHA),
    ];
    let vni = vec![
        random_events(40_000, FP_VNI_ALPHA),
        random_events(40_000, FP_VNI_MARKS_ALPHA),
    ];
    let mut all = 0xcbf2_9ce4_8422_2325u64;
    for cfg in cases {
        let evs = if cfg.method == InputMethod::Vni {
            &vni
        } else {
            &telex
        };
        let mut e = Engine::new(cfg.clone());
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mix = |h: &mut u64, v: u64| {
            *h ^= v;
            *h = h.wrapping_mul(0x0100_0000_01b3);
        };
        for evs in evs {
            for ev in evs {
                let act = match *ev {
                    Ev::Key(c) => e.key(c),
                    Ev::Back => e.backspace(),
                };
                match act {
                    Action::Pass => mix(&mut h, 1),
                    Action::Replace {
                        backspaces,
                        text,
                        resend,
                    } => {
                        mix(&mut h, 2 + backspaces as u64 * 4 + resend as u64);
                        for b in text.bytes() {
                            mix(&mut h, b as u64);
                        }
                    }
                }
                for b in e.shown().bytes() {
                    mix(&mut h, b as u64);
                }
            }
        }
        all ^= h.rotate_left(7);
        println!(
            "{:?} {:?} spell={} free={} restore={} -> {h:016x}",
            cfg.method, cfg.tone_style, cfg.spell_check, cfg.free_marking, cfg.auto_restore
        );
    }
    println!("ALL {all:016x}");
}

/// Words of 10 to 16 keys, one Backspace, a space. Most of them leave a mark
/// behind, so the Backspace runs the repair search, and many have no fitting
/// answer, so the search runs to the end.
fn repair_fail_events(words: usize) -> Vec<Ev> {
    const ALPHA: &[u8] = b"aaaeeeiioouuydntchgsfrxjwwk";
    let mut x: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let mut out = Vec::new();
    for _ in 0..words {
        for _ in 0..(10 + next() % 7) {
            out.push(Ev::Key(
                ALPHA[(next() % ALPHA.len() as u64) as usize] as char,
            ));
        }
        out.push(Ev::Back);
        out.push(Ev::Key(' '));
    }
    out
}

/// Search random 12 to 16 key words for the slowest single Backspace, then
/// time that word again (best of many runs). This is the real worst case of the
/// repair search: a word whose current text no shorter key list reproduces.
fn worst_backspace() {
    let alphas: [&[u8]; 4] = [
        b"aeouwsfrxjdtnch",
        b"aaooeeuuwwssjjrrxx",
        b"uoieaywsrfxjtnmcg",
        b"aaaaeeeeoooouuuunnnssjjtt",
    ];
    let mut x: u64 = 0xDEAD_BEEF_1234_5679;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let mut e = Engine::new(Config::default());
    let (mut slowest, mut word) = (0u128, String::new());
    for iter in 0..300_000u32 {
        let alpha = alphas[(iter % 4) as usize];
        let n = 12 + (next() % 5) as usize;
        let s: String = (0..n)
            .map(|_| alpha[(next() % alpha.len() as u64) as usize] as char)
            .collect();
        // Fastest of three tries, so a scheduler hiccup is not mistaken for a slow word.
        let mut ns = u128::MAX;
        for _ in 0..3 {
            e.reset();
            for c in s.chars() {
                black_box(e.key(c));
            }
            let t = Instant::now();
            black_box(e.backspace());
            ns = ns.min(t.elapsed().as_nanos());
        }
        if ns > slowest {
            (slowest, word) = (ns, s);
        }
    }
    time_word("worst_backspace_found", &word);
}

/// Latency of one Backspace after a fixed word (best of many runs).
fn time_word(name: &str, word: &str) {
    let mut e = Engine::new(Config::default());
    let mut best = u128::MAX;
    for _ in 0..200 {
        e.reset();
        for c in word.chars() {
            black_box(e.key(c));
        }
        let t = Instant::now();
        black_box(e.backspace());
        best = best.min(t.elapsed().as_nanos());
    }
    println!("{name:<26} Backspace after {word:?}: {best} ns");
}

/// Every key sequence of up to 8 events over two small alphabets (letters that
/// make and break tones, the brackets, Backspace, space), each typed into a
/// fresh engine. Random streams rarely reach the corners where a replay meets a
/// key that ends the word; this does. Compare the hash before and after a change:
/// `BENCH_EXHAUSTIVE=1 cargo bench -p vibekey-engine`.
fn exhaustive() {
    const ALPHABETS: [&[Ev]; 2] = [
        &[
            Ev::Key('a'),
            Ev::Key('s'),
            Ev::Key('z'),
            Ev::Key('['),
            Ev::Key('w'),
            Ev::Back,
            Ev::Key(' '),
        ],
        &[
            Ev::Key('o'),
            Ev::Key('j'),
            Ev::Key('x'),
            Ev::Key(']'),
            Ev::Key('d'),
            Ev::Back,
            Ev::Key(' '),
        ],
    ];
    const LEN: usize = 8;
    let mut all = 0xcbf2_9ce4_8422_2325u64;
    for alpha in ALPHABETS {
        let n = alpha.len();
        let mut e = Engine::new(Config::default());
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut count = 0u64;
        for len in 1..=LEN {
            let mut idx = vec![0usize; len];
            loop {
                e.reset();
                for &i in &idx {
                    let act = match alpha[i] {
                        Ev::Key(c) => e.key(c),
                        Ev::Back => e.backspace(),
                    };
                    let (a, t, r) = match act {
                        Action::Pass => (0usize, 0usize, 0usize),
                        Action::Replace {
                            backspaces,
                            text,
                            resend,
                        } => (
                            1 + backspaces,
                            text.bytes().map(|b| b as usize).sum(),
                            resend as usize,
                        ),
                    };
                    h = (h ^ (a as u64 * 131 + t as u64 * 7 + r as u64))
                        .wrapping_mul(0x0100_0000_01b3);
                    for b in e.shown().bytes() {
                        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
                    }
                }
                count += 1;
                // Next sequence (odometer); stop after the last one.
                let mut k = len;
                let done = loop {
                    if k == 0 {
                        break true;
                    }
                    k -= 1;
                    idx[k] += 1;
                    if idx[k] < n {
                        break false;
                    }
                    idx[k] = 0;
                };
                if done {
                    break;
                }
            }
        }
        println!("EXHAUSTIVE {count} sequences -> {h:016x}");
        all ^= h.rotate_left(11);
    }
    println!("EXHAUSTIVE ALL {all:016x}");
}
