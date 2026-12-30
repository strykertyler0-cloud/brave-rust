//! Icons of websites, kept by the browser. The engine hands them over when a page is
//! open, so that showing a bookmark never has to ask its website for anything.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Where the browser UI finds them.
pub const ROUTE: &str = "/icon/";
/// Larger ones are pictures, not icons.
pub const MAX_BYTES: usize = 64 * 1024;
/// More than the UI remembers, with room for tabs that are open or asleep.
const MAX_FILES: usize = 400;
const MAX_ADDRESS: usize = 2048;

type Picture = (&'static str, Arc<[u8]>);

struct Held {
    picture: Picture,
    is_private: bool,
}

#[derive(Clone)]
pub struct Icons {
    folder: PathBuf,
    held: Arc<Mutex<HashMap<String, Held>>>,
    /// The icon for the address a page gives for it.
    sources: Arc<Mutex<HashMap<String, (String, bool)>>>,
}

impl Icons {
    pub fn new(data_dir: &Path) -> Self {
        Self { folder: data_dir.join("icons"), held: Arc::default(), sources: Arc::default() }
    }

    fn held(&self) -> MutexGuard<'_, HashMap<String, Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sources(&self) -> MutexGuard<'_, HashMap<String, (String, bool)>> {
        self.sources.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The icon at `address`, if it was needed before.
    pub fn known(&self, address: &str, is_private: bool) -> Option<String> {
        let sources = self.sources();
        let (icon, was_private) = sources.get(address)?;
        (is_private || !was_private).then(|| icon.clone())
    }

    /// Keep the icon from `address` and return the address the UI loads it from. Those of private
    /// windows never reach the disk.
    pub fn keep(&self, address: &str, bytes: &[u8], is_private: bool) -> Option<String> {
        let kind = kind_of(bytes).filter(|_| bytes.len() <= MAX_BYTES)?;
        let hash = crate::webview::sha256(bytes);
        let name: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
        let mut held = self.held();
        let known = held.get(&name).is_some_and(|h| is_private || !h.is_private);
        if !known {
            held.insert(name.clone(), Held { picture: (kind, bytes.into()), is_private });
            if !is_private {
                let (folder, name, bytes) = (self.folder.clone(), name.clone(), bytes.to_vec());
                std::thread::spawn(move || save(&folder, &name, &bytes));
            }
        }
        let icon = format!("{ROUTE}{name}");
        // Some pages carry the whole picture in its address.
        if address.len() <= MAX_ADDRESS {
            self.sources().insert(address.to_string(), (icon.clone(), is_private));
        }
        Some(icon)
    }

    /// The icon that `uri` stands for.
    pub fn load(&self, uri: &str) -> Option<Picture> {
        let name = uri.split_once(ROUTE)?.1;
        if !is_name(name) {
            return None;
        }
        if let Some(held) = self.held().get(name) {
            return Some(held.picture.clone());
        }
        let bytes = std::fs::read(self.folder.join(name)).ok()?;
        let picture: Picture = (kind_of(&bytes)?, bytes.into());
        let held = Held { picture: picture.clone(), is_private: false };
        self.held().insert(name.to_string(), held);
        Some(picture)
    }

    pub fn forget_private(&self) {
        self.held().retain(|_, h| !h.is_private);
        self.sources().retain(|_, (_, is_private)| !*is_private);
    }

    /// Icons tell which sites were visited, so they go with the history: all of them, or
    /// those needed since a time in seconds since 1970.
    pub fn forget(&self, since: Option<i64>) {
        self.held().retain(|_, h| h.is_private);
        self.sources().retain(|_, (_, is_private)| *is_private);
        let since = since.and_then(|s| Some(UNIX_EPOCH + Duration::from_secs(u64::try_from(s).ok()?)));
        for (needed, file) in self.files() {
            if since.is_none_or(|since| needed >= since) {
                let _ = std::fs::remove_file(file);
            }
        }
    }

    fn files(&self) -> Vec<(SystemTime, PathBuf)> {
        let files = std::fs::read_dir(&self.folder).into_iter().flatten().flatten();
        files.filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect()
    }

    /// Delete those that were needed longest ago, when there are too many.
    pub fn tidy(&self) {
        let mut files = self.files();
        files.sort_unstable();
        for (_, file) in files.iter().take(files.len().saturating_sub(MAX_FILES)) {
            let _ = std::fs::remove_file(file);
        }
    }
}

fn save(folder: &Path, name: &str, bytes: &[u8]) {
    let file = folder.join(name);
    // One that is there already is marked as needed.
    let marked = std::fs::File::options()
        .write(true)
        .open(&file)
        .and_then(|f| f.set_modified(SystemTime::now()));
    if marked.is_err() {
        let saved = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&file, bytes));
        if let Err(e) = saved {
            crate::log_error!("an icon could not be saved: {e}");
        }
    }
}

