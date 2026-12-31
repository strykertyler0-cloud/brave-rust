//! Brave Shields engine: thread-safe `adblock-rust` wrapper, rules for single sites,
//! HTTPS auto-upgrade, cleaner links, and cached `.dat` filter updater.

pub mod bundled_rules;
#[cfg(test)]
mod cost;
pub mod fingerprint;
pub mod links;
pub mod rules;
mod stand_ins;
pub mod updater;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};

use adblock::cosmetic_filter_cache::UrlSpecificResources;
use adblock::request::Request;
use adblock::Engine;
use serde::{Deserialize, Serialize};
use url::Url;

use rules::{Level, SiteRule};

/// Runs in each page as it begins to load.
const HIDE_SCRIPT: &str = include_str!("hide.js");
/// For the rules that a style sheet cannot express.
const STEPS_SCRIPT: &str = include_str!("steps.js");

/// Classification for a blocked network request (used for Shields counters).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    Ad,
    Tracker,
    /// Harmless as far as anybody knows, but the user wants no scripts of other sites here.
    Script,
}

/// A request that is not to go out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    pub kind: BlockKind,
    /// What the page gets instead, as a `data:` address. Mostly nothing.
    pub stand_in: Option<String>,
}

impl From<BlockKind> for Blocked {
    fn from(kind: BlockKind) -> Self {
        Self { kind, stand_in: None }
    }
}

/// Whether a selector has steps that no style sheet knows, see `steps.js`.
fn has_steps(selector: &str) -> bool {
    const STEPS: [&str; 8] = [
        ":has-text(", ":-abp-contains(", ":upward(", ":matches-path(", ":matches-attr(", ":matches-css", ":min-text-length(", ":xpath(",
    ];
    selector.contains(':') && STEPS.iter().any(|step| selector.contains(step))
}

/// One-shot latch that opens once the filter engine has been loaded.
#[derive(Default)]
struct ReadyLatch {
    open: AtomicBool,
    lock: Mutex<bool>,
    signal: Condvar,
}

impl ReadyLatch {
    fn open(&self) {
        if let Ok(mut guard) = self.lock.lock() {
            *guard = true;
        }
        self.open.store(true, Ordering::Release);
        self.signal.notify_all();
    }

    #[inline]
    fn wait(&self) {
        if self.open.load(Ordering::Acquire) {
            return;
        }
        if let Ok(guard) = self.lock.lock() {
            let _guard = self.signal.wait_while(guard, |ready| !*ready);
        }
    }
}

/// Thread-safe Brave Shields filter engine with atomic snapshot swapping and
/// per-domain exception tracking.
#[derive(Clone)]
pub struct ShieldsEngine {
    engine: Arc<RwLock<Engine>>,
    /// The user's own rules, which go before all others.
    own: Arc<RwLock<Option<Engine>>>,
    ready: Arc<ReadyLatch>,
    /// The [`Level`] of sites without a rule of their own.
    default_level: Arc<AtomicU8>,
    /// Spares taking the lock when there are no rules.
    has_rules: Arc<AtomicBool>,
    /// By lowercase hostname.
    rules: Arc<RwLock<HashMap<String, SiteRule>>>,
}

impl std::fmt::Debug for ShieldsEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = self.rules.read().map(|e| e.len()).unwrap_or(0);
        f.debug_struct("ShieldsEngine")
            .field("rules", &count)
            .finish()
    }
}

impl ShieldsEngine {
    #[cfg(test)]
    /// Compile the offline bundled starter rules into a fresh `ShieldsEngine`.
    pub fn new_bundled() -> Self {
        let engine = updater::compile_bundled_engine();
        Self::from_engine(engine)
    }

    /// Load the engine on a background thread so the window can appear first. The first
    /// request check waits until it is ready, so nothing is ever let through unfiltered.
    pub fn load_in_background(cache_path: PathBuf) -> Self {
        let shields = Self {
            ..Self::empty()
        };
        let worker = shields.clone();
        let load = move || {
            worker.swap_engine(updater::load_engine_or_bundled(&cache_path));
            worker.ready.open();
        };
        let spawned = std::thread::Builder::new()
            .name("shields-loader".to_string())
            .spawn(load.clone());
        if spawned.is_err() {
            load();
        }
        shields
    }

    #[cfg(test)]
    /// Build an engine from custom filter lines (useful for tests).
    pub fn from_rules<I, S>(rules: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let engine = updater::compile_rules(rules);
        Self::from_engine(engine)
    }

    fn empty() -> Self {
        Self {
            engine: Arc::new(RwLock::new(Engine::default())),
            own: Arc::default(),
            ready: Arc::default(),
            default_level: Arc::new(AtomicU8::new(Level::Standard as u8)),
            has_rules: Arc::default(),
            rules: Arc::default(),
        }
    }

