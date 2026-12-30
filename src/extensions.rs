//! Extension packages: fetching them from the web store, checking and unpacking
//! them, and reading what a manifest says. Loading them is WebView2's job.

use std::fs;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::config::{decode_base64_image, encode_base64};
use crate::net;
use crate::types::ExtensionInfo;

const MAX_PACKAGE: u64 = 96 * 1024 * 1024;
const MAX_UNPACKED: u64 = 400 * 1024 * 1024;
const MAX_FILES: usize = 20_000;
const MAX_ICON: u64 = 256 * 1024;
const MAX_KEY: usize = 8 * 1024;
const STORE_TIMEOUT: Duration = Duration::from_secs(90);
/// How the list of permissions names extensions such as VPNs.
pub const USES_PROXY: &str = "Decide which servers your connection goes through";

/// A package that is unpacked but not yet approved by the user.
#[derive(Debug, Clone)]
pub struct Unpacked {
    pub folder: PathBuf,
    /// Known when the package was signed.
    pub id: Option<String>,
    pub info: ExtensionInfo,
}

/// The ID in a web store address, or the ID itself.
pub fn store_id(source: &str) -> Option<String> {
    let is_id = |s: &str| s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b));
    let source = source.trim();
    if is_id(source) {
        return Some(source.to_string());
    }
    let url = url::Url::parse(source).ok()?;
    let host = url.host_str()?;
    if host != "chromewebstore.google.com" && host != "chrome.google.com" {
        return None;
    }
    url.path_segments()?.find(|s| is_id(s)).map(String::from)
}

/// Download a signed package from the Chrome Web Store and unpack it in `parent`.
pub fn fetch_from_store(id: &str, engine: &str, parent: &Path) -> Result<Unpacked, String> {
    let url = format!(
        "https://clients2.google.com/service/update2/crx?response=redirect&acceptformat=crx2,crx3\
         &prodversion={engine}&x=id%3D{id}%26installsource%3Dondemand%26uc"
    );
    let package = net::get(&url, MAX_PACKAGE, STORE_TIMEOUT)?;
    if package.is_empty() {
        return Err("The web store has no version of it for this browser".to_string());
    }
    let unpacked = unpack(&package, parent)?;
    if unpacked.id.as_deref() != Some(id) {
        let _ = fs::remove_dir_all(&unpacked.folder);
        return Err("The package is not the one that was asked for".to_string());
    }
    Ok(unpacked)
}

pub fn read_package(file: &Path, parent: &Path) -> Result<Unpacked, String> {
    let size = fs::metadata(file).map_or(0, |m| m.len());
    if size > MAX_PACKAGE {
        return Err("That file is too large for an extension".to_string());
    }
    let package = fs::read(file).map_err(|_| "The file could not be read".to_string())?;
    unpack(&package, parent)
}

/// Unpack a `.crx` or `.zip` into a new folder inside `parent`.
fn unpack(package: &[u8], parent: &Path) -> Result<Unpacked, String> {
    let (zip, key) = if package.starts_with(b"Cr24") {
        let (zip, key) = crx_contents(package)?;
        (zip, Some(key))
    } else {
        (package, None)
    };
    let id = key.map(extension_id);
    let folder = (1..)
        .map(|n| parent.join(format!("{}.{n}", id.as_deref().unwrap_or("package"))))
        .find(|p| !p.exists())
        .unwrap_or_default();
    let result = fs::create_dir_all(&folder)
        .map_err(|_| "The extension folder could not be created".to_string())
        .and_then(|()| unzip(zip, &folder))
        .and_then(|()| {
            if let Some(key) = key {
                add_key(&folder, key)?;
            }
            describe(&folder, parent).ok_or_else(|| "It has no readable manifest".to_string())
        });
    match result {
        Ok(info) => Ok(Unpacked { folder, id, info }),
        Err(message) => {
            let _ = fs::remove_dir_all(&folder);
            Err(message)
        }
    }
}

/// With its public key in the manifest an unpacked extension keeps the ID it has in
/// the store, which its own pages and servers rely on.
fn add_key(folder: &Path, key: &[u8]) -> Result<(), String> {
    let path = folder.join("manifest.json");
    let mut manifest = read_manifest(folder).ok_or("It has no readable manifest")?;
    manifest["key"] = Value::from(encode_base64(key));
    fs::write(&path, manifest.to_string()).map_err(|e| format!("Could not save the manifest: {e}"))
}

