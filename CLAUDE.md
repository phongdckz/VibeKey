# VibeKey - project context for AI agents

Read this first. It is a map and a list of traps, so you do not have to scan the whole repo.
Deeper design notes: `docs/ARCHITECTURE.md` (engine, hook, threads; written before the macro editor and the
About tab, so the file list there is incomplete). User-facing behaviour and settings: `README.md`.

## What it is

A small, portable Vietnamese keyboard for Windows, written in Rust. One exe (about 450 KB), no installer, no network unless the user turns on the update
check, no runtime dependency except `windows-sys` and one small signature crate (`ed25519-compact`, update check only). Telex, Simple Telex and VNI; Unicode output only. Tray icon, a settings
window, a macro (abbreviation) editor. MIT licence, author Phong Cao Do. Version 0.1.10 (see `Cargo.toml`).

## Workspace

```text
Cargo.toml                       workspace; edition 2024, rust-version 1.85; release profile tuned for size
crates/vibekey-engine/           PURE Rust. No I/O, no platform code, #![forbid(unsafe_code)], no dependencies
  src/types.rs                   Letter, Mark, Tone, Config, InputMethod, ToneStyle
  src/method.rs                  key classification per input method
  src/ortho.rs                   spelling tables, validator, tone placement
  src/glyph.rs                   (letter, tone) -> precomposed char
  src/word.rs                    the word being typed and all edit rules
  src/macros.rs                  MacroTable (parse/expand), check_entry + EntryError (shared validation)
  src/engine.rs                  public API: Engine::key / backspace / literal -> Action::{Pass, Replace}
  tests/typing.rs                golden tests + random-input consistency test
  benches/engine.rs              std-only benchmark + output fingerprint (harness = false)
crates/vibekey/                  Windows app (windows-sys + ed25519-compact; all `unsafe` lives here)
  src/main.rs                    start-up, single instance mutex, message loop (calls macro_editor::pre_translate)
  src/hook.rs                    low-level keyboard/mouse hooks, SendInput, hotkeys, the Engine (own thread)
  src/shell.rs                   hidden "VibeKeyShell" window: tray icon, tray menu, 3 s macro-file poll timer
  src/ui/                        settings window "VibeKeySettings", hand-drawn with GDI+ (4 tabs), split by job:
    mod.rs                         constants, Field / Btn / Id / Hit, the Ui struct, re-exports (the public surface)
    theme.rs                       Theme, system_is_dark, strings_for, apply_frame_theme
    model.rs                       what controls read and change, activate, tabs, hit test (no drawing)
    paint.rs                       layout (measure + paint in one pass), draw_row, draw_button, About card
    window.rs                      window class, show(), sizing, wnd_proc
  src/update.rs                  PURE update logic: Version, signed Manifest, marker file, swap_in / rollback (tested)
  src/update_net.rs              WinHTTP GET, BCrypt SHA-256, update worker threads, watch_new_instance (all update `unsafe`)
  src/trace.rs                   opt-in diagnostic log (trace=true or the General tab switch, start/stop at run time via `App::sync_trace`), written by its own thread, never from the hook
  src/state.rs                   ModeMemory: last mode + per-program mode, vibekey.state text (pure, tested)
  src/macro_editor.rs            macro editor window "VibeKeyMacros", NATIVE controls (list view + edits)
  src/macro_file.rs              macros.txt as a line model that keeps comments and unreadable lines (pure, testable)
  src/gfx.rs                     GDI+ wrapper, logo and icon drawing
  src/config.rs                  vibekey.ini / macros.txt parsing, Paths::locate (portable vs %APPDATA%), write_atomic
  src/i18n.rs                    Strings (VI and EN), nested MacroStrings for the editor
  src/app.rs                     process-wide state (settings, hook handle, macro file stamp)
  src/util.rs                    helpers shared by the Windows modules: `wide` (UTF-16 for Win32), `lock` (poison-tolerant mutex lock)
  src/autostart.rs               optional HKCU Run entry
  vibekey.manifest, vibekey.rc   asInvoker, PerMonitorV2 DPI, UTF-8 code page, Common-Controls v6; icon + version info
  examples/make_icon.rs          regenerates assets/vibekey.ico
```

