# Changelog

All notable changes to VibeKey. Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the
project uses [Semantic Versioning](https://semver.org/). Dates are written as MMM D, YYYY.

## [Unreleased]

## [0.1.11] - Dec 22, 2026

### Fixed

- Telex: the brackets `[` `]` `{` `}` can now be typed. Press the key twice: `[` gives `ơ`, `[[` gives `[`. Shift may
  differ between the two presses and the second one decides the character (`{[` gives `[`). Before, `[[` gave `ơơ`.

## [0.1.10] - Dec 21, 2026

### Fixed

- Abbreviations with a stroke now type correctly. `QDDND` gives `QĐND`, `hddnd` gives `hđnd` and `ddhqg` gives `đhqg`
  (VNI `9` works the same way). A word with no vowel is taken as an abbreviation: `dd` gives `đ` anywhere in it, the
  bar stays when the word ends, and a third `d` undoes it. Words with a vowel before the `dd` (`add`, `middle`) are
  unchanged. A macro whose key has a stroke (`qđnd`) now matches too.
- Side effect: a vowelless English word with `dd` such as `ddr` or `hdd` now shows `đ`; type `dd` once more to undo it.

## [0.1.9] - Dec 21, 2026

### Fixed

- Space then Backspace then more letters now carries on with the word. Before, `this`, Space, Backspace, `s` gave
  `thís` and `kee`, Space, Backspace, `en` gave `kêen`; they now give `this` and `keen`, the same as typing the word in
  one go. Only a Space brings the word back, and only until the next key. VibeKey still does not follow the caret, so a
  word is forgotten after an arrow key or a mouse click.

## [0.1.8] - Dec 16, 2026

### Added

- A "Diagnostic log" switch in the General tab. It starts and stops `vibekey-trace.log` at once, with no restart. The
  file is cleared when the app starts and appended to when the switch is turned off and on again. At 8 MiB the log stops
  (the newest lines are dropped, the file ends with a note), the switch shows as off, and one click starts a fresh file.
  The log records the keys typed in the focused program, so keep it private. `trace=true` in `vibekey.ini` still works.

### Changed

- The "Check now" button in the About tab is greyed out for 30 s after a check, so repeated clicks do not each send a
  request to GitHub.

## [0.1.7] - Dec 16, 2026

### Changed

- The stroke key can now be typed after the rest of the word, like the other marks. With "Free marking" on, `dud` gives
  `đu` and `duowcjd` gives `được` (VNI: `du9`, `duo7c59`). The word must still be a valid syllable, so `dead` and
  `band` are left alone. Side effect: `did` now gives `đi`; turn "Free marking" off to keep the old behaviour.
- Undoing the stroke still works only right after the first `d` (`ddd` gives `dd`).

## [0.1.6] - Dec 15, 2026

### Changed

- Internal refactor with no change in behaviour: long functions are split into named steps and duplicated helpers are
  merged. The exe is about 3.5 KB smaller.
- Typing is a little faster (about 5 to 10% in the engine benchmark): a key that needs no correction no longer compares
  the whole word on screen.
- `.gitignore` now excludes `*.pem`, so the update signing key cannot be committed by accident.

## [0.1.5] - Dec 15, 2026

### Changed

- Version bump only, with no change to the program. It exists to test the self-update from 0.1.4.

## [0.1.4] - Dec 15, 2026

### Added

- "Restart" item in the tray menu, next to Exit. It saves the state, quits, and starts the exe again.
- Optional update check (General tab, off by default, asked once) and a "Check now" button in the About tab. A newer
  release is announced by a tray balloon, a tray menu item and the About tab. Nothing is downloaded until you confirm.
- One-click update from GitHub Releases. The release workflow publishes `update.txt` (version, file name, SHA-256, size)
  and `update.txt.sig` (Ed25519 signature). VibeKey verifies the signature, the size and the SHA-256, swaps the exe in
  place (the old one becomes `vibekey.exe.old`) and restarts. If the new exe quits within 10 seconds of the restart,
  the old one is restored automatically. `vibekey.exe.old` is deleted after the new version has run for a minute with
  the keyboard hook active.
- The release workflow refuses a tag that differs from the version in `Cargo.toml`, and fails when the signing secret
  `UPDATE_SIGNING_KEY` is missing.
- Settings keys `check_updates` and `update_prompted`.
- New dependency `ed25519-compact` (update signature check only). The exe grows by about 41 KB.
- Versions before 0.1.4 have no updater. Install 0.1.4 by hand once; later releases can be installed from inside the app.

### Changed

- The Vietnamese icon is a plain white V on red. The yellow tone mark above the V is gone, and the V is centred like the E.

### Fixed

- The tray "Restart" item and the update restart now offer to save unsaved changes in the macro editor first, and
  Cancel keeps VibeKey running.

## [0.1.3] - Dec 15, 2026

### Added

- GitHub Actions release workflow (`.github/workflows/release.yml`). Pushing a tag like `0.1.3` builds the Windows x64
  exe and publishes it as a GitHub release. This version has no change to the program itself; it exists to test the
  workflow.

## [0.1.2] - Dec 15, 2026

### Changed

- VibeKey now starts in English on the very first start (it was Vietnamese). This applies whenever there is no
  `vibekey.state` yet, so an upgrade from 0.1.0 also starts in English once; after that the last mode is restored as
  before.
- New logo colours. Vietnamese mode is a white V with a yellow tone mark on red, English mode is a white E on blue (it was
  amber on blue and white on slate grey). The tray icon, the window icon and the exe icon (`vibekey.ico`) all follow.

## [0.1.1] - Dec 14, 2026

### Added

- Remembers the typing mode (Vietnamese or English) per program. The mode of the program you leave is stored and the
  stored mode of the program you enter is applied. The last mode is also restored at start-up (`vibekey.state`).
- Engine benchmark: `cargo bench -p vibekey-engine` (standard library only). Two extra modes check that a speed change
  leaves the output untouched: `BENCH_FINGERPRINT=1` (hash of every action over 48 configurations) and
  `BENCH_EXHAUSTIVE=1` (every sequence of up to 8 events over bracket, tone and Backspace alphabets).

### Changed

- Faster typing engine. Telex typing went from about 200 to about 122 ns per key, and a word-break restore of a
  non-Vietnamese word from about 337 to about 165 ns per key.
- Faster Backspace repair. A repair after a typical word takes about 1 microsecond (was 4.1). The worst case found by
  search (`ruowsowowrjxrx`, 469 trials) takes about 0.35 ms (was 1.7 ms).
- Repair and restore now type trial key lists into a scratch word without rendering, and start each trial from the
  saved state of the unchanged keys. The second engine and the per-trial allocations are gone.
- Spelling tables (nuclei, initials, finals) are packed into integers and sorted at build time, so a lookup is a binary
  search. Letter rendering is a direct `match`. The tables stay readable lists in the source, and unit tests compare
  every lookup with a plain scan of the original table.
- Settings window code split into `ui/` modules (`theme`, `model`, `paint`, `window`). No change in behaviour.
- Output of the typing engine is unchanged. Release exe size: 354,304 to 355,328 bytes (+1 KB).

### Fixed

- Auto-restore of a non-Vietnamese word keeps working after a Backspace (`inte<<jection` gives `injection`).
- Windows 11 Notepad no longer shows wrong letters for a batch of Unicode key events (`instead` typed as `ddddddd`).
  For programs in `paced_apps` (default `notepad.exe`), plain letters, digits and space are sent as real key events and
  every other character as its own step.
- A replayed key that ends a word (Telex `[` after an earlier key was dropped) could trip a debug assertion in
  `cargo test` builds. It now starts a new word, as typing does.

### Documentation

- `docs/ARCHITECTURE.md` describes the replay searches and their measured cost. Removed the outdated "120
  microseconds" figure.
- `CLAUDE.md` documents how to run the benchmark and the two output checks.

## [0.1.0] - not released

First working version, never tagged. It was developed on the `develop` branch.

### Added

- Vietnamese keyboard for Windows in one portable exe, with no installer and no network access. Telex, Simple Telex and
  VNI input methods, Unicode output only.
- Pure Rust typing engine (`vibekey-engine`, no dependencies, no unsafe code) with spell checking, tone placement
  (classic and modern style), free marking, and auto-restore of words that are not Vietnamese.
- Tray icon, hotkeys, and a custom-drawn settings window with Vietnamese and English text and a light and dark theme.
- About tab.
- Macro (abbreviation) editor with a native list view, checked entries, and live reload of `macros.txt`.

[0.1.11]: https://github.com/phongdckz/VibeKey/compare/0.1.10...0.1.11
[0.1.10]: https://github.com/phongdckz/VibeKey/compare/0.1.9...0.1.10
[0.1.9]: https://github.com/phongdckz/VibeKey/compare/0.1.8...0.1.9
[0.1.8]: https://github.com/phongdckz/VibeKey/compare/0.1.7...0.1.8
[0.1.7]: https://github.com/phongdckz/VibeKey/compare/0.1.6...0.1.7
[0.1.6]: https://github.com/phongdckz/VibeKey/compare/0.1.5...0.1.6
[0.1.5]: https://github.com/phongdckz/VibeKey/compare/0.1.4...0.1.5
[0.1.4]: https://github.com/phongdckz/VibeKey/compare/0.1.3...0.1.4
[0.1.3]: https://github.com/phongdckz/VibeKey/compare/0.1.2...0.1.3
[0.1.2]: https://github.com/phongdckz/VibeKey/compare/0.1.1...0.1.2
[0.1.1]: https://github.com/phongdckz/VibeKey/compare/4fc9580...v0.1.1
[0.1.0]: https://github.com/phongdckz/VibeKey/commit/b08353e