/// The ID the engine will give the extension in `folder`: from its key, or from the
/// path when it has none.
pub fn id_of(folder: &Path) -> String {
    let key = read_manifest(folder)
        .and_then(|m| decode_base64_image(m["key"].as_str()?, MAX_KEY).ok());
    key.map_or_else(
        || {
            let path = folder.as_os_str().encode_wide();
            extension_id(&path.flat_map(u16::to_le_bytes).collect::<Vec<u8>>())
        },
        |key| extension_id(&key),
    )
}

fn extension_id(public_key: &[u8]) -> String {
    crate::webview::sha256(public_key)[..16]
        .iter()
        .flat_map(|b| [b >> 4, b & 15])
        .map(|n| char::from(b'a' + n))
        .collect()
}

/// The archive inside a CRX3 package and the key of its developer, once the
/// signature over the archive has been verified.
fn crx_contents(package: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let damaged = || "The package is damaged".to_string();
    let word = |at: usize| -> Option<usize> {
        let bytes = package.get(at..at + 4)?.try_into().ok()?;
        usize::try_from(u32::from_le_bytes(bytes)).ok()
    };
    if word(4) != Some(3) {
        return Err("The package uses an old format".to_string());
    }
    let header_len = word(8).ok_or_else(damaged)?;
    let end = header_len.checked_add(12).ok_or_else(damaged)?;
    let header = package.get(12..end).ok_or_else(damaged)?;
    let zip = &package[end..];

    let fields = proto_fields(header).ok_or_else(damaged)?;
    let signed = fields
        .iter()
        .find(|(n, _)| *n == 10_000)
        .map(|(_, data)| *data)
        .ok_or_else(damaged)?;
    let id = proto_fields(signed)
        .and_then(|f| f.into_iter().find(|(n, _)| *n == 1))
        .map(|(_, data)| data)
        .ok_or_else(damaged)?;

    let mut message = b"CRX3 SignedData\0".to_vec();
    message.extend((signed.len() as u32).to_le_bytes());
    message.extend(signed);
    message.extend(zip);
    let hash = crate::webview::sha256(&message);

    // Field 2 holds RSA proofs. The developer's is the one the ID comes from.
    fields
        .iter()
        .filter(|(n, _)| *n == 2)
        .filter_map(|(_, proof)| {
            let proof = proto_fields(proof)?;
            let part = |n| proof.iter().find(|(f, _)| *f == n).map(|(_, d)| *d);
            Some((part(1)?, part(2)?))
        })
        .find(|(key, _)| crate::webview::sha256(key)[..16] == *id)
        .filter(|(key, signature)| crate::webview::verify_rsa(key, &hash, signature))
        .map(|(key, _)| (zip, key))
        .ok_or_else(|| "The package's signature is not valid".to_string())
}

/// The length-delimited fields of a protocol buffer.
fn proto_fields(mut data: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    fn varint(data: &mut &[u8]) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = data.split_first()?;
            *data = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
    let mut out = Vec::new();
    while !data.is_empty() {
        let tag = varint(&mut data)?;
        if tag & 7 != 2 {
            return None;
        }
        let len = usize::try_from(varint(&mut data)?).ok()?;
        out.push((tag >> 3, data.get(..len)?));
        data = &data[len..];
    }
    Some(out)
}

