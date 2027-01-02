use crate::advice::Advice;
use crate::shields::rules::{Level, RuleChange, SiteRule};
use crate::shields::BlockKind;
use serde::{Deserialize, Serialize};

pub use crate::settings::*;

/// Shared layout constants (logical px). `chrome.css` declares the same values so
/// the page WebView and the browser UI always line up.
pub const TOOLBAR_HEIGHT: u32 = 44;
pub const TOP_TABS_HEIGHT: u32 = 40;
pub const BOOKMARKS_BAR_HEIGHT: u32 = 32;
pub const SIDEBAR_WIDTH: u32 = 224;
pub const SIDEBAR_COLLAPSED_WIDTH: u32 = 48;
pub const SIDE_PANEL_WIDTH: u32 = 340;
/// Frame left around the page in a restored window; doubles as the resize border.
pub const PAGE_INSET: u32 = 6;
pub const NEWTAB_URL: &str = "brave://newtab";
pub const SETTINGS_URL: &str = "brave://settings";
pub const EXTENSIONS_URL: &str = "brave://extensions";
pub const CHROME_UI_ORIGIN: &str = "chrome-ui://app/index.html";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GroupId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabGroup {
    pub id: GroupId,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub collapsed: bool,
}

/// Two tabs shown side by side. `ratio` is the left one's share, in thousandths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Split<T> {
    pub left: T,
    pub right: T,
    pub ratio: u16,
}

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
    pub is_locked: bool,
    pub group: Option<GroupId>,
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryQuery {
    pub text: String,
    /// Not older than this, in seconds since 1970.
    pub since: Option<i64>,
    /// Older than this.
    pub until: Option<i64>,
    /// Time and ID of the last entry that is there already.
    pub before: Option<(i64, i64)>,
    pub limit: usize,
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

/// One tab of a saved session. Private windows are never recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub favicon: Option<String>,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub is_locked: bool,
    #[serde(default)]
    pub group: Option<GroupId>,
}

/// `active` and `splits` refer to tabs by their position.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionWindow {
    pub tabs: Vec<SessionTab>,
    #[serde(default)]
    pub active: usize,
    #[serde(default)]
    pub groups: Vec<TabGroup>,
    #[serde(default)]
    pub splits: Vec<Split<usize>>,
}

/// A session the user saved under a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSession {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub tabs: usize,
    pub windows: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedTabInfo {
    pub index: usize,
    pub title: String,
    pub url: String,
    pub favicon: Option<String>,
}

