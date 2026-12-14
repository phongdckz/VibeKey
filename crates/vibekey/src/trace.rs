//! Opt-in diagnostic log, for finding out why a program mis-handles the text
//! VibeKey sends. Switched on with `trace=true` in `vibekey.ini` (restart to
//! apply); off by default, and then costs one atomic load per call site.
//!
//! The hook thread must never touch the disk, so lines are formatted there and
//! handed over a channel to a writer thread that appends them to
//! `vibekey-trace.log`. The file holds the keys typed in whatever program had
//! focus, so it is private data: it is never uploaded, and the user decides
//! whether to share it.

use std::fmt::Arguments;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::Instant;

/// The writer stops at this size, so a forgotten trace cannot fill the disk.
const MAX_BYTES: usize = 8 * 1024 * 1024;

static ON: AtomicBool = AtomicBool::new(false);
static TX: OnceLock<Sender<String>> = OnceLock::new();
static START: OnceLock<Instant> = OnceLock::new();

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Create (truncate) the log file and start the writer. Does nothing when the
/// file cannot be created.
pub fn init(path: &Path, header: &str) {
    let Ok(mut file) = std::fs::File::create(path) else { return };
    let _ = file.write_all(header.as_bytes());
    let (tx, rx) = channel::<String>();
    let spawned = std::thread::Builder::new().name("vibekey-trace".into()).spawn(move || {
        let mut written = 0usize;
        while let Ok(line) = rx.recv() {
            written += line.len();
            if written > MAX_BYTES || file.write_all(line.as_bytes()).and_then(|_| file.flush()).is_err() {
                break;
            }
        }
    });
    if spawned.is_ok() {
        let _ = START.set(Instant::now());
        let _ = TX.set(tx);
        ON.store(true, Ordering::Relaxed);
    }
}

/// One line, stamped with milliseconds since start-up.
pub fn log(args: Arguments) {
    if let (Some(tx), Some(t0)) = (TX.get(), START.get()) {
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let _ = tx.send(format!("{ms:10.3} {args}\n"));
    }
}

macro_rules! trace {
    ($($arg:tt)*) => {
        if $crate::trace::enabled() {
            $crate::trace::log(format_args!($($arg)*));
        }
    };
}
pub(crate) use trace;
