//! New versions: asking GitHub for the latest release, fetching its installer, checking
//! it and putting it in place.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{net, setup};

/// A test build can be pointed somewhere else; a released one only ever asks GitHub.
const OTHER_FEED: Option<&str> = option_env!("BRAVE_RUST_UPDATE_FEED");
const FEED: &str = "https://api.github.com/repos/strykertyler0-cloud/brave-rust/releases/latest";
const FILES: &str = "https://github.com/strykertyler0-cloud/brave-rust/releases/download/";

const MAX_ANSWER: u64 = 2 * 1024 * 1024;
const MAX_PACKAGE: u64 = 200 * 1024 * 1024;
const ASK_TIMEOUT: Duration = Duration::from_secs(20);
const FETCH_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const RETRY_AFTER: [Duration; 3] = [Duration::from_secs(2), Duration::from_secs(10), Duration::from_secs(30)];
const STATE_FILE: &str = "updates.json";
const FOLDER: &str = "updates";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    /// In Markdown.
    pub notes: String,
    pub url: String,
    pub size: u64,
    /// In lower-case hex.
    pub sha256: String,
}

/// What is remembered between runs, for all profiles together.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// When GitHub answered last, in seconds since 1970.
    pub checked_at: i64,
    pub release: Option<Release>,
    /// The version that is in place, for browsers that still run the one before.
    pub installed: String,
    /// The version that ran last, to notice that this one is new.
    pub last_run: String,
    /// A version that did not start here. It is not fetched again unasked.
    pub refused: String,
    /// The user knows about that.
    pub refusal_told: bool,
}

impl State {
    pub fn load(root: &Path) -> Self {
        let raw = fs::read(root.join(STATE_FILE)).unwrap_or_default();
        serde_json::from_slice(&raw).unwrap_or_default()
    }

    pub fn save(&self, root: &Path) {
        let text = serde_json::to_vec(self).unwrap_or_default();
        // In one step, so that a power cut leaves the old or the new state.
        let fresh = root.join("updates.json.new");
        let saved = fs::write(&fresh, text).and_then(|()| fs::rename(&fresh, root.join(STATE_FILE)));
        if let Err(e) = saved {
            crate::log_error!("the state of updates could not be saved: {e}");
        }
    }
}

/// `version` did not start, and the one before is back.
pub fn refuse(root: &Path, version: &str) {
    let refused = version.to_string();
    State { refused, refusal_told: false, installed: String::new(), ..State::load(root) }.save(root);
}

/// `true` when `version` comes after `other`. Anything that is not a plain version
/// number is never newer.
pub fn is_newer(version: &str, other: &str) -> bool {
    let parts = |v: &str| -> Option<[u32; 3]> {
        let mut parts = v.split('.').map(|p| p.parse().ok());
        let all = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(all)
    };
    matches!((parts(version), parts(other)), (Some(a), Some(b)) if a > b)
}

/// The latest release.
pub fn latest() -> Result<Release, String> {
    let answer = net::get(OTHER_FEED.unwrap_or(FEED), MAX_ANSWER, ASK_TIMEOUT)?;
    let answer: Value = serde_json::from_slice(&answer).map_err(|_| "GitHub's answer could not be read")?;
    let files = OTHER_FEED.map_or(FILES, |_| "http://127.0.0.1");
    read_release(&answer, files).ok_or_else(|| "The latest release has no installer".to_string())
}

/// `files` is where its installer must come from.
fn read_release(answer: &Value, files: &str) -> Option<Release> {
    let version = answer["tag_name"].as_str()?.trim_start_matches('v').to_string();
    let name = format!("BraveRust-Setup-{version}.exe");
    let asset = answer["assets"].as_array()?.iter().find(|a| a["name"] == name.as_str())?;
    let url = asset["browser_download_url"].as_str().filter(|u| u.starts_with(files))?;
    let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
    let size = asset["size"].as_u64().filter(|size| *size <= MAX_PACKAGE)?;
    let is_hash = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
    is_hash.then(|| Release {
        version,
        notes: answer["body"].as_str().unwrap_or_default().trim().to_string(),
        url: url.to_string(),
        size,
        sha256,
    })
}