    #[cfg(test)]
    fn from_engine(mut engine: Engine) -> Self {
        updater::equip(&mut engine);
        let shields = Self { engine: Arc::new(RwLock::new(engine)), ..Self::empty() };
        shields.ready.open();
        shields
    }

    pub fn set_default_level(&self, level: Level) {
        self.default_level.store(level as u8, Ordering::Relaxed);
    }

    /// Rules in the words of filter lists, one in each line.
    pub fn set_own_rules(&self, text: &str) {
        let engine = (!text.trim().is_empty()).then(|| updater::compile_own_rules(text));
        if let Ok(mut own) = self.own.write() {
            *own = engine;
        }
    }

    /// What there is to hide and to run on a page.
    fn page_rules(&self, url: &str) -> Option<UrlSpecificResources> {
        self.ready.wait();
        let mut found = self.engine.read().ok()?.url_cosmetic_resources(url);
        if let Some(own) = self.own.read().ok()?.as_ref() {
            let more = own.url_cosmetic_resources(url);
            found.hide_selectors.extend(more.hide_selectors);
            found.procedural_actions.extend(more.procedural_actions);
            found.exceptions.extend(more.exceptions);
            // Both sets of functions are the same, and only what runs them differs.
            if !more.injected_script.is_empty() {
                found.injected_script.push_str(&format!("\n{{\n{}\n}}", more.injected_script));
            }
            found.hide_selectors.retain(|s| !found.exceptions.contains(s));
        }
        Some(found)
    }

    pub fn default_level(&self) -> Level {
        Level::from_number(self.default_level.load(Ordering::Relaxed))
    }

    /// Replace all rules with those from the database.
    pub fn set_rules(&self, rules: impl IntoIterator<Item = (String, SiteRule)>) {
        if let Ok(mut guard) = self.rules.write() {
            *guard = rules.into_iter().filter(|(_, rule)| !rule.is_empty()).collect();
            self.has_rules.store(!guard.is_empty(), Ordering::Release);
        }
    }

    /// Set the rule for a site, given as an address or a hostname.
    pub fn set_rule(&self, site: &str, rule: SiteRule) {
        let Some(host) = extract_domain(site) else {
            return;
        };
        if let Ok(mut guard) = self.rules.write() {
            if rule.is_empty() {
                guard.remove(&host);
            } else {
                guard.insert(host, rule);
            }
            self.has_rules.store(!guard.is_empty(), Ordering::Release);
        }
    }

    /// The rule for a site. Asked for every request, so it neither locks nor allocates
    /// while there are no rules.
    pub fn rule(&self, site: &str) -> SiteRule {
        if !self.has_rules.load(Ordering::Acquire) {
            return SiteRule::default();
        }
        let Some(host) = extract_host_cow(site) else {
            return SiteRule::default();
        };
        let rules = self.rules.read();
        rules.ok().and_then(|r| r.get(host.as_ref()).copied()).unwrap_or_default()
    }

    pub fn level(&self, site: &str) -> Level {
        self.rule(site).level.unwrap_or_else(|| self.default_level())
    }

    /// Whether Shields do anything on a site.
    pub fn is_up(&self, site: &str) -> bool {
        self.level(site) != Level::Off
    }

    /// How strictly the sites with a rule of their own are kept from telling this PC from
    /// others.
    pub fn disguises(&self) -> BTreeMap<String, u8> {
        let rules = self.rules.read();
        let level_of = |(host, rule): (&String, &SiteRule)| {
            let level = if rule.allow_fingerprinting { Level::Off } else { rule.level? };
            Some((host.clone(), level as u8))
        };
        rules.map(|r| r.iter().filter_map(level_of).collect()).unwrap_or_default()
    }

    /// The sites whose data goes when they are closed.
    pub fn forgotten_sites(&self) -> Vec<String> {
        let rules = self.rules.read();
        let is_forgotten = |(host, rule): (&String, &SiteRule)| rule.forget.then(|| host.clone());
        rules.map(|r| r.iter().filter_map(is_forgotten).collect()).unwrap_or_default()
    }

    /// The script that hides empty ad boxes on a page, and the names it must leave
    /// alone: `None` when rules for any site do not apply there.
    pub fn hide_script(&self, url: &str) -> Option<(String, Option<HashSet<String>>)> {
        if !is_http_or_https(url) || !self.is_up(url) || self.rule(url).allow_ads {
            return None;
        }
        let found = self.page_rules(url)?;
        let (steps, plain): (Vec<_>, Vec<_>) = found.hide_selectors.iter().partition(|s| has_steps(s));
        let list = serde_json::to_string(&plain).ok()?;
        let is_generic = !found.generichide;
        let mut script = format!("{}({list}, {is_generic});", HIDE_SCRIPT.trim());
        // These are written as JSON already.
        let mut rules: Vec<Cow<str>> = found.procedural_actions.iter().map(|r| r.as_str().into()).collect();
        rules.extend(steps.iter().filter_map(|s| serde_json::to_string(s).ok()).map(Cow::Owned));
        if !rules.is_empty() {
            script.push_str(&format!("\n{}([{}]);", STEPS_SCRIPT.trim(), rules.join(",")));
        }
        Some((script, is_generic.then_some(found.exceptions)))
    }

