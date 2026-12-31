//! Filter-list compilation, binary `.dat` snapshot persistence (<30ms startup),
//! and the updater for the lists.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use adblock::lists::{FilterSet, ParseOptions};
use adblock::regex_manager::RegexManagerDiscardPolicy;
use adblock::resources::PermissionMask;
use adblock::Engine;

use crate::shields::{bundled_rules, stand_ins, ShieldsEngine};

/// Upstream EasyList filter URL.
pub const EASYLIST_URL: &str = "https://easylist.to/easylist/easylist.txt";

/// Upstream EasyPrivacy filter URL.
pub const EASYPRIVACY_URL: &str = "https://easylist.to/easylist/easyprivacy.txt";

/// What uBlock Origin adds to those two: ads that hide among a site's own files, video ads
/// and repairs for sites that blocking has broken. They are fetched from where its authors
/// publish them, and may use more of the small scripts than other lists.
const UBLOCK_URLS: [&str; 4] = [
    "https://ublockorigin.github.io/uAssetsCDN/filters/filters.min.txt",
    "https://ublockorigin.github.io/uAssetsCDN/filters/privacy.min.txt",
    "https://ublockorigin.github.io/uAssetsCDN/filters/quick-fixes.min.txt",
    "https://ublockorigin.github.io/uAssetsCDN/filters/unbreak.min.txt",
];

/// Lists the user can add, by the name that the settings use.
pub const MORE_LISTS: [(&str, &str); 2] = [
    ("cookies", "https://secure.fanboy.co.nz/fanboy-cookiemonster.txt"),
    ("social", "https://easylist.to/easylist/fanboy-social.txt"),
];

/// Starts the first line of a snapshot; the lists in it follow.
const SNAPSHOT: &str = "brave-rust-shields-3";

/// Skip remote download when cached `adblock.dat` is younger than 24 hours.
pub const CACHE_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// HTTP timeout per filter list download.
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);

/// Upper bound on a single downloaded filter list (16 MiB) to bound peak RAM.
const MAX_REMOTE_LIST_BYTES: u64 = 16 * 1024 * 1024;

/// Upper bound on cached `adblock.dat` snapshot size (32 MiB) to guard against
/// corrupt or runaway cache files before reading into memory.
const MAX_CACHE_BYTES: u64 = 32 * 1024 * 1024;

#[cfg(test)]
/// Compile an iterator of Adblock filter lines into an `adblock::Engine`.
pub fn compile_rules<I, S>(lines: I) -> Engine
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut text = String::new();
    for line in lines {
        text.push_str(line.as_ref());
        text.push('\n');
    }
    compile_filter_lists([text])
}

/// Configure aggressive regex cache eviction so rarely triggered compiled
/// regex filters do not accumulate RAM over long browsing sessions.
pub(crate) fn apply_low_ram_policy(engine: &Engine) {
    engine.set_regex_discard_policy(RegexManagerDiscardPolicy {
        cleanup_interval: Duration::from_secs(30),
        discard_unused_time: Duration::from_secs(60),
    });
}

/// Give an engine what is not kept in the snapshot.
pub(crate) fn equip(engine: &mut Engine) {
    apply_low_ram_policy(engine);
    engine.use_resources(stand_ins::all());
}

/// Compile one or more raw filter-list text blobs into an `adblock::Engine`.
pub fn compile_filter_lists<I, S>(lists: I) -> Engine
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut filter_set = FilterSet::new(false);
    let opts = ParseOptions::default();
    for list in lists {
        filter_set.add_filter_list(list.into(), opts);
    }
    let engine = Engine::new_with_filter_set(filter_set);
    apply_low_ram_policy(&engine);
    engine
}

/// Compile what the user wrote. They know what they ask for, as far as it goes.
pub fn compile_own_rules(text: &str) -> Engine {
    let mut filter_set = FilterSet::new(false);
    filter_set.add_filter_list(text.to_string(), ParseOptions { permissions: stand_ins::TRUSTED, ..ParseOptions::default() });
    let mut engine = Engine::new_with_filter_set(filter_set);
    equip(&mut engine);
    engine
}

/// Compile the offline bundled starter rules into an `adblock::Engine`.
pub fn compile_bundled_engine() -> Engine {
    compile_filter_lists([bundled_rules::BUNDLED_RULES])
}