Dependency direction is one way: `vibekey` -> `vibekey-engine`. Keep platform code out of the engine.

## Commands

```bat
cargo test --workspace          :: engine unit + golden tests, config, macro_file tests
cargo clippy --workspace --all-targets   :: kept at zero warnings
cargo build --release           :: target\release\vibekey.exe
cargo bench -p vibekey-engine   :: engine timings (release profile, so opt-level z like the shipped exe)
```

Performance work on the engine: run `cargo bench -p vibekey-engine` before and after. A speed change must not change
output, so also run `BENCH_FINGERPRINT=1 cargo bench -p vibekey-engine` (hashes every Action over 48 configs, ends with an
`ALL <hash>` line) and diff the two outputs. The fingerprint's random streams do NOT separate every variant (a refused
replay key left untouched vs the word cleared gave the same hash), so for changes to `replay`, `repair_raw` or
`restore_keys` also run `BENCH_EXHAUSTIVE=1 cargo bench -p vibekey-engine` (every sequence of up to 8 events over
bracket / tone / Backspace alphabets, about 25 s) and compare its `EXHAUSTIVE ALL` hash with the one from the old code. The replay searches (`Engine::repair_raw`, `restore_keys`) and `ortho::check`
are the hot spots; `opt-level = "z"` makes slice compares and table scans expensive, so tables are packed integers.

`target/` and `/ref/` (third-party reference material) are git-ignored. `Cargo.lock` is tracked.

## How typing works (30-second version)

Hook thread sees a key -> `Engine::key(c)` -> `Action::Pass` (let the key through) or `Action::Replace { backspaces,
text, resend }` (swallow the key, send Backspaces plus Unicode text with `SendInput`, tagged `dwExtraInfo = MAGIC` so
the hook ignores its own output). The engine always knows what it put on screen (`shown`). Word state resets on mouse
click, foreground change, Ctrl/Alt/Win combos and non-character keys. Tone placement is computed at render time, never
moved by hand.

## Settings and files

- `vibekey.ini` (`key=value`) and `macros.txt` live next to the exe if that folder is writable or already holds the
  ini (portable mode), else in `%APPDATA%\VibeKey`. Parsing is forgiving; unknown keys are ignored.
- Limits: files 256 KiB (`config::MAX_FILE_BYTES`; a larger macro file is silently ignored on load, so every writer must
  check), macro key 32 chars, text 1024 chars, 4096 macros, word 40 letters.
- Macro file format: one `key:text` per line (a tab also separates), `;` or `#` start a comment, a later duplicate key
  wins. A key cannot contain whitespace, control characters or `:`, and cannot start with `;` or `#`. `check_entry` in
  `macros.rs` is the single source of these rules; the parser, `MacroFile` and the editor all use it.
- Macros match the TEXT SHOWN on screen after Vietnamese transforms (so key `dd` can never match, it shows `đ`), and
  expand on a word break (space, Enter, punctuation). `macro_auto_case` adapts to `Vn` / `VN`.
- Changing the macro file: the shell timer polls its mtime every 3 s and reloads; the editor calls
  `app().refresh_macros_if_changed()` after saving to apply at once.
- `vibekey.state` (next to the ini) holds the mode of the last run (`mode=vi|en`) and `app=<exe>;<vi|en>` lines (max 256,
  least recently changed dropped first). There is NO start-up setting: the app starts in the saved mode (English on
  the first run). The old `start_vietnamese` ini key is ignored. The hook thread never writes files: it changes
  `ModeMemory` (shared `Arc<Mutex>`) and posts `WM_APP_STATE`; the shell restarts a 2 s `TIMER_SAVE`, and
  `app().save_state()` writes only if the text changed. `main` saves once more after the hook thread has stopped.