/// What one tab costs. Tabs of the same site can share a process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabResources {
    pub tab_id: TabId,
    pub memory_mb: f32,
    pub cpu_percent: f32,
    pub shared_with: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessResources {
    pub kind: String,
    pub memory_mb: f32,
    pub cpu_percent: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormerProfile {
    pub name: String,
    /// Its data is part of the browser now.
    pub is_merged: bool,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SitePermission {
    pub origin: String,
    pub kind: String,
    pub allowed: bool,
}

/// A saved login without its password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLogin {
    pub id: i64,
    pub origin: String,
    pub username: String,
    pub has_note: bool,
    /// When the password was last changed, and last filled in by this browser.
    pub updated_at: i64,
    pub used_at: Option<i64>,
}

/// Logins whose password should be changed, by ID.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordCheckup {
    pub weak: Vec<i64>,
    /// Each group has the same password on different websites.
    pub reused: Vec<Vec<i64>>,
    /// Known from a leak. `None` until the user has asked for that check.
    pub leaked: Option<Vec<i64>>,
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
    /// 0 when the server did not say.
    pub total_bytes: u64,
    pub state: DownloadState,
    /// Why it failed, or what to consider before it starts.
    pub note: Option<String>,
    pub category: String,
    pub added_at: i64,
    /// The finished file is still where it was saved.
    pub exists: bool,
    pub bytes_per_second: u64,
    pub seconds_left: Option<u64>,
    /// How many parts are loading at the same time; 0 while the engine does it.
    pub connections: usize,
    pub open_when_done: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    /// Waiting for the user to confirm it.
    Asking,
    /// Waiting for other downloads to finish.
    Queued,
    InProgress,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadAction {
    /// Go ahead with a download that is waiting for confirmation.
    Accept,
    Pause,
    Resume,
    Cancel,
    Retry,
    /// Begin with one that waits, without regard to how many run.
    StartNow,
    Open,
    Show,
    /// Take it off the list; the file stays.
    Remove,
    /// Open the file as soon as it is there, or not.
    OpenWhenDone,
    /// Put the finished file in the recycle bin.
    DeleteFile,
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
    /// Where it came from: `builtin`, `store`, `file` or `folder`.
    pub source: String,
    /// `data:` address of its icon.
    pub icon: Option<String>,
    pub has_popup: bool,
    pub has_options: bool,
    /// What it may do, in plain words.
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Weather {
    pub place: String,
    pub temperature: f32,
    pub feels_like: f32,
    pub code: u16,
    pub is_day: bool,
    pub high: f32,
    pub low: f32,
    /// `(ISO date, code, high, low)` for the days after today.
    pub days: Vec<(String, u16, f32, f32)>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedHost {
    pub host: String,
    pub kind: BlockKind,
    pub count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ShieldStats {
    pub total_blocked: u64,
    pub ads_blocked: u64,
    pub trackers_blocked: u64,
    pub https_upgrades: u64,
}

/// What Shields did on one day, such as 20261230.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayCount {
    pub day: i64,
    pub ads: u64,
    pub trackers: u64,
    pub upgrades: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteTotal {
    pub host: String,
    pub ads: u64,
    pub trackers: u64,
    pub upgrades: u64,
}

/// A host that websites wanted something from and did not get.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedTotal {
    pub host: String,
    pub is_ad: bool,
    pub count: u64,
    /// On so many different websites.
    pub sites: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyReport {
    pub days: Vec<DayCount>,
    pub sites: Vec<SiteTotal>,
    pub blocked: Vec<BlockedTotal>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteReport {
    pub days: Vec<DayCount>,
    pub blocked: Vec<BlockedTotal>,
}

/// Which cookie: there can be several of one name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CookieKey {
    pub name: String,
    pub domain: String,
    pub path: String,
}

/// A cookie without its value, which is nobody's business: it can be the key to an account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cookie {
    #[serde(flatten)]
    pub key: CookieKey,
    /// Seconds since 1970; `None` when it goes with the browser.
    pub expires_at: Option<i64>,
    pub is_secure: bool,
    pub is_http_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CookieSite {
    pub site: String,
    pub count: usize,
    /// So many of them stay when the browser closes.
    pub kept: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidePanelKind {
    #[default]
    None,
    Tabs,
    Bookmarks,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStage {
    #[default]
    Idle,
    Checking,
    /// This is the latest version.
    Current,
    Available,
    Downloading,
    /// In place; it runs from the next start on.
    Ready,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    pub stage: UpdateStage,
    /// The new version, if there is one.
    pub version: Option<String>,
    pub notes: String,
    pub size: u64,
    pub received: u64,
    pub checked_at: i64,
    pub message: String,
}

/// Commands sent from Chrome UI / New Tab Page to Rust via `window.ipc.postMessage(JSON.stringify(cmd))`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
        /// Where it goes in the strip, at the end by default.
        #[serde(default)]
        index: Option<usize>,
    },
    OpenInTab {
        tab_id: TabId,
        url: String,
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
        /// The group it lands in.
        #[serde(default)]
        group: Option<GroupId>,
    },
    MoveTabToNewWindow {
        tab_id: TabId,
    },
    ToggleLockTab {
        tab_id: TabId,
    },
    SleepTab {
        tab_id: TabId,
    },
    CreateGroup {
        tab_ids: Vec<TabId>,
        #[serde(default)]
        name: String,
        color: String,
    },
    UpdateGroup {
        group: TabGroup,
    },
    MoveGroup {
        group_id: GroupId,
        to_index: usize,
    },
    /// `None` takes the tab out of its group.
    SetTabGroup {
        tab_id: TabId,
        #[serde(default)]
        group_id: Option<GroupId>,
    },
    Ungroup {
        group_id: GroupId,
    },
    CloseGroup {
        group_id: GroupId,
    },
    /// Show another tab, or a new one, beside the active one.
    SplitWith {
        #[serde(default)]
        tab_id: Option<TabId>,
    },
    Unsplit,
    SwapSplit,
    SetSplitRatio {
        ratio: u16,
    },
    CloseDuplicateTabs,
    ReopenClosed {
        index: usize,
    },
    /// The tab panel wants its closed tabs and saved sessions.
    ListTabHistory,
    SaveSession {
        name: String,
    },
    OpenSavedSession {
        id: i64,
    },
    DeleteSavedSession {
        id: i64,
    },
    CaptureTab {
        tab_id: TabId,
    },
    ListTabResources,

    DeleteFormerProfiles,
    ListBookmarkSources,
    ImportBookmarks {
        source: String,
    },
    SetGaming {
        on: bool,
    },
    /// Which programs run, to choose a game from.
    ListPrograms,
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
        /// The names of what is open.
        #[serde(default)]
        open: Vec<String>,
    },
    /// A link is dragged over the bar or a page: `over`, `drop` or `away`.
    CarryLink {
        url: String,
        title: String,
        x: f32,
        y: f32,
        phase: String,
    },
    FocusAddress,
    FocusPage,
    ToggleSidePanel {
        panel: SidePanelKind,
    },

    // Brave Shields
    SetSiteShields {
        domain: String,
        #[serde(flatten)]
        change: RuleChange,
    },
    /// What Shields did in the last days, on all websites or on one.
    PrivacyReport {
        days: i64,
    },
    SiteReport {
        host: String,
    },
    ForgetReport {
        host: String,
    },
    /// The cookies of one website, or how many each one has.
    ListCookies {
        site: Option<String>,
    },
    /// One of them, or without `cookie` all that the website has stored.
    DeleteCookies {
        site: String,
        cookie: Option<CookieKey>,
    },
    ListBlocked,
    UpdateFilterLists,

    // Site permissions and security
    AnswerPermission {
        id: u64,
        allow: bool,
        remember: bool,
    },
    ListSitePermissions,
    /// `None` goes back to asking.
    SetSitePermission {
        origin: String,
        kind: String,
        #[serde(default)]
        allowed: Option<bool>,
    },
    /// Delete the active site's cookies and stored data.
    ClearSiteData,
    /// Open an address without encryption after the warning page.
    OpenInsecure {
        url: String,
    },
    /// Restart to apply engine settings, bringing the open tabs back.
    RestartBrowser,
    CheckForUpdates,
    InstallUpdate,
    /// The settings page waits for a key combination, so none may run a command.
    RecordKeys {
        on: bool,
    },

    // New tab page
    FindPlace {
        query: String,
    },
    RefreshWeather,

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
    /// Behind the bookmark `after` in the bar, or to its start.
    MoveBookmark {
        id: i64,
        after: Option<i64>,
    },
    ToggleCurrentBookmark,
    ListBookmarks,

    // History
    ListHistory {
        query: HistoryQuery,
    },
    DeleteVisits {
        ids: Vec<i64>,
    },

    // Settings & Memory Saver
    /// Partial update: only the keys present in `settings` change.
    UpdateSettings {
        settings: serde_json::Value,
    },
    /// Back to the defaults. Bookmarks, history and passwords are not settings.
    ResetSettings,
    /// Let the user choose this browser in the settings of Windows.
    MakeDefaultBrowser,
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
        /// Only what is newer than this many hours.
        #[serde(default)]
        hours: Option<u32>,
    },
    ExitApp,

    // Downloads
    ListDownloads,
    ClearDownloads,
    ControlDownload {
        id: u64,
        action: DownloadAction,
    },
    /// Pause or resume everything that can be.
    ControlAllDownloads {
        action: DownloadAction,
    },
    /// Fetch files by their addresses.
    DownloadAddresses {
        urls: Vec<String>,
    },
    /// Give a finished file another name in its folder.
    RenameDownload {
        id: u64,
        name: String,
    },
    /// Work out the SHA-256 checksum of a finished file.
    HashDownload {
        id: u64,
    },
    OpenDownloadDir,
    PickDownloadDir,

    // Extensions
    ListExtensions,
    LoadUnpackedExtension {
        #[serde(default)]
        path: Option<String>,
    },
    /// Fetch an extension by its web store address or ID.
    InstallExtension {
        source: String,
    },
    InstallExtensionFile,
    /// Look in the Chrome Web Store: for some words, or in a category without them.
    BrowseStore {
        text: String,
        category: String,
    },
    /// The user's answer to the list of permissions.
    AnswerInstall {
        accept: bool,
    },
    UpdateExtensions,
    OpenExtensionPopup {
        id: String,
        /// Right edge and top of the popup, in window CSS px.
        x: f64,
        y: f64,
    },
    CloseExtensionPopup,
    OpenExtensionOptions {
        id: String,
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
        #[serde(default)]
        note: String,
    },
    EditPassword {
        id: i64,
        url: String,
        username: String,
        password: String,
        note: String,
    },
    ExportPasswords,
    CheckPasswords,
    /// Also ask the service that knows leaked passwords.
    CheckLeaks,
    GeneratePassword {
        recipe: crate::passwords::Recipe,
    },
    CopyMadePassword {
        password: String,
    },
    /// Put the password that was suggested into the page's form for a new one.
    UseSuggestedPassword,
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
    /// Icons by host that the UI itself kept before 0.9.
    AdoptIcons {
        icons: std::collections::HashMap<String, String>,
    },
    /// These bookmarks and shortcuts are on screen without an icon.
    FindIcons {
        urls: Vec<String>,
    },
    AnswerSavePassword {
        answer: SaveAnswer,
    },
    AllowPasswordSite {
        origin: String,
    },

    /// Show one of the browser's own pages, in the tab that has it if there is one.
    OpenBuiltin {
        page: String,
        #[serde(default)]
        section: String,
    },
    /// The settings page is on screen and wants its data.
    SettingsReady,

    // Bootstrap / handshake
    UiReady {
        /// The page already holds the state it was served with.
        booted: bool,
    },
    /// The page stands still for `first_look.rs`.
    Posed,
    NtpReady,
    /// The pointer rests on a sleeping tab.
    ReachFor {
        tab_id: TabId,
    },
    /// The user is about to go somewhere: have a page ready. With an address, they are
    /// pressing a link to it.
    WarmUp {
        #[serde(default)]
        url: Option<String>,
    },
}

/// About the engine that shows the pages.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineInfo {
    pub version: String,
    /// In seconds since 1970.
    pub built_at: Option<i64>,
    /// It is months behind, and misses what was repaired since.
    pub is_old: bool,
    /// Windows was told not to bring new versions.
    pub updates_off: bool,
}

/// Events pushed from Rust to Chrome UI / New Tab Page via `window.__BRAVE_EVENT__(event)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
// Built once per window and written out as JSON right away, never kept or moved around.
#[allow(clippy::large_enum_variant)]
pub enum UiEvent {
    /// The picture for the next start is taken.
    PoseOver,
    /// Where the user pressed the mouse before the UI was there.
    EarlyPress {
        x: i32,
        y: i32,
    },
    /// A button of the bar was pressed that opens something of the page below.
    BarPressed {
        name: String,
        /// Where a menu goes.
        x: f32,
        y: f32,
        tab_id: Option<TabId>,
        group_id: Option<GroupId>,
        /// Of an extension.
        id: Option<String>,
    },
    /// The bar was pressed somewhere else while something was open.
    BarTouched,
    /// Where things are in the bar: `[x, y, width, height]` each.
    BarLayout {
        places: std::collections::HashMap<String, [f32; 4]>,
        address: [f32; 4],
        head: f32,
        side: f32,
    },
    /// The icon of a site is there now.
    IconKept {
        host: String,
        icon: String,
    },
    /// All of them, by host.
    SiteIcons {
        icons: std::collections::HashMap<String, String>,
    },
    InitState {
        window_id: WindowId,
        is_private: bool,
        is_maximized: bool,
        tabs: Vec<TabSummary>,
        groups: Vec<TabGroup>,
        splits: Vec<Split<TabId>>,
        active_tab_id: Option<TabId>,
        side_panel: SidePanelKind,
        stats: ShieldStats,
        settings: AppSettings,
        site_icons: std::collections::HashMap<String, String>,
        restart_needed: bool,
        zoom_percent: u16,
        is_fullscreen: bool,
        wallpaper_url: Option<String>,
        is_portable: bool,
        data_dir: String,
        version: String,
        engine: EngineInfo,
        is_current_bookmarked: bool,
        /// `(id, label, default keys)` of every keyboard shortcut.
        shortcuts: Vec<(String, String, Vec<String>)>,
    },
    TabsUpdated {
        tabs: Vec<TabSummary>,
        groups: Vec<TabGroup>,
        splits: Vec<Split<TabId>>,
        active_tab_id: Option<TabId>,
        is_current_bookmarked: bool,
    },
    TabUpdated {
        tab: TabSummary,
        /// Only for the current tab.
        is_current_bookmarked: Option<bool>,
    },
    ShieldsUpdated {
        tab_id: TabId,
        domain: String,
        level: Level,
        default_level: Level,
        rule: SiteRule,
        tab_blocked: u64,
        stats: ShieldStats,
    },
    PrivacyReported {
        days: i64,
        report: PrivacyReport,
        advice: Vec<Advice>,
    },
    SiteReported {
        host: String,
        report: SiteReport,
        level: Level,
        default_level: Level,
        rule: SiteRule,
        last_visit: Option<i64>,
    },
    CookieSites {
        sites: Vec<CookieSite>,
    },
    SiteCookies {
        site: String,
        cookies: Vec<Cookie>,
    },
    Gaming {
        is_on: bool,
        /// Switched on by the user rather than by a game.
        is_asked: bool,
        game: Option<String>,
        /// Its program, which its rule goes by.
        program: Option<String>,
        /// Tabs in the background sleep meanwhile.
        has_room: bool,
        /// Memory given back when it began.
        freed_mb: Option<f32>,
    },
    BookmarkSources {
        sources: Vec<crate::bookmarks::Source>,
    },
    BookmarksImported {
        source: String,
        added: usize,
        /// Were bookmarks here before.
        known: usize,
    },
    BlockedHosts {
        tab_id: TabId,
        hosts: Vec<BlockedHost>,
    },
    FilterLists {
        /// `None` while there are only the rules that come with the program.
        updated_at: Option<i64>,
        is_busy: bool,
        has_failed: bool,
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
        /// What was asked for, so that late answers can be told apart.
        query: HistoryQuery,
        entries: Vec<HistoryEntry>,
    },
    /// Something was added to history or deleted from it.
    HistoryChanged,
    /// `None` when this copy of the browser is not installed.
    DefaultBrowser {
        is_default: Option<bool>,
    },
    SidePanelChanged {
        panel: SidePanelKind,
    },
    SettingsUpdated {
        settings: AppSettings,
        /// Some of them wait for the browser to start again.
        restart_needed: bool,
    },
    TabHistory {
        closed: Vec<ClosedTabInfo>,
        sessions: Vec<SavedSession>,
    },
    TabCaptured {
        tab_id: TabId,
        image: String,
    },
    TabResources {
        tabs: Vec<TabResources>,
        other: Vec<ProcessResources>,
        /// Of the whole computer, by all programs.
        pc_memory_percent: u32,
    },
    Programs {
        programs: Vec<crate::webview::OpenProgram>,
    },
    OpenPerformance,
    /// The shield in the address bar.
    OpenShields,
    FormerProfiles {
        profiles: Vec<FormerProfile>,
    },
    AskPermission {
        id: u64,
        origin: String,
        kind: String,
    },
    /// The page that asked has gone.
    PermissionWithdrawn {
        id: u64,
    },
    SitePermissions {
        entries: Vec<SitePermission>,
    },
    Places {
        query: String,
        places: Vec<WeatherPlace>,
    },
    WeatherUpdated {
        weather: Option<Weather>,
        error: Option<String>,
    },
    AskInstall {
        extension: Box<ExtensionInfo>,
    },
    DownloadHashed {
        id: u64,
        /// `None` when the file cannot be read.
        sha256: Option<String>,
    },
    DownloadFinished {
        id: u64,
        filename: String,
        ok: bool,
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
    /// The answer to `BrowseStore`, with what was asked.
    StoreOffers {
        text: String,
        category: String,
        offers: Vec<crate::store::Offer>,
        error: Option<String>,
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
    FindAgain {
        forward: bool,
    },
    FindResult {
        /// 1-based index of the highlighted match, 0 when there is none.
        active: u32,
        total: u32,
    },
    OpenCommandPalette,
    NtpData {
        frequent: Vec<HistoryEntry>,
        recent: Vec<HistoryEntry>,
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
        note: String,
    },
    PasswordCheckup {
        checkup: PasswordCheckup,
        /// Why the leaks could not be asked for.
        error: Option<String>,
    },
    PasswordGenerated {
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
        /// A new password, if the field is for one.
        suggestion: Option<String>,
    },
    AskSavePassword {
        origin: String,
        username: String,
        update: bool,
    },
    UpdateStatus {
        status: UpdateStatus,
    },
    /// This is the first run of a new version.
    Updated {
        version: String,
    },
    FocusOmnibox,
    /// The user clicked into a page.
    PageFocused,
    /// A page tried to open a window without a click.
    PopupBlocked {
        url: String,
    },
}