    /// What has to run on a page before its own scripts do, so that these find no ads to
    /// show. `None` for most.
    pub fn site_script(&self, url: &str) -> Option<String> {
        let host = extract_host_cow(url).filter(|_| is_http_or_https(url))?;
        if !self.is_up(url) || self.rule(url).allow_ads {
            return None;
        }
        let found = self.page_rules(url)?.injected_script;
        if found.is_empty() {
            return None;
        }
        // The engine runs it in every frame, and the frames of a page are other sites.
        let host = serde_json::to_string(host.as_ref()).ok()?;
        Some(format!("(() => {{\nif (location.hostname !== {host}) return;\n{found}\n}})();"))
    }

    /// The script that hides boxes known by one of these names.
    pub fn hide_named(&self, classes: &[String], ids: &[String], except: &HashSet<String>) -> Option<String> {
        let mut found = self.engine.read().ok()?.hidden_class_id_selectors(classes, ids, except);
        if let Some(own) = self.own.read().ok()?.as_ref() {
            found.extend(own.hidden_class_id_selectors(classes, ids, except));
        }
        if found.is_empty() {
            return None;
        }
        let list = serde_json::to_string(&found).ok()?;
        Some(format!("{}({list}, false);", HIDE_SCRIPT.trim()))
    }

    /// Atomically swap the underlying compiled `adblock::Engine` (called by the
    /// background updater once fresh EasyList + EasyPrivacy lists are compiled).
    pub fn swap_engine(&self, mut new_engine: Engine) {
        updater::equip(&mut new_engine);
        if let Ok(mut guard) = self.engine.write() {
            *guard = new_engine;
        }
    }

    #[cfg(test)]
    /// Serialize the current engine to raw binary bytes for `adblock.dat` caching.
    pub fn serialize_raw(&self) -> Result<Vec<u8>, String> {
        let guard = self
            .engine
            .read()
            .map_err(|_| "shields engine RwLock poisoned".to_string())?;
        updater::serialize_engine(&guard)
    }

    #[cfg(test)]
    pub fn check_request(
        &self,
        url: &str,
        source_url: &str,
        request_type: &str,
    ) -> Option<BlockKind> {
        self.check_request_as(url, source_url, request_type, "get")
    }

    #[cfg(test)]
    pub fn check_request_as(&self, url: &str, source_url: &str, request_type: &str, method: &str) -> Option<BlockKind> {
        self.look_at(url, source_url, request_type, method).map(|b| b.kind)
    }

    /// Whether a request is to be blocked, and as what. Runs for every request.
    ///
    /// - `url`: Target resource URL.
    /// - `source_url`: Page / document URL initiating the request (may be empty
    ///   for top-level navigations).
    /// - `request_type`: Resource type string understood by `adblock-rust`
    ///   (e.g. `"script"`, `"image"`, `"xmlhttprequest"`, `"subdocument"`,
    ///   `"document"`, `"stylesheet"`, `"font"`, `"media"`, `"other"`).
    pub fn look_at(&self, url: &str, source_url: &str, request_type: &str, method: &str) -> Option<Blocked> {
        // Zero-alloc pre-filter BEFORE acquiring any lock: immediately bypass
        // internal schemes (`chrome-ui://`, `brave://`, `about:`,
        // `data:`, `blob:`, `file://`, `javascript:`), CORS preflight (`OPTIONS`)
        // requests, and any non-HTTP(S) URL.
        if method.eq_ignore_ascii_case("options") || !is_http_or_https(url) {
            return None;
        }

        self.ready.wait();

        // Respect global default + per-site Shields toggle (keyed on page/source
        // domain, or target domain when source_url is absent). The exceptions
        // read lock (if even needed) is dropped before acquiring `self.engine`.
        let site_ref = if !source_url.is_empty() {
            source_url
        } else {
            url
        };
        let rule = self.rule(site_ref);
        let level = rule.level.unwrap_or_else(|| self.default_level());
        if level == Level::Off {
            return None;
        }

        let effective_source = if source_url.is_empty() { url } else { source_url };

        // Fast zero-alloc bypass for essential DRM/playback endpoints (e.g. Spotify
        // Widevine license & audio CDN) so previously cached `adblock.dat` snapshots
        // never break media playback while actual ads/trackers remain blocked.
        if is_essential_media_playback_request(url, effective_source) {
            return None;
        }

        let Ok(request) = Request::new(url, effective_source, request_type, method) else {
            return None;
        };

        // Messages that a page sends without waiting for an answer.
        let is_report = matches!(request_type, "ping" | "csp");
        if level == Level::Strict && is_report && request.is_third_party && !rule.allow_trackers {
            return Some(BlockKind::Tracker.into());
        }

        let asked_own = self.own.read().ok()?.as_ref().map(|own| own.check_network_request_subset(&request, false, true));
        let result = match asked_own {
            Some(own) if own.filter.is_some() || own.exception.is_some() => own,
            _ => self.engine.read().ok()?.check_network_request(&request),
        };

        let is_foreign = || rule.block_foreign_scripts && request_type == "script" && request.is_third_party;
        if result.should_block() {
            let (kind, is_allowed) = if bundled_rules::is_likely_tracker_url(url) {
                (BlockKind::Tracker, rule.allow_trackers)
            } else {
                (BlockKind::Ad, rule.allow_ads)
            };
            if !is_allowed {
                return Some(Blocked { kind, stand_in: result.redirect });
            }
        }
        is_foreign().then(|| BlockKind::Script.into())
    }
}

