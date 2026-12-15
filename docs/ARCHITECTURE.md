# VibeKey architecture

## Layout

```text
Cargo.toml                    workspace, release profile tuned for size
crates/
  vibekey-engine/             pure Rust, no dependencies, no unsafe code
    src/types.rs              Letter, Mark, Tone, Config
    src/method.rs             Telex / Simple Telex / VNI key classification
    src/ortho.rs              Vietnamese spelling tables and validator
    src/glyph.rs              (letter, tone) -> precomposed Unicode character
    src/word.rs               the word being typed, all editing rules
    src/macros.rs             abbreviation table
    src/engine.rs             public API, screen diff, word breaks
    tests/typing.rs           golden tests and a random-input sync test
    benches/engine.rs         std-only benchmark and output fingerprint (cargo bench)
  vibekey/                    Windows application (windows-sys, plus ed25519-compact for update signatures)
    src/hook.rs               low-level hooks, SendInput, hotkeys
    src/shell.rs              hidden window, tray icon and menu
    src/ui/                   settings window (hand-drawn flat controls)
      mod.rs                  constants, control types, the Ui state struct
      theme.rs                colours, dark mode, strings lookup, frame theme
      model.rs                what each control reads and changes (no drawing)
      paint.rs                layout and painting, one path for measure and draw
      window.rs               window class, creation, sizing, message loop
    src/gfx.rs                GDI+ wrapper: rounded shapes, text, icon
    src/config.rs             settings and macro files, portable paths
    src/state.rs              remembered typing mode: last run and per program
    src/macro_editor.rs       macro editor window (native controls)
    src/macro_file.rs         macros.txt as a line model that keeps comments
    src/i18n.rs               Vietnamese and English strings
    src/app.rs                shared state between threads
    src/autostart.rs          optional HKCU Run entry
    src/main.rs               start-up, single instance, message loop
    vibekey.manifest          asInvoker, per-monitor DPI v2, UTF-8
    vibekey.rc                resources: exe icon, manifest, version info
    build.rs                  compiles vibekey.rc (embed-resource, SDK rc.exe)
    assets/vibekey.ico        generated logo, 16 to 256 px (checked in)
    examples/make_icon.rs     regenerates the .ico and a preview sheet
docs/
  ARCHITECTURE.md             this file
```

The dependency arrow points one way: `vibekey` depends on `vibekey-engine`. The engine knows nothing about Windows, so it can be tested on any platform and reused for another front end.

## Engine

### Data model

A word is a list of `Letter { base, mark, upper, synth }` plus a single `Tone`.

- `base` is the lowercase base letter, `mark` is `None`, `Circumflex`, `Breve`, `Horn` or `Stroke`.
- `synth` records that the letter was created by a key (for example the `w` that became `ư`), so that typing the key again can restore the original.
- The tone is stored once for the whole word. Where it is drawn is decided at render time (`ortho::tone_index`), so there is no code that moves a tone when the word changes. Classic style (hòa) and modern style (hoà) are a single branch in that function.

### Key flow

```text
key(c)
  -> classify(method, c)            Op::Tone | Roof | Hook | Stroke | Insert | None
  -> word.feed(c)                   try_edit(op): apply, validate, roll back if invalid
  -> render new text
  -> diff(previous render, new)     common prefix is kept
  -> Action::Pass | Action::Replace { backspaces, text, resend }
```

`Replace` tells the platform layer how many characters to erase and what to type. Because the engine always knows what it last put on screen (`Engine::shown`), a Backspace key press is also routed through the engine, which re-renders and corrects the screen when the tone has to move.

### Validation

`ortho::check` returns `Valid`, `Pending` or `Invalid`.