/// Serialize a compiled `adblock::Engine` to raw bytes suitable for `adblock.dat`.
pub fn serialize_engine(engine: &Engine) -> Result<Vec<u8>, String> {
    let bytes = engine.serialize();
    if bytes.is_empty() {
        Err("serialized adblock engine was empty".to_string())
    } else {
        Ok(bytes)
    }
}

/// Deserialize an `adblock::Engine` from raw `adblock.dat` bytes.
pub fn deserialize_engine(bytes: &[u8]) -> Result<Engine, String> {
    if bytes.is_empty() {
        return Err("empty adblock cache buffer".to_string());
    }
    let mut engine = Engine::default();
    engine
        .deserialize(bytes)
        .map_err(|e| format!("failed to deserialize adblock engine: {e:?}"))?;
    apply_low_ram_policy(&engine);
    Ok(engine)
}

/// Load a precompiled engine from `cache_path` (`adblock.dat`).
pub fn load_engine_from_cache(cache_path: &Path) -> Result<Engine, String> {
    let meta = fs::metadata(cache_path)
        .map_err(|e| format!("failed to stat {}: {e}", cache_path.display()))?;
    let len = meta.len();
    if len == 0 || len > MAX_CACHE_BYTES {
        return Err(format!("invalid cache size ({len} bytes) for {}", cache_path.display()));
    }
    let mut bytes = fs::read(cache_path)
        .map_err(|e| format!("failed to read {}: {e}", cache_path.display()))?;
    // Snapshots from before 0.7 have no first line. They still block.
    if bytes.starts_with(SNAPSHOT.as_bytes()) {
        let end = bytes.iter().position(|b| *b == b'\n').map_or(0, |at| at + 1);
        bytes.drain(..end);
    }
    deserialize_engine(&bytes)
}

fn first_line(lists: &[String]) -> String {
    format!("{SNAPSHOT} {}\n", lists.join(","))
}

/// When the snapshot was made, if it holds just these lists.
pub fn updated_at(cache_path: &Path, lists: &[String]) -> Option<i64> {
    let mut line = String::new();
    let file = File::open(cache_path).ok()?;
    let modified = file.metadata().ok()?.modified().ok()?;
    BufReader::new(file.take(200)).read_line(&mut line).ok()?;
    (line == first_line(lists)).then(|| modified.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64))
}

/// Atomically write a compiled engine snapshot to `cache_path` (`adblock.dat`).
pub fn save_engine_to_cache(cache_path: &Path, engine: &Engine, lists: &[String]) -> Result<(), String> {
    if let Some(parent) = cache_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create cache dir {}: {e}", parent.display()))?;
    }

    let tmp_path = cache_path.with_extension("dat.tmp");
    {
        let bytes = serialize_engine(engine)?;
        let mut file = File::create(&tmp_path)
            .map_err(|e| format!("failed to create temp cache {}: {e}", tmp_path.display()))?;
        file.write_all(first_line(lists).as_bytes())
            .and_then(|()| file.write_all(&bytes))
            .map_err(|e| format!("failed to write temp cache {}: {e}", tmp_path.display()))?;
        // `bytes` is dropped immediately after writing, before rename.
    }

    // On Windows, fs::rename fails if destination exists; remove existing first.
    if cache_path.exists() {
        let _ = fs::remove_file(cache_path);
    }
    fs::rename(&tmp_path, cache_path)
        .map_err(|e| format!("failed to persist {}: {e}", cache_path.display()))
}

/// Load cached `adblock.dat` if valid (<30ms startup), else compile bundled rules.
pub fn load_engine_or_bundled(cache_path: &Path) -> Engine {
    match load_engine_from_cache(cache_path) {
        Ok(engine) => engine,
        Err(_) => compile_bundled_engine(),
    }
}

/// Returns `true` if `cache_path` exists, has a sane size, and was modified
/// less than `max_age` ago.
pub fn is_cache_fresh(cache_path: &Path, max_age: Duration) -> bool {
    let Ok(meta) = fs::metadata(cache_path) else {
        return false;
    };
    let len = meta.len();
    if len == 0 || len > MAX_CACHE_BYTES {
        return false;
    }
    let Ok(modified) = meta.modified() else {
        return false;
    };
    match SystemTime::now().duration_since(modified) {
        Ok(age) => age < max_age,
        // Clock skew into the future -> treat as fresh to avoid tight re-fetch loops.
        Err(_) => true,
    }
}