/// The website that a host belongs to: `a.example.co.uk` is part of `example.co.uk`, while
/// `a.github.io` stands for itself.
pub fn site_of(host: &str) -> &str {
    let host = host.trim_start_matches('.');
    psl::domain(host.as_bytes())
        .filter(|d| d.suffix().is_known())
        .and_then(|d| std::str::from_utf8(d.as_bytes()).ok())
        .unwrap_or(host)
}

/// Auto-upgrade an `http://` URL to `https://` when Shields is enabled for the site.
///
/// Returns `Some(upgraded_url)` when an upgrade should occur, or `None` when:
/// - `site_shields_enabled` is `false`,
/// - `url` is not `http://` (e.g. already `https://`, `brave://`, `about:blank`),
/// - `url` points to localhost, a `.local` host, or a loopback/private LAN IP
///   (to avoid breaking local development servers and router admin pages).
pub fn maybe_upgrade_https(url: &str, site_shields_enabled: bool) -> Option<String> {
    if !site_shields_enabled {
        return None;
    }

    // Zero-alloc fast reject for `https://`, `brave://`, `chrome-ui://`, etc.
    let trimmed = url.trim_start();
    if trimmed.len() < 7 || !trimmed.as_bytes()[..7].eq_ignore_ascii_case(b"http://") {
        return None;
    }

    let mut parsed = Url::parse(trimmed).ok()?;
    if parsed.scheme() != "http" {
        return None;
    }

    let host = parsed.host_str()?;
    if is_local_or_private_host(host) {
        return None;
    }

    parsed.set_scheme("https").ok()?;
    Some(parsed.into())
}

/// Zero-allocation host extraction for common ASCII URLs and bare hostnames.
///
/// Handles `http://` / `https://` / generic `scheme://`, optional `user:pass@`,
/// IPv6 `[::1]`, optional `:port`, and trailing `.`. Returns `None` for
/// non-ASCII (IDN/punycode), percent-encoded, or non-hierarchical schemes
/// (`about:`, `data:`, `blob:`, etc.) so callers can fall back to `Url::parse`
/// only on rare edge cases.
pub fn extract_host_slice(input: &str) -> Option<&str> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    let rest = if let Some(pos) = trimmed.find("://") {
        let scheme = &trimmed[..pos];
        if scheme.is_empty()
            || !scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            return None;
        }
        &trimmed[pos + 3..]
    } else {
        trimmed
    };

    // Authority ends at the first `/`, `?`, or `#`.
    let authority_end = rest
        .bytes()
        .position(|b| matches!(b, b'/' | b'?' | b'#'))
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }

    // Strip optional `userinfo@`.
    let host_port = match authority.rsplit_once('@') {
        Some((_, hp)) => hp,
        None => authority,
    };
    if host_port.is_empty() {
        return None;
    }

    // Extract host without optional `:port`.
    let host = if host_port.starts_with('[') {
        let end_bracket = host_port.find(']')?;
        let after = &host_port[end_bracket + 1..];
        if !after.is_empty() {
            let port = after.strip_prefix(':')?;
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
        }
        &host_port[..=end_bracket]
    } else if let Some((h, port)) = host_port.rsplit_once(':') {
        // Reject non-numeric suffix (e.g. `about:blank`, `data:text/plain`, `mailto:foo`).
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        h
    } else {
        host_port
    };

    let host = host.trim_end_matches('.');
    if host.is_empty() {
        return None;
    }

    // Validate pure ASCII host (fall back to `Url::parse` for IDN or percent-encoding).
    let valid_chars = if host.starts_with('[') {
        host.bytes()
            .all(|b| b.is_ascii_hexdigit() || matches!(b, b'[' | b']' | b':' | b'.'))
    } else {
        host.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
    };
    if !valid_chars {
        return None;
    }

    Some(host)
}

