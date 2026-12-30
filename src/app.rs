//! Multi-window `tao` event loop, tab manager (the New Tab Page needs no WebView
//! of its own), IPC router, Brave Shields integration (batched stats & coalesced
//! IPC), sessions, themes, custom wallpaper serving, real WebView2 + built-in
//! extensions, downloads, process-tree RAM telemetry, and Memory Saver.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tao::dpi::LogicalSize;
use tao::event::{ElementState, Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::keyboard::{KeyCode, ModifiersState};
use tao::window::{Fullscreen, Icon, ResizeDirection, Theme, Window, WindowBuilder};
use wry::{PageLoadEvent, Rect};

use crate::config::{self, AppConfig};
use crate::memory_saver::{MemorySaver, SleepAction, TabActivity};
use crate::shields::{self, BlockKind, ShieldsEngine};
use crate::storage::Storage;
use crate::types::{
    AppSettings, DownloadItem, ExtensionInfo, IpcCommand, MemoryInfo, OverlayRect, SessionTab,
    SessionWindow, ShieldStats, SidePanelKind, TabId, TabSleepState, TabSummary, UiEvent, WindowId,
    NEWTAB_URL, PAGE_INSET, SETTINGS_URL, SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, SIDE_PANEL_WIDTH,
    BOOKMARKS_BAR_HEIGHT, TOOLBAR_HEIGHT, TOP_TABS_HEIGHT,
};
use crate::ui;
use crate::webview::{
    self, Appearance, BrowserShortcut, ChildWebView, ContentCallbacks, PageTheme, WallpaperLoader,
    WebViewExtension, WebViewProfilePool, ZOrder,
};

mod logins;

const MEMORY_SAVER_TICK_INTERVAL: Duration = Duration::from_secs(15);
/// Long enough for the page that used the spare to get going first.
const SPARE_REFILL_DELAY: Duration = Duration::from_millis(1500);
const FIRST_SPARE_DELAY: Duration = Duration::from_millis(400);
const STATS_FLUSH_COALESCE_INTERVAL: Duration = Duration::from_millis(150);
const DEFAULT_WINDOW_WIDTH: f64 = 1280.0;
const DEFAULT_WINDOW_HEIGHT: f64 = 820.0;
const MIN_WINDOW_WIDTH: f64 = 640.0;
const MIN_WINDOW_HEIGHT: f64 = 420.0;
const PAGE_CORNER_RADIUS: f64 = 8.0;
const MAX_OVERLAYS: usize = 8;
const MAX_CLOSED_TABS: usize = 25;
const FREQUENT_PAGES: usize = 6;
const MAX_DOWNLOADS_HISTORY: usize = 50;
const INSTANCE_LOCK_FILE: &str = "instance.lock";
const INSTANCE_IPC_TIMEOUT: Duration = Duration::from_millis(500);
const INSTANCE_IPC_MAX_BYTES: u64 = 64 * 1024;

/// Internal events routed through `tao::event_loop::EventLoopProxy<AppEvent>`.
pub enum AppEvent {
    PrepareSpare {
        window_id: WindowId,
    },
    LoginHint {
        window_id: WindowId,
        tab_id: TabId,
        page: String,
        hint: webview::LoginHint,
    },
    UserVerified {
        window_id: WindowId,
        action: logins::SecretAction,
        ok: bool,
    },
    Notice {
        window_id: WindowId,
        message: String,
    },
    IpcCommand {
        window_id: WindowId,
        raw: String,
    },
    TabTitleChanged {
        window_id: WindowId,
        tab_id: TabId,
        title: String,
    },
    TabPageLoad {
        window_id: WindowId,
        tab_id: TabId,
        event: PageLoadEvent,
        url: String,
    },
    TabSourceChanged {
        window_id: WindowId,
        tab_id: TabId,
        url: String,
    },
    TabHistoryChanged {
        window_id: WindowId,
        tab_id: TabId,
        can_go_back: bool,
        can_go_forward: bool,
    },
    TabAudioChanged {
        window_id: WindowId,
        tab_id: TabId,
        is_audible: bool,
    },
    FaviconChanged {
        window_id: WindowId,
        tab_id: TabId,
        favicon: Option<String>,
    },
    ZoomFactorChanged {
        window_id: WindowId,
        tab_id: TabId,
        zoom_percent: u16,
    },
    DownloadUpdated {
        item: DownloadItem,
    },
    ExtensionsFetched {
        window_id: Option<WindowId>,
        result: Result<Vec<WebViewExtension>, String>,
        notice: Option<String>,
    },
    ExtensionLoaded {
        window_id: WindowId,
        folder_path: String,
        result: Result<WebViewExtension, String>,
    },
    BrowsingDataCleared {
        window_id: WindowId,
        message: String,
    },
    ShieldBlocked {
        window_id: WindowId,
        tab_id: TabId,
        kind: BlockKind,
    },
    HttpsUpgrade {
        window_id: WindowId,
        tab_id: TabId,
        upgraded_url: String,
    },
    OpenUrlInNewTab {
        window_id: WindowId,
        url: String,
        background: bool,
    },
    PageFullscreen {
        window_id: WindowId,
        tab_id: TabId,
        on: bool,
    },
    FindResult {
        window_id: WindowId,
        tab_id: TabId,
        total: u32,
        active: u32,
    },
    OpenExternalUrl(String),
    Shortcut {
        window_id: WindowId,
        shortcut: BrowserShortcut,
    },
    FlushShieldsStats,
    MemorySaverTick,
}

struct TabState {
    id: TabId,
    title: String,
    url: String,
    favicon: Option<String>,
    is_loading: bool,
    is_audible: bool,
    is_muted: bool,
    is_pinned: bool,
    can_go_back: bool,
    can_go_forward: bool,
    sleep_state: TabSleepState,
    last_active: Instant,
    shields_blocked: u64,
    /// `None` for Zero-WebView `brave://newtab` tabs AND for `Unloaded` tabs.
    webview: Option<ChildWebView>,
}

impl TabState {
    fn to_summary(&self, is_active: bool, shields: &ShieldsEngine) -> TabSummary {
        let shields_enabled = if webview::is_internal_or_chrome_url(&self.url) {
            shields.default_enabled()
        } else {
            shields.is_shields_enabled_for(&self.url)
        };

        TabSummary {
            id: self.id,
            title: self.title.clone(),
            url: self.url.clone(),
            favicon: self.favicon.clone(),
            is_active,
            is_loading: self.is_loading,
            is_audible: self.is_audible,
            is_muted: self.is_muted,
            is_pinned: self.is_pinned,
            can_go_back: self.can_go_back,
            can_go_forward: self.can_go_forward,
            sleep_state: self.sleep_state,
            shields_blocked: self.shields_blocked,
            shields_enabled,
        }
    }

    /// Adopt a freshly created WebView, carrying over per-tab state it must honour.
    fn attach_webview(&mut self, webview: ChildWebView) {
        if self.is_muted {
            webview.set_muted(true);
        }
        self.webview = Some(webview);
        self.sleep_state = TabSleepState::Active;
    }

    /// What a session stores for this tab, or `None` for pages not worth restoring.
    fn to_session(&self) -> Option<SessionTab> {
        if webview::is_internal_or_chrome_url(&self.url) {
            return None;
        }
        Some(SessionTab {
            url: self.url.clone(),
            title: self.title.clone(),
            // Inline icons can be large; they come back with the page anyway.
            favicon: self.favicon.clone().filter(|f| !f.starts_with("data:")),
            is_pinned: self.is_pinned,
        })
    }
}

/// The settings that decide where the page sits in the window.
#[derive(Clone, Copy)]
struct LayoutPrefs {
    bookmarks_bar: bool,
    vertical_tabs: bool,
    sidebar_collapsed: bool,
}

struct ClosedTab {
    tab: SessionTab,
    index: usize,
}

/// The tab a page view reports to; a spare page gets its tab when it is used.
type TabSlot = Rc<Cell<TabId>>;

struct SparePage {
    webview: ChildWebView,
    tab: TabSlot,
}

struct BrowserWindow {
    tao_id: tao::window::WindowId,
    window: Window,
    is_private: bool,
    chrome: ChildWebView,
    tabs: Vec<TabState>,
    spare: Option<SparePage>,
    active_tab: Option<TabId>,
    side_panel: SidePanelKind,
    overlays: Vec<OverlayRect>,
    closed_tabs: Vec<ClosedTab>,
    last_maximized: bool,
    /// Fullscreen requested by the user (F11).
    is_fullscreen: bool,
    /// Fullscreen requested by the active page, for example by a video player.
    page_fullscreen: bool,
    is_focused: bool,
    modifiers: ModifiersState,
}

impl BrowserWindow {
    fn logical_size(&self) -> Option<(f64, f64)> {
        let phys = self.window.inner_size();
        if phys.width == 0 || phys.height == 0 {
            return None;
        }
        let scale = self.window.scale_factor().max(0.5);
        let logical: LogicalSize<f64> = phys.to_logical(scale);
        Some((logical.width, logical.height))
    }

    fn chrome_rect(&self) -> Option<Rect> {
        let (w, h) = self.logical_size()?;
        Some(webview::make_logical_rect(0.0, 0.0, w, h))
    }

    fn covers_screen(&self) -> bool {
        self.is_fullscreen || self.page_fullscreen
    }

    fn content_bounds(&self, prefs: LayoutPrefs) -> Option<(f64, f64, f64, f64)> {
        let (w, h) = self.logical_size()?;
        if self.covers_screen() {
            return Some((0.0, 0.0, w, h));
        }
        Some(compute_content_bounds(
            w,
            h,
            prefs,
            self.side_panel != SidePanelKind::None,
            self.window.is_maximized(),
        ))
    }

    fn sync_layout(&self, prefs: LayoutPrefs) {
        let Some(chrome_rect) = self.chrome_rect() else {
            return;
        };
        let _ = self.chrome.set_bounds(chrome_rect);
        self.chrome.set_z_order(ZOrder::Bottom);

        let Some((x, y, w, h)) = self.content_bounds(prefs) else {
            return;
        };
        if let Some(wv) = self.active_tab_ref().and_then(|t| t.webview.as_ref()) {
            let _ = wv.set_bounds(webview::make_logical_rect(x, y, w, h));
            self.shape_page(wv, (x, y, w, h));
            wv.set_z_order(ZOrder::Top);
        }
    }

    /// Re-cut the active page after only the overlays changed.
    fn sync_overlays(&self, prefs: LayoutPrefs) {
        if let (Some(bounds), Some(wv)) = (
            self.content_bounds(prefs),
            self.active_tab_ref().and_then(|t| t.webview.as_ref()),
        ) {
            self.shape_page(wv, bounds);
        }
    }

    fn shape_page(&self, wv: &ChildWebView, (x, y, w, h): (f64, f64, f64, f64)) {
        let scale = self.window.scale_factor().max(0.5);
        let px = |v: f64| (v * scale).round() as i32;
        let radius = if self.covers_screen() || self.window.is_maximized() {
            0
        } else {
            px(PAGE_CORNER_RADIUS)
        };
        let holes: Vec<OverlayRect> = self
            .overlays
            .iter()
            .map(|o| OverlayRect {
                x: o.x - px(x),
                y: o.y - px(y),
                ..*o
            })
            .collect();
        wv.set_shape(px(w), px(h), radius, &holes);
    }

    /// Give the page or, when there is none, the browser UI keyboard focus.
    fn focus_content(&self) {
        match self.active_tab_ref().and_then(|t| t.webview.as_ref()) {
            Some(wv) => {
                let _ = wv.focus();
            }
            None => {
                let _ = self.chrome.focus();
            }
        }
    }

    fn active_webview(&self) -> Option<&ChildWebView> {
        self.active_tab_ref()?.webview.as_ref()
    }

    /// Index at which the first unpinned tab sits.
    fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|t| t.is_pinned).count()
    }

    /// Move a tab to `to_index`, keeping pinned tabs together at the front.
    fn move_tab(&mut self, tab_id: TabId, to_index: usize) {
        let Some(from) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let tab = self.tabs.remove(from);
        let pinned = self.pinned_count();
        let (lo, hi) = if tab.is_pinned {
            (0, pinned)
        } else {
            (pinned, self.tabs.len())
        };
        self.tabs.insert(to_index.clamp(lo, hi), tab);
    }

    fn active_tab_ref(&self) -> Option<&TabState> {
        let active_id = self.active_tab?;
        self.tabs.iter().find(|t| t.id == active_id)
    }

    fn tab_mut(&mut self, tab_id: TabId) -> Option<&mut TabState> {
        self.tabs.iter_mut().find(|t| t.id == tab_id)
    }

    fn emit_chrome(&self, event: &UiEvent) {
        if let Ok(script) = ui::ui_event_script(event) {
            let _ = self.chrome.evaluate_script(&script);
        }
    }

    fn summaries(&self, shields: &ShieldsEngine) -> Vec<TabSummary> {
        self.tabs
            .iter()
            .map(|t| t.to_summary(self.active_tab == Some(t.id), shields))
            .collect()
    }
}

#[derive(Default)]
struct PendingStatsBatch {
    db_ads: u64,
    db_trackers: u64,
    db_https_upgrades: u64,
    dirty_tabs: HashSet<(WindowId, TabId)>,
    ntp_stats_dirty: bool,
    downloads_dirty: bool,
    flush_scheduled: bool,
}

impl PendingStatsBatch {
    fn has_db_deltas(&self) -> bool {
        (self.db_ads | self.db_trackers | self.db_https_upgrades) != 0
    }

    fn is_dirty(&self) -> bool {
        self.has_db_deltas()
            || !self.dirty_tabs.is_empty()
            || self.ntp_stats_dirty
            || self.downloads_dirty
    }
}

/// UI updates collected during one pass of the event loop. A page load raises
/// half a dozen events; the browser UI hears about them once.
#[derive(Default)]
struct PendingUi {
    /// Windows whose whole tab list changed.
    tab_lists: HashSet<WindowId>,
    single_tabs: HashSet<(WindowId, TabId)>,
    shields: HashSet<(WindowId, TabId)>,
}

struct BrowserApp {
    config: AppConfig,
    storage: Storage,
    shields: ShieldsEngine,
    memory_saver: MemorySaver,
    settings: AppSettings,
    https_upgrade_enabled: Arc<AtomicBool>,
    stats: ShieldStats,
    pending_ui: RefCell<PendingUi>,
    /// Open tabs changed since the session was last written.
    session_dirty: Cell<bool>,
    /// Windows of the previous run, until restored or cleared.
    previous_session: Vec<SessionWindow>,
    /// Processes are currently running in Windows' efficiency mode.
    eco_mode: bool,
    shared_wallpaper_file: Arc<RwLock<Option<String>>>,
    wallpaper_version: u64,
    pending_stats: PendingStatsBatch,
    flush_notify_tx: mpsc::Sender<()>,
    window_icon: Option<Icon>,
    pool: WebViewProfilePool,
    proxy: EventLoopProxy<AppEvent>,
    windows: HashMap<WindowId, BrowserWindow>,
    tao_to_win: HashMap<tao::window::WindowId, WindowId>,
    downloads: Vec<DownloadItem>,
    unpacked_ext_paths: HashMap<String, String>,
    startup_extensions_restored: bool,
    logins: logins::LoginState,
    /// New for every run, so sites cannot link one session to the next.
    fingerprint_salt: u64,
    instance_guard: Option<SingleInstanceGuard>,
    next_window_id: u64,
    next_tab_id: u64,
}