/// Whether the snapshot is old, or was made with other lists.
pub fn is_stale(cache_path: &Path, lists: &[String]) -> bool {
    !is_cache_fresh(cache_path, CACHE_MAX_AGE) || updated_at(cache_path, lists).is_none()
}

/// The marks that the servers gave the lists in the snapshot, by address.
type Marks = BTreeMap<String, String>;

fn marks_path(cache_path: &Path) -> PathBuf {
    cache_path.with_extension("marks")
}

/// Fetch the lists, put them to work and keep them. Blocks, so call it from a worker
/// thread. The text is dropped as soon as it is compiled. When none has changed, which the
/// servers tell in a few bytes, there is nothing to do.
pub fn refresh(cache_path: &Path, engine: &ShieldsEngine, lists: &[String]) -> Result<(), String> {
    let agent = crate::net::agent(FETCH_TIMEOUT);
    let more = MORE_LISTS.iter().filter(|(name, _)| lists.iter().any(|l| l == name)).map(|(_, url)| *url);
    let urls: Vec<&str> = [EASYLIST_URL, EASYPRIVACY_URL].into_iter().chain(UBLOCK_URLS).chain(more).collect();

    let is_same_choice = updated_at(cache_path, lists).is_some();
    let old: Marks = fs::read(marks_path(cache_path))
        .ok()
        .filter(|_| is_same_choice)
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default();
    let mut fetched = Vec::new();
    for url in &urls {
        fetched.push(fetch_list(&agent, url, old.get(*url).map(String::as_str))?);
    }
    if fetched.iter().all(Option::is_none) {
        let file = File::options().write(true).open(cache_path);
        return file.and_then(|f| f.set_modified(SystemTime::now())).map_err(|e| e.to_string());
    }

    let mut filter_set = FilterSet::new(false);
    filter_set.add_filter_list(bundled_rules::BUNDLED_RULES.to_string(), ParseOptions::default());
    let mut marks = Marks::new();
    for (url, list) in urls.into_iter().zip(fetched) {
        let list = match list {
            Some(list) => list,
            None => fetch_list(&agent, url, None)?.ok_or("a list came without its text")?,
        };
        let is_trusted = UBLOCK_URLS.contains(&url);
        let permissions = if is_trusted { stand_ins::TRUSTED } else { PermissionMask::default() };
        filter_set.add_filter_list(list.text, ParseOptions { permissions, ..ParseOptions::default() });
        marks.extend(list.mark.map(|mark| (url.to_string(), mark)));
    }
    let compiled = Engine::new_with_filter_set(filter_set);
    // Without the marks everything is fetched again next time, which does no harm.
    let _ = fs::remove_file(marks_path(cache_path));
    let saved = save_engine_to_cache(cache_path, &compiled, lists);
    if saved.is_ok() {
        let _ = serde_json::to_vec(&marks).map(|raw| fs::write(marks_path(cache_path), raw));
    }
    engine.swap_engine(compiled);
    saved
}

struct FetchedList {
    text: String,
    mark: Option<String>,
}

/// Stream a remote filter list line-by-line, discarding empty/comment/header
/// lines so multi-MB comment blocks never sit in RAM. `None` when it is still the one
/// that `mark` stands for.
fn fetch_list(agent: &ureq::Agent, url: &str, mark: Option<&str>) -> Result<Option<FetchedList>, String> {
    let mut request = agent.get(url);
    if let Some(mark) = mark {
        request = request.header("If-None-Match", mark);
    }
    let mut response = request.call().map_err(|e| format!("GET {url} failed: {e}"))?;
    if response.status() == 304 {
        return Ok(None);
    }
    let mark = response.headers().get("etag").and_then(|v| v.to_str().ok()).map(String::from);
    let limited = response.body_mut().as_reader().take(MAX_REMOTE_LIST_BYTES);
    let text = compact_filter_reader(limited).map_err(|e| format!("failed reading body from {url}: {e}"))?;
    // A page of an airport's network instead of the list would leave no protection.
    if text.lines().take(100).count() < 100 {
        return Err(format!("{url} did not send a filter list"));
    }
    Ok(Some(FetchedList { text, mark }))
}

