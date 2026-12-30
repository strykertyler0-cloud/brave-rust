use std::path::{Path, PathBuf};

use url::{form_urlencoded, Url};

use crate::profiles::{Registry, DEFAULT_ID};
use crate::types::{SearchEngine, SearchKeyword, EXTENSIONS_URL, NEWTAB_URL, SETTINGS_URL};

const APP_DIR_NAME: &str = "brave-rust";
pub const MAX_WALLPAPER_BYTES: usize = 8 * 1024 * 1024; // 8 MiB

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub portable: bool,
    /// Folder shared by all profiles.
    pub root_dir: PathBuf,
    /// The current profile's own folder.
    pub data_dir: PathBuf,
    pub profile: String,
    pub startup_urls: Vec<String>,
    pub new_private_window: bool,
    /// Bring the open tabs back, whatever the startup setting says.
    pub restore_session: bool,
    /// Process that must be gone before this one may start.
    pub wait_for: Option<u32>,
}

impl AppConfig {
    /// Parse CLI arguments from `std::env::args()`.
    pub fn from_args() -> Self {
        Self::from_args_iter(std::env::args().skip(1))
    }

    /// Parse CLI flags and startup URLs from an iterator (test-friendly).
    pub fn from_args_iter<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut portable = false;
        let mut profile = None;
        let mut startup_urls = Vec::new();
        let mut new_private_window = false;
        let mut restore_session = false;
        let mut wait_for = None;
        for arg in args {
            let value = arg.as_ref();
            if let Some(id) = value.strip_prefix("--profile=") {
                profile = Some(id.to_string());
            } else if let Some(pid) = value.strip_prefix("--wait-for=") {
                wait_for = pid.parse().ok();
            } else {
                match value {
                    "--portable" => portable = true,
                    "--private" => new_private_window = true,
                    "--restore" => restore_session = true,
                    // Unknown flags are ignored rather than searched for.
                    _ if value.starts_with('-') => {}
                    _ => startup_urls.extend(parse_startup_url(value)),
                }
            }
        }
        let cfg = Self::with_portable(portable);
        let profiles = Registry::new(&cfg.root_dir);
        let profile = profile
            .filter(|id| profiles.get(id).is_some())
            .unwrap_or_else(|| profiles.last_used());
        Self {
            data_dir: profiles.data_dir(&profile),
            profile,
            startup_urls,
            new_private_window,
            restore_session,
            wait_for,
            ..cfg
        }
    }

    pub fn profiles(&self) -> Registry {
        Registry::new(&self.root_dir)
    }

    /// Build config for either portable (`./data`) or standard (`%LOCALAPPDATA%\brave-rust`) mode.
    pub fn with_portable(portable: bool) -> Self {
        let data_dir = if portable {
            std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join("data")
        } else {
            dirs::data_local_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(APP_DIR_NAME)
        };
        Self {
            portable,
            root_dir: data_dir.clone(),
            data_dir,
            profile: DEFAULT_ID.to_string(),
            startup_urls: Vec::new(),
            new_private_window: false,
            restore_session: false,
            wait_for: None,
        }
    }

    /// Ensure data, WebView2, and wallpapers directories exist on disk.
    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(self.webview_data_dir())?;
        std::fs::create_dir_all(self.wallpapers_dir())?;
        Ok(())
    }

    /// Path to SQLite database file.
    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("brave-rust.db")
    }

    /// Path to persistent WebView2 user data directory (Normal windows).
    pub fn webview_data_dir(&self) -> PathBuf {
        self.data_dir.join("webview2")
    }

    /// Compiled filter lists. They hold nothing personal, so profiles share them.
    pub fn adblock_cache_path(&self) -> PathBuf {
        self.root_dir.join("adblock.dat")
    }

    /// Extensions installed from the web store, unpacked.
    /// What unfinished downloads need to go on.
    pub fn downloads_dir(&self) -> PathBuf {
        self.data_dir.join("downloads")
    }

    pub fn extensions_dir(&self) -> PathBuf {
        self.data_dir.join("extensions")
    }

    /// Directory storing user-uploaded custom wallpapers.
    pub fn wallpapers_dir(&self) -> PathBuf {
        self.data_dir.join("wallpapers")
    }

    /// Decode, validate (PNG/JPEG/WEBP magic bytes, `<= 8 MiB`), and atomically persist a custom wallpaper.
    /// Returns the safe filename (e.g. `"custom.png"`).
    pub fn save_custom_wallpaper(&self, data_base64: &str) -> Result<String, String> {
        let bytes = decode_base64_image(data_base64, MAX_WALLPAPER_BYTES)?;
        let (ext, _mime) = detect_wallpaper_format(&bytes).ok_or_else(|| {
            "Unsupported image format: only PNG, JPEG, and WEBP images are allowed".to_string()
        })?;

        let dir = self.wallpapers_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("failed to create wallpapers directory: {e}"))?;

        let filename = format!("custom.{ext}");
        let target_path = dir.join(&filename);
        let tmp_path = dir.join(format!("custom.{ext}.tmp"));

        std::fs::write(&tmp_path, &bytes)
            .map_err(|e| format!("failed writing wallpaper temp file: {e}"))?;
        if target_path.exists() {
            let _ = std::fs::remove_file(&target_path);
        }
        std::fs::rename(&tmp_path, &target_path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp_path);
            format!("failed finalizing wallpaper file: {e}")
        })?;

        // Clean up older custom.* formats so only the active uploaded wallpaper stays on disk.
        for other_ext in ["png", "jpg", "webp"] {
            if other_ext != ext {
                let old_path = dir.join(format!("custom.{other_ext}"));
                if old_path.exists() {
                    let _ = std::fs::remove_file(old_path);
                }
            }
        }

        Ok(filename)
    }

    /// Load a previously saved custom wallpaper by safe filename, returning `(mime, bytes)`.
    pub fn load_custom_wallpaper(&self, filename: &str) -> Option<(&'static str, Vec<u8>)> {
        if !is_safe_wallpaper_filename(filename) {
            return None;
        }
        let path = self.wallpapers_dir().join(filename);
        let bytes = std::fs::read(&path).ok()?;
        if bytes.len() > MAX_WALLPAPER_BYTES {
            return None;
        }
        let (_ext, mime) = detect_wallpaper_format(&bytes)?;
        Some((mime, bytes))
    }
}

