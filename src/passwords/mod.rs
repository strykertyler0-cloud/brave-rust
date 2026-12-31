//! Saved passwords: which logins fit a page, reading a browser's CSV export, and
//! encryption. Secrets are encrypted with Windows' per-user key (DPAPI) before they
//! reach the database, so the file is useless to other accounts or machines.

use std::path::Path;

mod checkup;
mod strength;

use url::Url;

use crate::storage::Storage;
use crate::types::UiEvent;

pub use checkup::{leaked, look, Looked};
pub use strength::{generate, strength, Recipe, USUAL_LENGTH};

/// Largest export read; tens of thousands of logins fit well within it.
pub const MAX_IMPORT_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct ImportedLogin {
    pub origin: String,
    pub username: String,
    pub password: String,
    pub note: String,
}

/// A login as it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedLogin {
    pub origin: String,
    pub username: String,
    pub password: Vec<u8>,
    pub note: Option<Vec<u8>>,
}

impl SealedLogin {
    /// `None` when Windows cannot encrypt it, and then it is not kept at all.
    pub fn new(origin: String, username: String, password: &str, note: &str) -> Option<Self> {
        let note = match note.trim() {
            "" => None,
            note => Some(encrypt(note)?),
        };
        Some(Self { origin, username, password: encrypt(password)?, note })
    }
}

// Never print a password, not even in a failed assertion or a debug log.
impl std::fmt::Debug for ImportedLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ImportedLogin({} at {})", self.username, self.origin)
    }
}

/// `scheme://host[:port]` of a web address; `None` for anything else.
pub fn origin_of(url: &str) -> Option<String> {
    let parsed = Url::parse(url.trim()).ok()?;
    matches!(parsed.scheme(), "http" | "https")
        .then(|| parsed.origin().ascii_serialization())
        .filter(|origin| origin != "null")
}

/// How well a login saved for `saved` fits a page at `page` (both origins).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// Another host of the same site, such as `accounts.` and `www.`.
    SameSite,
    SameHost,
}

pub fn fit(saved: &str, page: &str) -> Option<Fit> {
    let (saved, page) = (Url::parse(saved).ok()?, Url::parse(page).ok()?);
    // A login saved over https must never be offered to an unencrypted page.
    if saved.scheme() == "https" && page.scheme() != "https" {
        return None;
    }
    let (a, b) = (saved.host_str()?, page.host_str()?);
    if a == b {
        let same_port = saved.port_or_known_default() == page.port_or_known_default()
            || (saved.scheme() != page.scheme() && saved.port().is_none() && page.port().is_none());
        return same_port.then_some(Fit::SameHost);
    }
    if saved.port().is_some() || page.port().is_some() {
        return None;
    }
    (site(a)? == site(b)?).then_some(Fit::SameSite)
}

/// `example.co.uk` for `www.example.co.uk`. The public suffix list keeps `a.github.io` and
/// `b.github.io` apart.
fn site(host: &str) -> Option<String> {
    let domain = psl::domain(host.as_bytes())?;
    domain
        .suffix()
        .is_known()
        .then(|| String::from_utf8_lossy(domain.as_bytes()).into_owned())
}

/// What the logins of one website have in common.
pub fn site_of(origin: &str) -> String {
    let host = Url::parse(origin).ok().and_then(|url| url.host_str().map(str::to_string));
    host.map_or_else(|| origin.to_string(), |host| site(&host).unwrap_or(host))
}