fn unzip(zip: &[u8], folder: &Path) -> Result<(), String> {
    let damaged = || "The package is damaged".to_string();
    let half = |at: usize| zip.get(at..at + 2).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    let word = |at: usize| {
        zip.get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    // The directory at the end lists every file.
    let start = zip.len().saturating_sub(66_000);
    let end = zip[start..]
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .map(|at| at + start)
        .ok_or("That file is not an extension package")?;
    let count = half(end + 10).ok_or_else(damaged)?;
    let mut at = word(end + 16).ok_or_else(damaged)?;
    if count > MAX_FILES {
        return Err("The package holds too many files".to_string());
    }
    let mut total = 0u64;
    for _ in 0..count {
        if zip.get(at..at + 4) != Some(b"PK\x01\x02") {
            return Err(damaged());
        }
        let field = |offset| half(at + offset).ok_or_else(damaged);
        let method = field(10)?;
        let packed = word(at + 20).ok_or_else(damaged)?;
        let size = word(at + 24).ok_or_else(damaged)? as u64;
        let (name_len, extra, comment) = (field(28)?, field(30)?, field(32)?);
        let local = word(at + 42).ok_or_else(damaged)?;
        let name = zip.get(at + 46..at + 46 + name_len).ok_or_else(damaged)?;
        let name = std::str::from_utf8(name).map_err(|_| damaged())?;
        at += 46 + name_len + extra + comment;

        total += size;
        if total > MAX_UNPACKED {
            return Err("The package is too large once unpacked".to_string());
        }
        // The store's own checksums; the engine refuses folders that contain them.
        if name.starts_with("_metadata/") {
            continue;
        }
        let relative = Path::new(name);
        if name.contains(['\\', ':']) || !relative.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err("The package contains an unsafe file name".to_string());
        }
        let target = folder.join(relative);
        if name.ends_with('/') {
            fs::create_dir_all(&target).map_err(|_| damaged())?;
            continue;
        }
        let data_at = local
            + 30
            + half(local + 26).ok_or_else(damaged)?
            + half(local + 28).ok_or_else(damaged)?;
        let data = data_at
            .checked_add(packed)
            .and_then(|to| zip.get(data_at..to))
            .ok_or_else(damaged)?;
        let mut content = Vec::new();
        let read = match method {
            0 => data.take(size + 1).read_to_end(&mut content),
            8 => flate2::read::DeflateDecoder::new(data)
                .take(size + 1)
                .read_to_end(&mut content),
            _ => return Err("The package is compressed in an unknown way".to_string()),
        };
        if read.is_err() || content.len() as u64 != size {
            return Err(damaged());
        }
        target
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&target, content))
            .map_err(|_| "The extension could not be unpacked".to_string())?;
    }
    Ok(())
}

fn read_manifest(folder: &Path) -> Option<Value> {
    let raw = fs::read_to_string(folder.join("manifest.json")).ok()?;
    let raw = raw.trim_start_matches('\u{feff}');
    serde_json::from_str(raw)
        .or_else(|_| serde_json::from_str(&strip_comments(raw)))
        .ok()
        .filter(Value::is_object)
}

/// Chromium allows `//` comments in manifests; JSON does not.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut quoted, mut escaped) = (false, false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if !quoted && c == '/' && chars.peek() == Some(&'/') {
            while chars.next_if(|c| *c != '\n').is_some() {}
            continue;
        }
        if c == '"' && !escaped {
            quoted = !quoted;
        }
        escaped = c == '\\' && !escaped;
        out.push(c);
    }
    out
}

/// What the browser shows about the extension in `folder`. The caller adds the ID.
/// `packages` is where the browser unpacks the files it installs.
pub fn describe(folder: &Path, packages: &Path) -> Option<ExtensionInfo> {
    let manifest = read_manifest(folder)?;
    let text = |key: &str| manifest[key].as_str().unwrap_or_default().to_string();
    let source = if folder.parent() != Some(packages) {
        "folder"
    } else if text("update_url").contains("google.com/service/update2") {
        "store"
    } else {
        "file"
    };
    Some(ExtensionInfo {
        id: String::new(),
        name: localized(folder, &manifest, &text("name")),
        version: text("version"),
        description: localized(folder, &manifest, &text("description")),
        enabled: true,
        is_builtin: false,
        path: Some(folder.display().to_string()),
        source: source.to_string(),
        icon: icon(folder, &manifest),
        has_popup: page(&manifest, "popup").is_some(),
        has_options: page(&manifest, "options").is_some(),
        permissions: permissions(&manifest),
    })
}

/// The extension's `popup` or `options` page, relative to its folder.
pub fn page_of(folder: &Path, which: &str) -> Option<String> {
    page(&read_manifest(folder)?, which)
}

fn page(manifest: &Value, which: &str) -> Option<String> {
    let value = if which == "popup" {
        let action = ["action", "browser_action", "page_action"];
        action.iter().find_map(|k| manifest[*k]["default_popup"].as_str())
    } else {
        manifest["options_ui"]["page"]
            .as_str()
            .or_else(|| manifest["options_page"].as_str())
    };
    value
        .map(|p| p.trim_start_matches('/').to_string())
        .filter(|p| !p.is_empty() && !p.contains("://"))
}