/// Extract a normalized lowercase host without allocating when the slice is
/// already lowercase ASCII.
pub(crate) fn extract_host_cow(input: &str) -> Option<Cow<'_, str>> {
    if let Some(host) = extract_host_slice(input) {
        if host.bytes().any(|b| b.is_ascii_uppercase()) {
            return Some(Cow::Owned(host.to_ascii_lowercase()));
        }
        return Some(Cow::Borrowed(host));
    }
    extract_domain_via_url_parse(input).map(Cow::Owned)
}

/// Extract a normalized lowercase domain/host from a full URL or bare host string.
pub fn extract_domain(input: &str) -> Option<String> {
    extract_host_cow(input).map(Cow::into_owned)
}

fn extract_domain_via_url_parse(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(parsed) = Url::parse(trimmed) {
        if let Some(host) = parsed.host_str() {
            return normalize_host(host);
        }
    }

    // Bare domain or host:port without scheme.
    let candidate = format!("https://{trimmed}");
    if let Ok(parsed) = Url::parse(&candidate) {
        if let Some(host) = parsed.host_str() {
            return normalize_host(host);
        }
    }

    None
}

fn normalize_host(host: &str) -> Option<String> {
    let normalized = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

/// Fast zero-alloc check for HTTP/HTTPS URLs (`http://` or `https://`).
#[inline]
pub fn is_http_or_https(url: &str) -> bool {
    let bytes = url.as_bytes();
    if bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://") {
        return true;
    }
    if bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://") {
        return true;
    }
    // Rare leading whitespace fallback.
    let trimmed = url.trim_start().as_bytes();
    (trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case(b"https://"))
        || (trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case(b"http://"))
}

fn is_essential_media_playback_request(url: &str, source_url: &str) -> bool {
    let Some(host) = extract_host_slice(url) else {
        return false;
    };
    let is_spotify_source = extract_host_slice(source_url).is_some_and(|sh| {
        sh.eq_ignore_ascii_case("open.spotify.com") || ends_with_ignore_ascii_case(sh, ".spotify.com")
    });
    if !is_spotify_source {
        return false;
    }

    // Spotify audio & static asset CDNs (never ad/tracking hosts).
    if host.eq_ignore_ascii_case("audio-ak-spotify-com.akamaized.net")
        || (ends_with_ignore_ascii_case(host, ".akamaized.net")
            && contains_ascii_ignore_case(host, "spotify"))
        || ends_with_ignore_ascii_case(host, ".scdn.co")
        || ends_with_ignore_ascii_case(host, ".spotifycdn.com")
    {
        return true;
    }

    // Spotify `spclient` Widevine DRM license & playback control endpoints.
    if ends_with_ignore_ascii_case(host, ".spotify.com")
        && contains_ascii_ignore_case(host, "spclient")
    {
        if let Some(path_start) = url
            .find("://")
            .and_then(|i| url[i + 3..].find('/').map(|p| i + 3 + p))
        {
            let path = &url[path_start..];
            const ALLOWED_PREFIXES: &[&str] = &[
                "/widevine-license/",
                "/melody/",
                "/storage-resolve/",
                "/track-playback/",
                "/connect-state/",
                "/color-lyrics/",
            ];
            if ALLOWED_PREFIXES
                .iter()
                .any(|prefix| starts_with_ignore_ascii_case(path, prefix))
            {
                return true;
            }
        }
    }

    false
}

#[inline]
fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