/// The same kind of file, which every browser and password manager reads.
pub fn write_export(logins: &[ImportedLogin]) -> String {
    let cell = |text: &str| {
        if text.contains([',', '"', '\r', '\n']) || text.trim() != text {
            format!("\"{}\"", text.replace('"', "\"\""))
        } else {
            text.to_string()
        }
    };
    let mut out = String::from("name,url,username,password,note\r\n");
    for login in logins {
        let name = login.origin.split_once("://").map_or(login.origin.as_str(), |(_, host)| host);
        let cells = [name, &login.origin, &login.username, &login.password, &login.note].map(cell);
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

/// Read the CSV that Brave, Chrome, Edge and Firefox export. Returns the logins and
/// how many rows were left out (app passwords, empty passwords, broken rows).
pub fn parse_export(text: &str) -> Result<(Vec<ImportedLogin>, usize), String> {
    let mut rows = csv_rows(text.trim_start_matches('\u{feff}')).into_iter();
    let header: Vec<String> = rows
        .next()
        .unwrap_or_default()
        .iter()
        .map(|c| c.trim().to_ascii_lowercase())
        .collect();
    let column = |names: &[&str]| header.iter().position(|h| names.contains(&h.as_str()));
    let (Some(url), Some(user), Some(pass)) = (
        column(&["url", "login_uri", "website"]),
        column(&["username", "login_username", "user name"]),
        column(&["password", "login_password"]),
    ) else {
        return Err("That file is not a password export: it needs url, username and password columns.".into());
    };

    let note = column(&["note", "notes"]);
    let mut logins = Vec::new();
    let mut skipped = 0;
    for row in rows {
        let cell = |i: usize| row.get(i).map(String::as_str).unwrap_or_default();
        match (origin_of(cell(url)), cell(pass)) {
            (Some(origin), password) if !password.is_empty() => logins.push(ImportedLogin {
                origin,
                username: cell(user).to_string(),
                password: password.to_string(),
                note: note.map(cell).unwrap_or_default().to_string(),
            }),
            _ => skipped += 1,
        }
    }
    Ok((logins, skipped))
}

/// Import an exported file. Logins already saved with the same password are left
/// alone; a different password in the file replaces the saved one.
pub fn import_file(storage: &Storage, path: &Path) -> Result<UiEvent, String> {
    let unreadable = |_| "That file could not be read".to_string();
    if std::fs::metadata(path).map_err(unreadable)?.len() > MAX_IMPORT_BYTES {
        return Err("That file is too large to be a password export".into());
    }
    let bytes = std::fs::read(path).map_err(unreadable)?;
    let (logins, skipped) = parse_export(&String::from_utf8_lossy(&bytes))?;

    let (mut added, mut updated, mut unchanged) = (0, 0, 0);
    let mut changes = Vec::new();
    for login in logins {
        let known = storage
            .find_login(&login.origin, &login.username)
            .map_err(|e| e.to_string())?;
        match known {
            None => added += 1,
            Some(old) if decrypt(&old).as_ref() == Some(&login.password) => {
                unchanged += 1;
                continue;
            }
            Some(_) => updated += 1,
        }
        let sealed = SealedLogin::new(login.origin, login.username, &login.password, &login.note)
            .ok_or("Windows could not encrypt the passwords, so nothing was imported")?;
        changes.push(sealed);
    }
    storage
        .save_logins(&changes)
        .map_err(|_| "The passwords could not be saved".to_string())?;
    Ok(UiEvent::PasswordsImported {
        added,
        updated,
        unchanged,
        skipped,
        file: path.display().to_string(),
    })
}

/// RFC 4180: quoted cells may hold commas, line breaks and doubled quotes.
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            ',' if !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted && chars.peek() == Some(&'\n') => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    rows
}

#[cfg(target_os = "windows")]
mod vault {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    const PURPOSE: &[u8] = b"brave-rust saved password v1";

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        }
    }

    /// Copy the result out, then wipe and free the buffer Windows allocated.
    unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        let slice = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let copy = slice.to_vec();
        slice.fill(0);
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        copy
    }

    pub fn encrypt(secret: &str) -> Option<Vec<u8>> {
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptProtectData(
                &blob(secret.as_bytes()),
                None,
                Some(&blob(PURPOSE)),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
            .ok()?;
            Some(take(out))
        }
    }

    pub fn decrypt(sealed: &[u8]) -> Option<String> {
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(
                &blob(sealed),
                None,
                Some(&blob(PURPOSE)),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
            .ok()?;
            String::from_utf8(take(out)).ok()
        }
    }
}

/// Without a system key store nothing is saved, rather than saved in the clear.
#[cfg(not(target_os = "windows"))]
mod vault {
    pub fn encrypt(_secret: &str) -> Option<Vec<u8>> {
        None
    }
    pub fn decrypt(_sealed: &[u8]) -> Option<String> {
        None
    }
}

