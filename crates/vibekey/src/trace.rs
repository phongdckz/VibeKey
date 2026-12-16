//! Opt-in diagnostic log, for finding out why a program mis-handles the text
//! VibeKey sends. Switched on with the "Diagnostic log" toggle in the General
//! tab or `trace=true` in `vibekey.ini`, and it can be switched on and off while
//! the program runs. Off by default, and then costs one atomic load per call site.
//!
//! The hook thread must never touch the disk, so lines are formatted there and
//! handed over a channel to a writer thread that appends them to
//! `vibekey-trace.log`. The file holds the keys typed in whatever program had
//! focus, so it is private data: it is never uploaded, and the user decides
//! whether to share it.
//!
//! The first `start` of a process clears the file; later ones (the toggle turned
//! off and on again) append, so one run keeps one continuous log.

use std::fmt::Arguments;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

/// The writer stops at this size (counting what the file held already), so a
/// forgotten trace cannot fill the disk.
const MAX_BYTES: u64 = 8 * 1024 * 1024;

static ON: AtomicBool = AtomicBool::new(false);
/// The writer hit `MAX_BYTES` and stopped the trace. Stays set until `stop`.
static CAPPED: AtomicBool = AtomicBool::new(false);
/// True once this process has opened the file, so the next start appends.
static OPENED: AtomicBool = AtomicBool::new(false);
static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

struct Active {
    tx: Sender<String>,
    t0: Instant,
    writer: JoinHandle<()>,
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The trace stopped by itself because the file reached `MAX_BYTES`. The file
/// ends with a line saying so. Call `stop` to clear this before starting again.
pub fn capped() -> bool {
    CAPPED.load(Ordering::Relaxed)
}

/// Open the log file and start the writer. The first call of the process clears
/// the file, later calls append after a blank line, except that a file already
/// at the size limit is cleared too. Does nothing when tracing is already on,
/// stopped at the limit (call `stop` first) or the file cannot be opened.
pub fn start(path: &Path, header: &str) {
    let Ok(mut active) = ACTIVE.lock() else { return };
    if active.is_some() || capped() {
        return;
    }
    // Within 4 KiB of the limit counts as full: there is no room left for a useful trace.
    let full = std::fs::metadata(path).is_ok_and(|m| m.len() + 4096 >= MAX_BYTES);
    let append = OPENED.load(Ordering::Relaxed) && !full;
    let mut options = OpenOptions::new();
    options.create(true);
    if append {
        options.append(true);
    } else {
        options.write(true).truncate(true);
    }
    let Ok(mut file) = options.open(path) else { return };
    let mut written = file.metadata().map(|m| m.len()).unwrap_or(0);
    let head = if append { format!("\n{header}") } else { header.to_string() };
    if file.write_all(head.as_bytes()).is_err() {
        return;
    }
    written += head.len() as u64;
    OPENED.store(true, Ordering::Relaxed);

    let (tx, rx) = channel::<String>();
    let spawned = std::thread::Builder::new().name("vibekey-trace".into()).spawn(move || {
        while let Ok(line) = rx.recv() {
            written += line.len() as u64;
            if written > MAX_BYTES {
                // Say why the log ends here, then switch tracing off. `CAPPED` goes first so
                // that no moment exists where tracing is off and not yet marked as capped.
                CAPPED.store(true, Ordering::Relaxed);
                ON.store(false, Ordering::Relaxed);
                let _ = file.write_all(b"; size limit (8 MiB) reached, trace stopped\n");
                break;
            }
            if file.write_all(line.as_bytes()).and_then(|_| file.flush()).is_err() {
                // Disk full or file gone: same state as the size limit, minus the closing line.
                CAPPED.store(true, Ordering::Relaxed);
                ON.store(false, Ordering::Relaxed);
                break;
            }
        }
    });
    if let Ok(writer) = spawned {
        *active = Some(Active { tx, t0: Instant::now(), writer });
        ON.store(true, Ordering::Relaxed);
    }
}

/// Stop logging: lines already queued are written, then the file is closed.
/// Not for the hook thread (it waits for the writer to finish).
pub fn stop() {
    ON.store(false, Ordering::Relaxed);
    CAPPED.store(false, Ordering::Relaxed);
    let taken = ACTIVE.lock().ok().and_then(|mut a| a.take());
    if let Some(a) = taken {
        drop(a.tx);
        let _ = a.writer.join();
    }
}

/// One line, stamped with milliseconds since this trace started. The hook thread
/// must not wait, so a line is dropped if `start` or `stop` holds the lock.
pub fn log(args: Arguments) {
    if let Ok(guard) = ACTIVE.try_lock() {
        if let Some(a) = guard.as_ref() {
            let ms = a.t0.elapsed().as_secs_f64() * 1000.0;
            let _ = a.tx.send(format!("{ms:10.3} {args}\n"));
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_stop_append() {
        let dir = std::env::temp_dir().join(format!("vibekey-trace-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.log");
        std::fs::write(&path, "old content\n").unwrap();

        assert!(!enabled());
        start(&path, "; one\n");
        assert!(enabled());
        trace!("first {}", 1);
        stop();
        assert!(!enabled());
        trace!("dropped");

        start(&path, "; two\n");
        trace!("second");
        stop();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("old content"), "first start clears the file");
        assert!(text.contains("; one") && text.contains("first 1"));
        assert!(text.contains("; two") && text.contains("second"), "restart appends");
        assert!(!text.contains("dropped"));
        assert!(text.find("first 1").unwrap() < text.find("; two").unwrap());

        // Size limit: the oldest lines stay, tracing switches itself off, the file says why.
        start(&path, "; three\n");
        let filler = "x".repeat(200);
        for _ in 0..(MAX_BYTES as usize / 200 + 1000) {
            trace!("{filler}");
        }
        for _ in 0..500 {
            if capped() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(capped() && !enabled(), "writer stopped at the limit");
        let len = std::fs::metadata(&path).unwrap().len();
        assert!(len <= MAX_BYTES + 100, "file stays near the limit, got {len}");
        let tail = std::fs::read_to_string(&path).unwrap();
        assert!(tail.ends_with("size limit (8 MiB) reached, trace stopped\n"));
        assert!(tail.contains("first 1"), "older lines are kept");
        start(&path, "; ignored\n");
        assert!(!enabled(), "no restart until stop clears the limit");

        // After stop the full file is cleared instead of appended to.
        stop();
        assert!(!capped());
        start(&path, "; four\n");
        assert!(enabled());
        stop();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "; four\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
