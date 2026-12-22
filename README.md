# VibeKey

A small, portable Vietnamese keyboard for Windows, written in Rust.

The icon is a white **V** on red while Vietnamese is on, and a white **E** on blue while it is off.

- One file, about 450 KB, no installer, no DLL. No network access unless you turn on update checks (see "Updates").
- Telex, Simple Telex and VNI. Output is Unicode.
- Settings window with a status header (logo, mode, Vi/En switch) and four tabs (Typing, Shortcuts, General, About), in light and dark mode.
- Tray icon: click it to switch between Vietnamese (V) and English (E), double-click it to open the settings.

Status: version 0.1.10. See "Limitations" before relying on it.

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
| `[[` `]]` | `[` `]` | `{{` `}}` | `{` `}` |

Typing the same key again undoes the mark (`aaa` gives `aa`). For the bracket keys Shift may differ between the two presses, and the second press decides the character (`{[` gives `[`). Marks can be typed after the rest of the word (`thuowng` and `tuongw` are both fine, and so are `dud` for `đu` and `duowcjd` for `được`).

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
| `trace` | `true`, `false` | Diagnostics: write `vibekey-trace.log` next to the settings. Also the "Diagnostic log" switch in the General tab, which takes effect at once (no restart); the file is cleared at app start and appended to when the switch is turned off and on again. At 8 MiB the log stops (newest lines are dropped, the file ends with a note) and the switch shows as off; one click starts a fresh file. It records the keys typed in the focused program, so check it before sharing |
| `check_updates` | `true`, `false` (default) | Look for a new release on GitHub about once a day (see "Updates"). The About tab button works either way |
| `update_prompted` | `true`, `false` | Set once VibeKey has asked about update checks, so it does not ask again |

### Remembered mode

VibeKey starts in the mode it was in when you last closed it (English on the very first start). There is no "start in Vietnamese" setting any more; an old `start_vietnamese` line in `vibekey.ini` is ignored.

With "Remember mode per app" on (the default), each program keeps its own mode. When you leave a program, VibeKey remembers the mode you left it in, and when you come back it switches to that mode. A program VibeKey has not seen yet keeps the current mode. Switching with the hotkey, the tray icon or the Vi / En switch changes the mode of the program you are in. Clicking the taskbar or the tray does not count as leaving the program.

The modes are saved in `vibekey.state` next to `vibekey.ini` (up to 256 programs, the one changed longest ago is forgotten first). The file is rewritten about two seconds after a change and once at exit. Delete it to forget everything.

### Macros

Open the macro editor from the tray menu ("Edit macros...") or from the Shortcuts tab of the settings window. Select a macro to change it, type a new abbreviation to add one, then press Save (Ctrl+S). Delete removes the selected macro. Macros are not expanded while you type in the editor itself.

The editor keeps the comments and any lines it cannot read when it saves. Abbreviations cannot contain spaces or `:`, cannot start with `;` or `#`, and can be 32 characters long. An expansion can be 1024 characters long and there can be 4096 macros.

The data is one `abbreviation:text` per line in `macros.txt`, so the file can still be edited by hand. It is reloaded when it changes.

## Updates

VibeKey can update itself from the releases page of the project on GitHub. It does not touch the network unless you allow it.