## The two windows (different UI technology on purpose)

- Settings (`ui/`): custom-drawn GDI+, no child controls. `Ui::layout(cv: Option<&Canvas>, ...)` is ONE code path for
  measuring (cv = None) and painting; hit rectangles are produced by the same pass. Add a setting by: field in
  `config::Settings` + parse/serialize in `config.rs`, a `Field` variant (`ui/mod.rs`) + `rows_for` entry and toggle/choice handling (`ui/model.rs`), strings in BOTH
  `VI` and `EN`, and the engine `Config` if it affects typing.
- Macro editor (`macro_editor.rs`): native `SysListView32` (virtual, `LVS_OWNERDATA`, rows read from `MacroFile`), two
  `EDIT` boxes, buttons. Themed with `SetWindowTheme` (`DarkMode_Explorer` / `DarkMode_CFD`) plus `WM_CTLCOLOR*` and
  brushes; follows `AppsUseLightTheme`. Changes stay in memory until Save; close asks if dirty; save asks before
  overwriting a file changed outside the app. Keys: Enter in an edit adds/updates, Del removes, Ctrl+S saves, Esc closes.
  Tab/Enter/Esc work because `main.rs` calls `macro_editor::pre_translate` before dispatch (`IsDialogMessageW`).
  State is `Cell`/`RefCell` and never borrowed across a Win32 call, because Win32 re-enters the window procedure.
  `WM_CLOSE` calls `DestroyWindow` last and touches nothing after (the state box is freed in `WM_NCDESTROY`).
- `ui::Theme`, `ui::system_is_dark`, `ui::apply_frame_theme`, `ui::strings_for` are `pub(crate)` and shared.

## Threads

UI thread: tray/shell window, settings window, macro editor, message loop. Hook thread: hooks, WinEvent hook, the
`Engine`. They share `Arc<Mutex<Shared>>` plus thread messages (`WM_HOOK_RELOAD` etc.). The hook callback must return
fast or Windows removes the hook, so no file I/O there.

Hook quirks worth knowing:
- Macros are switched off while the foreground window belongs to VibeKey's own process (`State::sync_macros`,
  `own_window`), otherwise typing `vn` in the macro editor would expand before it can be added.
- `refresh_focus()` uses `try_borrow_mut` on `STATE` and silently does nothing when `STATE` is already borrowed. Code
  that runs with `STATE` borrowed (`apply_shared`, `on_key`) must call `State::update_focus` on `self` directly, as
  `apply_shared` now does. Focus is also re-checked on every key down.
- Unicode key events (`VK_PACKET`, what `tap_unit` sends) share one per-thread "current character" slot that the target
  reads when it translates the key. A slow target (Windows 11 Notepad) reads it after the next packet overwrote it, so a
  batch of packets comes out as wrong letters (`instead` -> `ddddddd`, `ín` -> `nn`). Pausing between packets did NOT
  fix it. What fixed it: for programs in `Settings::paced_apps` (default `notepad.exe`), `send` types ASCII letters,
  digits and space with real key events (`RealKeys::plan`: layout, CapsLock and a held Shift are respected, otherwise it
  falls back to a packet) and sends each remaining packet as its own step (`Outbox`). Found with `trace=true` (see
  `trace.rs`; the log holds typed text, never commit or upload it). The hook sees none of its own injected events.
- Per-program mode (`State::enter_app`, `mode_changed`): on focus change the mode of the program being left is stored,
  then the mode stored for the new one is applied (a program never seen keeps the current mode). Ignored as "not a
  program": VibeKey's own windows, windows `inspect_window` cannot open (no exe name), and the taskbar / tray overflow
  (`is_shell_surface`; `Shell_TrayWnd`, `Shell_SecondaryTrayWnd` and `TopLevelWindowForOverflowXamlIsland` were seen on
  this Windows 11 machine, `NotifyIconOverflowWindow` is the Windows 10 name), so a tray click does not count as leaving
  the program. Store apps share `ApplicationFrameHost.exe`, so they share one mode. A real tray click, real focus
  changes and typing were not exercised from this machine. The shell also saves on `WM_ENDSESSION`.
