# VibeKey

A small, portable Vietnamese keyboard for Windows, written in Rust.

The icon is a white **V** with a yellow tone mark on red while Vietnamese is on, and a white **E** on blue while it is off.

- One file, about 350 KB, no installer, no DLL, no network access.
- Telex, Simple Telex and VNI. Output is Unicode.
- Settings window with a status header (logo, mode, Vi/En switch) and four tabs (Typing, Shortcuts, General, About), in light and dark mode.
- Tray icon: click it to switch between Vietnamese (V) and English (E), double-click it to open the settings.

Status: version 0.1.3. See "Limitations" before relying on it.

## Use

1. Run `vibekey.exe`. On the first start the settings window opens.
2. Type in any program. Switch between Vietnamese and English with the hotkey (default Ctrl+Shift) or by clicking the tray icon.
3. Double-click the tray icon, or right-click it, for the settings, the macro editor, Restart and Exit.

Running it a second time only opens the settings window of the running copy.

### Telex quick reference

| Type | Get | Type | Get |
|------|-----|------|-----|
| `aa` `ee` `oo` | â ê ô | `s` `f` `r` `x` `j` | sắc, huyền, hỏi, ngã, nặng |
| `aw` | ă | `z` | remove tone |
| `ow` `uw` `w` | ơ ư ư | `dd` | đ |
| `ww` | w (the second `w` undoes `ư`) | `aww` | aw |
| `[` `]` | ơ ư | `Vieetj` | Việt |

Typing the same key again undoes the mark (`aaa` gives `aa`). Marks can be typed after the rest of the word (`thuowng` and `tuongw` are both fine).

VNI uses the digits 1-5 for tones, 6 for ^, 7 for the horn, 8 for the breve and 9 for đ.

## Portable behaviour

Settings live in `vibekey.ini`, macros in `macros.txt` and the remembered typing mode in `vibekey.state`.

- If `vibekey.ini` exists next to the program, or the folder is writable, VibeKey keeps its files there. Copy the folder to a USB stick and the settings travel with it.
- If the folder is read-only (for example under Program Files), files go to `%APPDATA%\VibeKey`.
- The registry is untouched unless you turn on "Start with Windows". That adds one value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` and turning the switch off removes it.

## Settings

All options are in the settings window and in `vibekey.ini`.

| Key | Values | Meaning |
|-----|--------|---------|
| `method` | `telex`, `simple_telex`, `vni` | Input method. Simple Telex has no `[` `]` shortcuts |
| `tone_style` | `classic`, `modern` | hòa or hoà |
| `free_marking` | `true`, `false` | Allow marks typed after the rest of the word |
| `spell_check` | `true`, `false` | Only transform when the syllable can be Vietnamese |
| `auto_restore` | `true`, `false` | Put the typed keys back for non-Vietnamese words (`windows`) |
| `macros` | `true`, `false` | Expand abbreviations from `macros.txt` |
| `macro_auto_case` | `true`, `false` | `Vn` expands to a capitalised text, `VN` to upper case |
| `hotkey` | `ctrl+shift`, `alt+z`, `ctrl+space`, `none` | Switch Vietnamese and English |
| `remember_app_mode` | `true`, `false` | Each program keeps its own Vietnamese or English mode (see "Remembered mode") |
| `language` | `auto`, `vi`, `en` | Interface language |
| `excluded_apps` | `game.exe;code.exe` | Programs where VibeKey does nothing |
| `paced_apps` | `notepad.exe` (default) | Programs that mix up corrections VibeKey sends (Windows 11 Notepad). For these, ASCII letters, digits and space are sent as real key events, and every Unicode character is sent on its own after a pause. Empty turns it off. Not in the settings window |
| `pace_ms` | `0` to `20` (default 5) | Pause between the steps of a correction in paced programs |
| `settle_ms` | `0` to `60` (default 30) | Wait after a correction before the next key is handled, in paced programs |
| `trace` | `true`, `false` | Diagnostics: write `vibekey-trace.log` next to the settings (restart to apply). It records the keys typed in the focused program, so check it before sharing |

### Remembered mode

VibeKey starts in the mode it was in when you last closed it (English on the very first start). There is no "start in Vietnamese" setting any more; an old `start_vietnamese` line in `vibekey.ini` is ignored.

With "Remember mode per app" on (the default), each program keeps its own mode. When you leave a program, VibeKey remembers the mode you left it in, and when you come back it switches to that mode. A program VibeKey has not seen yet keeps the current mode. Switching with the hotkey, the tray icon or the Vi / En switch changes the mode of the program you are in. Clicking the taskbar or the tray does not count as leaving the program.

The modes are saved in `vibekey.state` next to `vibekey.ini` (up to 256 programs, the one changed longest ago is forgotten first). The file is rewritten about two seconds after a change and once at exit. Delete it to forget everything.

### Macros

Open the macro editor from the tray menu ("Edit macros...") or from the Shortcuts tab of the settings window. Select a macro to change it, type a new abbreviation to add one, then press Save (Ctrl+S). Delete removes the selected macro. Macros are not expanded while you type in the editor itself.

The editor keeps the comments and any lines it cannot read when it saves. Abbreviations cannot contain spaces or `:`, cannot start with `;` or `#`, and can be 32 characters long. An expansion can be 1024 characters long and there can be 4096 macros.