/// Resolve `__MSG_name__` from the extension's own translations.
fn localized(folder: &Path, manifest: &Value, text: &str) -> String {
    let Some(key) = text.strip_prefix("__MSG_").and_then(|t| t.strip_suffix("__")) else {
        return text.to_string();
    };
    let locale = manifest["default_locale"].as_str().unwrap_or("en");
    if !locale.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return text.to_string();
    }
    [locale, "en", "en_US"]
        .iter()
        .find_map(|l| {
            let raw = fs::read_to_string(folder.join("_locales").join(l).join("messages.json")).ok()?;
            let messages: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
            let (_, entry) = messages
                .as_object()?
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))?;
            entry["message"].as_str().map(String::from)
        })
        .unwrap_or_else(|| text.to_string())
}

/// The icon closest to the size it is drawn at, as a `data:` address.
fn icon(folder: &Path, manifest: &Value) -> Option<String> {
    let sizes = [&manifest["icons"], &manifest["action"]["default_icon"]];
    let mut icons: Vec<(u32, &str)> = sizes
        .iter()
        .filter_map(|v| v.as_object())
        .flatten()
        .filter_map(|(size, path)| Some((size.parse().ok()?, path.as_str()?)))
        .collect();
    icons.sort_by_key(|(size, _)| (*size < 32, *size));
    let (_, path) = icons.first()?;
    let relative = Path::new(path.trim_start_matches('/'));
    if !relative.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
        return None;
    }
    let file = folder.join(relative);
    let mime = match file.extension()?.to_str()? {
        "svg" => "image/svg+xml",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "image/png",
    };
    if fs::metadata(&file).ok()?.len() > MAX_ICON {
        return None;
    }
    Some(format!("data:{mime};base64,{}", encode_base64(&fs::read(file).ok()?)))
}