pub use vault::{decrypt, encrypt};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_brave_export() {
        let csv = "\u{feff}name,url,username,password,note\r\n\
            github.com,https://github.com/login,ada,\"p,\"\"q\"\"\nr\",\r\n\
            app,android://abc@com.example/,ada,x,\r\n\
            empty,https://example.com/,ada,,\r\n\
            plain,http://router.local:8080/a,,admin,hi\r\n";
        let (logins, skipped) = parse_export(csv).unwrap();
        assert_eq!(skipped, 2);
        assert_eq!(logins.len(), 2);
        assert_eq!(logins[0].origin, "https://github.com");
        assert!(logins[0].password == "p,\"q\"\nr");
        assert_eq!(logins[1].origin, "http://router.local:8080");
        assert_eq!(logins[1].username, "");
        assert!(parse_export("a,b,c\n1,2,3").is_err());
        assert!(parse_export("").is_err());
    }

    #[test]
    fn an_export_reads_back_the_same() {
        let login = |origin: &str, username: &str, password: &str, note: &str| ImportedLogin {
            origin: origin.into(),
            username: username.into(),
            password: password.into(),
            note: note.into(),
        };
        let all = vec![
            login("https://github.com", "ada", "p,\"q\"\r\n =1", "two\nlines"),
            login("http://router.local:8080", "", " spaces ", ""),
            login("https://example.com", "üser", "✓", ""),
        ];
        let (back, skipped) = parse_export(&write_export(&all)).unwrap();
        assert_eq!(skipped, 0);
        assert!(back == all);
    }

    #[test]
    fn logins_only_fit_their_own_site() {
        let f = |a, b| fit(a, b);
        assert_eq!(f("https://github.com", "https://github.com"), Some(Fit::SameHost));
        assert_eq!(f("http://example.com", "https://example.com"), Some(Fit::SameHost));
        assert_eq!(f("https://www.example.com", "https://accounts.example.com"), Some(Fit::SameSite));
        // Never from https to http, across sites, or across ports.
        assert_eq!(f("https://example.com", "http://example.com"), None);
        assert_eq!(f("https://example.com", "https://example.com.evil.net"), None);
        assert_eq!(f("https://example.com", "https://notexample.com"), None);
        assert_eq!(f("https://ada.github.io", "https://eve.github.io"), None);
        assert_eq!(f("https://example.co.uk", "https://evil.co.uk"), None);
        assert_eq!(f("https://example.com:8443", "https://example.com"), None);
        assert_eq!(f("http://127.0.0.1:1", "http://127.0.0.2:1"), None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn secrets_round_trip_encrypted() {
        let sealed = encrypt("correct horse ✓").unwrap();
        assert!(!sealed.windows(7).any(|w| w == b"correct"));
        assert_eq!(decrypt(&sealed).as_deref(), Some("correct horse ✓"));
        assert!(decrypt(b"garbage").is_none());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn importing_twice_changes_nothing_the_second_time() {
        let path = std::env::temp_dir().join(format!("brave-rust-import-{}.csv", std::process::id()));
        std::fs::write(&path, "url,username,password\nhttps://a.com/x,ada,one\nhttps://b.com,eve,two\n").unwrap();
        let db = Storage::open_in_memory().unwrap();
        let counts = |event| match event {
            UiEvent::PasswordsImported { added, updated, unchanged, .. } => (added, updated, unchanged),
            other => panic!("{other:?}"),
        };
        assert_eq!(counts(import_file(&db, &path).unwrap()), (2, 0, 0));
        assert_eq!(counts(import_file(&db, &path).unwrap()), (0, 0, 2));
        std::fs::write(&path, "url,username,password\nhttps://a.com/y,ada,three\n").unwrap();
        assert_eq!(counts(import_file(&db, &path).unwrap()), (0, 1, 0));
        let sealed = db.find_login("https://a.com", "ada").unwrap().unwrap();
        assert_eq!(decrypt(&sealed).as_deref(), Some("three"));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn debug_output_hides_the_password() {
        let (logins, _) = parse_export("url,username,password\nhttps://a.com,ada,hunter2").unwrap();
        assert!(!format!("{logins:?}").contains("hunter2"));
    }
}