impl BrowserApp {
    fn new(
        config: AppConfig,
        proxy: EventLoopProxy<AppEvent>,
        flush_notify_tx: mpsc::Sender<()>,
    ) -> Result<Self, String> {
        config
            .ensure_dirs()
            .map_err(|e| format!("failed to initialize data directory: {e}"))?;

        let storage = Storage::open(&config.db_path())
            .map_err(|e| format!("failed to open SQLite database: {e}"))?;

        let mut settings = storage.get_settings().unwrap_or_default();
        settings.sanitize();
        let stats = storage.get_stats().unwrap_or_default();
        let disabled_domains = storage.list_disabled_shield_domains().unwrap_or_default();

        let previous_session = storage.get_session().unwrap_or_default();

        let shields = ShieldsEngine::load_in_background(config.adblock_cache_path());
        shields.set_default_enabled(settings.shields_enabled_default);
        shields.set_exceptions(disabled_domains);

        let memory_saver = MemorySaver::from_settings(&settings);
        let https_upgrade_enabled = Arc::new(AtomicBool::new(settings.https_upgrade_enabled));
        let shared_wallpaper_file = Arc::new(RwLock::new(settings.custom_wallpaper_file.clone()));
        let mut pool = WebViewProfilePool::new(config.webview_data_dir());
        pool.set_theme(PageTheme::from_setting(&settings.theme));

        let (icon_rgba, icon_w, icon_h) = config::app_icon_rgba();
        let window_icon = Icon::from_rgba(icon_rgba, icon_w, icon_h).ok();

        Ok(Self {
            config,
            storage,
            shields,
            memory_saver,
            settings,
            https_upgrade_enabled,
            stats,
            pending_ui: RefCell::default(),
            session_dirty: Cell::new(false),
            previous_session,
            eco_mode: false,
            shared_wallpaper_file,
            wallpaper_version: 1,
            pending_stats: PendingStatsBatch::default(),
            flush_notify_tx,
            window_icon,
            pool,
            proxy,
            windows: HashMap::new(),
            tao_to_win: HashMap::new(),
            downloads: Vec::new(),
            unpacked_ext_paths: HashMap::new(),
            startup_extensions_restored: false,
            logins: logins::LoginState::default(),
            fingerprint_salt: RandomState::new().build_hasher().finish(),
            instance_guard: None,
            next_window_id: 1,
            next_tab_id: 1,
        })
    }

    fn make_wallpaper_loader(&self) -> WallpaperLoader {
        let cfg = self.config.clone();
        let file_ref = Arc::clone(&self.shared_wallpaper_file);
        Arc::new(move || {
            let filename = file_ref.read().ok()?.clone()?;
            cfg.load_custom_wallpaper(&filename)
        })
    }

    fn custom_wallpaper_url(&self) -> Option<String> {
        self.settings
            .custom_wallpaper_file
            .as_ref()
            .filter(|f| !f.trim().is_empty())
            .map(|_| format!("/wallpaper?v={}", self.wallpaper_version))
    }

    fn alloc_window_id(&mut self) -> WindowId {
        let id = WindowId(self.next_window_id);
        self.next_window_id += 1;
        id
    }

    fn alloc_tab_id(&mut self) -> TabId {
        let id = TabId(self.next_tab_id);
        self.next_tab_id += 1;
        id
    }

    fn layout_prefs(&self) -> LayoutPrefs {
        LayoutPrefs {
            bookmarks_bar: self.settings.show_bookmarks_bar,
            vertical_tabs: self.settings.uses_vertical_tabs(),
            sidebar_collapsed: self.settings.sidebar_collapsed,
        }
    }

    fn is_private(&self, window_id: WindowId) -> bool {
        self.windows.get(&window_id).is_some_and(|w| w.is_private)
    }

    /// Persist settings unless the change came from a private window.
    fn save_settings_from(&self, window_id: WindowId) {
        if !self.is_private(window_id) {
            let _ = self.storage.save_settings(&self.settings);
        }
    }

    fn native_theme(&self, is_private: bool) -> Option<Theme> {
        match self.settings.theme.as_str() {
            _ if is_private => Some(Theme::Dark),
            "light" => Some(Theme::Light),
            "dark" => Some(Theme::Dark),
            _ => None,
        }
    }

    fn appearance_of(&self, window: &Window, is_private: bool) -> Appearance {
        let dark = match self.settings.theme.as_str() {
            "light" => false,
            "dark" => true,
            _ => window.theme() == Theme::Dark,
        };
        Appearance {
            dark: dark || is_private,
            is_private,
        }
    }

    /// Bring native windows and every open page in line with the chosen theme.
    fn apply_theme(&mut self) {
        let theme = PageTheme::from_setting(&self.settings.theme);
        self.pool.set_theme(theme);
        for win in self.windows.values() {
            win.window.set_theme(self.native_theme(win.is_private));
            let look = self.appearance_of(&win.window, win.is_private);
            webview::apply_window_appearance(&win.window, look);
            win.chrome.set_theme(theme, win.is_private, look.frame_rgba());
            for tab in &win.tabs {
                if let Some(wv) = &tab.webview {
                    wv.set_theme(theme, win.is_private, webview::PAGE_WHITE);
                }
            }
        }
    }

    fn is_url_bookmarked(&self, url: &str) -> bool {
        if webview::is_internal_or_chrome_url(url) {
            return false;
        }
        self.storage.is_bookmarked(url).unwrap_or(false)
    }

    fn schedule_stats_flush(&mut self) {
        if !self.pending_stats.flush_scheduled {
            self.pending_stats.flush_scheduled = true;
            let _ = self.flush_notify_tx.send(());
        }
    }

    fn flush_pending_stats(&mut self) {
        self.pending_stats.flush_scheduled = false;
        if !self.pending_stats.is_dirty() {
            return;
        }

        if self.pending_stats.has_db_deltas() {
            let ads = std::mem::take(&mut self.pending_stats.db_ads);
            let trackers = std::mem::take(&mut self.pending_stats.db_trackers);
            let https = std::mem::take(&mut self.pending_stats.db_https_upgrades);
            let _ = self.storage.increment_stats(ads, trackers, https);
        }

        let dirty_tabs: Vec<(WindowId, TabId)> = self.pending_stats.dirty_tabs.drain().collect();
        for (win_id, tab_id) in dirty_tabs {
            self.push_shields_update_for_tab(win_id, tab_id);
        }

        if self.pending_stats.ntp_stats_dirty {
            self.pending_stats.ntp_stats_dirty = false;
            let event = UiEvent::StatsUpdated { stats: self.stats };
            for win in self.windows.values() {
                win.emit_chrome(&event);
            }
        }

        if std::mem::take(&mut self.pending_stats.downloads_dirty) {
            self.broadcast_downloads_list();
        }
    }