/// The manifest's permissions in plain words, the far-reaching ones first.
fn permissions(manifest: &Value) -> Vec<String> {
    let list = |v: &Value| -> Vec<String> {
        let items = v.as_array().into_iter().flatten();
        items.filter_map(|p| p.as_str().map(String::from)).collect()
    };
    let named = list(&manifest["permissions"]);
    let mut hosts = list(&manifest["host_permissions"]);
    for script in manifest["content_scripts"].as_array().into_iter().flatten() {
        hosts.extend(list(&script["matches"]));
    }
    hosts.extend(named.iter().filter(|p| p.contains("://") || *p == "<all_urls>").cloned());

    let mut out = Vec::new();
    let everywhere = |h: &String| h == "<all_urls>" || h.contains("://*/");
    if hosts.iter().any(everywhere) {
        out.push("Read and change everything on every website you visit".to_string());
    } else if !hosts.is_empty() {
        let mut sites: Vec<&str> = hosts
            .iter()
            .filter_map(|h| h.split("://").nth(1)?.split('/').next())
            .map(|h| h.trim_start_matches("*."))
            .collect();
        sites.sort_unstable();
        sites.dedup();
        let more = sites.len().saturating_sub(4);
        sites.truncate(4);
        let tail = if more > 0 { format!(" and {more} more") } else { String::new() };
        out.push(format!("Read and change your data on {}{tail}", sites.join(", ")));
    }
    const KNOWN: &[(&str, &str)] = &[
        ("debugger", "Control pages through the developer tools"),
        ("nativeMessaging", "Exchange messages with programs on this PC"),
        ("proxy", USES_PROXY),
        ("history", "Read and change your browsing history"),
        ("cookies", "Read and change cookies"),
        ("webRequest", "See the requests that pages make"),
        ("tabs", "See the addresses and titles of open tabs"),
        ("webNavigation", "See which pages you open"),
        ("bookmarks", "Read and change bookmarks"),
        ("downloads", "Start and manage downloads"),
        ("management", "Manage other extensions"),
        ("privacy", "Change privacy settings"),
        ("clipboardRead", "Read what you copy"),
        ("clipboardWrite", "Change what you have copied"),
        ("geolocation", "Know where you are"),
        ("desktopCapture", "Capture the screen"),
        ("tabCapture", "Capture the contents of a tab"),
        ("declarativeNetRequest", "Block or redirect requests"),
        ("declarativeNetRequestWithHostAccess", "Block or redirect requests"),
        ("notifications", "Show notifications"),
    ];
    for (id, meaning) in KNOWN {
        if named.iter().any(|p| p == id) && !out.iter().any(|o| o == meaning) {
            out.push(meaning.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zip whose files are stored without compression.
    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut out, mut directory) = (Vec::new(), Vec::new());
        for (name, data) in files {
            let (at, len) = (out.len() as u32, (data.len() as u32).to_le_bytes());
            let name_len = (name.len() as u16).to_le_bytes();
            out.extend(b"PK\x03\x04");
            out.extend([0; 14]);
            for part in [&len[..], &len, &name_len, &[0, 0], name.as_bytes(), data] {
                out.extend(part);
            }
            directory.extend(b"PK\x01\x02");
            directory.extend([0; 16]);
            for part in [&len[..], &len, &name_len, &[0; 12], &at.to_le_bytes(), name.as_bytes()] {
                directory.extend(part);
            }
        }
        let at = (out.len() as u32).to_le_bytes();
        let count = (files.len() as u16).to_le_bytes();
        let size = (directory.len() as u32).to_le_bytes();
        out.extend(directory);
        out.extend(b"PK\x05\x06\0\0\0\0");
        for part in [&count[..], &count, &size, &at, &[0, 0]] {
            out.extend(part);
        }
        out
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("brave_rust_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn packages_are_unpacked_and_described() {
        let dir = scratch("ext_ok");
        let manifest = br#"{ // made by hand
            "manifest_version": 3, "name": "__MSG_app__", "version": "2.1", "default_locale": "en",
            "permissions": ["tabs", "storage"], "host_permissions": ["https://*.example.com/*"],
            "icons": {"16": "i/s.png", "48": "i/b.png"}, "action": {"default_popup": "p.html"} }"#;
        let package = zip(&[
            ("manifest.json", manifest),
            ("_locales/en/messages.json", br#"{"APP": {"message": "Probe"}}"#),
            ("_metadata/verified_contents.json", b"[]"),
            ("i/b.png", b"big"),
            ("p.html", b"hi"),
        ]);
        let ext = unpack(&package, &dir).unwrap();
        assert_eq!((ext.info.name.as_str(), ext.info.version.as_str()), ("Probe", "2.1"));
        assert_eq!(ext.info.icon.as_deref(), Some("data:image/png;base64,Ymln"));
        assert!(ext.info.has_popup && !ext.info.has_options);
        assert_eq!(page_of(&ext.folder, "popup").as_deref(), Some("p.html"));
        assert!(!ext.folder.join("_metadata").exists());
        assert_eq!(
            ext.info.permissions,
            [
                "Read and change your data on example.com",
                "See the addresses and titles of open tabs"
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_packages_leave_nothing_behind() {
        let dir = scratch("ext_bad");
        let escape = zip(&[("manifest.json", b"{}"), ("../evil.txt", b"x")]);
        assert!(unpack(&escape, &dir).unwrap_err().contains("unsafe"));
        assert!(unpack(&zip(&[("a.txt", b"x")]), &dir).is_err(), "no manifest");
        assert!(unpack(b"not a package", &dir).is_err());
        // A signed package whose signature does not match is refused.
        let mut forged = b"Cr24\x03\0\0\0\x08\0\0\0".to_vec();
        forged.extend([0x82, 0xf1, 0x04, 0x04, 0x0a, 0x02, 1, 2]);
        forged.extend(zip(&[("manifest.json", b"{}")]));
        assert!(unpack(&forged, &dir).unwrap_err().contains("signature"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        assert!(!dir.parent().unwrap().join("evil.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_addresses_give_the_id() {
        let id = "cjpalhdlnbpafiamejdnhcphjbkeiagm";
        assert_eq!(store_id(id).as_deref(), Some(id));
        let url = format!("https://chromewebstore.google.com/detail/some-name/{id}?hl=en");
        assert_eq!(store_id(&url).as_deref(), Some(id));
        assert_eq!(store_id(&format!("https://evil.example/detail/x/{id}")), None);
        assert_eq!(store_id("hello"), None);
    }

    #[test]
    fn ids_match_the_ones_chromium_computes() {
        // SHA-256 of nothing starts e3b0c442 98fc1c14 9afbf4c8 996fb924.
        assert_eq!(extension_id(b""), "odlameecjipmbmbejkplpemijjgpljce");
    }
}
