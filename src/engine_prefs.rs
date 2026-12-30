//! Privacy switches that Chromium itself has to enforce. WebView2 offers no call for
//! them, so they go into the engine's own preference files before it starts, the same
//! entries that a browser's settings page would write.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::types::AppSettings;

const ENGINE_EXIT: Duration = Duration::from_secs(5);

/// `None` keeps whatever DNS server Windows uses.
pub fn dns_template(settings: &AppSettings) -> Option<&str> {
    match settings.privacy.dns_provider.as_str() {
        "cloudflare" => Some("https://cloudflare-dns.com/dns-query"),
        "quad9" => Some("https://dns.quad9.net/dns-query"),
        "adguard" => Some("https://dns.adguard-dns.com/dns-query"),
        "custom" => Some(settings.privacy.dns_custom.as_str()).filter(|t| is_dns_template(t)),
        _ => None,
    }
}

pub fn is_dns_template(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|u| u.scheme() == "https" && u.has_host())
        && !value.contains(char::is_whitespace)
}

/// Settings that only take effect when the engine starts.
pub fn needs_restart(old: &AppSettings, new: &AppSettings) -> bool {
    old.privacy.block_third_party_cookies != new.privacy.block_third_party_cookies
        || old.privacy.hide_local_addresses != new.privacy.hide_local_addresses
        || dns_template(old) != dns_template(new)
}

/// Bring the engine's preferences in line, before it starts.
pub fn apply(webview_dir: &Path, settings: &AppSettings) -> io::Result<()> {
    let base = webview_dir.join("EBWebView");
    let dns = match dns_template(settings) {
        Some(template) => json!({ "mode": "secure", "templates": template }),
        None => json!({ "mode": "automatic", "templates": "" }),
    };
    edit(&base, "Local State", &[(&["dns_over_https"], dns)])?;

    let cookies = settings.privacy.block_third_party_cookies;
    let webrtc = if settings.privacy.hide_local_addresses {
        "default_public_interface_only"
    } else {
        "default"
    };
    edit(
        &base,
        "Default/Preferences",
        &[
            (&["profile", "cookie_controls_mode"], json!(u8::from(cookies))),
            (&["profile", "block_third_party_cookies"], json!(cookies)),
            (&["webrtc", "ip_handling_policy"], json!(webrtc)),
        ],
    )
}

fn edit(base: &Path, file: &str, entries: &[(&[&str], Value)]) -> io::Result<()> {
    let path = base.join(file);
    if changed(&path, entries)?.is_none() {
        return Ok(());
    }
    // The engine of the run before writes its files once more while it shuts down.
    wait_until_gone(&base.join("lockfile"));
    let Some(root) = changed(&path, entries)? else {
        return Ok(());
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_atomically(&path, &serde_json::to_vec(&root)?)
}

/// The file with `entries` in it, or `None` when they are there already.
fn changed(path: &Path, entries: &[(&[&str], Value)]) -> io::Result<Option<Map<String, Value>>> {
    let mut root = match std::fs::read(path) {
        // A file this cannot parse is the engine's to repair, not ours to replace.
        Ok(raw) => serde_json::from_slice::<Map<String, Value>>(&raw)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Map::new(),
        Err(e) => return Err(e),
    };
    let mut any = false;
    for (keys, value) in entries {
        any |= set(&mut root, keys, value);
    }
    Ok(any.then_some(root))
}

fn wait_until_gone(lock: &Path) {
    let until = Instant::now() + ENGINE_EXIT;
    // The engine holds this file open; one that can be removed was left by a crash.
    while std::fs::remove_file(lock).is_err() && lock.exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Set a nested entry; `true` if that changed anything.
fn set(map: &mut Map<String, Value>, keys: &[&str], value: &Value) -> bool {
    match keys {
        [] => false,
        [last] => {
            if map.get(*last) == Some(value) {
                return false;
            }
            map.insert((*last).to_string(), value.clone());
            true
        }
        [first, rest @ ..] => {
            let child = map.entry(*first).or_insert_with(|| json!({}));
            if !child.is_object() {
                *child = json!({});
            }
            child.as_object_mut().is_some_and(|m| set(m, rest, value))
        }
    }
}

/// Replace `path` in one step, so a crash leaves the old file or the new one.
fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_are_merged_into_what_the_engine_wrote() {
        let dir = std::env::temp_dir().join(format!("brave_rust_prefs_{}", std::process::id()));
        let prefs = dir.join("EBWebView/Default/Preferences");
        std::fs::create_dir_all(prefs.parent().unwrap()).unwrap();
        std::fs::write(&prefs, r#"{"profile":{"name":"x"},"other":[1]}"#).unwrap();

        let mut settings = AppSettings::default();
        settings.privacy.dns_provider = "quad9".to_string();
        apply(&dir, &settings).unwrap();
        let read = |p: &Path| serde_json::from_slice::<Value>(&std::fs::read(p).unwrap()).unwrap();
        let now = read(&prefs);
        assert_eq!(now["profile"]["name"], "x");
        assert_eq!(now["other"], json!([1]));
        assert_eq!(now["profile"]["cookie_controls_mode"], 1);
        let state = dir.join("EBWebView/Local State");
        assert_eq!(read(&state)["dns_over_https"]["mode"], "secure");

        settings.privacy.block_third_party_cookies = false;
        settings.privacy.dns_provider = "system".to_string();
        apply(&dir, &settings).unwrap();
        assert_eq!(read(&prefs)["profile"]["cookie_controls_mode"], 0);
        assert_eq!(read(&state)["dns_over_https"]["mode"], "automatic");

        std::fs::write(&prefs, "not json").unwrap();
        assert!(apply(&dir, &settings).is_err());
        assert_eq!(std::fs::read(&prefs).unwrap(), b"not json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_usable_dns_addresses_count() {
        let with = |custom: &str| {
            let mut s = AppSettings::default();
            s.privacy.dns_provider = "custom".to_string();
            s.privacy.dns_custom = custom.to_string();
            s
        };
        assert!(dns_template(&with("https://dns.example/dns-query{?dns}")).is_some());
        assert!(dns_template(&with("http://dns.example/")).is_none());
        assert!(dns_template(&with("nonsense")).is_none());
    }
}