- The foreground WinEvent hook uses `WINEVENT_SKIPOWNPROCESS`, so entering VibeKey's own windows is detected only on the
  next key press.

## Updates (self-update from GitHub Releases)

Opt-in (`check_updates`, default false; the About tab button always works). Flow and trust model:

- The release workflow writes `update.txt` (`version`, `asset`, `sha256`, `size`) and `update.txt.sig` (raw 64-byte Ed25519
  over the exact bytes of `update.txt`). The app fetches `releases/latest/download/update.txt(.sig)`, calls `update::verify`
  BEFORE `Manifest::parse`, builds the asset URL itself (`Manifest::asset_url`, never read from the manifest), checks size,
  `MZ` and SHA-256 (`update_net::sha256`, BCrypt), then `update::swap_in` (rename exe -> `.old`, `.new` -> exe, 5 retries for
  an antivirus lock, undo on failure). A running exe can be renamed but not overwritten, which is the whole trick.
- `PUBLIC_KEYS` in `update.rs` is the only trust anchor. It holds the release public key (set since 0.1.4); an all-zero
  slot never verifies (fail closed). The private key lives only in the GitHub secret `UPDATE_SIGNING_KEY` and an offline backup;
  never put it, or any token, in the repo. The second slot is for key rotation.
- Workers (`update_net::spawn_check` / `spawn_install`) run on their own thread, never the hook or UI thread, and report
  through `App::set_update_state` + one `WM_APP_UPDATE` posted to the shell. `release` has `panic = "abort"`, so a worker must
  not panic: no `unwrap` in `update_net.rs`.
- After an install the shell calls `macro_editor::close_for_restart()` (the editor's own save prompt; Cancel aborts the
  restart), then the existing Restart path in `main` starts the exe from `App::exe_path` (cached at start: after the rename
  `current_exe()` may report either name). `App::watch_restart` makes the OLD process watch the new one for 10 s
  (`watch_new_instance`): the new tray window `VibeKeyShell` appearing is success; the new exe exiting first triggers
  `update::rollback` and a relaunch of the old exe; a slow-but-alive new exe is left alone.
- `vibekey.update` marker (`state=pending|rolled_back`, `version`) lives in the settings folder. A `pending` marker for the
  running version arms `TIMER_HEALTHY` (60 s, 5 s in debug builds); if the hook thread is still alive then,
  `update::confirm_healthy` deletes `vibekey.exe.old` and the marker. Nothing else deletes `.old`. `rolled_back` makes that
  version "not offered again in this run".
- Debug builds only (`cfg(debug_assertions)`, absent from release): `VIBEKEY_UPDATE_BASE` (replaces the `releases` base,
  may be `http://127.0.0.1:PORT/...`) and `VIBEKEY_UPDATE_PUBKEY` (64 hex digits, extra trusted key). They let the whole flow
  run against a local HTTP server with a throwaway key; see "Testing" below.
- The workflow refuses a tag that differs from the `Cargo.toml` version (otherwise every install would be offered the same
  update again) and fails if the `UPDATE_SIGNING_KEY` secret is missing.

## Conventions

- Text (code, comments, docs, UI strings in English): ASCII hyphen `-` only. No en dash or em dash anywhere.
- Every user-visible string goes into `i18n.rs` in BOTH `VI` and `EN`; a field missing in one is a compile error.
- Engine stays `forbid(unsafe_code)` and I/O free. App `unsafe` sits inside `unsafe fn` bodies / `unsafe {}` blocks.
- File writes go through `config::write_atomic` (temp file then rename).
- `windows-sys` features are opt-in per module: a missing constant or function usually means a missing feature in
  `crates/vibekey/Cargo.toml` (e.g. `Win32_UI_Controls` for list view and `SetWindowTheme`). The `SS_*` static styles do
  not exist in the crate, `macro_editor.rs` defines them locally. Handles are raw pointers (`HWND = *mut c_void`).