/// Parse a CLI positional argument into a navigable startup URL.
/// Accepts `http://`, `https://`, `file://`, and existing local `.html`/`.htm` files.
pub fn parse_startup_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let parsed = Url::parse(trimmed).ok()?;
        if parsed.host_str().is_some() {
            return Some(parsed.into());
        }
        return None;
    }

    if lower.starts_with("file://") {
        let parsed = Url::parse(trimmed).ok()?;
        return Some(parsed.into());
    }

    let path = Path::new(trimmed);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if matches!(ext.as_deref(), Some("html" | "htm")) && path.is_file() {
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().ok()?.join(path)
        };
        let canonical = std::fs::canonicalize(&abs).unwrap_or(abs);
        let clean_path = strip_windows_verbatim_prefix(&canonical);
        return Url::from_file_path(&clean_path).ok().map(String::from);
    }

    None
}

fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = path.to_str() {
            if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{stripped}"));
            }
            if let Some(stripped) = s.strip_prefix(r"\\?\") {
                return PathBuf::from(stripped);
            }
        }
    }
    path.to_path_buf()
}

/// Validate a single filename segment (no path separators, no `..`, safe extension).
pub fn is_safe_wallpaper_filename(filename: &str) -> bool {
    if filename.is_empty()
        || filename.len() > 64
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || filename.starts_with('.')
    {
        return false;
    }
    let valid_chars = filename
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    if !valid_chars {
        return false;
    }
    let lower = filename.to_ascii_lowercase();
    lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".webp")
}