fn is_name(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn is_address(address: &str) -> bool {
    address.strip_prefix(ROUTE).is_some_and(is_name)
}

pub fn is_picture(bytes: &[u8]) -> bool {
    kind_of(bytes).is_some_and(|_| bytes.len() <= MAX_BYTES)
}

/// What kind of picture it is, going by its content alone.
fn kind_of(bytes: &[u8]) -> Option<&'static str> {
    let starts: [(&[u8], &'static str); 5] = [
        (b"\x89PNG", "image/png"),
        (b"\x00\x00\x01\x00", "image/x-icon"),
        (b"GIF8", "image/gif"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"RIFF", "image/webp"),
    ];
    let known = starts.iter().find(|(start, _)| bytes.starts_with(start)).map(|(_, kind)| *kind);
    known.or_else(|| {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
        head.contains("<svg").then_some("image/svg+xml")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_icons_and_forgets_private_ones() {
        let dir = std::env::temp_dir().join(format!("brave-rust-icons-{}", std::process::id()));
        let icons = Icons::new(&dir);
        let own = icons.keep("https://a.example/i", b"\x89PNG own", false).unwrap();
        let secret = icons.keep("https://b.example/i", b"GIF8 secret", true).unwrap();
        assert!(is_address(&own) && own != secret);
        let uri = format!("http://chrome-ui.app{secret}");
        assert_eq!(icons.load(&uri).unwrap().0, "image/gif");
        assert_eq!(icons.known("https://a.example/i", false), Some(own.clone()));
        assert_eq!(icons.known("https://b.example/i", false), None);
        assert_eq!(icons.known("https://b.example/i", true), Some(secret));
        icons.forget_private();
        assert_eq!(icons.known("https://b.example/i", true), None);
        assert!(icons.load(&uri).is_none());
        // Written on another thread.
        let file = dir.join("icons").join(own.trim_start_matches(ROUTE));
        for _ in 0..100 {
            if std::fs::read(&file).is_ok_and(|b| b == b"\x89PNG own") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(&*Icons::new(&dir).load(&own).unwrap().1, b"\x89PNG own");
        assert_eq!(std::fs::read_dir(dir.join("icons")).unwrap().count(), 1);
        icons.tidy();
        assert!(file.exists());
        icons.forget(Some(4_000_000_000));
        assert!(file.exists(), "older than what is deleted");
        icons.forget(None);
        assert!(icons.load(&own).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn takes_nothing_but_pictures() {
        let icons = Icons::new(Path::new("nowhere"));
        assert!(icons.keep("", b"<html><script>", true).is_none());
        assert!(icons.keep("", &[&b"\x89PNG"[..], &vec![0; MAX_BYTES]].concat(), true).is_none());
        assert!(icons.load("http://chrome-ui.app/icon/../../data.db").is_none());
        assert!(!is_address("https://example.com/favicon.ico"));
    }
}