    fn create_window(
        &mut self,
        target: &EventLoopWindowTarget<AppEvent>,
        is_private: bool,
        initial_url: Option<String>,
    ) -> Result<WindowId, String> {
        let window_id = self.alloc_window_id();
        let title = if is_private {
            "Brave Rust — Private"
        } else {
            "Brave Rust"
        };

        let mut builder = WindowBuilder::new()
            .with_title(title)
            .with_decorations(false)
            .with_theme(self.native_theme(is_private))
            .with_resizable(true)
            .with_inner_size(LogicalSize::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT))
            .with_min_inner_size(LogicalSize::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT));
        if let Some(icon) = self.window_icon.clone() {
            builder = builder.with_window_icon(Some(icon));
        }

        let window = builder
            .build(target)
            .map_err(|e| format!("failed to build window: {e}"))?;

        let appearance = self.appearance_of(&window, is_private);
        webview::apply_window_polish(&window, appearance);

        let tao_id = window.id();
        let scale = window.scale_factor().max(0.5);
        let logical: LogicalSize<f64> = window.inner_size().to_logical(scale);
        let chrome_rect = webview::make_logical_rect(0.0, 0.0, logical.width, logical.height);

        let wallpaper_loader = self.make_wallpaper_loader();
        let proxy_ipc = self.proxy.clone();
        let proxy_key = self.proxy.clone();
        let chrome = ChildWebView::create_chrome(
            &window,
            &mut self.pool,
            appearance,
            chrome_rect,
            ui::render_chrome_page(&self.settings, is_private),
            wallpaper_loader,
            move |raw| {
                let _ = proxy_ipc.send_event(AppEvent::IpcCommand { window_id, raw });
            },
            move |shortcut| {
                let _ = proxy_key.send_event(AppEvent::Shortcut {
                    window_id,
                    shortcut,
                });
            },
        )
        .map_err(|e| format!("failed to build Chrome WebView: {e}"))?;

        let is_maximized = window.is_maximized();
        let browser_win = BrowserWindow {
            tao_id,
            window,
            is_private,
            chrome,
            tabs: Vec::new(),
            active_tab: None,
            spare: None,
            side_panel: SidePanelKind::None,
            overlays: Vec::new(),
            closed_tabs: Vec::new(),
            last_maximized: is_maximized,
            is_fullscreen: false,
            page_fullscreen: false,
            is_focused: true,
            modifiers: ModifiersState::empty(),
        };

        self.tao_to_win.insert(tao_id, window_id);
        self.windows.insert(window_id, browser_win);

        // Restore persisted unpacked Chromium extensions into the Normal profile once on startup.
        if !is_private && !self.startup_extensions_restored {
            self.startup_extensions_restored = true;
            self.restore_persisted_extensions(window_id);
        }

        let start_url = initial_url.unwrap_or_else(|| NEWTAB_URL.to_string());
        self.open_tab(window_id, Some(start_url), true);

        Ok(window_id)
    }

    fn restore_persisted_extensions(&mut self, window_id: WindowId) {
        let saved = self.storage.list_unpacked_extensions().unwrap_or_default();
        if saved.is_empty() {
            return;
        }
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        if !win.chrome.supports_browser_extensions() {
            return;
        }

        for (folder_path, _enabled) in saved {
            if !std::path::Path::new(&folder_path).is_dir() {
                continue;
            }
            let proxy = self.proxy.clone();
            let path_clone = folder_path.clone();
            win.chrome.add_browser_extension(&folder_path, move |res| {
                let _ = proxy.send_event(AppEvent::ExtensionLoaded {
                    window_id,
                    folder_path: path_clone,
                    result: res,
                });
            });
        }
    }

    fn build_content_webview(
        &mut self,
        window_id: WindowId,
        tab_id: TabId,
        logical_url: &str,
        visible: bool,
    ) -> Option<ChildWebView> {
        let prefs = self.layout_prefs();
        let zoom_percent = self.settings.zoom_percent;
        let spare = self.windows.get_mut(&window_id)?.spare.take();
        let win = self.windows.get(&window_id)?;
        let (x, y, w, h) = win.content_bounds(prefs).unwrap_or_else(|| {
            compute_content_bounds(
                DEFAULT_WINDOW_WIDTH,
                DEFAULT_WINDOW_HEIGHT,
                prefs,
                false,
                false,
            )
        });
        let bounds = webview::make_logical_rect(x, y, w, h);
        let appearance = self.appearance_of(&win.window, win.is_private);

        if let Some(spare) = spare {
            spare.tab.set(tab_id);
            let wv = spare.webview;
            self.adopt_page(&wv, appearance);
            let _ = wv.set_bounds(bounds);
            wv.set_zoom(zoom_percent);
            wv.set_memory_usage_low(!visible);
            if wv.load_url(logical_url).is_ok() {
                let _ = wv.set_visible(visible);
                self.schedule_spare(window_id, SPARE_REFILL_DELAY);
                return Some(wv);
            }
        }
        self.schedule_spare(window_id, SPARE_REFILL_DELAY);

        let callbacks = self.make_content_callbacks(window_id, Rc::new(Cell::new(tab_id)));
        let start_script = self.start_script(appearance.is_private);
        let shields = self.shields.clone();
        let https_flag = self.https_upgrade_enabled.clone();

        let win_ref = self.windows.get(&window_id)?;
        match ChildWebView::create_content(
            &win_ref.window,
            &mut self.pool,
            appearance,
            logical_url,
            bounds,
            visible,
            zoom_percent,
            shields,
            https_flag,
            callbacks,
            &start_script,
        ) {
            Ok(wv) => Some(wv),
            Err(err) => {
                eprintln!("[shell] failed to create content webview for tab {tab_id:?}: {err}");
                None
            }
        }
    }

    fn adopt_page(&self, webview: &ChildWebView, appearance: Appearance) {
        webview.set_theme(
            PageTheme::from_setting(&self.settings.theme),
            appearance.is_private,
            appearance.page_rgba(),
        );
    }

    fn start_script(&self, is_private: bool) -> String {
        let salt = if is_private {
            !self.fingerprint_salt
        } else {
            self.fingerprint_salt
        };
        shields::fingerprint::script(&self.shields, self.settings.fingerprint_protection, salt)
    }

    /// Bring every page view in line with the Shields switches; loads use it next.
    fn apply_start_scripts(&self) {
        for win in self.windows.values() {
            let script = self.start_script(win.is_private);
            let spare = win.spare.iter().map(|s| &s.webview);
            for page in win.tabs.iter().filter_map(|t| t.webview.as_ref()).chain(spare) {
                page.set_start_script(&script);
            }
        }
    }

    /// Get a page ready ahead of time, once the window has had a moment to settle.
    fn schedule_spare(&self, window_id: WindowId, delay: Duration) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let _ = proxy.send_event(AppEvent::PrepareSpare { window_id });
        });
    }

    /// Creating a page view and starting its process takes far longer than
    /// navigating one, so each window keeps an empty one for its next tab.
    fn prepare_spare(&mut self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        if win.spare.is_some() || win.window.is_minimized() {
            return;
        }
        let Some((x, y, w, h)) = win.content_bounds(self.layout_prefs()) else {
            return;
        };
        let appearance = self.appearance_of(&win.window, win.is_private);
        let tab: TabSlot = Rc::new(Cell::new(TabId(0)));
        let callbacks = self.make_content_callbacks(window_id, Rc::clone(&tab));
        let start_script = self.start_script(appearance.is_private);
        let created = ChildWebView::create_content(
            &self.windows[&window_id].window,
            &mut self.pool,
            appearance,
            "",
            webview::make_logical_rect(x, y, w, h),
            false,
            self.settings.zoom_percent,
            self.shields.clone(),
            self.https_upgrade_enabled.clone(),
            callbacks,
            &start_script,
        );
        if let (Ok(webview), Some(win)) = (created, self.windows.get_mut(&window_id)) {
            win.spare = Some(SparePage { webview, tab });
        }
    }

    fn make_content_callbacks(&self, window_id: WindowId, tab: TabSlot) -> ContentCallbacks {
        let p_login = (self.proxy.clone(), Rc::clone(&tab));
        let p_find = (self.proxy.clone(), Rc::clone(&tab));
        let p_full = (self.proxy.clone(), Rc::clone(&tab));
        let p_title = (self.proxy.clone(), Rc::clone(&tab));
        let p_load = (self.proxy.clone(), Rc::clone(&tab));
        let p_src = (self.proxy.clone(), Rc::clone(&tab));
        let p_hist = (self.proxy.clone(), Rc::clone(&tab));
        let p_aud = (self.proxy.clone(), Rc::clone(&tab));
        let p_fav = (self.proxy.clone(), Rc::clone(&tab));
        let p_zoom = (self.proxy.clone(), Rc::clone(&tab));
        let p_dl = (self.proxy.clone(), Rc::clone(&tab));
        let p_blk = (self.proxy.clone(), Rc::clone(&tab));
        let p_https = (self.proxy.clone(), Rc::clone(&tab));
        let p_new = (self.proxy.clone(), Rc::clone(&tab));
        let p_key = (self.proxy.clone(), Rc::clone(&tab));

        ContentCallbacks {
            on_find_result: Rc::new(move |total, active| {
                let _ = p_find.0.send_event(AppEvent::FindResult {
                    window_id,
                    tab_id: p_find.1.get(),
                    total,
                    active,
                });
            }),
            on_page_fullscreen: Box::new(move |on| {
                let _ = p_full.0.send_event(AppEvent::PageFullscreen {
                    window_id,
                    tab_id: p_full.1.get(),
                    on,
                });
            }),
            on_title_changed: Box::new(move |title| {
                let _ = p_title.0.send_event(AppEvent::TabTitleChanged {
                    window_id,
                    tab_id: p_title.1.get(),
                    title,
                });
            }),
            on_page_load: Box::new(move |event, url| {
                let _ = p_load.0.send_event(AppEvent::TabPageLoad {
                    window_id,
                    tab_id: p_load.1.get(),
                    event,
                    url,
                });
            }),
            on_source_changed: Box::new(move |url| {
                let _ = p_src.0.send_event(AppEvent::TabSourceChanged {
                    window_id,
                    tab_id: p_src.1.get(),
                    url,
                });
            }),
            on_history_changed: Box::new(move |can_go_back, can_go_forward| {
                let _ = p_hist.0.send_event(AppEvent::TabHistoryChanged {
                    window_id,
                    tab_id: p_hist.1.get(),
                    can_go_back,
                    can_go_forward,
                });
            }),
            on_audio_changed: Box::new(move |is_audible| {
                let _ = p_aud.0.send_event(AppEvent::TabAudioChanged {
                    window_id,
                    tab_id: p_aud.1.get(),
                    is_audible,
                });
            }),
            on_favicon_changed: Box::new(move |favicon| {
                let _ = p_fav.0.send_event(AppEvent::FaviconChanged {
                    window_id,
                    tab_id: p_fav.1.get(),
                    favicon,
                });
            }),
            on_zoom_changed: Box::new(move |zoom_percent| {
                let _ = p_zoom.0.send_event(AppEvent::ZoomFactorChanged {
                    window_id,
                    tab_id: p_zoom.1.get(),
                    zoom_percent,
                });
            }),
            on_download_update: Box::new(move |item| {
                let _ = p_dl.0.send_event(AppEvent::DownloadUpdated { item });
            }),
            on_shield_blocked: Box::new(move |kind| {
                let _ = p_blk.0.send_event(AppEvent::ShieldBlocked {
                    window_id,
                    tab_id: p_blk.1.get(),
                    kind,
                });
            }),
            on_https_upgrade: Box::new(move |upgraded_url| {
                let _ = p_https.0.send_event(AppEvent::HttpsUpgrade {
                    window_id,
                    tab_id: p_https.1.get(),
                    upgraded_url,
                });
            }),
            on_new_tab_requested: Box::new(move |url, background| {
                let _ = p_new.0.send_event(AppEvent::OpenUrlInNewTab {
                    window_id,
                    url,
                    background,
                });
            }),
            on_login_hint: Box::new(move |page, hint| {
                let _ = p_login.0.send_event(AppEvent::LoginHint {
                    window_id,
                    tab_id: p_login.1.get(),
                    page,
                    hint,
                });
            }),
            on_shortcut: Box::new(move |shortcut| {
                let _ = p_key.0.send_event(AppEvent::Shortcut {
                    window_id,
                    shortcut,
                });
            }),
        }
    }

    fn sync_all_window_layouts(&self) {
        let prefs = self.layout_prefs();
        for win in self.windows.values() {
            win.sync_layout(prefs);
        }
    }

    fn apply_builtin_extensions_to_tab(&self, tab: &TabState) {
        if webview::is_internal_or_chrome_url(&tab.url) {
            return;
        }
        if let Some(wv) = &tab.webview {
            let script = webview::builtin_extensions_sync_script(
                &self.settings.enabled_builtin_extensions,
                &tab.url,
            );
            let _ = wv.evaluate_script(&script);
        }
    }

    fn apply_builtin_extensions_to_all_tabs(&self) {
        for win in self.windows.values() {
            for tab in &win.tabs {
                self.apply_builtin_extensions_to_tab(tab);
            }
        }
    }

    fn open_tab(&mut self, window_id: WindowId, url: Option<String>, activate: bool) -> Option<TabId> {
        self.open_tab_at(window_id, url, activate, usize::MAX)
    }

    /// Open a link next to the page it came from.
    fn open_link(&mut self, window_id: WindowId, url: String, activate: bool) {
        let index = self
            .windows
            .get(&window_id)
            .and_then(|w| w.tabs.iter().position(|t| Some(t.id) == w.active_tab))
            .map_or(usize::MAX, |i| i + 1);
        self.open_tab_at(window_id, Some(url), activate, index);
    }

    fn open_tab_at(
        &mut self,
        window_id: WindowId,
        url: Option<String>,
        activate: bool,
        index: usize,
    ) -> Option<TabId> {
        if activate {
            self.leave_page_fullscreen(window_id);
        }

        let logical_url = match url {
            Some(raw) if !raw.trim().is_empty() => {
                config::normalize_omnibox_input(&raw, &self.settings.search_engine)
            }
            _ => NEWTAB_URL.to_string(),
        };

        let builtin = webview::builtin_page_title(&logical_url);
        let is_ntp = builtin.is_some();
        let default_title = match builtin {
            Some(title) => title.to_string(),
            None => config::extract_domain(&logical_url).unwrap_or_else(|| logical_url.clone()),
        };

        let tab_id = self.alloc_tab_id();

        if activate {
            if let Some(win) = self.windows.get_mut(&window_id) {
                if let Some(prev_id) = win.active_tab {
                    if let Some(prev) = win.tab_mut(prev_id) {
                        prev.last_active = Instant::now();
                        if let Some(wv) = &prev.webview {
                            let _ = wv.set_visible(false);
                            if !prev.is_audible && !wv.is_playing_audio() {
                                wv.set_memory_usage_low(true);
                            }
                        }
                    }
                }
            }
        }

        let webview = if is_ntp {
            None
        } else {
            self.build_content_webview(window_id, tab_id, &logical_url, activate)
        };

        let tab = TabState {
            id: tab_id,
            title: default_title,
            url: logical_url,
            favicon: None,
            is_loading: !is_ntp,
            is_audible: false,
            is_muted: false,
            is_pinned: false,
            can_go_back: false,
            can_go_forward: false,
            sleep_state: TabSleepState::Active,
            last_active: Instant::now(),
            shields_blocked: 0,
            webview,
        };

        let prefs = self.layout_prefs();
        if let Some(win) = self.windows.get_mut(&window_id) {
            let at = index.clamp(win.pinned_count(), win.tabs.len());
            win.tabs.insert(at, tab);
            if activate || win.active_tab.is_none() {
                win.active_tab = Some(tab_id);
                win.overlays.clear();
            }
            win.sync_layout(prefs);
            if is_ntp && activate {
                let _ = win.chrome.focus();
            }
        }

        if !is_ntp {
            self.run_memory_saver_tick_inner(false);
        }

        self.push_tabs_updated(window_id);
        self.push_active_shields_update(window_id);
        Some(tab_id)
    }

    /// Add a tab that loads only once it is selected.
    fn add_sleeping_tab(&mut self, window_id: WindowId, saved: SessionTab, index: usize) -> TabId {
        let tab_id = self.alloc_tab_id();
        if let Some(win) = self.windows.get_mut(&window_id) {
            let pinned = win.pinned_count();
            let at = if saved.is_pinned {
                index.min(pinned)
            } else {
                index.clamp(pinned, win.tabs.len())
            };
            win.tabs.insert(
                at,
                TabState {
                    id: tab_id,
                    title: saved.title,
                    url: saved.url,
                    favicon: saved.favicon.filter(|f| is_valid_favicon_url(f)),
                    is_loading: false,
                    is_audible: false,
                    is_muted: false,
                    is_pinned: saved.is_pinned,
                    can_go_back: false,
                    can_go_forward: false,
                    sleep_state: TabSleepState::Unloaded,
                    last_active: Instant::now(),
                    shields_blocked: 0,
                    webview: None,
                },
            );
        }
        self.push_tabs_updated(window_id);
        tab_id
    }

    /// Fill `window_id` with a saved window's tabs, replacing a blank New Tab Page.
    fn restore_into(&mut self, window_id: WindowId, saved: SessionWindow) {
        let blank = self.windows.get(&window_id).and_then(|w| {
            let tab = w.active_tab_ref()?;
            webview::is_newtab_url(&tab.url).then_some(tab.id)
        });
        let ids: Vec<TabId> = saved
            .tabs
            .into_iter()
            .filter(|t| !webview::is_internal_or_chrome_url(&t.url))
            .map(|t| self.add_sleeping_tab(window_id, t, usize::MAX))
            .collect();
        let Some(&target) = ids.get(saved.active.min(ids.len().saturating_sub(1))) else {
            return;
        };
        self.select_tab(window_id, target);
        if let (Some(blank), Some(win)) = (blank, self.windows.get_mut(&window_id)) {
            win.tabs.retain(|t| t.id != blank);
        }
        self.push_tabs_updated(window_id);
    }

    fn restore_previous_session(
        &mut self,
        window_id: WindowId,
        target: &EventLoopWindowTarget<AppEvent>,
    ) {
        if self.is_private(window_id) {
            return;
        }
        let mut saved = std::mem::take(&mut self.previous_session).into_iter();
        if let Some(first) = saved.next() {
            self.restore_into(window_id, first);
        }
        for window in saved {
            if let Ok(id) = self.create_window(target, false, None) {
                self.restore_into(id, window);
            }
        }
        self.push_ntp_data(window_id);
    }

    /// Remember the open tabs of all normal windows. A run in which nothing was
    /// opened keeps the previous record.
    fn save_session(&self) {
        self.session_dirty.set(false);
        let mut ids: Vec<_> = self.windows.keys().copied().collect();
        ids.sort_unstable_by_key(|id| id.0);
        let windows: Vec<SessionWindow> = ids
            .iter()
            .filter_map(|id| self.windows.get(id))
            .filter(|w| !w.is_private)
            .filter_map(|w| {
                let tabs: Vec<_> = w
                    .tabs
                    .iter()
                    .filter_map(|t| t.to_session().map(|s| (t.id, s)))
                    .collect();
                let active = tabs
                    .iter()
                    .position(|(id, _)| Some(*id) == w.active_tab)
                    .unwrap_or(0);
                let tabs: Vec<_> = tabs.into_iter().map(|(_, s)| s).collect();
                (!tabs.is_empty()).then_some(SessionWindow { tabs, active })
            })
            .collect();
        if !windows.is_empty() {
            let _ = self.storage.save_session(&windows);
        }
    }

    /// Drop everything that could bring visited pages back.
    fn forget_sessions(&mut self) {
        self.previous_session.clear();
        for win in self.windows.values_mut() {
            win.closed_tabs.clear();
        }
        let _ = self.storage.clear_session();
        let ids: Vec<_> = self.windows.keys().copied().collect();
        for id in ids {
            self.push_ntp_data(id);
        }
    }

    fn reopen_closed_tab(&mut self, window_id: WindowId) {
        let Some(closed) = self
            .windows
            .get_mut(&window_id)
            .and_then(|w| w.closed_tabs.pop())
        else {
            return;
        };
        let id = self.add_sleeping_tab(window_id, closed.tab, closed.index);
        self.select_tab(window_id, id);
    }

    fn duplicate_tab(&mut self, window_id: WindowId, tab_id: TabId) {
        let source = self.windows.get(&window_id).and_then(|w| {
            let index = w.tabs.iter().position(|t| t.id == tab_id)?;
            Some((index, w.tabs[index].url.clone()))
        });
        if let Some((index, url)) = source {
            self.open_tab_at(window_id, Some(url), true, index + 1);
        }
    }

    /// Close every unpinned tab for which `matches(index, id)` holds, ending on `keep`.
    fn close_tabs_where(
        &mut self,
        window_id: WindowId,
        keep: TabId,
        control_flow: &mut ControlFlow,
        matches: impl Fn(usize, TabId) -> bool,
    ) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        if !win.tabs.iter().any(|t| t.id == keep) {
            return;
        }
        let doomed: Vec<TabId> = win
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| t.id != keep && !t.is_pinned && matches(*i, t.id))
            .map(|(_, t)| t.id)
            .collect();
        if win.active_tab.is_some_and(|id| doomed.contains(&id)) {
            self.select_tab(window_id, keep);
        }
        for id in doomed {
            self.close_tab(window_id, id, control_flow);
        }
    }

    fn toggle_mute(&mut self, window_id: WindowId, tab_id: TabId) {
        if let Some(tab) = self
            .windows
            .get_mut(&window_id)
            .and_then(|w| w.tab_mut(tab_id))
        {
            tab.is_muted = !tab.is_muted;
            if let Some(wv) = &tab.webview {
                wv.set_muted(tab.is_muted);
            }
        }
        self.push_single_tab_updated(window_id, tab_id);
    }

    fn select_tab(&mut self, window_id: WindowId, tab_id: TabId) {
        self.leave_page_fullscreen(window_id);
        self.flush_pending_stats();

        let Some((prev_id, is_ntp, needs_recreate, recreate_url, was_suspended)) =
            self.windows.get(&window_id).and_then(|win| {
                let target = win.tabs.iter().find(|t| t.id == tab_id)?;
                let ntp = webview::is_builtin_page(&target.url);
                Some((
                    win.active_tab,
                    ntp,
                    !ntp && (target.webview.is_none() || target.sleep_state == TabSleepState::Unloaded),
                    target.url.clone(),
                    target.sleep_state == TabSleepState::Suspended,
                ))
            })
        else {
            return;
        };

        let prefs = self.layout_prefs();
        let zoom_percent = self.settings.zoom_percent;

        if prev_id == Some(tab_id) && !needs_recreate && !was_suspended {
            if let Some(win) = self.windows.get(&window_id) {
                win.sync_layout(prefs);
                if is_ntp {
                    let _ = win.chrome.focus();
                } else if let Some(active) = win.active_tab_ref() {
                    if let Some(wv) = &active.webview {
                        wv.set_memory_usage_low(false);
                        wv.set_zoom(zoom_percent);
                        let _ = wv.set_visible(true);
                        let _ = wv.focus();
                    }
                }
            }
            return;
        }

        if let Some(old_id) = prev_id {
            if old_id != tab_id {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(old) = win.tab_mut(old_id) {
                        old.last_active = Instant::now();
                        if let Some(wv) = &old.webview {
                            wv.stop_find();
                            let _ = wv.set_visible(false);
                            if !old.is_audible && !wv.is_playing_audio() {
                                wv.set_memory_usage_low(true);
                            }
                        }
                    }
                }
            }
        }

        let recreated_wv = if needs_recreate {
            self.build_content_webview(window_id, tab_id, &recreate_url, true)
        } else {
            None
        };

        if let Some(win) = self.windows.get_mut(&window_id) {
            win.active_tab = Some(tab_id);
            win.overlays.clear();

            if let Some(tab) = win.tab_mut(tab_id) {
                tab.last_active = Instant::now();
                if is_ntp {
                    drop(tab.webview.take());
                    tab.sleep_state = TabSleepState::Active;
                } else if let Some(wv) = recreated_wv {
                    tab.attach_webview(wv);
                    tab.is_loading = true;
                    tab.shields_blocked = 0;
                } else if was_suspended {
                    if let Some(wv) = &tab.webview {
                        wv.resume();
                        wv.set_zoom(zoom_percent);
                    }
                    tab.sleep_state = TabSleepState::Active;
                } else if let Some(wv) = &tab.webview {
                    wv.set_memory_usage_low(false);
                    wv.set_zoom(zoom_percent);
                    let _ = wv.set_visible(true);
                }
            }

            win.sync_layout(prefs);
            win.focus_content();
        }

        if needs_recreate {
            self.run_memory_saver_tick_inner(false);
        }

        self.push_tabs_updated(window_id);
        self.push_active_shields_update(window_id);
    }

    fn close_tab(
        &mut self,
        window_id: WindowId,
        tab_id: TabId,
        control_flow: &mut ControlFlow,
    ) {
        self.flush_pending_stats();

        let next_active = {
            let Some(win) = self.windows.get_mut(&window_id) else {
                return;
            };
            let Some(idx) = win.tabs.iter().position(|t| t.id == tab_id) else {
                return;
            };
            let was_active = win.active_tab == Some(tab_id);
            let removed = win.tabs.remove(idx);
            if let Some(tab) = removed.to_session() {
                win.closed_tabs.push(ClosedTab { tab, index: idx });
                if win.closed_tabs.len() > MAX_CLOSED_TABS {
                    win.closed_tabs.remove(0);
                }
            }
            drop(removed);

            if win.tabs.is_empty() {
                win.active_tab = None;
                None
            } else if was_active {
                let next_idx = idx.min(win.tabs.len() - 1);
                Some(win.tabs[next_idx].id)
            } else {
                win.active_tab
            }
        };

        let is_empty = self
            .windows
            .get(&window_id)
            .map(|w| w.tabs.is_empty())
            .unwrap_or(true);

        if is_empty {
            self.close_window(window_id, control_flow);
            return;
        }

        if let Some(next_id) = next_active {
            let currently_active = self.windows.get(&window_id).and_then(|w| w.active_tab);
            if currently_active != Some(next_id) {
                self.select_tab(window_id, next_id);
                return;
            }
        }

        self.push_tabs_updated(window_id);
        self.push_active_shields_update(window_id);
    }

    fn cleanup_instance_lock(&mut self) {
        self.instance_guard.take();
    }

    fn preferred_external_window(&self) -> Option<WindowId> {
        self.windows
            .iter()
            .find(|(_, w)| !w.is_private && w.is_focused)
            .or_else(|| self.windows.iter().find(|(_, w)| !w.is_private))
            .or_else(|| self.windows.iter().next())
            .map(|(&id, _)| id)
    }

    fn close_window(&mut self, window_id: WindowId, control_flow: &mut ControlFlow) {
        self.flush_pending_stats();

        // The last normal window is the session to come back to; any other window
        // that closes simply leaves it.
        let normal_windows = self.windows.values().filter(|w| !w.is_private).count();
        if normal_windows == 1 && !self.is_private(window_id) {
            self.save_session();
        } else {
            self.session_dirty.set(true);
        }

        if let Some(win) = self.windows.remove(&window_id) {
            self.tao_to_win.remove(&win.tao_id);
            drop(win);
        }
        if self.windows.is_empty() {
            self.cleanup_instance_lock();
            *control_flow = ControlFlow::Exit;
        }
    }

    fn cycle_tab(&mut self, window_id: WindowId, delta: isize) {
        let next_id = self.windows.get(&window_id).and_then(|win| {
            let len = win.tabs.len();
            if len <= 1 {
                return None;
            }
            let cur = win
                .active_tab
                .and_then(|id| win.tabs.iter().position(|t| t.id == id))
                .unwrap_or(0);
            let next = (cur as isize + delta).rem_euclid(len as isize) as usize;
            Some(win.tabs[next].id)
        });

        if let Some(tab_id) = next_id {
            self.select_tab(window_id, tab_id);
        }
    }

    fn navigate_active_tab(&mut self, window_id: WindowId, raw_input: &str) {
        self.flush_pending_stats();

        let Some(active_id) = self.windows.get(&window_id).and_then(|w| w.active_tab) else {
            self.open_tab(window_id, Some(raw_input.to_string()), true);
            return;
        };

        let mut target_url =
            config::normalize_omnibox_input(raw_input, &self.settings.search_engine);

        if !webview::is_internal_or_chrome_url(&target_url)
            && self.https_upgrade_enabled.load(Ordering::Relaxed)
            && self.shields.is_shields_enabled_for(&target_url)
        {
            if let Some(upgraded) = shields::maybe_upgrade_https(&target_url, true) {
                target_url = upgraded;
                self.buffer_https_upgrade(window_id, active_id);
            }
        }

        let prefs = self.layout_prefs();
        self.leave_page_fullscreen(window_id);

        if let Some(title) = webview::builtin_page_title(&target_url) {
            if let Some(win) = self.windows.get_mut(&window_id) {
                win.overlays.clear();
                if let Some(tab) = win.tab_mut(active_id) {
                    drop(tab.webview.take());
                    tab.url = target_url;
                    tab.title = title.to_string();
                    tab.favicon = None;
                    tab.shields_blocked = 0;
                    tab.is_loading = false;
                    tab.is_audible = false;
                    tab.can_go_back = false;
                    tab.can_go_forward = false;
                    tab.sleep_state = TabSleepState::Active;
                    tab.last_active = Instant::now();
                }
                win.sync_layout(prefs);
                let _ = win.chrome.focus();
            }
            self.push_tabs_updated(window_id);
            self.push_active_shields_update(window_id);
            return;
        }

        let needs_create = self
            .windows
            .get(&window_id)
            .and_then(|w| w.active_tab_ref())
            .map(|t| t.webview.is_none())
            .unwrap_or(false);

        let created = if needs_create {
            self.build_content_webview(window_id, active_id, &target_url, true)
        } else {
            None
        };

        if let Some(win) = self.windows.get_mut(&window_id) {
            win.overlays.clear();
            if let Some(tab) = win.tab_mut(active_id) {
                if config::extract_domain(&tab.url) != config::extract_domain(&target_url) {
                    tab.favicon = None;
                }
                tab.url = target_url.clone();
                tab.shields_blocked = 0;
                tab.is_loading = true;
                tab.sleep_state = TabSleepState::Active;
                tab.last_active = Instant::now();

                if let Some(wv) = created {
                    tab.attach_webview(wv);
                } else if let Some(wv) = &tab.webview {
                    wv.set_memory_usage_low(false);
                    let _ = wv.load_url(&target_url);
                }
            }
            win.sync_layout(prefs);
            win.focus_content();
        }

        if needs_create {
            self.run_memory_saver_tick_inner(false);
        }

        self.push_tabs_updated(window_id);
        self.push_active_shields_update(window_id);
    }

    fn set_zoom_delta(&mut self, window_id: WindowId, delta: i16) {
        let next = if delta == 0 {
            100u16
        } else {
            (self.settings.zoom_percent as i32 + delta as i32).clamp(50, 200) as u16
        };
        if next == self.settings.zoom_percent && delta != 0 {
            return;
        }
        self.apply_zoom_percent(window_id, next, true);
    }

    fn apply_zoom_percent(&mut self, window_id: WindowId, zoom_percent: u16, force_apply: bool) {
        let clamped = zoom_percent.clamp(50, 200);
        if !force_apply && clamped == self.settings.zoom_percent {
            return;
        }
        self.settings.zoom_percent = clamped;

        let is_private = self
            .windows
            .get(&window_id)
            .map(|w| w.is_private)
            .unwrap_or(false);
        if !is_private {
            let _ = self.storage.save_settings(&self.settings);
        }

        for win in self.windows.values() {
            for tab in &win.tabs {
                if let Some(wv) = &tab.webview {
                    wv.set_zoom(clamped);
                }
            }
            win.emit_chrome(&UiEvent::ZoomChanged {
                zoom_percent: clamped,
            });
        }
    }

    fn toggle_fullscreen(&mut self, window_id: WindowId) {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        if win.page_fullscreen {
            // The page follows up with its own "left fullscreen" event.
            win.is_fullscreen = false;
            if let Some(wv) = win.active_webview() {
                let _ = wv.evaluate_script("document.exitFullscreen && document.exitFullscreen();");
            }
            return;
        }
        win.is_fullscreen = !win.is_fullscreen;
        self.apply_fullscreen(window_id);
    }

    /// A page can only stay fullscreen while it is the one being shown.
    fn leave_page_fullscreen(&mut self, window_id: WindowId) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            if win.page_fullscreen {
                win.page_fullscreen = false;
                self.apply_fullscreen(window_id);
            }
        }
    }

    fn apply_fullscreen(&mut self, window_id: WindowId) {
        let prefs = self.layout_prefs();
        if let Some(win) = self.windows.get_mut(&window_id) {
            let on = win.covers_screen();
            if on != win.window.fullscreen().is_some() {
                win.window
                    .set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
            }
            webview::update_window_corners(&win.window, on || win.window.is_maximized());
            win.sync_layout(prefs);
            win.emit_chrome(&UiEvent::FullscreenChanged { is_fullscreen: on });
        }
    }

    fn broadcast_wallpaper_updated(&self) {
        let event = UiEvent::WallpaperUpdated {
            preset: self.settings.wallpaper_preset.clone(),
            custom_url: self.custom_wallpaper_url(),
            dim: self.settings.wallpaper_dim,
        };
        let settings_ev = UiEvent::SettingsUpdated {
            settings: self.settings.clone(),
        };
        for win in self.windows.values() {
            win.emit_chrome(&event);
            win.emit_chrome(&settings_ev);
        }
    }

    fn broadcast_downloads_list(&self) {
        let event = UiEvent::DownloadsList {
            downloads: self.downloads.clone(),
        };
        for win in self.windows.values() {
            win.emit_chrome(&event);
        }
    }

    fn request_extensions_list(&self, window_id: Option<WindowId>, notice: Option<String>) {
        let target_win = window_id
            .and_then(|id| self.windows.get(&id))
            .or_else(|| self.windows.values().find(|w| !w.is_private))
            .or_else(|| self.windows.values().next());

        let Some(win) = target_win else {
            return;
        };

        if !win.chrome.supports_browser_extensions() {
            self.emit_extensions_list(window_id, Vec::new(), false, notice);
            return;
        }

        let proxy = self.proxy.clone();
        win.chrome.get_browser_extensions(move |res| {
            let _ = proxy.send_event(AppEvent::ExtensionsFetched {
                window_id,
                result: res,
                notice,
            });
        });
    }

    fn emit_extensions_list(
        &self,
        window_id: Option<WindowId>,
        webview_exts: Vec<WebViewExtension>,
        supported: bool,
        error: Option<String>,
    ) {
        let mut extensions =
            webview::builtin_extensions_catalog(&self.settings.enabled_builtin_extensions);

        // WebView2 reports its own PDF viewer and clipboard components as
        // extensions; turning those off breaks pages, so they are not offered.
        const RUNTIME_COMPONENTS: [&str; 2] = [
            "mhjfbmdgcfjbbpaeojofohoefgiehjai",
            "dgiklkfkllikcanfonkcabmbdfmgleag",
        ];
        for ext in webview_exts {
            if RUNTIME_COMPONENTS.contains(&ext.id.as_str()) {
                continue;
            }
            let path = self.unpacked_ext_paths.get(&ext.id).cloned();
            extensions.push(ExtensionInfo {
                id: ext.id,
                name: if ext.name.trim().is_empty() {
                    "Unpacked Extension".to_string()
                } else {
                    ext.name
                },
                version: "MV3".to_string(),
                description: path
                    .as_deref()
                    .map(|p| format!("Unpacked Chromium extension ({p})"))
                    .unwrap_or_else(|| "Unpacked Chromium extension".to_string()),
                enabled: ext.enabled,
                is_builtin: false,
                path,
            });
        }

        let event = UiEvent::ExtensionsList {
            extensions,
            webview_extensions_supported: supported,
            error,
        };

        if let Some(wid) = window_id {
            if let Some(win) = self.windows.get(&wid) {
                win.emit_chrome(&event);
            }
        } else {
            for win in self.windows.values() {
                win.emit_chrome(&event);
            }
        }
    }

    /// Show the settings page, in the tab that already has it if there is one.
    fn open_settings(&mut self, window_id: WindowId, section: &str) {
        let url = if section.is_empty() {
            SETTINGS_URL.to_string()
        } else {
            format!("{SETTINGS_URL}/{section}")
        };
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let is_settings =
            |t: &&TabState| webview::is_builtin_page(&t.url) && !webview::is_newtab_url(&t.url);
        let open = win.tabs.iter().find(is_settings).map(|t| t.id);
        let on_new_tab = win
            .active_tab_ref()
            .is_some_and(|t| webview::is_newtab_url(&t.url));
        if let Some(id) = open {
            self.select_tab(window_id, id);
            self.navigate_active_tab(window_id, &url);
        } else if on_new_tab {
            self.navigate_active_tab(window_id, &url);
        } else {
            self.open_tab(window_id, Some(url), true);
        }
    }

    /// Bring everything the settings page shows up to date.
    fn push_settings_page(&mut self, window_id: WindowId) {
        self.flush_pending_stats();
        self.request_extensions_list(Some(window_id), None);
        self.push_passwords();
        self.push_memory_info();
    }

    fn toggle_side_panel(&mut self, window_id: WindowId, panel: SidePanelKind) {
        self.flush_pending_stats();

        let prefs = self.layout_prefs();
        let new_panel = if let Some(win) = self.windows.get_mut(&window_id) {
            win.side_panel = if win.side_panel == panel {
                SidePanelKind::None
            } else {
                panel
            };
            win.sync_layout(prefs);
            win.emit_chrome(&UiEvent::SidePanelChanged {
                panel: win.side_panel,
            });
            win.side_panel
        } else {
            return;
        };

        match new_panel {
            SidePanelKind::Bookmarks => self.push_bookmarks_list(window_id),
            SidePanelKind::History => self.push_history_list(window_id, None, 100),
            SidePanelKind::Downloads => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.emit_chrome(&UiEvent::DownloadsList {
                        downloads: self.downloads.clone(),
                    });
                }
            }
            SidePanelKind::None => {}
        }
    }

    fn buffer_https_upgrade(&mut self, window_id: WindowId, tab_id: TabId) {
        let is_private = self
            .windows
            .get(&window_id)
            .map(|w| w.is_private)
            .unwrap_or(false);

        self.stats.https_upgrades = self.stats.https_upgrades.saturating_add(1);

        if !is_private {
            self.pending_stats.db_https_upgrades =
                self.pending_stats.db_https_upgrades.saturating_add(1);
        }
        self.pending_stats.dirty_tabs.insert((window_id, tab_id));
        self.pending_stats.ntp_stats_dirty = true;
        self.schedule_stats_flush();
    }

    fn handle_shield_blocked(&mut self, window_id: WindowId, tab_id: TabId, kind: BlockKind) {
        let is_private = match self.windows.get_mut(&window_id) {
            Some(win) => {
                if let Some(tab) = win.tab_mut(tab_id) {
                    tab.shields_blocked = tab.shields_blocked.saturating_add(1);
                }
                win.is_private
            }
            None => return,
        };

        let (ads_delta, trackers_delta) = match kind {
            BlockKind::Ad => (1u64, 0u64),
            BlockKind::Tracker => (0u64, 1u64),
        };

        let stats = &mut self.stats;
        stats.ads_blocked = stats.ads_blocked.saturating_add(ads_delta);
        stats.trackers_blocked = stats.trackers_blocked.saturating_add(trackers_delta);
        stats.total_blocked = stats.total_blocked.saturating_add(ads_delta + trackers_delta);

        if !is_private {
            self.pending_stats.db_ads = self.pending_stats.db_ads.saturating_add(ads_delta);
            self.pending_stats.db_trackers =
                self.pending_stats.db_trackers.saturating_add(trackers_delta);
        }

        self.pending_stats.dirty_tabs.insert((window_id, tab_id));
        self.pending_stats.ntp_stats_dirty = true;
        self.schedule_stats_flush();
    }

    fn collect_tab_activities(&mut self) -> (Vec<TabActivity>, HashMap<TabId, WindowId>) {
        let mut activities = Vec::new();
        let mut tab_owner: HashMap<TabId, WindowId> = HashMap::new();
        let now = Instant::now();

        for (&win_id, win) in &mut self.windows {
            for tab in &mut win.tabs {
                let is_active = win.active_tab == Some(tab.id);
                if let Some(wv) = &tab.webview {
                    tab.is_audible = wv.is_playing_audio();
                } else {
                    tab.is_audible = false;
                }
                if is_active {
                    tab.last_active = now;
                }

                activities.push(TabActivity {
                    id: tab.id,
                    url: tab.url.clone(),
                    state: tab.sleep_state,
                    last_active: tab.last_active,
                    is_active,
                    is_audible: tab.is_audible,
                    is_pinned: tab.is_pinned,
                });
                tab_owner.insert(tab.id, win_id);
            }
        }

        (activities, tab_owner)
    }

    fn apply_sleep_actions(
        &mut self,
        actions: Vec<SleepAction>,
        tab_owner: &HashMap<TabId, WindowId>,
    ) -> HashSet<WindowId> {
        let mut dirty_windows: HashSet<WindowId> = HashSet::new();
        for action in actions {
            match action {
                SleepAction::Suspend(tab_id) => {
                    if let Some(&win_id) = tab_owner.get(&tab_id) {
                        if let Some(win) = self.windows.get_mut(&win_id) {
                            if let Some(tab) = win.tab_mut(tab_id) {
                                if let Some(wv) = &tab.webview {
                                    wv.suspend();
                                }
                                tab.sleep_state = TabSleepState::Suspended;
                                dirty_windows.insert(win_id);
                            }
                        }
                    }
                }
                SleepAction::Unload(tab_id) => {
                    if let Some(&win_id) = tab_owner.get(&tab_id) {
                        if let Some(win) = self.windows.get_mut(&win_id) {
                            if let Some(tab) = win.tab_mut(tab_id) {
                                drop(tab.webview.take());
                                tab.sleep_state = TabSleepState::Unloaded;
                                tab.is_loading = false;
                                tab.is_audible = false;
                                dirty_windows.insert(win_id);
                            }
                        }
                    }
                }
            }
        }
        dirty_windows
    }

    fn any_settings_page_shown(&self) -> bool {
        self.windows
            .values()
            .filter_map(|w| w.active_tab_ref())
            .any(|t| webview::builtin_page_title(&t.url) == Some("Settings"))
    }

    fn run_memory_saver_tick_inner(&mut self, flush_stats: bool) {
        if flush_stats {
            self.flush_pending_stats();
            if self.session_dirty.get() {
                self.save_session();
            }
        }

        let (activities, tab_owner) = self.collect_tab_activities();
        let actions = self.memory_saver.evaluate(Instant::now(), &activities);
        let mut memory_changed = false;

        if !actions.is_empty() {
            let dirty_windows = self.apply_sleep_actions(actions, &tab_owner);
            if !dirty_windows.is_empty() {
                for win_id in dirty_windows {
                    self.push_tabs_updated(win_id);
                }
                memory_changed = true;
            }
        }

        if memory_changed || (flush_stats && self.any_settings_page_shown()) {
            self.push_memory_info();
        }
    }

    fn sleep_inactive_tabs_now(&mut self) {
        self.flush_pending_stats();

        let (activities, tab_owner) = self.collect_tab_activities();
        let actions = self.memory_saver.force_unload_inactive(&activities);
        let count = actions.len();
        let dirty_windows = self.apply_sleep_actions(actions, &tab_owner);

        webview::trim_process_tree_memory();

        for win_id in dirty_windows {
            self.push_tabs_updated(win_id);
        }
        self.push_memory_info();
        let message = match count {
            0 => "No background tabs to put to sleep".to_string(),
            1 => "Put 1 tab to sleep".to_string(),
            n => format!("Put {n} tabs to sleep"),
        };
        for win in self.windows.values() {
            win.emit_chrome(&UiEvent::Toast {
                message: message.clone(),
            });
        }
    }

    fn compute_memory_info(&self) -> MemoryInfo {
        let mut active_tabs = 0u32;
        let mut suspended_tabs = 0u32;
        let mut unloaded_tabs = 0u32;
        for win in self.windows.values() {
            for tab in &win.tabs {
                match tab.sleep_state {
                    TabSleepState::Active => active_tabs += 1,
                    TabSleepState::Suspended => suspended_tabs += 1,
                    TabSleepState::Unloaded => unloaded_tabs += 1,
                }
            }
        }
        let (process_count, total_working_set_mb, total_private_mb) =
            webview::sample_process_tree_memory();
        MemoryInfo {
            total_working_set_mb,
            total_private_mb,
            process_count,
            active_tabs,
            suspended_tabs,
            unloaded_tabs,
        }
    }

    fn push_memory_info(&self) {
        if self.windows.is_empty() {
            return;
        }
        let memory = self.compute_memory_info();
        let event = UiEvent::MemoryUpdated { memory };
        for win in self.windows.values() {
            win.emit_chrome(&event);
        }
    }

    /// Step aside while the browser is out of sight: once every window is minimised
    /// and nothing is playing, run in efficiency mode and hand memory back.
    fn update_power_state(&mut self) {
        let idle = !self.windows.is_empty()
            && self.windows.values().all(|w| {
                (w.window.is_minimized() || w.window.inner_size().width == 0)
                    && !w.tabs.iter().any(|t| t.is_audible)
            });
        if idle == self.eco_mode {
            return;
        }
        self.eco_mode = idle;
        webview::set_process_eco_qos(idle);
        if idle {
            webview::trim_process_tree_memory();
        }
    }

    fn push_ntp_data(&self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let event = if win.is_private {
            UiEvent::NtpData {
                frequent: Vec::new(),
                restorable_tabs: 0,
            }
        } else {
            UiEvent::NtpData {
                frequent: self.storage.list_frequent(FREQUENT_PAGES).unwrap_or_default(),
                restorable_tabs: self.previous_session.iter().map(|w| w.tabs.len()).sum(),
            }
        };
        win.emit_chrome(&event);
    }

    fn push_init_state(&self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let active_url = win
            .active_tab_ref()
            .map(|t| t.url.as_str())
            .unwrap_or(NEWTAB_URL);
        let event = UiEvent::InitState {
            window_id,
            is_private: win.is_private,
            is_maximized: win.window.is_maximized(),
            tabs: win.summaries(&self.shields),
            active_tab_id: win.active_tab,
            side_panel: win.side_panel,
            stats: self.stats,
            settings: self.settings.clone(),
            is_portable: self.config.portable,
            data_dir: self.config.data_dir.display().to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            is_current_bookmarked: self.is_url_bookmarked(active_url),
        };
        win.emit_chrome(&event);
        win.emit_chrome(&UiEvent::WallpaperUpdated {
            preset: self.settings.wallpaper_preset.clone(),
            custom_url: self.custom_wallpaper_url(),
            dim: self.settings.wallpaper_dim,
        });
        win.emit_chrome(&UiEvent::ZoomChanged {
            zoom_percent: self.settings.zoom_percent,
        });
        win.emit_chrome(&UiEvent::FullscreenChanged {
            is_fullscreen: win.covers_screen(),
        });
    }

    /// Queue the tab list for the UI. See [`PendingUi`].
    fn push_tabs_updated(&self, window_id: WindowId) {
        self.session_dirty.set(true);
        self.pending_ui.borrow_mut().tab_lists.insert(window_id);
    }

    fn push_single_tab_updated(&self, window_id: WindowId, tab_id: TabId) {
        self.pending_ui
            .borrow_mut()
            .single_tabs
            .insert((window_id, tab_id));
    }

    fn push_shields_update_for_tab(&self, window_id: WindowId, tab_id: TabId) {
        self.pending_ui
            .borrow_mut()
            .shields
            .insert((window_id, tab_id));
    }

    /// Deliver the updates queued during this pass of the event loop.
    fn flush_pending_ui(&self) {
        let pending = std::mem::take(&mut *self.pending_ui.borrow_mut());
        for &window_id in &pending.tab_lists {
            self.emit_tab_list(window_id);
        }
        for (window_id, tab_id) in pending.single_tabs {
            if !pending.tab_lists.contains(&window_id) {
                self.emit_single_tab(window_id, tab_id);
            }
        }
        for (window_id, tab_id) in pending.shields {
            self.emit_shields(window_id, tab_id);
        }
    }

    fn emit_tab_list(&self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let active_url = win
            .active_tab_ref()
            .map(|t| t.url.as_str())
            .unwrap_or(NEWTAB_URL);
        let event = UiEvent::TabsUpdated {
            tabs: win.summaries(&self.shields),
            active_tab_id: win.active_tab,
            is_current_bookmarked: self.is_url_bookmarked(active_url),
        };
        win.emit_chrome(&event);
    }

    fn emit_single_tab(&self, window_id: WindowId, tab_id: TabId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(tab) = win.tabs.iter().find(|t| t.id == tab_id) else {
            return;
        };
        let summary = tab.to_summary(win.active_tab == Some(tab_id), &self.shields);
        win.emit_chrome(&UiEvent::TabUpdated { tab: summary });
    }

    fn push_active_shields_update(&self, window_id: WindowId) {
        let active_id = self.windows.get(&window_id).and_then(|w| w.active_tab);
        if let Some(tab_id) = active_id {
            self.push_shields_update_for_tab(window_id, tab_id);
        }
    }

    fn emit_shields(&self, window_id: WindowId, tab_id: TabId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(tab) = win.tabs.iter().find(|t| t.id == tab_id) else {
            return;
        };

        let domain = if webview::is_internal_or_chrome_url(&tab.url) {
            String::new()
        } else {
            config::extract_domain(&tab.url).unwrap_or_default()
        };
        let site_enabled = if domain.is_empty() {
            self.shields.default_enabled()
        } else {
            self.shields.is_shields_enabled_for(&domain)
        };

        win.emit_chrome(&UiEvent::ShieldsUpdated {
            tab_id,
            domain,
            site_enabled,
            tab_blocked: tab.shields_blocked,
            stats: self.stats,
        });
    }

    fn push_bookmarks_to_all(&self) {
        for id in self.windows.keys() {
            self.push_bookmarks_list(*id);
        }
    }

    fn push_bookmarks_list(&self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let bookmarks = self.storage.list_bookmarks().unwrap_or_default();
        let active_url = win
            .active_tab_ref()
            .map(|t| t.url.as_str())
            .unwrap_or(NEWTAB_URL);
        win.emit_chrome(&UiEvent::BookmarksList {
            bookmarks,
            is_current_bookmarked: self.is_url_bookmarked(active_url),
        });
    }

    fn push_history_list(&self, window_id: WindowId, query: Option<&str>, limit: usize) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let entries = self.storage.list_history(query, limit).unwrap_or_default();
        win.emit_chrome(&UiEvent::HistoryList { entries });
    }

    fn handle_shortcut(
        &mut self,
        window_id: WindowId,
        shortcut: BrowserShortcut,
        target: &EventLoopWindowTarget<AppEvent>,
        control_flow: &mut ControlFlow,
    ) {
        match shortcut {
            BrowserShortcut::NewTab => {
                self.open_tab(window_id, None, true);
            }
            BrowserShortcut::CloseTab => {
                if let Some(active_id) = self.windows.get(&window_id).and_then(|w| w.active_tab) {
                    self.close_tab(window_id, active_id, control_flow);
                }
            }
            BrowserShortcut::NewWindow => {
                let _ = self.create_window(target, false, None);
            }
            BrowserShortcut::NewPrivateWindow => {
                let _ = self.create_window(target, true, None);
            }
            BrowserShortcut::ReopenClosedTab => self.reopen_closed_tab(window_id),
            BrowserShortcut::SelectTab(index) => {
                let id = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| w.tabs.get(index))
                    .map(|t| t.id);
                if let Some(id) = id {
                    self.select_tab(window_id, id);
                }
            }
            BrowserShortcut::SelectLastTab => {
                let id = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| w.tabs.last())
                    .map(|t| t.id);
                if let Some(id) = id {
                    self.select_tab(window_id, id);
                }
            }
            BrowserShortcut::ToggleMute => {
                if let Some(id) = self.windows.get(&window_id).and_then(|w| w.active_tab) {
                    self.toggle_mute(window_id, id);
                }
            }
            BrowserShortcut::HardReload => {
                if let Some(wv) = self.windows.get(&window_id).and_then(|w| w.active_webview()) {
                    wv.hard_reload();
                }
            }
            BrowserShortcut::ToggleBookmark => self.toggle_current_bookmark(window_id),
            BrowserShortcut::ToggleBookmarks => {
                self.toggle_side_panel(window_id, SidePanelKind::Bookmarks);
            }
            BrowserShortcut::ToggleHistory => {
                self.toggle_side_panel(window_id, SidePanelKind::History);
            }
            BrowserShortcut::ToggleSidebar => {
                let patch = serde_json::json!({
                    "sidebar_collapsed": !self.settings.sidebar_collapsed
                });
                self.update_settings(window_id, &patch);
            }
            BrowserShortcut::CommandPalette => {
                if let Some(win) = self.windows.get(&window_id) {
                    let _ = win.chrome.focus();
                    win.emit_chrome(&UiEvent::OpenCommandPalette);
                }
            }
            BrowserShortcut::FocusOmnibox => {
                if let Some(win) = self.windows.get(&window_id) {
                    let _ = win.chrome.focus();
                    win.emit_chrome(&UiEvent::FocusOmnibox);
                }
            }
            BrowserShortcut::NextTab => self.cycle_tab(window_id, 1),
            BrowserShortcut::PrevTab => self.cycle_tab(window_id, -1),
            BrowserShortcut::Reload => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(active) = win.active_tab_ref() {
                        if let Some(wv) = &active.webview {
                            let _ = wv.reload();
                        }
                    }
                }
            }
            BrowserShortcut::GoBack => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(active) = win.active_tab_ref() {
                        if let Some(wv) = &active.webview {
                            let _ = wv.go_back();
                        }
                    }
                }
            }
            BrowserShortcut::GoForward => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(active) = win.active_tab_ref() {
                        if let Some(wv) = &active.webview {
                            let _ = wv.go_forward();
                        }
                    }
                }
            }
            BrowserShortcut::ZoomIn => self.set_zoom_delta(window_id, 10),
            BrowserShortcut::ZoomOut => self.set_zoom_delta(window_id, -10),
            BrowserShortcut::ZoomReset => self.set_zoom_delta(window_id, 0),
            BrowserShortcut::ToggleFullscreen => self.toggle_fullscreen(window_id),
            BrowserShortcut::Print => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(active) = win.active_tab_ref() {
                        if let Some(wv) = &active.webview {
                            wv.show_print_ui();
                        }
                    }
                }
            }
            BrowserShortcut::FindInPage => {
                if let Some(win) = self.windows.get(&window_id) {
                    let _ = win.chrome.focus();
                    win.emit_chrome(&UiEvent::OpenFindBar);
                }
            }
            BrowserShortcut::ToggleDownloads => {
                self.toggle_side_panel(window_id, SidePanelKind::Downloads);
            }
            BrowserShortcut::OpenDevTools => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(active) = win.active_tab_ref() {
                        if let Some(wv) = &active.webview {
                            wv.open_devtools();
                        }
                    }
                }
            }
            BrowserShortcut::OpenClearBrowsingData => {
                self.open_settings(window_id, "privacy");
            }
        }
    }

    fn toggle_current_bookmark(&mut self, window_id: WindowId) {
        let info = self.windows.get(&window_id).and_then(|win| {
            let tab = win.active_tab_ref()?;
            Some((win.is_private, tab.title.clone(), tab.url.clone()))
        });
        let Some((is_private, title, url)) = info else {
            return;
        };
        if !is_private && !webview::is_internal_or_chrome_url(&url) {
            if self.is_url_bookmarked(&url) {
                let _ = self.storage.remove_bookmark_by_url(&url);
            } else {
                let _ = self.storage.add_bookmark(&title, &url, None);
            }
        }
        self.push_bookmarks_to_all();
        self.push_tabs_updated(window_id);
    }

    /// Merge `patch` into the settings and apply whatever it changed.
    fn update_settings(&mut self, window_id: WindowId, patch: &serde_json::Value) {
        let Some(settings) = self.settings.merged_with(patch) else {
            return;
        };
        if settings == self.settings {
            return;
        }
        let old = std::mem::replace(&mut self.settings, settings);
        let new = &self.settings;

        let wallpaper_changed = new.wallpaper_preset != old.wallpaper_preset
            || new.wallpaper_dim != old.wallpaper_dim
            || new.custom_wallpaper_file != old.custom_wallpaper_file;
        let layout_changed = new.tab_layout != old.tab_layout
            || new.show_bookmarks_bar != old.show_bookmarks_bar
            || new.sidebar_collapsed != old.sidebar_collapsed;
        let theme_changed = new.theme != old.theme;
        let zoom_changed = new.zoom_percent != old.zoom_percent;
        let extensions_changed = new.enabled_builtin_extensions != old.enabled_builtin_extensions;
        let protection_changed = new.fingerprint_protection != old.fingerprint_protection
            || new.shields_enabled_default != old.shields_enabled_default;
        let shields_changed = new.shields_enabled_default != old.shields_enabled_default;

        if let Ok(mut guard) = self.shared_wallpaper_file.write() {
            guard.clone_from(&new.custom_wallpaper_file);
        }
        self.shields.set_default_enabled(new.shields_enabled_default);
        self.https_upgrade_enabled
            .store(new.https_upgrade_enabled, Ordering::Relaxed);
        self.memory_saver.apply_settings(new);
        self.save_settings_from(window_id);

        if layout_changed {
            self.sync_all_window_layouts();
        }
        if theme_changed {
            self.apply_theme();
        }
        if zoom_changed {
            for win in self.windows.values() {
                for wv in win.tabs.iter().filter_map(|t| t.webview.as_ref()) {
                    wv.set_zoom(self.settings.zoom_percent);
                }
            }
        }
        if extensions_changed {
            self.apply_builtin_extensions_to_all_tabs();
        }

        let event = UiEvent::SettingsUpdated {
            settings: self.settings.clone(),
        };
        for win in self.windows.values() {
            win.emit_chrome(&event);
        }
        if protection_changed {
            self.apply_start_scripts();
        }
        if shields_changed {
            let ids: Vec<WindowId> = self.windows.keys().copied().collect();
            for id in ids {
                self.push_tabs_updated(id);
                self.push_active_shields_update(id);
            }
        }
        if wallpaper_changed {
            self.broadcast_wallpaper_updated();
        }
    }

    fn handle_ipc_command(
        &mut self,
        window_id: WindowId,
        raw: &str,
        target: &EventLoopWindowTarget<AppEvent>,
        control_flow: &mut ControlFlow,
    ) {
        let Ok(cmd) = serde_json::from_str::<IpcCommand>(raw) else {
            return;
        };

        match cmd {
            IpcCommand::StartWindowDrag => {
                if let Some(win) = self.windows.get(&window_id) {
                    let _ = win.window.drag_window();
                }
            }
            IpcCommand::StartWindowResize { edge } => {
                let direction = match edge.as_str() {
                    "n" => ResizeDirection::North,
                    "e" => ResizeDirection::East,
                    "s" => ResizeDirection::South,
                    "w" => ResizeDirection::West,
                    "ne" => ResizeDirection::NorthEast,
                    "nw" => ResizeDirection::NorthWest,
                    "se" => ResizeDirection::SouthEast,
                    "sw" => ResizeDirection::SouthWest,
                    _ => return,
                };
                if let Some(win) = self.windows.get(&window_id) {
                    if !win.covers_screen() && !win.window.is_maximized() {
                        let _ = win.window.drag_resize_window(direction);
                    }
                }
            }
            IpcCommand::MinimizeWindow => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.window.set_minimized(true);
                }
            }
            IpcCommand::ToggleMaximizeWindow => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let next = !win.window.is_maximized();
                    win.window.set_maximized(next);
                    win.last_maximized = next;
                    webview::update_window_corners(&win.window, next);
                    win.emit_chrome(&UiEvent::WindowStateChanged { is_maximized: next });
                }
            }
            IpcCommand::CloseWindow => {
                self.close_window(window_id, control_flow);
            }
            IpcCommand::NewWindow => {
                let _ = self.create_window(target, false, None);
            }
            IpcCommand::NewPrivateWindow => {
                let _ = self.create_window(target, true, None);
            }
            IpcCommand::NewTab { url, background } => {
                self.open_tab(window_id, url, !background);
            }
            IpcCommand::CloseTab { tab_id } => {
                self.close_tab(window_id, tab_id, control_flow);
            }
            IpcCommand::SelectTab { tab_id } => {
                self.select_tab(window_id, tab_id);
            }
            IpcCommand::TogglePinTab { tab_id } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(tab) = win.tab_mut(tab_id) {
                        tab.is_pinned = !tab.is_pinned;
                        // Pinning appends to the pinned group; unpinning puts the
                        // tab first among the others.
                        let edge = if tab.is_pinned { usize::MAX } else { 0 };
                        win.move_tab(tab_id, edge);
                    }
                }
                self.push_tabs_updated(window_id);
            }
            IpcCommand::ToggleMuteTab { tab_id } => self.toggle_mute(window_id, tab_id),
            IpcCommand::DuplicateTab { tab_id } => self.duplicate_tab(window_id, tab_id),
            IpcCommand::MoveTab { tab_id, to_index } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.move_tab(tab_id, to_index);
                }
                self.push_tabs_updated(window_id);
            }
            IpcCommand::CloseOtherTabs { tab_id } => {
                self.close_tabs_where(window_id, tab_id, control_flow, |_, _| true);
            }
            IpcCommand::CloseTabsAfter { tab_id } => {
                let index = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| w.tabs.iter().position(|t| t.id == tab_id));
                if let Some(index) = index {
                    self.close_tabs_where(window_id, tab_id, control_flow, |i, _| i > index);
                }
            }
            IpcCommand::ReopenClosedTab => self.reopen_closed_tab(window_id),
            IpcCommand::RestoreSession => self.restore_previous_session(window_id, target),
            IpcCommand::Navigate { input } => {
                self.navigate_active_tab(window_id, &input);
            }
            IpcCommand::GoBack => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(active) = win.active_tab_ref() {
                        if let Some(wv) = &active.webview {
                            let _ = wv.go_back();
                        }
                    }
                }
            }
            IpcCommand::GoForward => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(active) = win.active_tab_ref() {
                        if let Some(wv) = &active.webview {
                            let _ = wv.go_forward();
                        }
                    }
                }
            }
            IpcCommand::Reload => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(active_id) = win.active_tab {
                        if let Some(tab) = win.tab_mut(active_id) {
                            tab.shields_blocked = 0;
                            if let Some(wv) = &tab.webview {
                                let _ = wv.reload();
                            }
                        }
                    }
                }
            }
            IpcCommand::StopLoading => {
                let active_id = if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(active_id) = win.active_tab {
                        if let Some(tab) = win.tab_mut(active_id) {
                            tab.is_loading = false;
                            if let Some(wv) = &tab.webview {
                                wv.stop();
                            }
                        }
                        Some(active_id)
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(tab_id) = active_id {
                    self.push_single_tab_updated(window_id, tab_id);
                }
            }
            IpcCommand::AutocompleteQuery { query } => {
                let suggestions = self.storage.autocomplete(&query, 8).unwrap_or_default();
                if let Some(win) = self.windows.get(&window_id) {
                    win.emit_chrome(&UiEvent::AutocompleteResults { query, suggestions });
                }
            }
            IpcCommand::SetOverlay { mut rects } => {
                rects.truncate(MAX_OVERLAYS);
                rects.retain(|r| r.w > 0 && r.h > 0);
                let prefs = self.layout_prefs();
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if win.overlays != rects {
                        win.overlays = rects;
                        win.sync_overlays(prefs);
                    }
                }
            }
            IpcCommand::FocusPage => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.focus_content();
                }
            }
            IpcCommand::ToggleSidePanel { panel } => {
                self.toggle_side_panel(window_id, panel);
            }
            IpcCommand::ToggleSiteShields { domain, enabled } => {
                self.flush_pending_stats();

                let is_private = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);

                self.shields.set_site_shields(&domain, enabled);
                self.apply_start_scripts();
                if !is_private {
                    let _ = self.storage.set_site_shields(&domain, enabled);
                }

                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(active_id) = win.active_tab {
                        if let Some(tab) = win.tab_mut(active_id) {
                            let tab_domain = config::extract_domain(&tab.url).unwrap_or_default();
                            if tab_domain.eq_ignore_ascii_case(&domain) {
                                tab.shields_blocked = 0;
                                if let Some(wv) = &tab.webview {
                                    let _ = wv.reload();
                                }
                            }
                        }
                    }
                }

                let all_ids: Vec<WindowId> = self.windows.keys().copied().collect();
                for wid in all_ids {
                    self.push_tabs_updated(wid);
                    self.push_active_shields_update(wid);
                }
            }
            IpcCommand::AddBookmark { title, url, folder } => {
                let is_private = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);
                if !is_private && !webview::is_internal_or_chrome_url(&url) {
                    let _ = self.storage.add_bookmark(&title, &url, folder.as_deref());
                }
                self.push_bookmarks_to_all();
                self.push_tabs_updated(window_id);
            }
            IpcCommand::RemoveBookmark { id } => {
                let is_private = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);
                if !is_private {
                    let _ = self.storage.remove_bookmark(id);
                }
                self.push_bookmarks_to_all();
                self.push_tabs_updated(window_id);
            }
            IpcCommand::ToggleCurrentBookmark => self.toggle_current_bookmark(window_id),
            IpcCommand::ListBookmarks => {
                self.push_bookmarks_list(window_id);
            }
            IpcCommand::ListHistory { query, limit } => {
                self.push_history_list(window_id, query.as_deref(), limit.unwrap_or(100));
            }
            IpcCommand::DeleteHistoryEntry { id } => {
                if !self.is_private(window_id) {
                    let _ = self.storage.delete_history_entry(id);
                }
                self.push_ntp_data(window_id);
            }
            IpcCommand::ClearHistory => {
                if !self.is_private(window_id) {
                    let _ = self.storage.clear_history();
                    self.forget_sessions();
                }
                self.push_history_list(window_id, None, 100);
            }
            IpcCommand::UpdateSettings { settings } => {
                self.update_settings(window_id, &settings);
            }
            IpcCommand::SleepInactiveTabs => {
                self.sleep_inactive_tabs_now();
            }
            IpcCommand::SetWallpaperPreset { preset } => {
                let is_private = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);
                self.settings.wallpaper_preset = preset;
                self.settings.sanitize();
                if !is_private {
                    let _ = self.storage.save_settings(&self.settings);
                }
                self.broadcast_wallpaper_updated();
            }
            IpcCommand::UploadCustomWallpaper {
                filename: _,
                data_base64,
            } => {
                let is_private = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);
                match self.config.save_custom_wallpaper(&data_base64) {
                    Ok(saved_name) => {
                        self.wallpaper_version = self.wallpaper_version.saturating_add(1);
                        self.settings.custom_wallpaper_file = Some(saved_name.clone());
                        self.settings.wallpaper_preset = "custom".to_string();
                        self.settings.sanitize();
                        if let Ok(mut guard) = self.shared_wallpaper_file.write() {
                            *guard = Some(saved_name);
                        }
                        if !is_private {
                            let _ = self.storage.save_settings(&self.settings);
                        }
                        self.broadcast_wallpaper_updated();
                    }
                    Err(err) => {
                        eprintln!("[shell] custom wallpaper upload rejected: {err}");
                        self.broadcast_wallpaper_updated();
                    }
                }
            }
            IpcCommand::ResetWallpaper => {
                let is_private = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);
                self.settings.wallpaper_preset = "none".to_string();
                self.settings.custom_wallpaper_file = None;
                self.settings.wallpaper_dim = 30;
                self.settings.sanitize();
                if let Ok(mut guard) = self.shared_wallpaper_file.write() {
                    *guard = None;
                }
                if !is_private {
                    let _ = self.storage.save_settings(&self.settings);
                }
                self.broadcast_wallpaper_updated();
            }
            IpcCommand::SetZoom { delta } => {
                self.set_zoom_delta(window_id, delta);
            }
            IpcCommand::ToggleFullscreen => {
                self.toggle_fullscreen(window_id);
            }
            IpcCommand::PrintPage => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(active) = win.active_tab_ref() {
                        if let Some(wv) = &active.webview {
                            wv.show_print_ui();
                        }
                    }
                }
            }
            IpcCommand::FindInPage { query, forward } => {
                if let Some(win) = self.windows.get(&window_id) {
                    match win.active_webview() {
                        Some(wv) if !query.is_empty() => wv.find(&query, forward),
                        Some(wv) => wv.stop_find(),
                        None => {}
                    }
                }
            }
            IpcCommand::StopFindInPage => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(wv) = win.active_webview() {
                        wv.stop_find();
                    }
                }
            }
            IpcCommand::OpenDevTools => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(active) = win.active_tab_ref() {
                        if let Some(wv) = &active.webview {
                            wv.open_devtools();
                        }
                    }
                }
            }
            IpcCommand::DeleteBrowsingData {
                clear_history,
                clear_cache,
                clear_cookies,
            } => {
                let is_private = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);

                if clear_history && !is_private {
                    let _ = self.storage.clear_history();
                    self.forget_sessions();
                    self.push_history_list(window_id, None, 100);
                }

                let mut parts = Vec::new();
                if clear_history {
                    parts.push("history");
                }
                if clear_cache {
                    parts.push("cache");
                }
                if clear_cookies {
                    parts.push("cookies");
                }
                let summary = if parts.is_empty() {
                    "Nothing selected to clear.".to_string()
                } else {
                    format!("Cleared {}.", parts.join(", "))
                };

                if let Some(win) = self.windows.get(&window_id) {
                    let proxy = self.proxy.clone();
                    win.chrome.clear_browsing_data(
                        clear_history,
                        clear_cache,
                        clear_cookies,
                        move |res| {
                            let message = match res {
                                Ok(()) => summary,
                                Err(err) => format!("Partially cleared ({err})"),
                            };
                            let _ = proxy.send_event(AppEvent::BrowsingDataCleared {
                                window_id,
                                message,
                            });
                        },
                    );
                }
            }
            IpcCommand::ExitApp => {
                self.flush_pending_stats();
                self.save_session();
                self.cleanup_instance_lock();
                *control_flow = ControlFlow::Exit;
            }
            IpcCommand::ListDownloads => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.emit_chrome(&UiEvent::DownloadsList {
                        downloads: self.downloads.clone(),
                    });
                }
            }
            IpcCommand::ClearDownloads => {
                self.downloads.retain(|d| d.state == "in_progress");
                self.broadcast_downloads_list();
            }
            IpcCommand::OpenDownloadFolder { path } => {
                webview::open_download_folder(&path);
            }
            IpcCommand::OpenSettings { section } => self.open_settings(window_id, &section),
            IpcCommand::SettingsReady => self.push_settings_page(window_id),
            IpcCommand::ListPasswords => self.push_passwords(),
            IpcCommand::ImportPasswords => self.import_passwords(window_id),
            IpcCommand::DeleteImportFile => self.delete_import_file(window_id),
            IpcCommand::AddPassword {
                url,
                username,
                password,
            } => self.add_password(window_id, &url, username, &password),
            IpcCommand::DeletePassword { id } => {
                let _ = self.storage.delete_login(id);
                self.push_passwords();
            }
            IpcCommand::DeleteAllPasswords => {
                let _ = self.storage.delete_all_logins();
                self.push_passwords();
            }
            IpcCommand::RevealPassword { id } => {
                self.request_secret(window_id, logins::SecretAction::Reveal(id));
            }
            IpcCommand::CopyPassword { id } => {
                self.request_secret(window_id, logins::SecretAction::Copy(id));
            }
            IpcCommand::FillPassword { id } => self.fill_password(window_id, id),
            IpcCommand::ListPageLogins => self.push_page_logins(window_id),
            IpcCommand::AnswerSavePassword { answer } => self.answer_save_offer(window_id, answer),
            IpcCommand::AllowPasswordSite { origin } => {
                let _ = self.storage.set_never_save(&origin, false);
                self.push_passwords();
            }
            IpcCommand::ListExtensions => {
                self.request_extensions_list(Some(window_id), None);
            }
            IpcCommand::LoadUnpackedExtension { path } => {
                let chosen = match path.filter(|p| !p.trim().is_empty()) {
                    Some(p) => Some(p),
                    None => self
                        .windows
                        .get(&window_id)
                        .and_then(|win| webview::pick_extension_folder(&win.window)),
                };
                let Some(folder_path) = chosen else {
                    return;
                };

                if let Some(win) = self.windows.get(&window_id) {
                    if !win.chrome.supports_browser_extensions() {
                        self.emit_extensions_list(
                            Some(window_id),
                            Vec::new(),
                            false,
                            Some("WebView2 runtime on this system does not support unpacked Chromium extensions.".to_string()),
                        );
                        return;
                    }
                    let proxy = self.proxy.clone();
                    let folder_clone = folder_path.clone();
                    win.chrome.add_browser_extension(&folder_path, move |res| {
                        let _ = proxy.send_event(AppEvent::ExtensionLoaded {
                            window_id,
                            folder_path: folder_clone,
                            result: res,
                        });
                    });
                }
            }
            IpcCommand::ToggleExtension { id, enabled } => {
                let is_private = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);

                if webview::is_builtin_extension_id(&id) {
                    if enabled {
                        if !self
                            .settings
                            .enabled_builtin_extensions
                            .iter()
                            .any(|e| e == &id)
                        {
                            self.settings.enabled_builtin_extensions.push(id);
                        }
                    } else {
                        self.settings
                            .enabled_builtin_extensions
                            .retain(|e| e != &id);
                    }
                    if !is_private {
                        let _ = self.storage.save_settings(&self.settings);
                    }
                    self.apply_builtin_extensions_to_all_tabs();
                    self.request_extensions_list(None, None);
                } else {
                    if let Some(folder_path) = self.unpacked_ext_paths.get(&id).cloned() {
                        if !is_private {
                            let _ = self
                                .storage
                                .set_unpacked_extension_enabled(&folder_path, enabled);
                        }
                    }
                    if let Some(win) = self.windows.get(&window_id) {
                        let proxy = self.proxy.clone();
                        win.chrome.set_browser_extension_enabled(&id, enabled, move |res| {
                            let notice = res.err();
                            let _ = proxy.send_event(AppEvent::IpcCommand {
                                window_id,
                                raw: r#"{"cmd":"list_extensions"}"#.to_string(),
                            });
                            if let Some(err) = notice {
                                eprintln!("[shell] toggle extension failed: {err}");
                                let _ = proxy.send_event(AppEvent::Notice {
                                    window_id,
                                    message: "Windows could not change that extension".to_string(),
                                });
                            }
                        });
                    }
                }
            }
            IpcCommand::RemoveExtension { id } => {
                if webview::is_builtin_extension_id(&id) {
                    return;
                }
                let is_private = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);

                if let Some(folder_path) = self.unpacked_ext_paths.remove(&id) {
                    if !is_private {
                        let _ = self.storage.remove_unpacked_extension(&folder_path);
                    }
                }

                if let Some(win) = self.windows.get(&window_id) {
                    let proxy = self.proxy.clone();
                    win.chrome.remove_browser_extension(&id, move |res| {
                        if let Err(err) = res {
                            eprintln!("[shell] remove extension failed: {err}");
                        }
                        let _ = proxy.send_event(AppEvent::IpcCommand {
                            window_id,
                            raw: r#"{"cmd":"list_extensions"}"#.to_string(),
                        });
                    });
                }
            }
            IpcCommand::UiReady => {
                self.flush_pending_stats();
                self.push_init_state(window_id);
                self.push_bookmarks_list(window_id);
            }
            IpcCommand::NtpReady => {
                self.flush_pending_stats();
                self.push_ntp_data(window_id);
                self.schedule_spare(window_id, FIRST_SPARE_DELAY);
            }
        }
    }

    fn handle_app_event(
        &mut self,
        event: AppEvent,
        target: &EventLoopWindowTarget<AppEvent>,
        control_flow: &mut ControlFlow,
    ) {
        match event {
            AppEvent::PrepareSpare { window_id } => self.prepare_spare(window_id),
            AppEvent::LoginHint {
                window_id,
                tab_id,
                page,
                hint,
            } => self.handle_login_hint(window_id, tab_id, &page, hint),
            AppEvent::Notice { window_id, message } => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.emit_chrome(&UiEvent::Toast { message });
                }
            }
            AppEvent::UserVerified {
                window_id,
                action,
                ok,
            } => self.user_verified(window_id, action, ok),
            AppEvent::IpcCommand { window_id, raw } => {
                self.handle_ipc_command(window_id, &raw, target, control_flow);
            }
            AppEvent::PageFullscreen {
                window_id,
                tab_id,
                on,
            } => {
                let changed = self.windows.get_mut(&window_id).is_some_and(|win| {
                    let relevant = win.active_tab == Some(tab_id) && win.page_fullscreen != on;
                    if relevant {
                        win.page_fullscreen = on;
                    }
                    relevant
                });
                if changed {
                    self.apply_fullscreen(window_id);
                }
            }
            AppEvent::FindResult {
                window_id,
                tab_id,
                total,
                active,
            } => {
                if let Some(win) = self.windows.get(&window_id) {
                    if win.active_tab == Some(tab_id) {
                        win.emit_chrome(&UiEvent::FindResult { active, total });
                    }
                }
            }
            AppEvent::TabTitleChanged {
                window_id,
                tab_id,
                title,
            } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(tab) = win.tab_mut(tab_id) {
                        if !title.trim().is_empty() {
                            tab.title = title;
                        }
                    }
                }
                self.push_single_tab_updated(window_id, tab_id);
            }
            AppEvent::TabPageLoad {
                window_id,
                tab_id,
                event,
                url,
            } => {
                let mut record_history_info: Option<(String, String)> = None;
                let mut is_active_tab = false;
                let mut inject_script: Option<String> = None;

                if let Some(win) = self.windows.get_mut(&window_id) {
                    let is_private = win.is_private;
                    is_active_tab = win.active_tab == Some(tab_id);
                    if let Some(tab) = win.tab_mut(tab_id) {
                        let domain_changed =
                            config::extract_domain(&tab.url) != config::extract_domain(&url);

                        match event {
                            PageLoadEvent::Started => {
                                if let Some(wv) = &tab.webview {
                                    wv.stop_find();
                                }
                                tab.is_loading = !webview::is_builtin_page(&url);
                                if domain_changed {
                                    tab.shields_blocked = 0;
                                    tab.favicon = None;
                                }
                                tab.url = url;
                                if self.settings.zoom_percent != 100 {
                                    if let Some(wv) = &tab.webview {
                                        wv.set_zoom(self.settings.zoom_percent);
                                    }
                                }
                            }
                            PageLoadEvent::Finished => {
                                tab.is_loading = false;
                                tab.url = url.clone();
                                if let Some(wv) = &tab.webview {
                                    wv.use_white_background();
                                    if self.settings.zoom_percent != 100 {
                                        wv.set_zoom(self.settings.zoom_percent);
                                    }
                                    tab.can_go_back = wv.can_go_back();
                                    tab.can_go_forward = wv.can_go_forward();
                                    if !webview::is_internal_or_chrome_url(&url) {
                                        if let Some(fav) = wv.favicon_uri() {
                                            tab.favicon = Some(fav);
                                        } else if tab.favicon.is_none() {
                                            tab.favicon = fallback_favicon_url(&url);
                                        }
                                        if !self.settings.enabled_builtin_extensions.is_empty() {
                                            inject_script = Some(
                                                webview::builtin_extensions_sync_script(
                                                    &self.settings.enabled_builtin_extensions,
                                                    &url,
                                                ),
                                            );
                                        }
                                    }
                                }
                                if webview::is_newtab_url(&url) {
                                    tab.title = "New Tab".to_string();
                                    tab.favicon = None;
                                } else if !is_private && !webview::is_internal_or_chrome_url(&url) {
                                    let title = if tab.title.is_empty() || tab.title == "New Tab" {
                                        config::extract_domain(&url).unwrap_or_else(|| url.clone())
                                    } else {
                                        tab.title.clone()
                                    };
                                    record_history_info = Some((title, url));
                                }
                            }
                        }
                    }
                }

                if let Some(script) = inject_script {
                    if let Some(win) = self.windows.get(&window_id) {
                        if let Some(tab) = win.tabs.iter().find(|t| t.id == tab_id) {
                            if let Some(wv) = &tab.webview {
                                let _ = wv.evaluate_script(&script);
                            }
                        }
                    }
                }
                self.session_dirty.set(true);

                if let Some((t, u)) = record_history_info {
                    let _ = self.storage.record_visit(&t, &u);
                }

                if matches!(event, PageLoadEvent::Finished) {
                    self.flush_pending_stats();
                }

                if is_active_tab {
                    self.push_tabs_updated(window_id);
                    self.push_active_shields_update(window_id);
                } else {
                    self.push_single_tab_updated(window_id, tab_id);
                }
            }
            AppEvent::TabSourceChanged {
                window_id,
                tab_id,
                url,
            } => {
                let mut is_active_tab = false;
                if let Some(win) = self.windows.get_mut(&window_id) {
                    is_active_tab = win.active_tab == Some(tab_id);
                    if let Some(tab) = win.tab_mut(tab_id) {
                        if tab.url != url {
                            if config::extract_domain(&tab.url) != config::extract_domain(&url) {
                                tab.shields_blocked = 0;
                                tab.favicon = None;
                            }
                            tab.url = url;
                        }
                        if self.settings.zoom_percent != 100 {
                            if let Some(wv) = &tab.webview {
                                wv.set_zoom(self.settings.zoom_percent);
                            }
                        }
                    }
                }
                if is_active_tab {
                    self.push_tabs_updated(window_id);
                    self.push_active_shields_update(window_id);
                } else {
                    self.push_single_tab_updated(window_id, tab_id);
                }
            }
            AppEvent::TabHistoryChanged {
                window_id,
                tab_id,
                can_go_back,
                can_go_forward,
            } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(tab) = win.tab_mut(tab_id) {
                        tab.can_go_back = can_go_back;
                        tab.can_go_forward = can_go_forward;
                    }
                }
                self.push_single_tab_updated(window_id, tab_id);
            }
            AppEvent::TabAudioChanged {
                window_id,
                tab_id,
                is_audible,
            } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(tab) = win.tab_mut(tab_id) {
                        tab.is_audible = is_audible;
                    }
                }
                self.push_single_tab_updated(window_id, tab_id);
                self.update_power_state();
            }
            AppEvent::FaviconChanged {
                window_id,
                tab_id,
                favicon,
            } => {
                let mut changed = false;
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(tab) = win.tab_mut(tab_id) {
                        if !webview::is_internal_or_chrome_url(&tab.url) {
                            let next = favicon
                                .filter(|u| is_valid_favicon_url(u))
                                .or_else(|| tab.favicon.clone());
                            if tab.favicon != next {
                                tab.favicon = next;
                                changed = true;
                            }
                        }
                    }
                }
                if changed {
                    self.push_single_tab_updated(window_id, tab_id);
                }
            }
            AppEvent::ZoomFactorChanged {
                window_id,
                tab_id,
                zoom_percent,
            } => {
                let desired = self.settings.zoom_percent;
                let (is_active, is_loading) = self
                    .windows
                    .get(&window_id)
                    .map(|w| {
                        let active = w.active_tab == Some(tab_id);
                        let loading = w
                            .tabs
                            .iter()
                            .find(|t| t.id == tab_id)
                            .map(|t| t.is_loading)
                            .unwrap_or(false);
                        (active, loading)
                    })
                    .unwrap_or((false, false));

                if !is_active {
                    return;
                }

                // WebView2 automatically resets ZoomFactor to 1.0 on cross-origin navigation;
                // restore our active zoom level instead of overwriting user preference.
                if is_loading && zoom_percent == 100 && desired != 100 {
                    if let Some(win) = self.windows.get(&window_id) {
                        if let Some(tab) = win.tabs.iter().find(|t| t.id == tab_id) {
                            if let Some(wv) = &tab.webview {
                                wv.set_zoom(desired);
                            }
                        }
                    }
                    return;
                }

                if zoom_percent != desired {
                    self.apply_zoom_percent(window_id, zoom_percent, false);
                }
            }
            AppEvent::DownloadUpdated { item } => {
                if let Some(existing) = self.downloads.iter_mut().find(|d| d.id == item.id) {
                    *existing = item;
                } else {
                    self.downloads.insert(0, item);
                    if self.downloads.len() > MAX_DOWNLOADS_HISTORY {
                        self.downloads.truncate(MAX_DOWNLOADS_HISTORY);
                    }
                }
                self.pending_stats.downloads_dirty = true;
                self.schedule_stats_flush();
            }
            AppEvent::ExtensionsFetched {
                window_id,
                result,
                notice,
            } => match result {
                Ok(list) => self.emit_extensions_list(window_id, list, true, notice),
                Err(err) => self.emit_extensions_list(window_id, Vec::new(), false, Some(err)),
            },
            AppEvent::ExtensionLoaded {
                window_id,
                folder_path,
                result,
            } => match result {
                Ok(ext) => {
                    let is_private = self
                        .windows
                        .get(&window_id)
                        .map(|w| w.is_private)
                        .unwrap_or(false);
                    self.unpacked_ext_paths
                        .insert(ext.id.clone(), folder_path.clone());
                    if !is_private {
                        let _ = self
                            .storage
                            .upsert_unpacked_extension(&folder_path, ext.enabled);
                    }
                    self.request_extensions_list(None, None);
                }
                Err(err) => {
                    self.request_extensions_list(Some(window_id), Some(err));
                }
            },
            AppEvent::BrowsingDataCleared { window_id, message } => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.emit_chrome(&UiEvent::BrowsingDataCleared { message });
                }
            }
            AppEvent::ShieldBlocked {
                window_id,
                tab_id,
                kind,
            } => {
                self.handle_shield_blocked(window_id, tab_id, kind);
            }
            AppEvent::HttpsUpgrade {
                window_id,
                tab_id,
                upgraded_url,
            } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(tab) = win.tab_mut(tab_id) {
                        tab.url = upgraded_url.clone();
                        if let Some(wv) = &tab.webview {
                            let _ = wv.load_url(&upgraded_url);
                        }
                    }
                }
                self.buffer_https_upgrade(window_id, tab_id);
            }
            AppEvent::OpenUrlInNewTab {
                window_id,
                url,
                background,
            } => {
                self.open_link(window_id, url, !background);
            }
            AppEvent::OpenExternalUrl(url) => {
                if let Some(win_id) = self.preferred_external_window() {
                    self.open_tab(win_id, Some(url), true);
                    if let Some(win) = self.windows.get(&win_id) {
                        webview::bring_window_to_foreground(&win.window);
                    }
                } else {
                    let _ = self.create_window(target, false, Some(url));
                }
            }
            AppEvent::Shortcut {
                window_id,
                shortcut,
            } => {
                self.handle_shortcut(window_id, shortcut, target, control_flow);
            }
            AppEvent::FlushShieldsStats => {
                self.flush_pending_stats();
            }
            AppEvent::MemorySaverTick => {
                self.run_memory_saver_tick_inner(true);
            }
        }
    }
}