/// Whether the lines after `!#if` are meant for this browser.
fn is_meant(condition: &str) -> bool {
    let has = |word: &str| matches!(word, "true" | "env_chromium" | "cap_user_stylesheet");
    condition.replace(['(', ')'], "").split("||").any(|part| {
        part.split("&&").map(str::trim).all(|word| word.strip_prefix('!').map_or_else(|| has(word), |not| !has(not.trim())))
    })
}

pub(super) fn compact_filter_reader<R: Read>(reader: R) -> std::io::Result<String> {
    let mut buf_reader = BufReader::new(reader);
    let mut out = String::new();
    let mut line = String::new();
    // Whether each open `!#if` applies.
    let mut parts: Vec<bool> = Vec::new();

    loop {
        line.clear();
        let n = buf_reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if let Some(word) = trimmed.strip_prefix("!#") {
            if let Some(condition) = word.strip_prefix("if ") {
                parts.push(is_meant(condition));
            } else if word.starts_with("else") {
                parts.iter_mut().rev().take(1).for_each(|p| *p = !*p);
            } else if word.starts_with("endif") {
                parts.pop();
            }
            continue;
        }
        if parts.contains(&false) || trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('[') {
            continue;
        }
        out.push_str(trimmed);
        out.push('\n');
    }
    out.shrink_to_fit();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load_cache_roundtrip_and_freshness() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "brave_rust_updater_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&tmp_dir);
        let cache_path = tmp_dir.join("adblock.dat");
        let _ = fs::remove_file(&cache_path);

        assert!(!is_cache_fresh(&cache_path, CACHE_MAX_AGE));

        let engine = compile_bundled_engine();
        let lists = vec!["social".to_string()];
        save_engine_to_cache(&cache_path, &engine, &lists).expect("save cache");
        assert!(!is_stale(&cache_path, &lists));
        assert!(is_stale(&cache_path, &[]), "other lists were chosen");

        let loaded = load_engine_from_cache(&cache_path).expect("load cache");
        let req = adblock::request::Request::new(
            "https://ad.doubleclick.net/pixel.gif",
            "https://example.com/",
            "image",
            "get",
        )
        .unwrap();
        assert!(loaded.check_network_request(&req).should_block());

        let _ = fs::remove_file(&cache_path);
        let _ = fs::remove_dir(&tmp_dir);
    }

    #[test]
    fn background_load_blocks_the_first_check_until_rules_are_in() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "brave_rust_background_load_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&tmp_dir);
        let cache_path = tmp_dir.join("adblock.dat");
        save_engine_to_cache(&cache_path, &compile_bundled_engine(), &[]).unwrap();
        let shields = ShieldsEngine::load_in_background(cache_path);
        let decision = shields.check_request(
            "https://ad.doubleclick.net/pixel.gif",
            "https://example.com/",
            "image",
        );
        assert!(decision.is_some());

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn corrupt_cache_falls_back_to_bundled() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "brave_rust_corrupt_cache_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&tmp_dir);
        let cache_path = tmp_dir.join("corrupt.dat");
        fs::write(&cache_path, b"not-a-valid-adblock-snapshot").unwrap();

        let engine = load_engine_or_bundled(&cache_path);
        let req = adblock::request::Request::new(
            "https://www.google-analytics.com/analytics.js",
            "https://example.com/",
            "script",
            "get",
        )
        .unwrap();
        assert!(engine.check_network_request(&req).should_block());

        let _ = fs::remove_file(&cache_path);
        let _ = fs::remove_dir(&tmp_dir);
    }

    #[test]
    fn compact_reader_strips_comments_and_blanks() {
        let raw = b"[Adblock Plus 2.0]\n! Comment\n\n  ||ads.example^  \n! Another\n||tracker.example^\n";
        let compacted = compact_filter_reader(&raw[..]).expect("compact should succeed");
        assert_eq!(compacted, "||ads.example^\n||tracker.example^\n");
    }

    #[test]
    fn lines_for_other_browsers_are_left_out() {
        let raw = b"a\n!#if env_chromium\nb\n!#if !env_chromium || cap_html_filtering\nc\n!#else\nd\n!#endif\n!#endif\n!#if (env_firefox && !env_mv3)\ne\n!#endif\nf\n";
        assert_eq!(compact_filter_reader(&raw[..]).unwrap(), "a\nb\nd\nf\n");
        assert!(is_meant("env_chromium && !env_mv3") && !is_meant("env_mobile"));
    }
}