/// Fetch the installer of `release` and put it in place of the running program, which
/// goes on as it is until it ends. `on_progress` gets the bytes received so far.
pub fn install(release: &Release, root: &Path, on_progress: &dyn Fn(u64)) -> Result<(), String> {
    let package = fetch(release, on_progress)?;
    let hash: String = crate::webview::sha256(&package).iter().map(|b| format!("{b:02x}")).collect();
    if package.len() as u64 != release.size || hash != release.sha256 {
        return Err("The download does not match what GitHub announced, so it was not used".to_string());
    }
    let folder = root.join(FOLDER);
    let file = folder.join(format!("BraveRust-Setup-{}.exe", release.version));
    let saved = fs::create_dir_all(&folder).and_then(|()| fs::write(&file, package));
    let result = saved
        .map_err(|e| format!("The update could not be saved: {e}"))
        .and_then(|()| setup::update_from(&file));
    let _ = fs::remove_dir_all(&folder);
    result
}

/// A connection that breaks off for a moment does not end the update.
fn fetch(release: &Release, on_progress: &dyn Fn(u64)) -> Result<Vec<u8>, String> {
    let mut waits = RETRY_AFTER.iter();
    loop {
        match (net::get_with(&release.url, release.size, FETCH_TIMEOUT, on_progress), waits.next()) {
            (Ok(package), _) => return Ok(package),
            (Err(e), None) => return Err(e),
            (Err(e), Some(wait)) => {
                crate::log_info!("the update is fetched again: {e}");
                std::thread::sleep(*wait);
            }
        }
    }
}

/// What an update that was cut short may have left.
pub fn tidy(root: &Path) {
    let folder: PathBuf = root.join(FOLDER);
    if folder.exists() {
        let _ = fs::remove_dir_all(folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compares_versions_by_their_numbers() {
        assert!(is_newer("0.6.0", "0.5.9"));
        assert!(is_newer("0.10.0", "0.9.12"));
        assert!(!is_newer("0.6.0", "0.6.0"));
        assert!(!is_newer("0.5.2", "0.6.0"));
        assert!(!is_newer("1.0.0-beta", "0.6.0"));
        assert!(!is_newer("1.0", "0.6.0"));
        assert!(!is_newer("1.0.0.0", "0.6.0"));
    }

    #[test]
    fn reads_a_release_and_takes_nothing_from_elsewhere() {
        let hash = "AB".repeat(32);
        let release = |url: &str, digest: &str| {
            json!({
                "tag_name": "v0.7.0",
                "body": "### New\r\n- A\n",
                "assets": [
                    { "name": "brave-rust-v0.7.0-windows-x86_64.zip" },
                    { "name": "BraveRust-Setup-0.7.0.exe", "size": 10, "digest": digest, "browser_download_url": url },
                ],
            })
        };
        let good = format!("{FILES}v0.7.0/BraveRust-Setup-0.7.0.exe");
        let digest = format!("sha256:{hash}");
        let read = read_release(&release(&good, &digest), FILES).unwrap();
        assert_eq!((read.version.as_str(), read.size), ("0.7.0", 10));
        assert_eq!(read.sha256, hash.to_lowercase());

        assert!(read_release(&release("https://example.com/x.exe", &digest), FILES).is_none());
        assert!(read_release(&release(&good, ""), FILES).is_none(), "no checksum, no update");
        assert!(read_release(&json!({}), FILES).is_none());
    }

    #[test]
    fn remembers_its_state() {
        let root = std::env::temp_dir().join(format!("brave-rust-updates-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        assert_eq!(State::load(&root), State::default());
        let state = State { checked_at: 5, installed: "0.7.0".into(), ..State::default() };
        state.save(&root);
        assert_eq!(State::load(&root), state);
        fs::remove_dir_all(root).unwrap();
    }
}
