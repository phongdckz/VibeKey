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
mod state;
#[cfg(windows)]
mod trace;
#[cfg(windows)]
mod ui;
mod update;
#[cfg(windows)]
mod update_net;

#[cfg(windows)]
fn main() {
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };

    // One instance per user session. A second launch just opens the settings.
    let guard = unsafe {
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

    // Taken once: after an update the file is renamed and Windows may report either name later.
    let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("vibekey.exe"));
    let exe_dir = exe_path.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    let paths = config::Paths::locate(&exe_dir, std::env::var_os("APPDATA").map(PathBuf::from));
    let first_run = !paths.ini.exists();
    let mut settings = paths.load_settings();
    let macros = paths.load_macros();
    if first_run {
        // The settings window opens now and shows the update switch, so the user is asked.
        settings.update_prompted = true;
        let _ = paths.save_settings(&settings);
    }
    // Start in the mode of the last run (English on the very first start).
    // A program with its own remembered mode takes over once it has focus.
    let (last_mode, memory) = paths.load_mode_memory();
    if settings.trace {
        trace::init(
            &paths.dir.join("vibekey-trace.log"),
            &format!(
                "; VibeKey trace. It contains the keys typed in the focused program: do not share it unless you are sure.\n; version {} paced_apps={:?} pace_ms={} settle_ms={}\n; columns: ms since start, event\n",
                env!("CARGO_PKG_VERSION"),
                settings.paced_apps,
                settings.pace_ms,
                settings.settle_ms
            ),
        );
    }
    let app = app::init(paths, exe_path, settings.clone(), memory);
    read_update_marker(app);

    let Some(_gdiplus) = gfx::Startup::new() else {
        return;
    };
    shell::allow_dark_menus();
    let Some(hwnd) = shell::create() else {
        return;
    };
    match hook::start(settings, macros, hwnd, last_mode.unwrap_or(false), app.memory()) {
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
    // The hook thread has stopped, so the mode and the per-program modes are final.
    if let Some(h) = app.take_hook() {
        h.shutdown();
    }
    app.save_state();

    // Restart from the tray menu: the state is saved and the hook is gone, so
    // release the single-instance mutex (the new copy would otherwise only
    // forward to this one and quit), then start the exe again.
    if shell::restart_requested() {
        unsafe {
            CloseHandle(guard);
        }
        let exe = app.exe_path().to_path_buf();
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let child = std::process::Command::new(&exe).args(&args).spawn();
        // After an update, watch the new instance: if it dies before it shows
        // its window, put the old exe back and start that instead.
        if app.watch_restart() {
            if let (Ok(mut child), update::UpdateState::ReadyToRestart(v)) = (child, app.update_state()) {
                let wait = std::time::Duration::from_secs(10);
                if update_net::watch_new_instance(&mut child, &exe, &app.marker_path(), v, wait) == update_net::Watch::RolledBack {
                    let _ = std::process::Command::new(&exe).args(&args).spawn();
                }
            }
        }
    }
}

/// Read what the last update left behind. A pending marker for this very
/// version means this is the first run after an update: the shell confirms it
/// is healthy after a minute and then deletes the old exe. A rolled-back
/// marker means the newer version failed to start and this (old) exe is back.
#[cfg(windows)]
fn read_update_marker(app: &'static app::App) {
    let path = app.marker_path();
    let small = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() < 1024);
    if !small {
        return;
    }
    let Some(marker) = std::fs::read_to_string(&path).ok().and_then(|t| update::Marker::parse(&t)) else {
        let _ = std::fs::remove_file(&path);
        return;
    };
    match marker.state {
        update::MarkerState::Pending if marker.version == update::Version::current() => app.set_post_update(true),
        update::MarkerState::RolledBack => {
            app.set_rolled_back(marker.version);
            let _ = std::fs::remove_file(&path);
        }
        // A pending marker for another version is stale; keep the old exe, drop the marker.
        update::MarkerState::Pending => {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("VibeKey runs on Windows only.");
}
