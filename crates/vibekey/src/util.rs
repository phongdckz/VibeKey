//! Small helpers shared by the Windows modules.
//!
//! `gfx.rs` keeps its own copy of `wide`: `examples/make_icon.rs` compiles that
//! file alone, so it cannot reach this module.

use std::sync::{Mutex, MutexGuard};

/// `s` as a NUL-terminated UTF-16 string, the form the `...W` Win32 functions take.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Lock `m`, carrying on with the data as it is when another thread panicked while holding it.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
