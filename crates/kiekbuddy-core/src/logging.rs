//! Tiny local file logger for troubleshooting.
//!
//! Writes timestamped lines to one file (`logs/kiekbuddy.log`, rotated to
//! `kiekbuddy.1.log` when it grows past 2 MB). The log stays on the PC and is
//! shown to the administrator in the PIN-protected settings, so a problem can
//! be diagnosed later without asking the client what happened.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::dates::now_utc_iso;
use crate::CoreResult;

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
const LOG_FILE_NAME: &str = "kiekbuddy.log";

struct Sink {
    path: PathBuf,
}

static SINK: OnceLock<Mutex<Sink>> = OnceLock::new();

/// Initialise the logger in `log_dir`. Safe to call once per process.
pub fn init(log_dir: &Path) -> CoreResult<PathBuf> {
    fs::create_dir_all(log_dir)?;
    let path = log_dir.join(LOG_FILE_NAME);
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > MAX_LOG_BYTES {
            let _ = fs::rename(&path, log_dir.join("kiekbuddy.1.log"));
        }
    }
    // Make sure the file exists so the tail can be read immediately.
    File::options().create(true).append(true).open(&path)?;
    let _ = SINK.set(Mutex::new(Sink { path: path.clone() }));
    Ok(path)
}

/// Path of the active log file, if logging was initialised.
pub fn log_path() -> Option<PathBuf> {
    SINK.get()
        .and_then(|m| m.lock().ok().map(|s| s.path.clone()))
}

fn write_line(level: &str, msg: &str) {
    let Some(sink) = SINK.get() else { return };
    let Ok(guard) = sink.lock() else { return };
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&guard.path)
    {
        let _ = writeln!(file, "{} [{level}] {msg}", now_utc_iso());
    }
}

pub fn info(msg: impl AsRef<str>) {
    write_line("INFO", msg.as_ref());
}
pub fn warn(msg: impl AsRef<str>) {
    write_line("WARN", msg.as_ref());
}
pub fn error(msg: impl AsRef<str>) {
    write_line("ERROR", msg.as_ref());
}

/// Last `max_lines` lines of the log (capped to `max_chars` characters), for
/// the worker's log viewer. Returns an empty string when logging is not active.
pub fn tail(max_lines: usize, max_chars: usize) -> String {
    let Some(path) = log_path() else {
        return String::new();
    };
    let Ok(content) = fs::read_to_string(&path) else {
        return String::new();
    };
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(max_lines.max(1));
    let joined = lines[start..].join("\n");
    let count = joined.chars().count();
    if count > max_chars {
        joined.chars().skip(count - max_chars).collect()
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_tails_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = init(dir.path()).unwrap();
        assert!(path.ends_with(LOG_FILE_NAME));
        info("test-regel-1");
        warn("test-regel-2");
        error("test-regel-3");
        let t = tail(2, 10_000);
        assert!(!t.contains("test-regel-1"));
        assert!(t.contains("test-regel-2"));
        assert!(t.contains("[ERROR] test-regel-3"));
        assert_eq!(log_path().unwrap(), path);
    }
}
