//! The part of the updater that touches Windows: HTTPS through WinHTTP, SHA-256
//! through BCrypt, the worker threads, and the watch the old process keeps on
//! the new one. All the `unsafe` of the updater lives here.
//!
//! Nothing in this file runs on the hook thread or on the UI thread: checks
//! and installs run on their own short-lived thread and report through
//! `App::set_update_state` plus one posted message to the shell window.

use crate::app::app;
use crate::config::{dir_is_writable, write_atomic};
use crate::shell;
use crate::update::{self, Manifest, Marker, MarkerState, UpdateError, UpdateState, Version};
use crate::util::wide;
use std::ffi::c_void;
use std::path::Path;
use std::process::Child;
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

// ---------------------------------------------------------------------------
// SHA-256

pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    // Windows 10 and later: the pseudo handle needs no open or close.
    let status = unsafe {
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, data.as_ptr(), u32::try_from(data.len()).ok()?, out.as_mut_ptr(), 32)
    };
    if status >= 0 { Some(out) } else { None }
}

// ---------------------------------------------------------------------------
// HTTPS GET

/// A WinHTTP handle that closes itself.
struct Handle(*mut c_void);

impl Handle {
    fn ok(self) -> Option<Handle> {
        if self.0.is_null() { None } else { Some(self) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// `https://host[:port]/path` -> (secure, host, port, path). Only the two
/// schemes the updater uses; the addresses come from constants, not users.
fn split_url(url: &str) -> Option<(bool, &str, u16, &str)> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(r) => (true, r),
        None => (false, url.strip_prefix("http://")?),
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (authority, if secure { INTERNET_DEFAULT_HTTPS_PORT } else { 80 }),
    };
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return None;
    }
    Some((secure, host, port, path))
}

/// Debug builds only: point the updater at a local test server. Release
/// builds ignore the variable, so it cannot redirect a shipped exe.
fn rewrite(url: &str) -> String {
    #[cfg(debug_assertions)]
    if let Ok(base) = std::env::var("VIBEKEY_UPDATE_BASE") {
        return url.replacen(update::BASE, base.trim_end_matches('/'), 1);
    }
    url.to_string()
}

/// Set a numeric WinHTTP option. False when WinHTTP refuses it.
fn set_option(h: &Handle, option: u32, value: u32) -> bool {
    unsafe { WinHttpSetOption(h.0, option, &value as *const u32 as *const c_void, 4) != 0 }
}

/// A WinHTTP session with the updater's timeouts, TLS versions and redirect policy.
fn open_session() -> Option<Handle> {
    let agent = wide(&format!("VibeKey/{}", env!("CARGO_PKG_VERSION")));
    let session = Handle(unsafe { WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0) }).ok()?;
    unsafe { WinHttpSetTimeouts(session.0, 10_000, 10_000, 20_000, 20_000) };

    // TLS 1.2 and 1.3 together; some Windows 10 builds reject 1.3, so retry with 1.2 alone.
    let both = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
    if !set_option(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, both) {
        set_option(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2);
    }
    // Never follow a redirect from https to http (this is also the default).
    set_option(&session, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP);
    Some(session)
}

/// A numeric response header (`WINHTTP_QUERY_*`), or `None` when it is absent.
fn query_number(req: &Handle, level: u32) -> Option<u32> {
    let mut v: u32 = 0;
    let mut len: u32 = 4;
    let ok = unsafe {
        WinHttpQueryHeaders(req.0, level | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), &mut v as *mut u32 as *mut c_void, &mut len, std::ptr::null_mut())
    };
    if ok != 0 { Some(v) } else { None }
}

/// Read the whole response body, failing as soon as it grows past `max_bytes`.
fn read_body(req: &Handle, max_bytes: usize) -> Result<Vec<u8>, UpdateError> {
    let mut body: Vec<u8> = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let mut got: u32 = 0;
        if unsafe { WinHttpReadData(req.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut got) } == 0 {
            return Err(UpdateError::Network);
        }
        if got == 0 {
            return Ok(body);
        }
        if body.len() + got as usize > max_bytes {
            return Err(UpdateError::Invalid);
        }
        body.extend_from_slice(&buf[..got as usize]);
    }
}

