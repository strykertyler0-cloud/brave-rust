//! Naming and sorting of downloaded files. No engine code in here.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

const CATEGORIES: [(&str, &str, &[&str]); 6] = [
    ("images", "Pictures", &["png", "jpg", "jpeg", "gif", "webp", "avif", "svg", "bmp", "ico", "heic", "tif", "tiff", "psd"]),
    ("video", "Videos", &["mp4", "mkv", "webm", "mov", "avi", "wmv", "m4v", "mpg", "mpeg", "ts"]),
    ("audio", "Music", &["mp3", "wav", "flac", "ogg", "m4a", "aac", "opus", "wma"]),
    ("documents", "Documents", &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "csv", "md", "epub", "rtf", "odt", "ods", "json", "xml", "html", "htm"]),
    ("archives", "Archives", &["zip", "rar", "7z", "tar", "gz", "xz", "bz2", "zst", "iso"]),
    ("programs", "Programs", &["exe", "msi", "msix", "appx", "bat", "cmd", "ps1", "jar", "apk", "vbs", "scr", "reg"]),
];

fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// The kind of file, as the download list filters it.
pub fn category(path: &Path) -> &'static str {
    let ext = extension(path);
    CATEGORIES
        .iter()
        .find(|(_, _, list)| list.contains(&ext.as_str()))
        .map_or("other", |(id, _, _)| id)
}

/// Name of the folder a file goes to when downloads are sorted.
pub fn category_folder(path: &Path) -> &'static str {
    let id = category(path);
    CATEGORIES
        .iter()
        .find(|(c, _, _)| *c == id)
        .map_or("Other", |(_, folder, _)| folder)
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "download".to_string())
}

/// The name without the ` (1)` that the engine adds because of a file in its own folder,
/// which need not be the folder the user chose.
pub fn original_name(offered: &Path) -> String {
    let name = file_name(offered);
    let plain = name.rfind(" (").and_then(|at| {
        let (number, rest) = name[at + 2..].split_once(')')?;
        let is_number = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        is_number.then(|| format!("{}{rest}", &name[..at]))
    });
    plain.filter(|p| offered.with_file_name(p).exists()).unwrap_or(name)
}

/// What the user typed as a file name, if Windows takes it. The old ending is added when
/// the new name has none, so that the file still opens.
pub fn new_name(typed: &str, old: &str) -> Option<String> {
    let typed = typed.trim().trim_end_matches(['.', ' ']);
    let is_bad = |c: char| c.is_control() || "<>:\"/\\|?*".contains(c);
    let stem = typed.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let is_device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if typed.is_empty() || typed.chars().count() > 200 || typed.contains(is_bad) || is_device {
        return None;
    }
    let ending = Path::new(old).extension().map(|e| e.to_string_lossy().into_owned());
    Some(match ending {
        Some(ending) if Path::new(typed).extension().is_none() => format!("{typed}.{ending}"),
        _ => typed.to_string(),
    })
}

/// `report.pdf`, or `report (1).pdf` when that is taken on disk or by a download
/// that has not written its file yet.
pub fn free_path(dir: &Path, name: &str, taken: &HashSet<PathBuf>) -> PathBuf {
    let first = dir.join(name);
    let is_free = |p: &PathBuf| !p.exists() && !taken.contains(p);
    if is_free(&first) {
        return first;
    }
    // Keep double endings such as `.tar.gz` together.
    let (stem, ext) = match name.find(".tar.") {
        Some(at) => name.split_at(at),
        None => name.rfind('.').filter(|at| *at > 0).map_or((name, ""), |at| name.split_at(at)),
    };
    (1..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(is_free)
        .unwrap_or(first)
}

/// Transfer speed, smoothed so that the number can be read.
#[derive(Debug, Default)]
pub struct Speed {
    last: Option<(Instant, u64)>,
    rate: f64,
}

impl Speed {
    pub fn update(&mut self, now: Instant, received: u64) {
        let Some((at, before)) = self.last else {
            self.last = Some((now, received));
            return;
        };
        let elapsed = now.saturating_duration_since(at).as_secs_f64();
        if elapsed < 0.4 {
            return;
        }
        let current = received.saturating_sub(before) as f64 / elapsed;
        let weight = if self.rate == 0.0 { 1.0 } else { 0.35 };
        self.rate += (current - self.rate) * weight;
        self.last = Some((now, received));
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn bytes_per_second(&self) -> u64 {
        self.rate as u64
    }

    pub fn seconds_left(&self, received: u64, total: u64) -> Option<u64> {
        (self.rate >= 1.0 && total > received).then(|| ((total - received) as f64 / self.rate).ceil() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn drops_the_number_the_engine_added() {
        let dir = std::env::temp_dir().join(format!("brave-rust-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.zip"), "").unwrap();
        assert_eq!(original_name(&dir.join("a (1).zip")), "a.zip");
        assert_eq!(original_name(&dir.join("b (1).zip")), "b (1).zip", "its own name");
        assert_eq!(original_name(&dir.join("a (x).zip")), "a (x).zip");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_are_sorted_by_their_ending() {
        assert_eq!(category(Path::new("a/B.PDF")), "documents");
        assert_eq!(category(Path::new("setup.exe")), "programs");
        assert_eq!(category(Path::new("noending")), "other");
        assert_eq!(category_folder(Path::new("x.jpg")), "Pictures");
        assert_eq!(file_name(Path::new("")), "download");
    }

    #[test]
    fn a_new_name_is_one_that_windows_takes() {
        assert_eq!(new_name(" notes ", "a.pdf").as_deref(), Some("notes.pdf"));
        assert_eq!(new_name("notes.txt", "a.pdf").as_deref(), Some("notes.txt"));
        assert_eq!(new_name("notes", "LICENSE").as_deref(), Some("notes"));
        for bad in ["", "  ", "...", "a/b", "..\\up", "c:x", "nul", "COM1.txt", "a\"b"] {
            assert_eq!(new_name(bad, "a.pdf"), None, "{bad}");
        }
    }

    #[test]
    fn taken_names_get_a_number() {
        let dir = std::env::temp_dir().join(format!("brave_rust_names_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.tar.gz"), "").unwrap();
        std::fs::write(dir.join("b.txt"), "").unwrap();
        let mut taken = HashSet::new();
        assert_eq!(free_path(&dir, "new.txt", &taken), dir.join("new.txt"));
        assert_eq!(free_path(&dir, "a.tar.gz", &taken), dir.join("a (1).tar.gz"));
        taken.insert(dir.join("b (1).txt"));
        assert_eq!(free_path(&dir, "b.txt", &taken), dir.join("b (2).txt"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn speed_and_time_left_follow_the_transfer() {
        let start = Instant::now();
        let mut speed = Speed::default();
        for second in 0..4 {
            speed.update(start + Duration::from_secs(second), second * 1000);
        }
        assert_eq!(speed.bytes_per_second(), 1000);
        assert_eq!(speed.seconds_left(3000, 5000), Some(2));
        assert_eq!(speed.seconds_left(3000, 0), None);
        speed.reset();
        assert_eq!(speed.bytes_per_second(), 0);
    }
}