The data is one `abbreviation:text` per line in `macros.txt`, so the file can still be edited by hand. It is reloaded when it changes.

## Build

Requires Rust 1.85 or newer and the MSVC toolchain.

```bat
cargo test --workspace
cargo build --release
```

The result is `target\release\vibekey.exe`.

## Limitations

- **Windows only.** The engine crate is portable, the application is not.
- **Elevated windows (expected, not tested).** Windows does not let a normal program send keys to an administrator window. VibeKey is designed to detect that and stay out of the way, but this was not tried against a real elevated window, so typing there may be passed through unchanged or may not work at all. Run VibeKey as administrator if you need it there.
- **Output is Unicode only.** TCVN3, VNI-Windows, VIQR and CP1258 output and the charset converter are not implemented.
- **Correction by Backspace.** VibeKey fixes a word by sending Backspace and the new text. Some programs (for example a browser address bar with autocomplete) can show a short flicker or an unwanted suggestion. In browsers (Chrome, Edge, Firefox, Brave, Opera, Vivaldi, Chromium, Arc, LibreWolf, Waterfox, Internet Explorer) VibeKey types one invisible throwaway character before the Backspaces, so the inline address-bar suggestion cannot swallow a letter (`dd` would otherwise show `dđ`).
- **Windows Notepad.** The new Notepad reads Unicode key events late, so a batch of them can come out as the wrong letters (`instead` became `ddddddd` or `ssstead`). VibeKey sends ASCII as real key events there (see `paced_apps`). Several Vietnamese letters in a row (for example `ương`) are still sent as Unicode, one at a time after a pause; this was checked with `thương` only. Other programs that behave the same way can be added to `paced_apps`.
- **Backspace and auto-restore.** A word edited with Backspace is still restored to the typed keys (`in`, `te`, two Backspaces, `jection` becomes `injection`). When a tone or mark survives the Backspace, VibeKey looks for which typed keys are left (up to 3 deleted keys among the last 16) and uses them only if typing them again shows exactly the text on screen; otherwise the word is left as it is. Tone keys that a later tone key replaced are dropped from the restored text (`i n j f` then `s` restores as `ins`, not `injfs`).
- **Late `dd`.** The stroke applies only to a one-letter word, so `did` stays `did` and `ddi` gives `đi`.
- **Telex `w`.** `how` gives `hơ`, because `hơ` is a valid word.
- **No installer and no signed binary.** The release build is not code-signed, so SmartScreen may warn on first run.
- **Test coverage.** The engine has 31 unit and golden tests plus a random-input consistency test (18,000 key sequences). The application was driven with automated key input (`SendKeys` into a WinForms text box) on Windows 11: Telex words, Backspace, the Ctrl+Shift switch, and that Ctrl+C and Ctrl+Shift+T do not switch. The settings window was redesigned afterwards (header, tabs, dropdown fields). Its four tabs were captured in light mode at 96 dpi in English and Vietnamese, a tab click and the opening of a dropdown menu were checked, and the layout code builds without warnings. Picking a menu item, the Vi/En header switch, keyboard navigation and scrolling were not re-checked after the redesign.
- **Remembered mode (not tested live).** The file format and the memory rules are unit tested. The taskbar and tray window class names VibeKey skips exist on the Windows 11 build it was written on, but the focus tracking, a real tray click, the save timer and saving at logoff were not exercised. The mode is kept per executable, so Microsoft Store apps (which all run under `ApplicationFrameHost.exe`) share one mode.
- **Not tested:** browsers, Office, terminals, games, remote desktop, elevated windows, dark mode, high-DPI scaling, multiple keyboard layouts, the tray menu, the "Start with Windows" switch, VNI and Simple Telex in a live application, and long-running stability.
- **Performance.** The engine takes about 180 ns per key in a release build and the idle process used about 16 MB of working set. It was not benchmarked against other Vietnamese keyboards.

## Project documents

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): design of VibeKey.

## License

MIT, see [LICENSE](LICENSE).