/// GET `url` and return the body, which must be at most `max_bytes` long.
pub fn http_get(url: &str, max_bytes: usize) -> Result<Vec<u8>, UpdateError> {
    let url = rewrite(url);
    let (secure, host, port, path) = split_url(&url).ok_or(UpdateError::Invalid)?;
    if !secure && !cfg!(debug_assertions) {
        return Err(UpdateError::Invalid);
    }
    let session = open_session().ok_or(UpdateError::Network)?;
    let host_w = wide(host);
    let conn = Handle(unsafe { WinHttpConnect(session.0, host_w.as_ptr(), port, 0) }).ok().ok_or(UpdateError::Network)?;
    let (verb, path_w) = (wide("GET"), wide(path));
    let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
    let req = unsafe { WinHttpOpenRequest(conn.0, verb.as_ptr(), path_w.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), flags) };
    let req = Handle(req).ok().ok_or(UpdateError::Network)?;
    let sent = unsafe {
        WinHttpSendRequest(req.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) != 0 && WinHttpReceiveResponse(req.0, std::ptr::null_mut()) != 0
    };
    if !sent {
        return Err(UpdateError::Network);
    }
    if query_number(&req, WINHTTP_QUERY_STATUS_CODE) != Some(200) {
        return Err(UpdateError::Network);
    }
    if query_number(&req, WINHTTP_QUERY_CONTENT_LENGTH).is_some_and(|n| n as usize > max_bytes) {
        return Err(UpdateError::Invalid);
    }
    read_body(&req, max_bytes)
}

// ---------------------------------------------------------------------------
// Workers

fn post_to_shell(install_failed: bool) {
    let w = shell::window();
    if !w.is_null() {
        unsafe { PostMessageW(w, shell::WM_APP_UPDATE, install_failed as usize, 0) };
    }
}

fn finish(state: UpdateState, install: bool) {
    let failed = install && matches!(state, UpdateState::Failed(_));
    if !install {
        // Any finished check (nothing new, found, failed) starts the cooldown.
        app().note_check_done();
    }
    app().set_update_state(state);
    app().end_update();
    post_to_shell(failed);
}

/// Fetch and verify the manifest. `Ok(None)` means the release is not newer.
fn check_once() -> Result<Option<Manifest>, UpdateError> {
    let manifest_bytes = http_get(update::MANIFEST_URL, update::MAX_MANIFEST_BYTES)?;
    let sig = http_get(update::SIG_URL, update::SIG_BYTES)?;
    if !update::verify(&manifest_bytes, &sig) {
        return Err(UpdateError::Signature);
    }
    let m = Manifest::parse(&manifest_bytes).map_err(|_| UpdateError::Invalid)?;
    Ok(if update::is_newer(m.version, Version::current()) { Some(m) } else { None })
}

/// Claim the single update slot and show `busy`. False when a worker already
/// runs, or when an update is already installed and waits for a restart (then
/// no other is offered or fetched).
fn begin(busy: UpdateState) -> bool {
    let a = app();
    if a.watch_restart() || !a.try_begin_update() {
        return false;
    }
    a.set_update_state(busy);
    post_to_shell(false);
    true
}

/// Run `work` on its own thread and report its result. A thread that cannot
/// start counts as a network failure, so the slot is always released.
fn run(name: &str, install: bool, work: Box<dyn FnOnce() -> UpdateState + Send>) {
    let spawned = std::thread::Builder::new().name(name.into()).spawn(move || finish(work(), install));
    if spawned.is_err() {
        finish(UpdateState::Failed(UpdateError::Network), install);
    }
}

/// Look for a newer release on a background thread. Refused for a short time
/// after a check ended, whoever asks (button, timer, keyboard).
pub fn spawn_check() {
    if app().check_cooling_down() || !begin(UpdateState::Checking) {
        return;
    }
    run("vibekey-update-check", false, Box::new(|| match check_once() {
        Ok(Some(m)) => match app().rolled_back() {
            // A version that just failed to start is not offered again in this run.
            Some(v) if v == m.version => UpdateState::RolledBack(v),
            _ => UpdateState::Available(m),
        },
        Ok(None) => UpdateState::UpToDate,
        Err(e) => UpdateState::Failed(e),
    }));
}

/// Download, verify and swap in the release described by `m`, on a background thread.
pub fn spawn_install(m: Manifest) {
    if !begin(UpdateState::Downloading) {
        return;
    }
    run("vibekey-update-install", true, Box::new(move || match install(&m) {
        Ok(()) => {
            app().set_watch_restart(true);
            UpdateState::ReadyToRestart(m.version)
        }
        Err(e) => UpdateState::Failed(e),
    }));
}

