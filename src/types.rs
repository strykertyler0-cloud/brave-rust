use serde::{Deserialize, Serialize};

/// Shared layout constants (logical px). `chrome.css` declares the same values so
/// the page WebView and the browser UI always line up.
pub const TOOLBAR_HEIGHT: u32 = 44;
pub const TOP_TABS_HEIGHT: u32 = 38;
pub const BOOKMARKS_BAR_HEIGHT: u32 = 32;
pub const SIDEBAR_WIDTH: u32 = 224;
pub const SIDEBAR_COLLAPSED_WIDTH: u32 = 48;
pub const SIDE_PANEL_WIDTH: u32 = 340;
/// Frame left around the page in a restored window; doubles as the resize border.
pub const PAGE_INSET: u32 = 6;
pub const NEWTAB_URL: &str = "brave://newtab";
pub const SETTINGS_URL: &str = "brave://settings";
pub const CHROME_UI_ORIGIN: &str = "chrome-ui://app/index.html";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TabSleepState {
    #[default]
    Active,
    Suspended,
    Unloaded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabSummary {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub favicon: Option<String>,
    pub is_active: bool,
    pub is_loading: bool,
    pub is_audible: bool,
    pub is_muted: bool,
    pub is_pinned: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub sleep_state: TabSleepState,
    pub shields_blocked: u64,
    pub shields_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub folder: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub visit_count: i64,
    pub last_visited_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutocompleteSource {
    Bookmark,
    History,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutocompleteSuggestion {
    pub title: String,
    pub url: String,
    pub source: AutocompleteSource,
    pub score: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", content = "url_template", rename_all = "snake_case")]
pub enum SearchEngine {
    Brave,
    DuckDuckGo,
    #[default]
    Google,
    Custom(String),
}

impl SearchEngine {
    pub fn display_name(&self) -> &str {
        match self {
            SearchEngine::Brave => "Brave Search",
            SearchEngine::DuckDuckGo => "DuckDuckGo",
            SearchEngine::Google => "Google",
            SearchEngine::Custom(_) => "Custom",
        }
    }
}

fn default_wallpaper_preset() -> String {
    "dusk".to_string()
}

fn default_wallpaper_dim() -> u8 {
    30
}

fn default_theme() -> String {
    "system".to_string()
}

fn default_accent() -> String {
    "iris".to_string()
}

fn default_tab_layout() -> String {
    "top".to_string()
}

fn default_startup_mode() -> String {
    "newtab".to_string()
}

fn default_zoom_percent() -> u16 {
    100
}

fn default_builtin_extensions() -> Vec<String> {
    vec!["cookie-blocker".to_string()]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub search_engine: SearchEngine,
    pub https_upgrade_enabled: bool,
    pub shields_enabled_default: bool,
    pub memory_saver_enabled: bool,
    pub suspend_after_secs: u64,
    pub unload_after_secs: u64,
    #[serde(alias = "max_live_tabs")]
    pub max_loaded_tabs: usize,
    #[serde(default = "default_wallpaper_preset")]
    pub wallpaper_preset: String,
    #[serde(default)]
    pub custom_wallpaper_file: Option<String>,
    #[serde(default = "default_wallpaper_dim")]
    pub wallpaper_dim: u8,
    /// `system`, `light` or `dark`.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// `iris`, `oxide`, `amber`, `fern`, `tide` or `plum`.
    #[serde(default = "default_accent")]
    pub accent: String,
    /// `vertical` (tabs in a left sidebar) or `top`.
    #[serde(default = "default_tab_layout")]
    pub tab_layout: String,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    /// `newtab`, or `restore` to reopen the previous session on launch.
    #[serde(default = "default_startup_mode")]
    pub startup_mode: String,
    #[serde(default = "default_zoom_percent")]
    pub zoom_percent: u16,
    #[serde(default = "default_builtin_extensions")]
    pub enabled_builtin_extensions: Vec<String>,
    #[serde(default = "default_true")]
    pub offer_to_save_passwords: bool,
    #[serde(default = "default_true")]
    pub show_bookmarks_bar: bool,
    #[serde(default = "default_true")]
    pub fingerprint_protection: bool,
    /// Which release's defaults these settings were last brought up to.
    #[serde(default)]
    pub defaults_version: u8,
}

const DEFAULTS_VERSION: u8 = 4;

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            search_engine: SearchEngine::Google,
            https_upgrade_enabled: true,
            shields_enabled_default: true,
            memory_saver_enabled: true,
            suspend_after_secs: 300,
            unload_after_secs: 3600,
            max_loaded_tabs: 12,
            wallpaper_preset: default_wallpaper_preset(),
            custom_wallpaper_file: None,
            wallpaper_dim: default_wallpaper_dim(),
            theme: default_theme(),
            accent: default_accent(),
            tab_layout: default_tab_layout(),
            sidebar_collapsed: false,
            startup_mode: default_startup_mode(),
            zoom_percent: default_zoom_percent(),
            enabled_builtin_extensions: default_builtin_extensions(),
            offer_to_save_passwords: true,
            show_bookmarks_bar: true,
            fingerprint_protection: true,
            defaults_version: DEFAULTS_VERSION,
        }
    }
}

impl AppSettings {
    /// Clamp numeric/enum fields into valid safe ranges.
    pub fn sanitize(&mut self) {
        self.wallpaper_dim = self.wallpaper_dim.min(80);
        self.zoom_percent = self.zoom_percent.clamp(50, 200);
        self.max_loaded_tabs = self.max_loaded_tabs.clamp(1, 50);
        if self.defaults_version < DEFAULTS_VERSION {
            // 0.4 has a new look and keeps tabs loaded for longer, so that going
            // back to one does not load it again.
            let new = Self::default();
            self.tab_layout = new.tab_layout;
            if self.accent == "oxide" {
                self.accent = new.accent;
            }
            self.suspend_after_secs = new.suspend_after_secs;
            self.unload_after_secs = new.unload_after_secs;
            self.max_loaded_tabs = new.max_loaded_tabs;
            if matches!(self.wallpaper_preset.as_str(), "none" | "aurora" | "minimal") {
                self.wallpaper_preset = new.wallpaper_preset;
            }
            self.defaults_version = DEFAULTS_VERSION;
        }
        // Presets were renamed in 0.3; map the old names so upgrades keep their look.
        let renamed = match self.wallpaper_preset.as_str() {
            "aurora" | "minimal" => Some("none"),
            "sunset" => Some("dusk"),
            "midnight" => Some("tide"),
            "emerald" => Some("moss"),
            "sakura" => Some("clay"),
            _ => None,
        };
        if let Some(name) = renamed {
            self.wallpaper_preset = name.to_string();
        }
        if !matches!(
            self.wallpaper_preset.as_str(),
            "none" | "dusk" | "tide" | "moss" | "clay" | "custom"
        ) {
            self.wallpaper_preset = default_wallpaper_preset();
        }
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            self.theme = default_theme();
        }
        if !matches!(
            self.accent.as_str(),
            "iris" | "oxide" | "amber" | "fern" | "tide" | "plum"
        ) {
            self.accent = default_accent();
        }
        if !matches!(self.tab_layout.as_str(), "vertical" | "top") {
            self.tab_layout = default_tab_layout();
        }
        if !matches!(self.startup_mode.as_str(), "newtab" | "restore") {
            self.startup_mode = default_startup_mode();
        }
    }

    pub fn uses_vertical_tabs(&self) -> bool {
        self.tab_layout == "vertical"
    }

    /// Overlay a partial JSON object on these settings. Unknown keys are ignored;
    /// a patch with a wrongly typed value is rejected as a whole.
    pub fn merged_with(&self, patch: &serde_json::Value) -> Option<Self> {
        let mut base = serde_json::to_value(self).ok()?;
        let target = base.as_object_mut()?;
        for (key, value) in patch.as_object()? {
            target.insert(key.clone(), value.clone());
        }
        let mut merged: Self = serde_json::from_value(base).ok()?;
        merged.sanitize();
        Some(merged)
    }
}