/// Entry point launching the multi-window `tao` event loop.
pub fn run(config: AppConfig) -> Result<(), String> {
    // Fast single-instance URL forwarding: when invoked by the OS as the default
    // browser (`brave-rust.exe "https://..."`), forward the URL(s) to the already
    // running instance in this profile and exit cleanly without spawning WebView2.
    if !config.startup_urls.is_empty()
        && try_forward_to_existing_instance(&config.data_dir, &config.startup_urls)
    {
        return Ok(());
    }

    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let (flush_tx, flush_rx) = mpsc::channel::<()>();

    let startup_urls = config.startup_urls.clone();
    let data_dir = config.data_dir.clone();
    let mut app = BrowserApp::new(config, proxy.clone(), flush_tx)?;
    app.instance_guard = start_single_instance_listener(&data_dir, proxy.clone());

    let first_url = startup_urls.first().cloned();
    let restore = first_url.is_none() && app.settings.startup_mode == "restore";
    let first_win_id = app.create_window(&event_loop, false, first_url)?;
    if restore {
        app.restore_previous_session(first_win_id, &event_loop);
    }
    for extra_url in startup_urls.into_iter().skip(1) {
        app.open_tab(first_win_id, Some(extra_url), true);
    }

    let _ = std::thread::Builder::new()
        .name("brave-scheduler".to_string())
        .spawn(move || {
            let mut next_mem_tick = Instant::now() + MEMORY_SAVER_TICK_INTERVAL;
            let mut pending_flush: Option<Instant> = None;

            loop {
                let now = Instant::now();
                let next_deadline = match pending_flush {
                    Some(flush_at) => flush_at.min(next_mem_tick),
                    None => next_mem_tick,
                };
                let wait = next_deadline.saturating_duration_since(now);

                match flush_rx.recv_timeout(wait) {
                    Ok(()) => {
                        if pending_flush.is_none() {
                            pending_flush = Some(Instant::now() + STATS_FLUSH_COALESCE_INTERVAL);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }

                let now = Instant::now();
                if pending_flush.is_some_and(|deadline| now >= deadline) {
                    pending_flush = None;
                    if proxy.send_event(AppEvent::FlushShieldsStats).is_err() {
                        break;
                    }
                }
                if now >= next_mem_tick {
                    next_mem_tick = now + MEMORY_SAVER_TICK_INTERVAL;
                    if proxy.send_event(AppEvent::MemorySaverTick).is_err() {
                        break;
                    }
                }
            }
        });

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                window_id: tao_id,
                event: win_event,
                ..
            } => {
                let Some(&window_id) = app.tao_to_win.get(&tao_id) else {
                    return;
                };

                match win_event {
                    WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                        let prefs = app.layout_prefs();
                        if let Some(win) = app.windows.get_mut(&window_id) {
                            win.sync_layout(prefs);
                            let is_max = win.window.is_maximized();
                            if is_max != win.last_maximized {
                                win.last_maximized = is_max;
                                webview::update_window_corners(
                                    &win.window,
                                    is_max || win.covers_screen(),
                                );
                                win.emit_chrome(&UiEvent::WindowStateChanged {
                                    is_maximized: is_max,
                                });
                            }
                        }
                        app.update_power_state();
                    }
                    WindowEvent::ThemeChanged(_) if app.settings.theme == "system" => {
                        app.apply_theme();
                    }
                    WindowEvent::Focused(focused) => {
                        if let Some(win) = app.windows.get_mut(&window_id) {
                            win.is_focused = focused;
                        }
                        app.update_power_state();
                    }
                    WindowEvent::CloseRequested => {
                        app.close_window(window_id, control_flow);
                    }
                    WindowEvent::ModifiersChanged(mods) => {
                        if let Some(win) = app.windows.get_mut(&window_id) {
                            win.modifiers = mods;
                        }
                    }
                    WindowEvent::KeyboardInput { event: key_ev, .. }
                        if key_ev.state == ElementState::Pressed =>
                    {
                        let mods = app
                            .windows
                            .get(&window_id)
                            .map(|w| w.modifiers)
                            .unwrap_or_default();
                        if let Some(shortcut) = match_tao_shortcut(key_ev.physical_key, mods) {
                            app.handle_shortcut(window_id, shortcut, target, control_flow);
                        }
                    }
                    _ => {}
                }
            }
            Event::UserEvent(app_event) => {
                app.handle_app_event(app_event, target, control_flow);
            }
            Event::MainEventsCleared => app.flush_pending_ui(),
            Event::LoopDestroyed => {
                app.flush_pending_stats();
                app.cleanup_instance_lock();
            }
            _ => {}
        }
    });
}

