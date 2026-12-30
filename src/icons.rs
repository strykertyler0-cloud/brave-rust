//! Icons of websites, kept by the browser. The engine hands them over when a page is
//! open, so that showing a bookmark never has to ask its website for anything.

use std::collections::{HashMap, HashSet};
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
/// Pixels across that look sharp in lists on every usual screen.
const SHARP: u32 = 32;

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

    /// Whether the picture behind an address of the UI is still there.
    pub fn has(&self, icon: &str) -> bool {
        name_of(icon).is_some_and(|name| self.held().contains_key(name) || self.folder.join(name).is_file())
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
    /// those needed since a time in seconds since 1970. The files named in `stay` stay.
    pub fn forget(&self, since: Option<i64>, stay: &HashSet<String>) {
        self.held().retain(|_, h| h.is_private);
        self.sources().retain(|_, (_, is_private)| *is_private);
        let since = since.and_then(|s| Some(UNIX_EPOCH + Duration::from_secs(u64::try_from(s).ok()?)));
        for (needed, file) in self.files(stay) {
            if since.is_none_or(|since| needed >= since) {
                let _ = std::fs::remove_file(file);
            }
        }
    }

    /// All but those in `except`.
    fn files(&self, except: &HashSet<String>) -> Vec<(SystemTime, PathBuf)> {
        let files = std::fs::read_dir(&self.folder).into_iter().flatten().flatten();
        files
            .filter(|f| f.file_name().to_str().is_none_or(|name| !except.contains(name)))
            .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
            .collect()
    }

    /// Delete those that were needed longest ago, when there are too many besides those in use.
    pub fn tidy(&self, in_use: &HashSet<String>) {
        let mut files = self.files(in_use);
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

/// The name of the file behind an address of the UI.
pub fn name_of(address: &str) -> Option<&str> {
    address.strip_prefix(ROUTE).filter(|name| is_name(name))
}

pub fn is_address(address: &str) -> bool {
    name_of(address).is_some()
}

/// Whether it is large enough for a sharp picture in lists, going by what the file says.
pub fn is_sharp(bytes: &[u8]) -> bool {
    let number = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    match kind_of(bytes) {
        Some("image/png") => number(16).is_some_and(|width| width >= SHARP),
        // The width of each picture in it, where 0 stands for 256.
        Some("image/x-icon") => {
            let count = usize::from(bytes.get(4).copied().unwrap_or(0));
            (0..count).filter_map(|i| bytes.get(6 + 16 * i)).any(|w| *w == 0 || u32::from(*w) >= SHARP)
        }
        kind => kind.is_some(),
    }
}

/// Where a page says its icon is: the address that suits best.
pub fn icon_in(html: &str, page: &str) -> Option<String> {
    let page = url::Url::parse(page).ok()?;
    let lower = html.to_ascii_lowercase();
    let mut best: Option<(u32, String)> = None;
    for (at, _) in lower.match_indices("<link") {
        let end = lower[at..].find('>').map_or(lower.len(), |end| at + end);
        let attribute = |name| attribute(&html[at..end], &lower[at..end], name);
        let rel = attribute("rel").unwrap_or_default().to_ascii_lowercase();
        let is_touch = rel.contains("apple-touch-icon");
        if !is_touch && !rel.split_ascii_whitespace().any(|word| word == "icon") {
            continue;
        }
        let href = attribute("href").unwrap_or_default().replace("&amp;", "&");
        let Some(address) = page.join(href.trim()).ok().filter(|a| a.scheme().starts_with("http")) else {
            continue;
        };
        let sizes = attribute("sizes").unwrap_or_default();
        let size = sizes.split(['x', 'X']).next().and_then(|n| n.trim().parse::<u32>().ok());
        // Smaller is better: just above what is sharp, then larger ones, then the unknown.
        let mut rank = match size {
            Some(size) if size >= SHARP => size - SHARP,
            Some(_) => 2000,
            None if is_touch => 180,
            None => 1000,
        };
        if attribute("media").is_some_and(|m| m.contains("dark")) {
            rank += 5000;
        }
        if best.as_ref().is_none_or(|(least, _)| rank < *least) {
            best = Some((rank, address.into()));
        }
    }
    best.map(|(_, address)| address)
}

/// The value of an attribute of one tag; `lower` is the tag in small letters.
fn attribute(tag: &str, lower: &str, name: &str) -> Option<String> {
    let mut from = 0;
    loop {
        let at = from + lower[from..].find(name)?;
        from = at + name.len();
        let is_start = lower[..at].ends_with([' ', '\n', '\t', '\r', '"', '\'', '/']);
        let rest = tag[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=').filter(|_| is_start) else {
            continue;
        };
        let rest = rest.trim_start();
        return Some(match rest.chars().next() {
            Some(quote @ ('"' | '\'')) => rest[1..].split(quote).next().unwrap_or_default().to_string(),
            _ => rest.split([' ', '\n', '\t', '\r']).next().unwrap_or_default().to_string(),
        });
    }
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
        let (none, own_name) = (HashSet::new(), HashSet::from([name_of(&own).unwrap().to_string()]));
        icons.tidy(&none);
        assert!(file.exists());
        icons.forget(Some(4_000_000_000), &none);
        assert!(file.exists(), "older than what is deleted");
        icons.forget(None, &own_name);
        assert!(file.exists(), "a bookmark needs it");
        icons.forget(None, &none);
        assert!(icons.load(&own).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_the_icon_a_page_names() {
        let found = |html: &str| icon_in(html, "https://a.example/start/");
        assert_eq!(found("<link rel=stylesheet href=/a.css>"), None);
        assert_eq!(found("<LINK REL='shortcut icon' HREF='i.png?a=1&amp;b=2'>").unwrap(), "https://a.example/start/i.png?a=1&b=2");
        let several = r#"<link rel="icon" sizes="16x16" href="/16.png"><link rel="icon" href="/48.png" sizes="48x48">
            <link rel="icon" sizes="32x32" media="(prefers-color-scheme: dark)" href="/dark.png">
            <link rel="apple-touch-icon" href="//cdn.example/touch.png"><link rel="mask-icon" href="/mask.svg">"#;
        assert_eq!(found(several).unwrap(), "https://a.example/48.png");
        assert_eq!(found(r#"<link rel="icon" href="data:image/png;base64,AA">"#), None);
        // Cut off in the middle, and letters of more than one byte.
        assert_eq!(found("<title>\u{fc}\u{130}</title><link rel=icon href=/x"), Some("https://a.example/x".into()));
    }

    #[test]
    fn knows_which_icons_are_sharp() {
        let ico = |width: u8| [&[0, 0, 1, 0, 1, 0, width][..], &[0; 15]].concat();
        assert!(!is_sharp(&ico(16)) && is_sharp(&ico(32)) && is_sharp(&ico(0)));
        let png = |width: u8| [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0"[..], &[width]].concat();
        assert!(!is_sharp(&png(16)) && is_sharp(&png(48)));
        assert!(is_sharp(b"<svg></svg>") && !is_sharp(b"<html>"));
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