- Tables hold the initial consonants, the vowel nuclei (each with the set of allowed final consonants and a "complete" flag) and the finals.
- `Pending` covers shapes that are not words yet but can become one (`uo` heading for `ươ`, `ie` heading for `iê`). Marks are never rejected while a word is pending.
- Special cases: `qu` and `gi` absorb the following `u` or `i`. `gh` and `ngh` go with front vowels, `k` goes with front vowels and `y`, `c` and `ng` do not.
- Words ending in `c`, `ch`, `p`, `t` only accept the acute and dot-below tones.
- The tables stay readable lists in the source. At build time they are packed into integers and sorted (`const fn`), so a lookup is a binary search over `u64` values and not a scan with slice compares. Unit tests compare every lookup with a plain scan of the original table.

### Auto-restore and foreign words

When a word becomes invalid (for example `windows`, `www`) the engine sets `foreign`, which stops all transforms for the rest of the word. At the word break, if the word contains transformed letters and the raw keystrokes are known, the engine replaces it with them (`resend` also re-sends the break key).

### Limits

| Item | Limit |
|------|-------|
| Word length | 40 letters, longer input is passed through |
| Macro key | 32 characters |
| Macro text | 1024 characters |
| Macro count | 4096 entries, extra lines are counted in `skipped` |
| Settings and macro file size | 256 KiB |

## Windows layer

### Threads

| Thread | Owns | Talks to others through |
|--------|------|-------------------------|
| UI thread | tray window, settings window, message loop | `Arc<Mutex<Shared>>`, `PostThreadMessageW` |
| Hook thread | keyboard and mouse hooks, WinEvent hook, the `Engine` | atomics, thread messages |
| Update worker (short-lived) | one update check or install: WinHTTP, SHA-256, file swap | `App` update state + `WM_APP_UPDATE` to the tray window |

The hook callback must return fast or Windows removes the hook. It therefore only runs the engine and sends one `SendInput` batch. Anything that can block (reading files, parsing macros) happens on the UI side and the result is handed over as a message.

### Input and output

- Input: `WH_KEYBOARD_LL`. The character for a key comes from `ToUnicodeEx` with flag 4 so the keyboard layout's dead-key state is not disturbed, using the layout of the foreground thread.
- Output: Backspace key events, then Unicode key events (`KEYEVENTF_UNICODE`), all in one `SendInput` call. Every event carries `dwExtraInfo = MAGIC` and the hook skips events with that tag. `VK_PACKET` events from other programs are skipped too. Other injected input, such as remote desktop or an on-screen keyboard, is processed like normal typing.
- Browser address bars and search boxes select an inline suggestion after the typed text (`d` shows `d[ropbox.com]`), and Backspace then deletes only that selection, so `dd` would give `dđ`. For browser processes (a built-in list of executable names) a correction first types U+202F, which replaces the selection or is simply appended, then sends one extra Backspace for it. There is no setting for this; it only runs in browsers.
- The foreground program is re-checked on every key press, not only on the foreground WinEvent. The event can be late or missing, and a stale answer would apply the exclusion list and the browser fix to the wrong program.
- The word is reset on a mouse button press (`WH_MOUSE_LL`, buttons only), on a change of foreground window (`SetWinEventHook`), on Ctrl, Alt or Win combinations and on keys that do not produce a character.

### Elevated windows

Windows blocks a normal process from injecting input into an elevated one (UIPI). VibeKey tries to open the foreground process token and, if that fails, does nothing so that keys are not swallowed when they could not be re-sent. This is the intended design and has **not been tested** against a real elevated window. Whether a low-level hook still sees keys there, and whether a failed token open is a reliable sign of elevation, are unverified. Expect Vietnamese typing not to work inside elevated windows unless VibeKey itself runs as administrator.

### Updater

Off by default (`check_updates`). The release workflow publishes `update.txt` (version, asset name, SHA-256, size) and `update.txt.sig` (Ed25519 over those exact bytes). The app checks the signature first, then reads the manifest, builds the download address itself from a pinned base, and checks size, `MZ` and SHA-256 of the download. The swap renames the running exe to `.old` and puts the new file in its place; the old process then watches the new one for 10 seconds and rolls back if it exits without showing its window. A marker file (`vibekey.update`) tells the new process that it is the first run after an update; after a minute with the hook alive it deletes `.old`. Details, files and traps are in `CLAUDE.md` ("Updates"); the pure logic is `update.rs` (tested), everything that touches Windows is `update_net.rs`.