/// Removes `<data_dir>/instance.lock` on shutdown if it still belongs to this instance.
struct SingleInstanceGuard {
    lock_path: PathBuf,
    expected_content: String,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if let Ok(current) = std::fs::read_to_string(&self.lock_path) {
            if current.trim() == self.expected_content {
                let _ = std::fs::remove_file(&self.lock_path);
            }
        }
    }
}

fn generate_instance_token() -> String {
    let now_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();

    let mut h1 = RandomState::new().build_hasher();
    h1.write_u128(now_nanos);
    h1.write_u32(pid);
    let part1 = h1.finish();

    let mut h2 = RandomState::new().build_hasher();
    h2.write_u64(part1 ^ 0x9E37_79B9_7F4A_7C15);
    h2.write_usize(&part1 as *const u64 as usize);
    let part2 = h2.finish();

    format!("{part1:016x}{part2:016x}")
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn read_instance_lock(data_dir: &Path) -> Option<(u16, String)> {
    let raw = std::fs::read_to_string(data_dir.join(INSTANCE_LOCK_FILE)).ok()?;
    let trimmed = raw.trim();
    let (port_str, token) = trimmed.split_once(':')?;
    let port: u16 = port_str.parse().ok()?;
    if port == 0 || token.len() < 16 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some((port, token.to_string()))
}

/// Attempt to forward startup URL(s) to an already-running instance for `data_dir`.
/// Returns `true` only after the running instance verifies the session token and replies `OK`.
fn try_forward_to_existing_instance(data_dir: &Path, urls: &[String]) -> bool {
    if urls.is_empty() {
        return false;
    }
    let Some((port, token)) = read_instance_lock(data_dir) else {
        return false;
    };

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(250)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(INSTANCE_IPC_TIMEOUT));
    let _ = stream.set_write_timeout(Some(INSTANCE_IPC_TIMEOUT));

    let mut payload = format!("TOKEN {token}\n");
    for url in urls {
        let clean = url.trim();
        if !clean.is_empty() && !clean.contains('\n') && !clean.contains('\r') {
            payload.push_str("OPEN ");
            payload.push_str(clean);
            payload.push('\n');
        }
    }
    payload.push_str("END\n");

    if stream.write_all(payload.as_bytes()).is_err() || stream.flush().is_err() {
        return false;
    }

    let mut reader = BufReader::new(stream.take(64));
    let mut reply = String::new();
    match reader.read_line(&mut reply) {
        Ok(n) if n > 0 => reply.trim() == "OK",
        _ => false,
    }
}