- **Off by default.** Turn on "Check for updates daily" in the General tab (`check_updates=true`). VibeKey then looks for a new release about 30 seconds after it starts and once a day. The "Check now" button in the About tab works whatever this switch says. The first time a version with this feature starts on top of an older settings file, one tray balloon asks you to choose. It does not ask again.
- **What is contacted.** `github.com` and the GitHub file servers it redirects to, over HTTPS (TLS 1.2 or 1.3, the Windows proxy settings are used). The request carries the program name and version (`VibeKey/0.1.10`) and nothing else.
- **What is checked.** Every release has `update.txt` (version, file name, SHA-256 and size of the exe) and `update.txt.sig`, an Ed25519 signature of that file. VibeKey verifies the signature with the public key built into the program, builds the download address itself, and checks the size and the SHA-256 of what it downloaded. If anything does not match, nothing is installed. A version that is not newer than the running one is never installed. This is not Windows code signing: the exe itself stays unsigned.
- **Installing.** When a newer version is found, a tray balloon, a tray menu item and the About tab tell you. Nothing is downloaded until you confirm. VibeKey then writes the new exe next to the old one, renames the old one to `vibekey.exe.old`, puts the new one in its place and restarts. If the macro editor holds unsaved changes it asks whether to save them first, and Cancel stops the restart (the new version then starts the next time you run VibeKey).
- **After the restart.** The old process waits up to 10 seconds for the new one to show its tray window. If the new exe quits before that, the old exe is put back and started again, and the About tab says which version failed. When the new version has run for a minute with the keyboard hook active, `vibekey.exe.old` is deleted. If the new version starts but misbehaves later, close VibeKey and rename `vibekey.exe.old` back to `vibekey.exe`.
- **Read-only folder.** If the program folder cannot be written (for example under Program Files), VibeKey cannot replace itself and offers to open the release page.
- **First install.** Versions before 0.1.4 cannot update themselves. Download 0.1.4 once by hand; from then on the app can fetch newer releases.
- `vibekey.update` (next to the settings) is a small marker the update leaves for the next start. It is deleted when the update is confirmed.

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
- **Space, then Backspace.** When a Space ends a word and you delete that Space at once, the word is current again, so the next key continues it (`t h i s`, Space, Backspace, `s` gives `this`, the same as `thiss`). Only the Space brings the word back, and only until the next key. Punctuation, Enter, a macro expansion, an auto-restored word, a click, an arrow key or a window change do not. VibeKey does not follow the caret, so after moving it with the arrow keys or the mouse the old word is forgotten; switch to English mode for such edits.
- **Late `d`.** With `free_marking` on, a `d` typed after the rest of the word gives the first letter the bar when the result is a valid syllable: `dud` gives `đu` and `duowcjd` gives `được`, but `did` also gives `đi`. Words that are not a valid syllable with the bar (`dead`, `band`) are left alone. Undoing (`ddd` gives `dd`) works only right after the first `d`. Turn `free_marking` off to get the old behaviour, where only `dd` at the start counts.
- **Abbreviations.** A word with no vowel is taken as an abbreviation, so `dd` gives `đ` anywhere in it and the bar stays when the word ends: `QDDND` gives `QĐND`, `hddnd` gives `hđnd`, `ddhqg` gives `đhqg`. A third `d` undoes it (`qddd` gives `qdd`). The same applies to VNI `9`. Words with a vowel before the `dd` (`add`, `middle`) are not changed. The side effect is that a vowelless English word such as `ddr` or `hdd` now also shows `đ` (type `dd` once more to undo, then continue).
- **Telex `w`.** `how` gives `hơ`, because `hơ` is a valid word.
- **No installer and no signed binary.** The release build is not code-signed, so SmartScreen may warn on first run, and some antivirus products may distrust a program that downloads and installs its own update. The update check uses its own signature (see "Updates"), which Windows does not know about.
- **Updates (partly tested).** Tested: version, manifest, signature, swap and rollback logic (unit tests); a real HTTPS download with a redirect from GitHub hosts; the whole flow against a local test server with debug builds (check, confirm, download, swap, restart, removal of the old exe, rollback of a new exe that quits at once, a bad signature, a wrong hash, and the macro editor asking to save before the restart); the Updates row in the About tab and the new switch in the General tab. Not tested: the tray balloon and its click, the one-time question after an upgrade, a real release (the repository must be public and the release signing key set up first), Windows 10, a FAT32 or exFAT drive, a read-only program folder, an antivirus holding the new file, a proxy.
- **Test coverage.** The engine has 31 unit and golden tests plus a random-input consistency test (18,000 key sequences). The application was driven with automated key input (`SendKeys` into a WinForms text box) on Windows 11: Telex words, Backspace, the Ctrl+Shift switch, and that Ctrl+C and Ctrl+Shift+T do not switch. The settings window was redesigned afterwards (header, tabs, dropdown fields). Its four tabs were captured in light mode at 96 dpi in English and Vietnamese, a tab click and the opening of a dropdown menu were checked, and the layout code builds without warnings. Picking a menu item, the Vi/En header switch, keyboard navigation and scrolling were not re-checked after the redesign.
- **Remembered mode (not tested live).** The file format and the memory rules are unit tested. The taskbar and tray window class names VibeKey skips exist on the Windows 11 build it was written on, but the focus tracking, a real tray click, the save timer and saving at logoff were not exercised. The mode is kept per executable, so Microsoft Store apps (which all run under `ApplicationFrameHost.exe`) share one mode.
- **Not tested:** browsers, Office, terminals, games, remote desktop, elevated windows, dark mode, high-DPI scaling, multiple keyboard layouts, the tray menu, the "Start with Windows" switch, VNI and Simple Telex in a live application, and long-running stability.
- **Performance.** The engine takes about 180 ns per key in a release build and the idle process used about 16 MB of working set. It was not benchmarked against other Vietnamese keyboards.

## Project documents

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): design of VibeKey.

## License

MIT, see [LICENSE](LICENSE).
