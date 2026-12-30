//! A small log file. Release builds have no console, so without it every failure
//! would vanish. Addresses and page titles never go in here.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE_NAME: &str = "brave-rust.log";
const MAX_BYTES: u64 = 512 * 1024;

static SINK: OnceLock<Mutex<File>> = OnceLock::new();

/// Start writing to `<data_dir>/brave-rust.log`, keeping one older file.
pub fn init(data_dir: &Path) {
    let path = data_dir.join(FILE_NAME);
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = fs::rename(&path, data_dir.join("brave-rust.old.log"));
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = SINK.set(Mutex::new(file));
    }
    std::panic::set_hook(Box::new(|info| write("panic", format_args!("{info}"))));
}

pub fn write(level: &str, message: std::fmt::Arguments<'_>) {
    let _ = writeln!(std::io::stderr(), "[{level}] {message}");
    if let Some(Ok(mut file)) = SINK.get().map(Mutex::lock) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let _ = writeln!(file, "{now} {level} {message}");
    }
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => { $crate::logging::write("error", format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => { $crate::logging::write("info", format_args!($($arg)*)) };
}