/// Detect PNG, JPEG, or WEBP strictly by magic bytes (rejecting SVG, HTML, scripts, etc.).
pub fn detect_wallpaper_format(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return Some(("png", "image/png"));
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(("jpg", "image/jpeg"));
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(("webp", "image/webp"));
    }
    None
}

pub fn encode_base64(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let at = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(DIGITS[(bits >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Zero-dependency RFC 4648 standard base64 decoder with optional `data:...;base64,` prefix stripping
/// and early decoded-size limit enforcement.
pub fn decode_base64_image(input: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let trimmed = input.trim();
    let payload = if let Some(rest) = trimmed.strip_prefix("data:") {
        let Some((meta, b64)) = rest.split_once(',') else {
            return Err("Invalid data URI: missing comma separator".to_string());
        };
        if !meta.to_ascii_lowercase().ends_with(";base64") {
            return Err("Invalid data URI: expected base64 encoding".to_string());
        }
        b64
    } else {
        trimmed
    };

    let mut out = Vec::with_capacity((payload.len() / 4).saturating_mul(3).min(max_bytes + 3));
    let mut buf = [0u8; 4];
    let mut len = 0usize;
    let mut padding = 0usize;

    for b in payload.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if padding > 0 && b != b'=' {
            return Err("Invalid base64: unexpected data after padding".to_string());
        }
        if b == b'=' {
            if len < 2 {
                return Err("Invalid base64 padding".to_string());
            }
            buf[len] = 0;
            len += 1;
            padding += 1;
        } else {
            let val = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return Err("Invalid base64 character".to_string()),
            };
            buf[len] = val;
            len += 1;
        }

        if len == 4 {
            let n = ((buf[0] as u32) << 18)
                | ((buf[1] as u32) << 12)
                | ((buf[2] as u32) << 6)
                | (buf[3] as u32);
            let emit = match padding {
                0 => 3,
                1 => 2,
                2 => 1,
                _ => return Err("Invalid base64 padding".to_string()),
            };
            if out.len() + emit > max_bytes {
                return Err(format!(
                    "Wallpaper exceeds maximum allowed size of {} MiB",
                    max_bytes / (1024 * 1024)
                ));
            }
            out.push(((n >> 16) & 0xFF) as u8);
            if emit >= 2 {
                out.push(((n >> 8) & 0xFF) as u8);
            }
            if emit == 3 {
                out.push((n & 0xFF) as u8);
            }
            len = 0;
            if padding > 0 {
                break;
            }
        }
    }

    if len != 0 {
        return Err("Invalid base64 length".to_string());
    }
    if out.is_empty() {
        return Err("Empty wallpaper payload".to_string());
    }
    Ok(out)
}

/// Build a search URL for the selected search engine (default: Google Search).
pub fn build_search_url(query: &str, engine: &SearchEngine) -> String {
    let encoded: String = form_urlencoded::byte_serialize(query.trim().as_bytes()).collect();
    match engine {
        SearchEngine::Brave => format!("https://search.brave.com/search?q={encoded}"),
        SearchEngine::DuckDuckGo => format!("https://duckduckgo.com/?q={encoded}"),
        SearchEngine::Google => format!("https://www.google.com/search?q={encoded}"),
        SearchEngine::Bing => format!("https://www.bing.com/search?q={encoded}"),
        SearchEngine::Ecosia => format!("https://www.ecosia.org/search?q={encoded}"),
        SearchEngine::Startpage => {
            format!("https://www.startpage.com/sp/search?query={encoded}")
        }
        SearchEngine::Custom(template) => {
            if template.contains("{query}") {
                template.replace("{query}", &encoded)
            } else if template.contains("%s") {
                template.replace("%s", &encoded)
            } else {
                format!("{template}{encoded}")
            }
        }
    }
}

/// `w rust` becomes a Wikipedia search when `w` is one of the user's keywords.
pub fn keyword_search(input: &str, keywords: &[SearchKeyword]) -> Option<String> {
    let (word, query) = input.trim().split_once(char::is_whitespace)?;
    let keyword = keywords
        .iter()
        .find(|k| k.keyword.eq_ignore_ascii_case(word))?;
    let encoded: String = form_urlencoded::byte_serialize(query.trim().as_bytes()).collect();
    Some(keyword.url.replace("{query}", &encoded))
}

/// Normalize raw omnibox input into a navigable URL or search query URL.
pub fn normalize_omnibox_input(input: &str, engine: &SearchEngine) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return NEWTAB_URL.to_string();
    }

    let lower = trimmed.to_ascii_lowercase();

    // Brave's own addresses for things that live in the settings page here.
    match lower.trim_end_matches('/') {
        "brave://settings/extensions" => return EXTENSIONS_URL.to_string(),
        "brave://password-manager" | "brave://passwords" => {
            return format!("{SETTINGS_URL}/passwords")
        }
        _ => {}
    }

    // Internal or explicit special schemes pass through as-is.
    if lower.starts_with("brave://")
        || lower.starts_with("chrome-ui://")
        || lower.starts_with("about:")
        || lower.starts_with("file://")
        || lower.starts_with("data:")
    {
        return trimmed.to_string();
    }

    // Explicit http(s) URLs.
    if lower.starts_with("http://") || lower.starts_with("https://") {
        if let Ok(parsed) = Url::parse(trimmed) {
            return parsed.into();
        }
    }

    // If input contains whitespace, it is always a search query.
    if trimmed.chars().any(char::is_whitespace) {
        return build_search_url(trimmed, engine);
    }

    // Localhost / loopback with optional port or path -> default http://
    if lower == "localhost"
        || lower.starts_with("localhost:")
        || lower.starts_with("localhost/")
        || lower.starts_with("127.0.0.1")
        || lower.starts_with("[::1]")
    {
        let candidate = format!("http://{trimmed}");
        if let Ok(parsed) = Url::parse(&candidate) {
            return parsed.into();
        }
    }

    // Bare domain or IPv4 address (e.g. `example.com`, `github.com/rust-lang`, `192.168.1.1:8080`).
    if looks_like_host(trimmed) {
        let candidate = format!("https://{trimmed}");
        if let Ok(mut parsed) = Url::parse(&candidate) {
            if let Some(host) = parsed.host_str() {
                // Routers and other devices at home rarely have a certificate.
                if crate::shields::is_local_or_private_host(host) {
                    let _ = parsed.set_scheme("http");
                }
                return parsed.into();
            }
        }
    }

    build_search_url(trimmed, engine)
}