fn start_single_instance_listener(
    data_dir: &Path,
    proxy: EventLoopProxy<AppEvent>,
) -> Option<SingleInstanceGuard> {
    start_single_instance_listener_with(data_dir, move |url| {
        let _ = proxy.send_event(AppEvent::OpenExternalUrl(url));
    })
}

fn start_single_instance_listener_with<F>(data_dir: &Path, on_url: F) -> Option<SingleInstanceGuard>
where
    F: Fn(String) + Send + 'static,
{
    let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let token = generate_instance_token();
    let content = format!("{port}:{token}");
    let lock_path = data_dir.join(INSTANCE_LOCK_FILE);

    if let Some(parent) = lock_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&lock_path, &content).is_err() {
        return None;
    }

    let expected_token = token;
    let _ = std::thread::Builder::new()
        .name("brave-instance-ipc".to_string())
        .spawn(move || {
            for incoming in listener.incoming() {
                let Ok(mut stream) = incoming else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(INSTANCE_IPC_TIMEOUT));
                let _ = stream.set_write_timeout(Some(INSTANCE_IPC_TIMEOUT));

                let mut authed = false;
                let mut urls = Vec::new();
                {
                    let reader = BufReader::new((&stream).take(INSTANCE_IPC_MAX_BYTES));
                    for (idx, line_res) in reader.lines().enumerate() {
                        let Ok(line) = line_res else {
                            break;
                        };
                        if idx == 0 {
                            let Some(presented) = line.strip_prefix("TOKEN ") else {
                                break;
                            };
                            if !constant_time_eq(presented.as_bytes(), expected_token.as_bytes()) {
                                break;
                            }
                            authed = true;
                        } else if line == "END" {
                            break;
                        } else if let Some(raw_url) = line.strip_prefix("OPEN ") {
                            if let Some(valid) = config::parse_startup_url(raw_url) {
                                urls.push(valid);
                            }
                        }
                    }
                }

                if authed {
                    for url in urls {
                        on_url(url);
                    }
                    let _ = stream.write_all(b"OK\n");
                    let _ = stream.flush();
                }
            }
        });

    Some(SingleInstanceGuard {
        lock_path,
        expected_content: content,
    })
}