- Git history so far uses short imperative messages ("Add about tab"). The author's global rules ask for Conventional
  Commits; follow the user's current instruction. Never commit or push unless asked.

## Testing and verification on this machine

- Windows 11, no Python installed. Use cargo, PowerShell or bash.
- Unit tests cover the engine, config parsing, `MacroFile`, `check_entry`. There is no automated UI or hook test.
- Claude's sandbox BLOCKS injected keyboard input (SendKeys / SendInput / keybd_event reach nothing, even a plain
  WinForms textbox), so the hook cannot be tested end to end from here. Say so instead of claiming it works. Never send
  blind keystrokes: they land in whatever window has focus. Verify foreground and focus first, or do not send.
- UI can be driven and screenshotted without input injection: run a COPY of the exe from a scratch folder (portable mode
  puts `vibekey.ini` and `macros.txt` beside it, so your real files stay untouched), find windows by class
  (`VibeKeyShell`, `VibeKeySettings`, `VibeKeyMacros`), post `WM_APP+3` (0x8003) to the shell to open settings, `PostMessage`
  mouse clicks to the settings window, then use `GetDlgItem` ids (list 101, key 102, text 103, add 104, delete 105,
  save 106, close 107, status static has id 0) with `WM_SETTEXT` / `BM_CLICK`, and `PrintWindow(hwnd, dc, 2)` to capture.
- PowerShell 5.1 traps: passing `$null` to a string P/Invoke parameter sends `""` (use `[NullString]::Value`); a script
  with non-ASCII text needs a UTF-8 BOM; `Set-ItemProperty` on theme registry values needs `-Type DWord`.
- Updater test without GitHub: build a copy of the repo with a higher version in `Cargo.toml` (in a scratch folder, so the
  real tree is untouched), serve `releases/latest/download/update.txt(.sig)` and `releases/download/X.Y.Z/<asset>` from a
  PowerShell `HttpListener`, sign `update.txt` with a throwaway `openssl genpkey -algorithm ed25519` key, start a COPY of the
  old debug exe with `VIBEKEY_UPDATE_BASE` and `VIBEKEY_UPDATE_PUBKEY` set, open About (`WM_APP+3` to the shell, click the
  About tab), post `WM_APP+21` to the settings window (check, then again for the confirm box), and answer the box with
  `WM_COMMAND` (`IDYES` = 6, `IDNO` = 7, `IDCANCEL` = 2). Use `[NullString]::Value` for a null window title in `FindWindowW`.
  `cargo test -p vibekey -- --ignored` runs the one test that needs a real network.
- A second launch of `vibekey.exe` only forwards to the running instance (mutex `Local\VibeKey.Singleton`), and a
  running exe locks `target\...\vibekey.exe`. Stop only processes you started.

## Known gaps (also in README "Limitations")

Not tested live: browsers, Office, terminals, games, remote desktop, elevated windows, high-DPI, multiple keyboard
layouts, the tray menu, "Start with Windows", VNI and Simple Telex in a real app, long-running stability. Output is
Unicode only (no TCVN3, VNI-Windows, VIQR, CP1258, no charset converter). Not code-signed (SmartScreen may warn).
The updater was exercised end to end only against a local test server (see "Testing"). Not tried: the tray balloon and its
click, the one-time "ask" balloon for upgraders, a real GitHub release (the repo must be public and the secret `UPDATE_SIGNING_KEY` must match `PUBLIC_KEYS`), Windows 10, FAT32 / exFAT, a read-only program folder, a proxy.
The macro editor was checked at 100% scale in light and dark mode through window messages; its hook bypass (macros off in
own windows) is compiled and reviewed but not exercised with real typing.