/// The `http` form of `url` when typing `input` led there without saying which of the two
/// was meant.
pub fn plain_form(input: &str, url: &str) -> Option<String> {
    let input = input.trim();
    let is_guess = !input.contains("://") && looks_like_host(input) && !input.contains(char::is_whitespace);
    url.strip_prefix("https://").filter(|_| is_guess).map(|rest| format!("http://{rest}"))
}

fn looks_like_host(input: &str) -> bool {
    let host_part = input
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    if host_part.is_empty() || host_part.starts_with('.') || host_part.ends_with('.') {
        return false;
    }

    // Strip optional :port for host validation.
    let host_only = match host_part.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => h,
        _ => host_part,
    };

    if !host_only.contains('.') {
        return false;
    }

    let mut labels = host_only.split('.');
    let Some(last) = host_only.rsplit('.').next() else {
        return false;
    };

    // Allow numeric IPv4 or alphabetic TLD of at least 2 chars.
    let is_ipv4 = host_only
        .split('.')
        .all(|part| !part.is_empty() && part.parse::<u8>().is_ok())
        && host_only.split('.').count() == 4;
    let valid_tld = last.len() >= 2 && last.chars().all(|c| c.is_ascii_alphabetic());

    if !is_ipv4 && !valid_tld {
        return false;
    }

    labels.all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_flag_resolves_local_data_dir() {
        let cfg = AppConfig::from_args_iter(["--portable"]);
        assert!(cfg.portable);
        assert!(cfg.data_dir.ends_with("data"));
        assert!(cfg.db_path().ends_with("brave-rust.db"));
        assert!(cfg.webview_data_dir().ends_with("webview2"));
        assert!(cfg.adblock_cache_path().ends_with("adblock.dat"));
    }

    #[test]
    fn default_config_uses_app_dir_name() {
        let cfg = AppConfig::from_args_iter(std::iter::empty::<&str>());
        assert!(!cfg.portable);
        assert!(cfg.data_dir.ends_with(APP_DIR_NAME));
        assert!(cfg.startup_urls.is_empty());
    }

    #[test]
    fn cli_startup_urls_parse_flags_urls_and_local_html_files() {
        let cfg = AppConfig::from_args_iter([
            "--portable",
            "--new-window",
            "--unknown-flag=1",
            "https://example.com",
            "http://localhost:8080/test?q=1",
            "not-a-url-or-file",
        ]);
        assert!(cfg.portable);
        assert_eq!(
            cfg.startup_urls,
            vec![
                "https://example.com/".to_string(),
                "http://localhost:8080/test?q=1".to_string(),
            ]
        );

        let bare = AppConfig::from_args_iter(["https://rust-lang.org/learn"]);
        assert!(!bare.portable);
        assert_eq!(
            bare.startup_urls,
            vec!["https://rust-lang.org/learn".to_string()]
        );

        let tmp_html = std::env::temp_dir().join(format!(
            "brave_rust_cli_test_{}.html",
            std::process::id()
        ));
        std::fs::write(&tmp_html, "<!doctype html><title>Test</title>").unwrap();
        let html_arg = tmp_html.to_string_lossy().into_owned();
        let missing_html = std::env::temp_dir()
            .join(format!("brave_rust_missing_{}.htm", std::process::id()))
            .to_string_lossy()
            .into_owned();

        let local_cfg = AppConfig::from_args_iter([html_arg.as_str(), missing_html.as_str()]);
        assert_eq!(local_cfg.startup_urls.len(), 1);
        assert!(local_cfg.startup_urls[0].starts_with("file:///"));
        assert!(local_cfg.startup_urls[0].ends_with(".html"));

        let _ = std::fs::remove_file(&tmp_html);
    }

    #[test]
    fn normalize_urls_and_searches() {
        let engine = SearchEngine::default();
        assert_eq!(engine, SearchEngine::Google);
        assert_eq!(normalize_omnibox_input("", &engine), NEWTAB_URL);
        assert_eq!(
            normalize_omnibox_input("brave://newtab", &engine),
            "brave://newtab"
        );
        assert_eq!(
            normalize_omnibox_input("https://rust-lang.org", &engine),
            "https://rust-lang.org/"
        );
        assert_eq!(
            normalize_omnibox_input("github.com/brave/adblock-rust", &engine),
            "https://github.com/brave/adblock-rust"
        );
        assert_eq!(
            normalize_omnibox_input("localhost:3000/api", &engine),
            "http://localhost:3000/api"
        );
        assert_eq!(
            normalize_omnibox_input("192.168.1.1/login", &engine),
            "http://192.168.1.1/login"
        );
        for (input, plain) in [
            ("example.org/a b", None),
            ("https://example.org/a", None),
            ("rust book", None),
            (" example.org/a ", Some("http://example.org/a")),
        ] {
            let url = normalize_omnibox_input(input, &engine);
            assert_eq!(plain_form(input, &url).as_deref(), plain, "{input}");
        }
        assert_eq!(
            normalize_omnibox_input("rust webview2 tutorial", &engine),
            "https://www.google.com/search?q=rust+webview2+tutorial"
        );
        assert_eq!(
            normalize_omnibox_input("singleword", &engine),
            "https://www.google.com/search?q=singleword"
        );
    }

    #[test]
    fn search_engine_url_builders() {
        assert_eq!(
            build_search_url("hello world", &SearchEngine::Brave),
            "https://search.brave.com/search?q=hello+world"
        );
        assert_eq!(
            build_search_url("hello world", &SearchEngine::DuckDuckGo),
            "https://duckduckgo.com/?q=hello+world"
        );
        assert_eq!(
            build_search_url("hello world", &SearchEngine::Google),
            "https://www.google.com/search?q=hello+world"
        );
        assert_eq!(
            build_search_url(
                "rust",
                &SearchEngine::Custom("https://kagi.com/search?q={query}".into())
            ),
            "https://kagi.com/search?q=rust"
        );
    }

    #[test]
    fn base64_and_wallpaper_validation_roundtrip() {
        for text in ["a", "ab", "abc", "\u{fb}\u{ff}~~"] {
            let encoded = encode_base64(text.as_bytes());
            assert_eq!(decode_base64_image(&encoded, 99).unwrap(), text.as_bytes());
        }
        // Minimal valid magic headers for PNG, JPEG, WEBP
        // PNG: 89 50 4E 47 0D 0A 1A 0A -> iVBORw0KGgo=
        let png = decode_base64_image("data:image/png;base64,iVBORw0KGgo=", 1024).unwrap();
        assert_eq!(detect_wallpaper_format(&png), Some(("png", "image/png")));

        // JPEG: FF D8 FF E0 00 10 -> /9j/4AAQ
        let jpg = decode_base64_image("/9j/4AAQ", 1024).unwrap();
        assert_eq!(detect_wallpaper_format(&jpg), Some(("jpg", "image/jpeg")));

        // WEBP: "RIFF\0\0\0\0WEBP" -> UklGRgAAAABXRUJQ
        let webp = decode_base64_image("UklGRgAAAABXRUJQ", 1024).unwrap();
        assert_eq!(detect_wallpaper_format(&webp), Some(("webp", "image/webp")));

        // Reject HTML / SVG payloads
        let html = decode_base64_image("PHN2Zz48L3N2Zz4=", 1024).unwrap();
        assert_eq!(detect_wallpaper_format(&html), None);

        // Reject oversized payloads early
        assert!(decode_base64_image("iVBORw0KGgo=", 4).is_err());
        assert!(decode_base64_image("!!!not-base64!!!", 1024).is_err());

        // Safe filename checks
        assert!(is_safe_wallpaper_filename("custom.png"));
        assert!(is_safe_wallpaper_filename("custom.webp"));
        assert!(!is_safe_wallpaper_filename("../custom.png"));
        assert!(!is_safe_wallpaper_filename("sub/custom.png"));
        assert!(!is_safe_wallpaper_filename("evil.svg"));
        assert!(!is_safe_wallpaper_filename(".hidden.png"));

        // Save & reload roundtrip on temp config dir
        let tmp_dir = std::env::temp_dir().join(format!(
            "brave_rust_wallpaper_test_{}",
            std::process::id()
        ));
        let cfg = AppConfig {
            data_dir: tmp_dir.clone(),
            ..AppConfig::from_args_iter(["--portable"])
        };
        assert!(cfg.save_custom_wallpaper("PHN2Zz48L3N2Zz4=").is_err());

        let saved = cfg
            .save_custom_wallpaper("data:image/png;base64,iVBORw0KGgo=")
            .unwrap();
        assert_eq!(saved, "custom.png");
        let (mime, loaded) = cfg.load_custom_wallpaper(&saved).unwrap();
        assert_eq!(mime, "image/png");
        assert_eq!(loaded, png);
        assert!(cfg.load_custom_wallpaper("../custom.png").is_none());

        // Saving a JPEG replaces previous custom.png cleanly
        let saved_jpg = cfg.save_custom_wallpaper("/9j/4AAQ").unwrap();
        assert_eq!(saved_jpg, "custom.jpg");
        assert!(cfg.load_custom_wallpaper("custom.png").is_none());
        assert_eq!(
            cfg.load_custom_wallpaper("custom.jpg").unwrap().0,
            "image/jpeg"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