/// Keys the native window sees itself, when no WebView has focus.
fn match_tao_shortcut(code: KeyCode, mods: ModifiersState) -> Option<BrowserShortcut> {
    let vk = match code {
        KeyCode::KeyB => 'B' as u32,
        KeyCode::KeyD => 'D' as u32,
        KeyCode::KeyF => 'F' as u32,
        KeyCode::KeyH => 'H' as u32,
        KeyCode::KeyI => 'I' as u32,
        KeyCode::KeyJ => 'J' as u32,
        KeyCode::KeyL => 'L' as u32,
        KeyCode::KeyM => 'M' as u32,
        KeyCode::KeyN => 'N' as u32,
        KeyCode::KeyO => 'O' as u32,
        KeyCode::KeyP => 'P' as u32,
        KeyCode::KeyR => 'R' as u32,
        KeyCode::KeyT => 'T' as u32,
        KeyCode::KeyW => 'W' as u32,
        KeyCode::Digit0 | KeyCode::Numpad0 => '0' as u32,
        KeyCode::Digit1 => '1' as u32,
        KeyCode::Digit2 => '2' as u32,
        KeyCode::Digit3 => '3' as u32,
        KeyCode::Digit4 => '4' as u32,
        KeyCode::Digit5 => '5' as u32,
        KeyCode::Digit6 => '6' as u32,
        KeyCode::Digit7 => '7' as u32,
        KeyCode::Digit8 => '8' as u32,
        KeyCode::Digit9 => '9' as u32,
        KeyCode::Tab => 0x09,
        KeyCode::ArrowLeft => 0x25,
        KeyCode::ArrowRight => 0x27,
        KeyCode::Delete => 0x2E,
        KeyCode::NumpadAdd => 0x6B,
        KeyCode::NumpadSubtract => 0x6D,
        KeyCode::F4 => 0x73,
        KeyCode::F5 => 0x74,
        KeyCode::F11 => 0x7A,
        KeyCode::F12 => 0x7B,
        KeyCode::Equal => 0xBB,
        KeyCode::Minus => 0xBD,
        _ => return None,
    };
    webview::match_shortcut(vk, mods.control_key(), mods.shift_key(), mods.alt_key())
}