fn install(m: &Manifest) -> Result<(), UpdateError> {
    let exe = app().exe_path().to_path_buf();
    let dir = exe.parent().ok_or(UpdateError::ReadOnlyFolder)?;
    if !dir_is_writable(dir) {
        return Err(UpdateError::ReadOnlyFolder);
    }
    let bytes = http_get(&m.asset_url(), m.size as usize)?;
    if bytes.len() as u64 != m.size || !bytes.starts_with(b"MZ") {
        return Err(UpdateError::Invalid);
    }
    if sha256(&bytes) != Some(m.sha256) {
        return Err(UpdateError::Hash);
    }
    let new = update::new_path(&exe);
    if std::fs::write(&new, &bytes).is_err() {
        let _ = std::fs::remove_file(&new);
        return Err(UpdateError::Replace);
    }
    // Write the marker first: a crash right after the swap must not leave an unmarked update.
    let marker = app().marker_path();
    let text = Marker { state: MarkerState::Pending, version: m.version }.to_text();
    if write_atomic(&marker, &text).is_err() {
        let _ = std::fs::remove_file(&new);
        return Err(UpdateError::Replace);
    }
    if update::swap_in(&exe, &new).is_err() {
        let _ = std::fs::remove_file(&new);
        let _ = std::fs::remove_file(&marker);
        return Err(UpdateError::Replace);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The old process watches the new one

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Watch {
    /// The new instance showed its window.
    Started,
    /// The new exe exited before showing a window; the old exe is back in place.
    RolledBack,
    /// No verdict (slow start, or the rollback itself failed). Leave everything as it is.
    Unknown,
}

/// Called by the old process after it started the new exe. Waits up to
/// `timeout` for the new instance's tray window. A process that is merely slow
/// is never touched; only one that has already exited without a window is
/// rolled back.
pub fn watch_new_instance(child: &mut Child, exe: &Path, marker: &Path, version: Version, timeout: Duration) -> Watch {
    let class = wide(shell::CLASS);
    let window_up = || unsafe { !FindWindowW(class.as_ptr(), std::ptr::null()).is_null() };
    let t0 = Instant::now();
    loop {
        if window_up() {
            return Watch::Started;
        }
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {}
            Err(_) => return Watch::Unknown,
        }
        if t0.elapsed() >= timeout {
            return Watch::Unknown;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if window_up() {
        return Watch::Started;
    }
    match update::rollback(exe) {
        Ok(()) => {
            let text = Marker { state: MarkerState::RolledBack, version }.to_text();
            let _ = write_atomic(marker, &text);
            Watch::RolledBack
        }
        Err(_) => Watch::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        let hex = |d: [u8; 32]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(sha256(b"abc").unwrap()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hex(sha256(b"").unwrap()), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    }

    /// Real TLS and a real redirect, against a stable public file. Needs a
    /// network, so it only runs with `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs network access"]
    fn https_get_follows_redirect() {
        let direct = http_get("https://raw.githubusercontent.com/BurntSushi/ripgrep/master/LICENSE-MIT", 64 * 1024).unwrap();
        let via_redirect = http_get("https://github.com/BurntSushi/ripgrep/raw/master/LICENSE-MIT", 64 * 1024).unwrap();
        assert!(String::from_utf8_lossy(&direct).contains("MIT"));
        assert_eq!(direct, via_redirect);
        // The size cap is enforced while reading.
        assert_eq!(http_get("https://raw.githubusercontent.com/BurntSushi/ripgrep/master/LICENSE-MIT", 100), Err(UpdateError::Invalid));
        // A missing file is a network-class error, not a panic.
        assert_eq!(http_get("https://github.com/phongdckz/VibeKey/releases/latest/download/does-not-exist.txt", 1024), Err(UpdateError::Network));
    }

    #[test]
    fn url_splitting() {
        assert_eq!(split_url("https://github.com/a/b"), Some((true, "github.com", 443, "/a/b")));
        assert_eq!(split_url("http://127.0.0.1:8099/x/y.txt"), Some((false, "127.0.0.1", 8099, "/x/y.txt")));
        assert_eq!(split_url("https://github.com"), Some((true, "github.com", 443, "/")));
        for bad in ["ftp://x/y", "github.com/a", "https:///a", "https://a b/c", "https://h:99999/", "https://us@er/x"] {
            assert_eq!(split_url(bad), None, "{bad}");
        }
    }
}