Trust: the public key in `update.rs` is the only anchor. A leaked private key means a hostile update for every user who turned updates on, so the key lives in a protected GitHub Environment and an offline backup. The signature is not Authenticode: Windows does not know it.

### Configuration and portability

`config::Paths::locate` chooses where files live:

1. If `vibekey.ini` already exists next to the executable, use that folder (portable mode).
2. Otherwise, if the executable folder is writable, use it and create the files there.
3. Otherwise use `%APPDATA%\VibeKey`.

Nothing is written to the registry unless the user switches on "Start with Windows". The value is removed again when the switch is turned off. Files are written to a temporary name and renamed, so a crash cannot leave a half-written file.

### Settings window

Drawn directly with GDI+ (anti-aliased rounded rectangles, Segoe UI Variable, double-buffered). Controls are toggle switches, segmented buttons and cards. It follows the system light or dark mode through the `AppsUseLightTheme` registry value, sets the dark title bar and caption colour through DWM attributes, scales per monitor, and supports keyboard use (Tab, Shift+Tab, Space, Enter, Left and Right on segmented controls, Esc).

## Logo and icons

`gfx::draw_logo` draws the logo with GDI+ geometry (no font), so the tray icon, the settings window icon and the exe icon come from one routine. Vietnamese mode is a white V on red (#C62828). English mode is a white E on blue (#0F6CBD). Stroke weights have a floor so the glyph holds up at 16 px.

The tray and window icons are rendered at run time for the current mode. The exe icon is `assets/vibekey.ico`, the red (Vietnamese) logo at 16, 20, 24, 32, 40, 48, 64, 128 and 256 px, generated once and checked in. After changing `draw_logo`, regenerate it and look at the preview:

```bat
cargo run -p vibekey --example make_icon -- crates\vibekey\assets\vibekey.ico preview.png
```

## Size

The release profile uses `opt-level = "z"`, link-time optimisation, one codegen unit, `panic = "abort"` and symbol stripping. The run-time dependencies are `windows-sys`, which compiles to direct imports, and `ed25519-compact` (pure Rust, no dependencies of its own), used only to check update signatures. `embed-resource` is a build-time dependency only. GDI+ ships with Windows.

### Backspace and the raw keys

`Word::raw` holds the keys typed in the word. After a Backspace there are two ways to keep it usable for auto-restore:

1. `Word::resync_raw`: when no tone or mark is left, each letter came from exactly one key, so `raw` is rebuilt from the letters (a Telex `w` that became `u` + horn is spelled `w` again). Exact and cheap.
2. `Engine::repair_raw`: when a mark survives, try dropping 1 to 3 keys (latest first, words up to 16 keys) and keep the first list that types into exactly the text on screen. If none fits, `edited` stays set and the word is not restored.

At a word break, `Engine::restore_keys` drops tone keys that a later key replaced, again only when typing the rest still shows the same text.

Both searches run on the hook thread and share one way of trying a key list: `Word::replay` applies the keys to a scratch `Word` with no rendering or diffing, and the word is rendered once at the end and compared. Nothing is allocated per trial (`Engine` keeps the scratch words and strings). `repair_raw` saves the word after every prefix of the keys and starts each trial from the state just before its first dropped key. `restore_keys` keeps the state of the keys before the one it is testing, for the same reason.

Cost, release build (`cargo bench -p vibekey-engine`): a repair after a typical word such as `chuyeenj` takes about 1 microsecond. The worst case found by search (`ruowsowowrjxrx`, 469 trials) takes about 0.35 milliseconds, once per word at most.