fn is_valid_favicon_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("data:")
}

fn fallback_favicon_url(page_url: &str) -> Option<String> {
    let parsed = url::Url::parse(page_url).ok()?;
    match parsed.scheme() {
        "http" | "https" => {}
        _ => return None,
    }
    let host = parsed.host_str()?;
    match parsed.port() {
        Some(port) => Some(format!("{}://{}:{}/favicon.ico", parsed.scheme(), host, port)),
        None => Some(format!("{}://{}/favicon.ico", parsed.scheme(), host)),
    }
}

/// Logical page bounds `(x, y, width, height)`: what is left after the toolbar, the
/// tab sidebar or tab strip, an open side panel and, in a restored window, the frame
/// that doubles as the resize border.
fn compute_content_bounds(
    win_w: f64,
    win_h: f64,
    prefs: LayoutPrefs,
    side_panel_open: bool,
    maximized: bool,
) -> (f64, f64, f64, f64) {
    let inset = if maximized { 0.0 } else { PAGE_INSET as f64 };
    let (left, top) = match (prefs.vertical_tabs, prefs.sidebar_collapsed) {
        (true, false) => (SIDEBAR_WIDTH as f64, TOOLBAR_HEIGHT as f64),
        (true, true) => (SIDEBAR_COLLAPSED_WIDTH as f64, TOOLBAR_HEIGHT as f64),
        (false, _) => (inset, (TOOLBAR_HEIGHT + TOP_TABS_HEIGHT) as f64),
    };
    let top = if prefs.bookmarks_bar {
        top + f64::from(BOOKMARKS_BAR_HEIGHT)
    } else {
        top
    };
    let right = if side_panel_open {
        SIDE_PANEL_WIDTH as f64
    } else {
        inset
    };
    (
        left,
        top,
        (win_w - left - right).max(0.0),
        (win_h - top - inset).max(0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_bounds_follow_layout_panel_and_window_state() {
        let bounds = |vertical_tabs, sidebar_collapsed, panel, maximized| {
            let prefs = LayoutPrefs {
                bookmarks_bar: false,
                vertical_tabs,
                sidebar_collapsed,
            };
            compute_content_bounds(1280.0, 820.0, prefs, panel, maximized)
        };
        // Vertical tabs: sidebar on the left, frame on the right and bottom.
        assert_eq!(bounds(true, false, false, false), (224.0, 44.0, 1050.0, 770.0));
        assert_eq!(bounds(true, true, false, false), (48.0, 44.0, 1226.0, 770.0));
        // The docked panel replaces the right frame.
        assert_eq!(bounds(true, false, true, false), (224.0, 44.0, 716.0, 770.0));
        // Tabs on top ignore the sidebar setting.
        assert_eq!(bounds(false, true, false, false), (6.0, 82.0, 1268.0, 732.0));
        // Maximized: the page runs to the screen edges.
        assert_eq!(bounds(false, false, false, true), (0.0, 82.0, 1280.0, 738.0));

        // The bookmarks bar takes its height off the top.
        let prefs = LayoutPrefs {
            bookmarks_bar: true,
            vertical_tabs: false,
            sidebar_collapsed: false,
        };
        assert_eq!(
            compute_content_bounds(1280.0, 820.0, prefs, false, false),
            (6.0, 114.0, 1268.0, 700.0)
        );

        // A tiny window clamps instead of going negative.
        let prefs = LayoutPrefs {
            bookmarks_bar: false,
            vertical_tabs: true,
            sidebar_collapsed: false,
        };
        let (_, _, w, h) = compute_content_bounds(200.0, 40.0, prefs, true, false);
        assert_eq!((w, h), (0.0, 0.0));
    }

    #[test]
    fn favicon_helpers_validate_and_fallback_cleanly() {
        assert!(is_valid_favicon_url("https://github.com/favicon.ico"));
        assert!(is_valid_favicon_url("data:image/png;base64,AAAA"));
        assert!(!is_valid_favicon_url("javascript:alert(1)"));
        assert!(!is_valid_favicon_url(""));

        assert_eq!(
            fallback_favicon_url("https://github.com/brave/adblock-rust"),
            Some("https://github.com/favicon.ico".to_string())
        );
        assert_eq!(
            fallback_favicon_url("http://localhost:3000/app"),
            Some("http://localhost:3000/favicon.ico".to_string())
        );
        assert_eq!(fallback_favicon_url("brave://newtab"), None);
    }

    #[test]
    fn single_instance_forwarding_and_token_validation() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "brave_rust_single_instance_test_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let lock_path = tmp_dir.join(INSTANCE_LOCK_FILE);
        let _ = std::fs::remove_file(&lock_path);

        let (tx, rx) = mpsc::channel::<String>();
        let guard = start_single_instance_listener_with(&tmp_dir, move |url| {
            let _ = tx.send(url);
        })
        .expect("listener should start");
        assert!(lock_path.exists(), "instance.lock must be created");

        // 1. Valid forwarding with matching token succeeds and delivers URLs.
        let forwarded = try_forward_to_existing_instance(
            &tmp_dir,
            &[
                "https://open.spotify.com/".to_string(),
                "https://example.com/docs".to_string(),
            ],
        );
        assert!(forwarded, "valid token forwarding should succeed");
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).as_deref(),
            Ok("https://open.spotify.com/")
        );
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).as_deref(),
            Ok("https://example.com/docs")
        );

        // 2. Wrong token is rejected without forwarding.
        let (port, _token) = read_instance_lock(&tmp_dir).expect("lock readable");
        let mut bad_client = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        let _ = bad_client.set_read_timeout(Some(Duration::from_millis(300)));
        let _ = bad_client.write_all(b"TOKEN 00000000000000000000000000000000\nOPEN https://evil.example/\nEND\n");
        let _ = bad_client.flush();
        let mut reply = String::new();
        let _ = BufReader::new(bad_client).read_line(&mut reply);
        assert_ne!(reply.trim(), "OK", "wrong token must not receive OK");
        assert!(rx.try_recv().is_err(), "wrong token must not forward URL");

        // 3. Dropping guard cleans up instance.lock.
        drop(guard);
        assert!(!lock_path.exists(), "instance.lock must be cleaned up on drop");

        // 4. Stale/missing lock returns false cleanly.
        assert!(!try_forward_to_existing_instance(
            &tmp_dir,
            &["https://example.com/".to_string()]
        ));

        let _ = std::fs::remove_dir(&tmp_dir);
    }
}