/// One tab of a saved session. Private windows are never recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub favicon: Option<String>,
    #[serde(default)]
    pub is_pinned: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionWindow {
    pub tabs: Vec<SessionTab>,
    #[serde(default)]
    pub active: usize,
}

/// A saved login without its password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLogin {
    pub id: i64,
    pub origin: String,
    pub username: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveAnswer {
    Save,
    Never,
    NotNow,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FieldRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Rectangle in physical px, relative to the browser window, that the browser UI
/// wants to show above the page (menus, suggestions, find bar).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[serde(default)]
    pub r: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadItem {
    pub id: u64,
    pub filename: String,
    pub url: String,
    pub save_path: String,
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    pub is_builtin: bool,
    pub path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct MemoryInfo {
    pub total_working_set_mb: f32,
    pub total_private_mb: f32,
    pub process_count: u32,
    pub active_tabs: u32,
    pub suspended_tabs: u32,
    pub unloaded_tabs: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ShieldStats {
    pub total_blocked: u64,
    pub ads_blocked: u64,
    pub trackers_blocked: u64,
    pub https_upgrades: u64,
}

impl ShieldStats {
    /// Conservative Brave-style estimate: ~40 KB saved per blocked ad/tracker request.
    pub fn estimated_bandwidth_saved_bytes(&self) -> u64 {
        self.total_blocked.saturating_mul(40 * 1024)
    }

    /// Conservative Brave-style estimate: ~50 ms saved per blocked ad/tracker request.
    pub fn estimated_time_saved_ms(&self) -> u64 {
        self.total_blocked.saturating_mul(50)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidePanelKind {
    #[default]
    None,
    Bookmarks,
    History,
    Downloads,
}

/// Commands sent from Chrome UI / New Tab Page to Rust via `window.ipc.postMessage(JSON.stringify(cmd))`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum IpcCommand {
    // Window controls
    StartWindowDrag,
    StartWindowResize {
        edge: String,
    },
    MinimizeWindow,
    ToggleMaximizeWindow,
    CloseWindow,
    NewWindow,
    NewPrivateWindow,

    // Tab management
    NewTab {
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        background: bool,
    },
    CloseTab {
        tab_id: TabId,
    },
    SelectTab {
        tab_id: TabId,
    },
    TogglePinTab {
        tab_id: TabId,
    },
    ToggleMuteTab {
        tab_id: TabId,
    },
    DuplicateTab {
        tab_id: TabId,
    },
    MoveTab {
        tab_id: TabId,
        to_index: usize,
    },
    CloseOtherTabs {
        tab_id: TabId,
    },
    CloseTabsAfter {
        tab_id: TabId,
    },
    ReopenClosedTab,
    RestoreSession,

    // Navigation
    Navigate {
        input: String,
    },
    GoBack,
    GoForward,
    Reload,
    StopLoading,

    // Omnibox & layout
    AutocompleteQuery {
        query: String,
    },
    SetOverlay {
        rects: Vec<OverlayRect>,
    },
    FocusPage,
    ToggleSidePanel {
        panel: SidePanelKind,
    },

    // Brave Shields
    ToggleSiteShields {
        domain: String,
        enabled: bool,
    },

    // Bookmarks
    AddBookmark {
        title: String,
        url: String,
        #[serde(default)]
        folder: Option<String>,
    },
    RemoveBookmark {
        id: i64,
    },
    ToggleCurrentBookmark,
    ListBookmarks,

    // History
    ListHistory {
        #[serde(default)]
        query: Option<String>,
        #[serde(default)]
        limit: Option<usize>,
    },
    DeleteHistoryEntry {
        id: i64,
    },
    ClearHistory,

    // Settings & Memory Saver
    /// Partial update: only the keys present in `settings` change.
    UpdateSettings {
        settings: serde_json::Value,
    },
    SleepInactiveTabs,

    // Wallpapers & Appearance
    SetWallpaperPreset {
        preset: String,
    },
    UploadCustomWallpaper {
        filename: String,
        data_base64: String,
    },
    ResetWallpaper,

    // Everyday browser controls
    SetZoom {
        delta: i16,
    },
    ToggleFullscreen,
    PrintPage,
    FindInPage {
        query: String,
        forward: bool,
    },
    StopFindInPage,
    OpenDevTools,
    DeleteBrowsingData {
        clear_history: bool,
        clear_cache: bool,
        clear_cookies: bool,
    },
    ExitApp,

    // Downloads
    ListDownloads,
    ClearDownloads,
    OpenDownloadFolder {
        path: String,
    },

    // Extensions
    ListExtensions,
    LoadUnpackedExtension {
        #[serde(default)]
        path: Option<String>,
    },
    ToggleExtension {
        id: String,
        enabled: bool,
    },
    RemoveExtension {
        id: String,
    },

    // Passwords
    ListPasswords,
    ImportPasswords,
    /// Delete the unencrypted file the last import was read from.
    DeleteImportFile,
    AddPassword {
        url: String,
        username: String,
        password: String,
    },
    DeletePassword {
        id: i64,
    },
    DeleteAllPasswords,
    RevealPassword {
        id: i64,
    },
    CopyPassword {
        id: i64,
    },
    FillPassword {
        id: i64,
    },
    ListPageLogins,
    AnswerSavePassword {
        answer: SaveAnswer,
    },
    AllowPasswordSite {
        origin: String,
    },

    /// Show the settings page at a section, reusing an open settings tab.
    OpenSettings {
        #[serde(default)]
        section: String,
    },
    /// The settings page is on screen and wants its data.
    SettingsReady,

    // Bootstrap / handshake
    UiReady,
    NtpReady,
}

/// Events pushed from Rust to Chrome UI / New Tab Page via `window.__BRAVE_EVENT__(event)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum UiEvent {
    InitState {
        window_id: WindowId,
        is_private: bool,
        is_maximized: bool,
        tabs: Vec<TabSummary>,
        active_tab_id: Option<TabId>,
        side_panel: SidePanelKind,
        stats: ShieldStats,
        settings: AppSettings,
        is_portable: bool,
        data_dir: String,
        version: String,
        is_current_bookmarked: bool,
    },
    TabsUpdated {
        tabs: Vec<TabSummary>,
        active_tab_id: Option<TabId>,
        is_current_bookmarked: bool,
    },
    TabUpdated {
        tab: TabSummary,
    },
    ShieldsUpdated {
        tab_id: TabId,
        domain: String,
        site_enabled: bool,
        tab_blocked: u64,
        stats: ShieldStats,
    },
    StatsUpdated {
        stats: ShieldStats,
    },
    AutocompleteResults {
        query: String,
        suggestions: Vec<AutocompleteSuggestion>,
    },
    BookmarksList {
        bookmarks: Vec<Bookmark>,
        is_current_bookmarked: bool,
    },
    HistoryList {
        entries: Vec<HistoryEntry>,
    },
    SidePanelChanged {
        panel: SidePanelKind,
    },
    SettingsUpdated {
        settings: AppSettings,
    },
    WindowStateChanged {
        is_maximized: bool,
    },
    MemoryUpdated {
        memory: MemoryInfo,
    },
    ZoomChanged {
        zoom_percent: u16,
    },
    FullscreenChanged {
        is_fullscreen: bool,
    },
    DownloadsList {
        downloads: Vec<DownloadItem>,
    },
    ExtensionsList {
        extensions: Vec<ExtensionInfo>,
        webview_extensions_supported: bool,
        error: Option<String>,
    },
    WallpaperUpdated {
        preset: String,
        custom_url: Option<String>,
        dim: u8,
    },
    OpenFindBar,
    FindResult {
        /// 1-based index of the highlighted match, 0 when there is none.
        active: u32,
        total: u32,
    },
    OpenCommandPalette,
    NtpData {
        frequent: Vec<HistoryEntry>,
        /// Tabs that can be brought back from the previous run.
        restorable_tabs: usize,
    },
    Toast {
        message: String,
    },
    BrowsingDataCleared {
        message: String,
    },
    PasswordsList {
        logins: Vec<SavedLogin>,
        never: Vec<String>,
    },
    PasswordsImported {
        added: usize,
        updated: usize,
        unchanged: usize,
        skipped: usize,
        file: String,
    },
    PasswordRevealed {
        id: i64,
        password: String,
    },
    /// Saved logins that fit the active page.
    PageLogins {
        tab_id: TabId,
        logins: Vec<SavedLogin>,
    },
    /// The user is in a login field of the page; `field` is in page CSS px.
    LoginField {
        tab_id: TabId,
        field: Option<FieldRect>,
        logins: Vec<SavedLogin>,
    },
    AskSavePassword {
        origin: String,
        username: String,
        update: bool,
    },
    FocusOmnibox,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_patch_changes_only_named_keys_and_sanitizes() {
        let base = AppSettings::default();
        let patch =
            serde_json::json!({"theme": "dark", "accent": "neon", "sidebar_collapsed": true});
        let merged = base.merged_with(&patch).unwrap();
        assert_eq!(merged.theme, "dark");
        assert_eq!(merged.accent, "iris", "unknown accents fall back");
        assert!(merged.sidebar_collapsed);
        assert_eq!(merged.max_loaded_tabs, base.max_loaded_tabs);

        assert!(base
            .merged_with(&serde_json::json!({"zoom_percent": "big"}))
            .is_none());
        assert!(base.merged_with(&serde_json::json!([1])).is_none());
    }

    #[test]
    fn renamed_wallpapers_map_to_new_presets() {
        for (old, new) in [
            ("aurora", "none"),
            ("minimal", "none"),
            ("sunset", "dusk"),
            ("midnight", "tide"),
            ("emerald", "moss"),
            ("sakura", "clay"),
            ("custom", "custom"),
            ("bogus", "dusk"),
        ] {
            let mut s = AppSettings {
                wallpaper_preset: old.to_string(),
                ..AppSettings::default()
            };
            s.sanitize();
            assert_eq!(s.wallpaper_preset, new, "{old}");
        }
    }
}