#[inline]
fn ends_with_ignore_ascii_case(s: &str, suffix: &str) -> bool {
    s.len() >= suffix.len()
        && s.as_bytes()[s.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

#[inline]
fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

pub fn is_local_or_private_host(host: &str) -> bool {
    let clean = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();

    if clean == "localhost"
        || clean.ends_with(".localhost")
        || clean.ends_with(".local")
    {
        return true;
    }

    if let Ok(ip) = clean.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
            }
            IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00 // fc00::/7 unique local
                    || (v6.segments()[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
            }
        };
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_known_ad_and_tracker_urls() {
        let shields = ShieldsEngine::new_bundled();

        let ad = shields.check_request(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://news.ycombinator.com/",
            "script",
        );
        assert!(ad.is_some(), "expected ad script to be blocked: {ad:?}");
        assert_eq!(ad, Some(BlockKind::Ad));

        let doubleclick = shields.check_request(
            "https://ad.doubleclick.net/ddm/ad/N1234.site/B5678",
            "https://example.com/article",
            "image",
        );
        assert!(doubleclick.is_some());
        assert_eq!(doubleclick, Some(BlockKind::Ad));

        let tracker = shields.check_request(
            "https://www.google-analytics.com/analytics.js",
            "https://example.com/",
            "script",
        );
        assert!(tracker.is_some(), "expected tracker script to be blocked: {tracker:?}");
        assert_eq!(tracker, Some(BlockKind::Tracker));

        let fb_pixel = shields.check_request(
            "https://connect.facebook.net/en_US/fbevents.js",
            "https://shop.example.com/",
            "script",
        );
        assert!(fb_pixel.is_some());
        assert_eq!(fb_pixel, Some(BlockKind::Tracker));

        let taboola = shields.check_request(
            "https://cdn.taboola.com/libtrc/publisher/loader.js",
            "https://blog.example.com/",
            "script",
        );
        assert!(taboola.is_some());
    }

    #[test]
    fn allows_normal_urls_and_internal_pages() {
        let shields = ShieldsEngine::new_bundled();

        let doc = shields.check_request(
            "https://www.rust-lang.org/",
            "https://www.rust-lang.org/",
            "document",
        );
        assert!(!doc.is_some());

        let img = shields.check_request(
            "https://github.githubassets.com/images/modules/logos_page/GitHub-Mark.png",
            "https://github.com/rust-lang/rust",
            "image",
        );
        assert!(!img.is_some());

        let internal = shields.check_request(
            "brave://newtab",
            "brave://newtab",
            "document",
        );
        assert!(!internal.is_some());
    }

    #[test]
    fn per_site_exception_bypasses_blocking() {
        let shields = ShieldsEngine::new_bundled();
        let ad_url = "https://ad.doubleclick.net/ddm/trackimp/123";
        let page_url = "https://example.com/post/1";

        // Enabled by default -> blocked.
        assert!(shields.is_up(page_url));
        assert!(shields.check_request(ad_url, page_url, "image").is_some());

        // Disable shields for example.com -> bypassed.
        let off = SiteRule { level: Some(Level::Off), ..SiteRule::default() };
        shields.set_rule(page_url, off);
        assert!(!shields.is_up("example.com"));
        assert!(!shields.check_request(ad_url, page_url, "image").is_some());

        // Other sites remain protected.
        assert!(
            shields
                .check_request(ad_url, "https://other-site.org/", "image")
                .is_some()
        );

        // Re-enable shields for example.com -> blocked again.
        shields.set_rule("example.com", SiteRule::default());
        assert!(shields.is_up(page_url));
        assert!(shields.check_request(ad_url, page_url, "image").is_some());
    }

    #[test]
    fn strict_sites_send_no_reports_elsewhere() {
        let shields = ShieldsEngine::new_bundled();
        let (page, other) = ("https://shop.example/", "https://log.other.example/r");
        assert!(shields.check_request(other, page, "ping").is_none());
        shields.set_rule(page, SiteRule { level: Some(Level::Strict), ..SiteRule::default() });
        assert_eq!(shields.check_request(other, page, "ping"), Some(BlockKind::Tracker));
        assert!(shields.check_request("https://log.shop.example/r", page, "ping").is_none());
        assert!(shields.check_request(other, page, "image").is_none());
    }

    #[test]
    fn hides_ad_boxes_where_the_rules_say_so() {
        let shields = ShieldsEngine::from_rules(["##.ad-box", "a.example##.promo", "b.example#@#.ad-box", "##[data-ad]"]);
        let (script, except) = shields.hide_script("https://a.example/").unwrap();
        assert!(script.contains(".promo") && script.contains("[data-ad]") && !script.contains("\".ad-box"));
        let named = |except: &HashSet<String>| shields.hide_named(&["ad-box".into()], &[], except);
        assert!(named(&except.unwrap()).unwrap().contains(".ad-box"));
        let (_, except) = shields.hide_script("https://b.example/").unwrap();
        assert!(named(&except.unwrap()).is_none());
        shields.set_default_level(Level::Off);
        assert!(shields.hide_script("https://a.example/").is_none());
    }

    #[test]
    fn a_page_gets_something_harmless_for_what_is_blocked() {
        let shields = ShieldsEngine::from_rules(["||ads.example^$script,redirect=noopjs", "||count.example^", "||count.example/a.gif$image,redirect=1x1.gif"]);
        let ask = |url| shields.look_at(url, "https://a.example/", "script", "get");
        let given = ask("https://ads.example/x.js").unwrap().stand_in.unwrap();
        assert!(given.starts_with("data:application/javascript;base64,"), "{given}");
        assert_eq!(ask("https://count.example/x.js").unwrap().stand_in, None);
        let dot = shields.look_at("https://count.example/a.gif", "https://a.example/", "image", "get");
        assert!(dot.unwrap().stand_in.unwrap().starts_with("data:image/gif"));
        assert_eq!(ask("https://fine.example/x.js"), None);
    }

    #[test]
    fn single_sites_get_their_scripts() {
        let shields = ShieldsEngine::from_rules(["a.example##+js(set, adsOn, false)", "a.example##+js(no-such-thing, x)", "b.example##+js(trusted-set, x, 1)"]);
        let script = shields.site_script("https://a.example/x").unwrap();
        assert!(script.contains("location.hostname !== \"a.example\"") && script.contains(r#"brSetConstant("adsOn", "false")"#), "{script}");
        assert_eq!(script.matches("function brChain(").count(), 1);
        assert_eq!(shields.site_script("https://b.example/"), None, "only for lists that are trusted");
        shields.set_rule("a.example", SiteRule { level: Some(Level::Off), ..SiteRule::default() });
        assert_eq!(shields.site_script("https://a.example/"), None);
    }

    #[test]
    fn own_rules_go_first() {
        let shields = ShieldsEngine::from_rules(["||ads.example^", "##.promo"]);
        shields.set_own_rules("@@||ads.example/player.js\n||mine.example^\nb.example##+js(set, x, 1)\nb.example##.gone:has-text(Ad)\nb.example#@#.promo");
        let is_blocked = |url| shields.check_request(url, "https://a.example/", "script").is_some();
        assert!(is_blocked("https://ads.example/a.js") && !is_blocked("https://ads.example/player.js"));
        assert!(is_blocked("https://mine.example/a.js"));
        assert!(shields.site_script("https://b.example/").is_some());
        let (script, except) = shields.hide_script("https://b.example/").unwrap();
        assert!(script.contains(r#"([".gone:has-text(Ad)"]);"#), "{script}");
        assert!(shields.hide_named(&["promo".into()], &[], &except.unwrap()).is_none());
        shields.set_own_rules(" \n");
        assert!(is_blocked("https://ads.example/player.js") && !is_blocked("https://mine.example/a.js"));
    }

    #[test]
    fn https_upgrade_rules() {
        // Upgrades plain HTTP when shields enabled.
        assert_eq!(
            maybe_upgrade_https("http://example.com/path?a=1#frag", true).as_deref(),
            Some("https://example.com/path?a=1#frag")
        );

        // Respects disabled shields.
        assert_eq!(maybe_upgrade_https("http://example.com/", false), None);

        // Already HTTPS -> None.
        assert_eq!(maybe_upgrade_https("https://example.com/", true), None);

        // Internal schemes -> None.
        assert_eq!(maybe_upgrade_https("brave://newtab", true), None);

        // Localhost and private LAN IPs -> None.
        assert_eq!(maybe_upgrade_https("http://localhost:3000/api", true), None);
        assert_eq!(maybe_upgrade_https("http://127.0.0.1:8080/", true), None);
        assert_eq!(maybe_upgrade_https("http://[::1]:5173/", true), None);
        assert_eq!(maybe_upgrade_https("http://192.168.1.1/admin", true), None);
        assert_eq!(maybe_upgrade_https("http://10.0.0.5/", true), None);
        assert_eq!(maybe_upgrade_https("http://printer.local/", true), None);
    }

    #[test]
    fn dat_serialize_and_deserialize_roundtrip() {
        let original = ShieldsEngine::new_bundled();
        let bytes = original
            .serialize_raw()
            .expect("serialize_raw should succeed");
        assert!(!bytes.is_empty());

        let tmp_dir = std::env::temp_dir().join(format!(
            "brave_rust_shields_test_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let cache_path = tmp_dir.join("adblock.dat");

        std::fs::write(&cache_path, &bytes).expect("write cache file");
        let reloaded = ShieldsEngine::from_engine(updater::load_engine_or_bundled(&cache_path));

        let _ = std::fs::remove_file(&cache_path);
        let _ = std::fs::remove_dir(&tmp_dir);

        assert!(
            reloaded
                .check_request(
                    "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                    "https://example.com/",
                    "script"
                )
                .is_some()
        );
        assert!(
            !reloaded
                .check_request("https://example.com/main.js", "https://example.com/", "script")
                .is_some()
        );
    }

    #[test]
    fn allows_spotify_drm_playback_and_options_while_blocking_ads() {
        // Test against both bundled rules AND a simulated legacy cached engine
        // that aggressively blocks `spclient.wg.spotify.com` and `scdn.co`.
        let bundled = ShieldsEngine::new_bundled();
        let legacy_strict = ShieldsEngine::from_rules([
            "||spclient.wg.spotify.com^",
            "||gae2-spclient.spotify.com^",
            "||scdn.co^",
            "||spotifycdn.com^",
            "||audio-ak-spotify-com.akamaized.net^",
            "||adeventtracker.spotify.com^",
            "||doubleclick.net^",
        ]);
        let page = "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT";

        let allowed_urls = [
            "https://gae2-spclient.spotify.com/widevine-license/v1/audio/license",
            "https://spclient.wg.spotify.com/widevine-license/v1/audio/license",
            "https://spclient.wg.spotify.com/melody/v1/license_url?keysystem=com.widevine.alpha",
            "https://spclient.wg.spotify.com/storage-resolve/v2/files/audio/interactive/11/abc",
            "https://spclient.wg.spotify.com/track-playback/v1/devices",
            "https://gae2-spclient.spotify.com/connect-state/v1/devices/hobs_123",
            "https://spclient.wg.spotify.com/color-lyrics/v2/track/123",
            "https://audio-ak-spotify-com.akamaized.net/audio/12345.mp4",
            "https://audio4-fa.scdn.co/audio/12345.mp4",
            "https://audio-gm-off.spotifycdn.com/audio/12345.mp4",
        ];

        for engine in [&bundled, &legacy_strict] {
            for url in allowed_urls {
                let decision = engine.check_request_as(url, page, "xmlhttprequest", "post");
                assert!(
                    !decision.is_some(),
                    "expected Spotify playback/DRM URL to be allowed: {url} -> {decision:?}"
                );
            }

            // CORS preflight OPTIONS must NEVER be blocked even for blocked hosts.
            let preflight = engine.check_request_as(
                "https://adeventtracker.spotify.com/v1/event",
                page,
                "xmlhttprequest",
                "OPTIONS",
            );
            assert!(!preflight.is_some(), "OPTIONS preflight must never be blocked");

            // Actual ads & trackers on Spotify remain blocked.
            let ad_doubleclick = engine.check_request_as(
                "https://ad.doubleclick.net/ddm/ad/spotify-banner",
                page,
                "image",
                "get",
            );
            assert!(ad_doubleclick.is_some(), "doubleclick ad must remain blocked");

            let ad_tracker = engine.check_request_as(
                "https://adeventtracker.spotify.com/v1/event",
                page,
                "xmlhttprequest",
                "post",
            );
            assert!(ad_tracker.is_some(), "adeventtracker must remain blocked");
        }
    }

    #[test]
    fn swap_engine_and_default_enabled_work() {
        let shields = ShieldsEngine::from_rules(["||ads-a.example^"]);
        assert!(
            shields
                .check_request("https://ads-a.example/x.js", "https://site.example/", "script")
                .is_some()
        );
        assert!(
            !shields
                .check_request("https://ads-b.example/x.js", "https://site.example/", "script")
                .is_some()
        );

        let replacement = updater::compile_rules(["||ads-b.example^"]);
        shields.swap_engine(replacement);
        assert!(
            !shields
                .check_request("https://ads-a.example/x.js", "https://site.example/", "script")
                .is_some()
        );
        assert!(
            shields
                .check_request("https://ads-b.example/x.js", "https://site.example/", "script")
                .is_some()
        );

        shields.set_default_level(Level::Off);
        assert!(
            !shields
                .check_request("https://ads-b.example/x.js", "https://site.example/", "script")
                .is_some()
        );
    }

    #[test]
    fn internal_and_non_http_schemes_bypass_immediately() {
        // Even with a wildcard-blocking rule, non-http(s) and internal schemes must bypass.
        let shields = ShieldsEngine::from_rules(["||chrome-ui^", "||newtab^", "||doubleclick.net^"]);
        for url in [
            "chrome-ui://app/index.html",
            "CHROME-UI://app/chrome.js",
            "chrome-ui://app/index.html",
            "brave://newtab",
            "about:blank",
            "data:text/html,<h1>hi</h1>",
            "blob:https://example.com/1234",
            "javascript:void(0)",
            "file:///C:/Users/test/index.html",
            "wss://ad.doubleclick.net/socket",
            "",
        ] {
            assert!(!is_http_or_https(url), "expected non-http(s): {url}");
            assert!(
                !shields.check_request(url, "https://example.com/", "document").is_some(),
                "non-http(s) URL must bypass shields: {url}"
            );
        }

        assert!(is_http_or_https("http://example.com/"));
        assert!(is_http_or_https("HTTPS://EXAMPLE.COM/path"));
    }

    #[test]
    fn extract_host_slice_and_cow_edge_cases() {
        assert_eq!(extract_host_slice("https://example.com/path?x=1#top"), Some("example.com"));
        assert_eq!(extract_host_slice("http://Sub.Example.COM:8080/a"), Some("Sub.Example.COM"));
        assert_eq!(extract_host_slice("https://user:pass@cdn.example.org/js"), Some("cdn.example.org"));
        assert_eq!(extract_host_slice("http://[::1]:5173/app"), Some("[::1]"));
        assert_eq!(extract_host_slice("https://example.com./foo"), Some("example.com"));
        assert_eq!(extract_host_slice("example.com:443/bar"), Some("example.com"));
        assert_eq!(extract_host_slice("example.com"), Some("example.com"));
        assert_eq!(extract_host_slice("about:blank"), None);
        assert_eq!(extract_host_slice("data:text/plain;base64,SGk="), None);
        assert_eq!(extract_host_slice("   "), None);

        // Zero-alloc Cow::Borrowed for already-lowercase ASCII hosts.
        assert!(matches!(
            extract_host_cow("https://example.com/page"),
            Some(Cow::Borrowed("example.com"))
        ));
        // Lowercased Cow::Owned when uppercase characters appear.
        assert_eq!(
            extract_host_cow("https://Example.COM/page").as_deref(),
            Some("example.com")
        );
        // Non-ASCII IDN falls back cleanly to Url::parse (punycode).
        assert_eq!(
            extract_domain("https://bücher.example/path").as_deref(),
            Some("xn--bcher-kva.example")
        );
    }
}
