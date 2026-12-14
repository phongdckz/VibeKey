//! VibeKey: a small, portable Vietnamese keyboard for Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod autostart;
mod config;
#[cfg(windows)]
mod gfx;
#[cfg(windows)]
mod hook;
mod i18n;
#[cfg(windows)]
mod macro_editor;
mod macro_file;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() {
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };

    // One instance per user session. A second launch just opens the settings.
    let _guard = unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, wide("Local\\VibeKey.Singleton").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let w = FindWindowW(wide("VibeKeyShell").as_ptr(), std::ptr::null());
            if !w.is_null() {
                PostMessageW(w, shell::WM_SHOW_SETTINGS, 0, 0);
            }
            return;
        }
        h
    };

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let paths = config::Paths::locate(&exe_dir, std::env::var_os("APPDATA").map(PathBuf::from));
    let first_run = !paths.ini.exists();
    let settings = paths.load_settings();
    let macros = paths.load_macros();
    if first_run {
        let _ = paths.save_settings(&settings);
    }
    let app = app::init(paths, settings.clone());

    let Some(_gdiplus) = gfx::Startup::new() else {
        return;
    };
    shell::allow_dark_menus();
    let Some(hwnd) = shell::create() else {
        return;
    };
    match hook::start(settings, macros, hwnd) {
        Ok(h) => app.set_hook(h),
        Err(_) => unsafe {
            DestroyWindow(hwnd);
            return;
        },
    }
    if first_run {
        ui::show();
    }

    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            // The settings window draws its own controls and needs nothing
            // here. The macro editor has native controls and takes Tab, Enter
            // and Esc first.
            if macro_editor::pre_translate(&msg) {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if let Some(h) = app.take_hook() {
        h.shutdown();
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("VibeKey runs on Windows only.");
}
