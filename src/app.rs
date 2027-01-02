//! The browser: its windows, the event loop and the commands of the browser UI. Each
//! area of work lives in a module of its own that extends [`BrowserApp`].

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use tao::dpi::LogicalSize;
use tao::event::{ElementState, Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::keyboard::{KeyCode, ModifiersState};
use tao::window::{Fullscreen, ResizeDirection, Theme, Window, WindowBuilder};
use wry::Rect;

use crate::bar::{Bar, Say};
use crate::config::{self, AppConfig};
use crate::guard::Guard;
use crate::icons::Icons;
use crate::instance::{self, Request};
use crate::memory_saver::MemorySaver;
use crate::passwords;
use crate::shields::{self, ShieldsEngine};
use crate::shortcuts::{BrowserShortcut, Keymap};
use crate::storage::Storage;
use crate::types::{
    AppSettings, EngineInfo, IpcCommand, NtpSection, OverlayRect, SessionTab, SessionWindow, ShieldStats, SidePanelKind,
    TabId, UiEvent, WindowId, BOOKMARKS_BAR_HEIGHT, NEWTAB_URL, PAGE_INSET,
    SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, SIDE_PANEL_WIDTH, TOOLBAR_HEIGHT, TOP_TABS_HEIGHT,
};
use crate::webview::{
    self, Appearance, ChildWebView, Crash, PageEvent, PageTheme, WebViewProfilePool, ZOrder,
};
use crate::safety::{self, Repair};
use crate::ui::look;
use crate::{draw, engine_prefs, log_error, log_info, setup, shortcuts, timeline, ui, updates as releases};

mod downloads;
mod extensions;
mod first_look;
mod feed;
mod homepage;
mod icons;
mod logins;
mod memory;
mod pages;
mod privacy;
mod privacy_page;
mod shields_ui;
mod former;
mod gaming;
mod recovery;
mod standby;
mod strip;
mod tabs;
mod trail;
mod updates;
mod welcome;

use strip::{TabState, TabStrip};

const DEFAULT_WINDOW_WIDTH: f64 = 1280.0;
const DEFAULT_WINDOW_HEIGHT: f64 = 820.0;
const MIN_WINDOW_WIDTH: f64 = 640.0;
const MIN_WINDOW_HEIGHT: f64 = 420.0;
const MAX_OVERLAYS: usize = 8;
/// Clearing data on the way out must not keep a closed window's process around.
const MAX_CLEANUP_TIME: Duration = Duration::from_secs(4);
const AFTER_FIRST_PAINT: Duration = Duration::from_millis(250);
const CLOSE_AGAIN_WITHIN: Duration = Duration::from_secs(8);

type Target = EventLoopWindowTarget<AppEvent>;
type Job = Box<dyn FnOnce(&mut BrowserApp) + Send>;

enum AppEvent {
    Page { tab_id: TabId, event: PageEvent },
    Ipc { window_id: WindowId, raw: String },
    Bar { window_id: WindowId, say: Say },
    Shortcut { window_id: WindowId, shortcut: BrowserShortcut },
    /// Another launch of this profile hands over what it was asked to do.
    Launch(Request),
    /// Finish something that was started on another thread or in the engine.
    Run(Job),
}

/// `(x, y, width, height)` in logical px.
type Area = (f64, f64, f64, f64);

/// The settings that decide where the page sits in the window.
#[derive(Clone, Copy)]
struct LayoutPrefs {
    /// `--radius` in `chrome.css`.
    corner: f64,
    bookmarks_bar: bool,
    vertical_tabs: bool,
    sidebar_collapsed: bool,
}

struct ClosedTab {
    tab: SessionTab,
    index: usize,
}

struct BrowserWindow {
    tao_id: tao::window::WindowId,
    /// Before the window, which would take its parts with it.
    bar: Bar,
    window: Window,
    is_private: bool,
    chrome: ChildWebView,
    tabs: TabStrip,
    popup: Option<extensions::Popup>,
    /// The extension whose popup was dismissed last. Pressing its button again takes
    /// focus from the popup first, which must not open it anew.
    popup_closed: Option<(String, Instant)>,
    side_panel: SidePanelKind,
    overlays: Vec<OverlayRect>,
    closed_tabs: Vec<ClosedTab>,
    last_maximized: bool,
    /// Fullscreen requested by the user (F11).
    is_fullscreen: bool,
    /// Fullscreen requested by the active page, for example by a video player.
    page_fullscreen: bool,
    is_focused: bool,
    is_closing: bool,
    modifiers: ModifiersState,
    ui_page: RefCell<UiPage>,
    /// The state that the UI's page starts with, taken when the page is served.
    boot: Arc<Mutex<String>>,
    /// The picture kept for the next start is out of date; this is what a new one shows.
    wanted_picture: Option<crate::start_picture::Key>,
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl BrowserWindow {
    /// Whether the page of the browser with this title is on screen.
    fn shows_builtin(&self, title: &str) -> bool {
        let shown = self.tabs.shown();
        let mut shown = shown.iter().filter_map(|id| self.tabs.get(*id));
        shown.any(|t| webview::builtin_page_title(&t.url) == Some(title))
    }

    fn logical_size(&self) -> Option<(f64, f64)> {
        let phys = self.window.inner_size();
        if phys.width == 0 || phys.height == 0 {
            return None;
        }
        let logical: LogicalSize<f64> = phys.to_logical(self.scale());
        Some((logical.width, logical.height))
    }

    fn scale(&self) -> f64 {
        self.window.scale_factor().max(0.5)
    }

    fn chrome_rect(&self) -> Option<Rect> {
        let (w, h) = self.logical_size()?;
        Some(webview::make_logical_rect(0.0, 0.0, w, h))
    }

    fn covers_screen(&self) -> bool {
        self.is_fullscreen || self.page_fullscreen
    }

    fn content_bounds(&self, prefs: LayoutPrefs) -> Option<Area> {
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

    /// Where each tab on screen goes.
    fn panes(&self, prefs: LayoutPrefs) -> Vec<(TabId, Area)> {
        let (Some(all), Some(active)) = (self.content_bounds(prefs), self.tabs.active) else {
            return Vec::new();
        };
        match self.tabs.split_of(active) {
            Some(split) if !self.page_fullscreen => {
                let (left, right) = split_area(all, split.ratio);
                vec![(split.left, left), (split.right, right)]
            }
            _ => vec![(active, all)],
        }
    }

    fn sync_layout(&self, prefs: LayoutPrefs) {
        let Some(chrome_rect) = self.chrome_rect() else {
            return;
        };
        self.place_bar();
        let _ = self.chrome.set_bounds(chrome_rect);
        self.chrome.set_z_order(ZOrder::Bottom);
        for (id, area) in self.panes(prefs) {
            if let Some(view) = self.tabs.get(id).and_then(|t| t.view.as_ref()) {
                let (x, y, w, h) = area;
                let _ = view.web.set_bounds(webview::make_logical_rect(x, y, w, h));
                self.shape_page(&view.web, area, prefs.corner);
                view.web.set_z_order(ZOrder::Top);
            }
        }
        // A page that fills the screen lies above the other half of a split view.
        if let (true, Some(web)) = (self.page_fullscreen, self.active_view()) {
            web.set_z_order(ZOrder::Top);
        }
    }

    fn place_bar(&self) {
        let size = self.window.inner_size();
        self.bar.place((size.width, size.height), self.scale(), self.window.is_maximized(), self.covers_screen());
        self.bar.set_overlays(&self.overlays);
    }

    /// Re-cut the bar and the pages after only the overlays changed.
    fn sync_overlays(&self, prefs: LayoutPrefs) {
        self.bar.set_overlays(&self.overlays);
        for (id, area) in self.panes(prefs) {
            if let Some(view) = self.tabs.get(id).and_then(|t| t.view.as_ref()) {
                self.shape_page(&view.web, area, prefs.corner);
            }
        }
    }

    fn shape_page(&self, web: &ChildWebView, (x, y, w, h): Area, corner: f64) {
        let scale = self.scale();
        let px = |v: f64| (v * scale).round() as i32;
        let radius = if self.covers_screen() || self.window.is_maximized() {
            0
        } else {
            px(corner)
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
        web.set_shape(px(w), px(h), radius, &holes);
    }

    /// Give the page or, when there is none, the browser UI keyboard focus.
    fn focus_content(&self) {
        let view = self.active_view();
        if view.is_some() || matches!(*self.ui_page.borrow(), UiPage::Ready) {
            let _ = view.unwrap_or(&self.chrome).focus();
        }
    }

    fn active_view(&self) -> Option<&ChildWebView> {
        Some(&self.tabs.active_tab()?.view.as_ref()?.web)
    }

    fn active_url(&self) -> &str {
        self.tabs.active_tab().map_or(NEWTAB_URL, |t| &t.url)
    }

    fn emit(&self, event: &UiEvent) {
        self.bar.take(event);
        let script = match ui::ui_event_script(event) {
            Ok(script) => script,
            Err(e) => {
                log_error!("could not encode a UI event: {e}");
                return;
            }
        };
        match &mut *self.ui_page.borrow_mut() {
            UiPage::Loading(waiting) => waiting.push(script),
            UiPage::Ready => {
                let _ = self.chrome.evaluate_script(&script);
            }
        }
    }
}

/// How far the page that draws the browser's UI is.
enum UiPage {
    /// It cannot take events yet, so they wait here.
    Loading(Vec<String>),
    Ready,
}

/// What a new window starts with.
enum FirstTab {
    Open(Option<String>),
    /// The caller fills it.
    Nothing,
    /// The same, with a tab dragged out of another window.
    Detached,
    /// Nobody sees this window yet, see `standby.rs`.
    Unseen,
}

struct BrowserApp {
    icons: Icons,
    site_icons: icons::SiteIcons,
    /// Names of the former profiles that this start brought over.
    is_first_start: bool,
    merged: Vec<String>,
    /// The user has to hear about it.
    repair: Option<Repair>,
    config: AppConfig,
    storage: Storage,
    shields: ShieldsEngine,
    lists: shields_ui::Lists,
    keeps_lists: bool,
    /// Origins that were open and whose data goes with their last tab.
    to_forget: HashSet<String>,
    guard: Guard,
    memory_saver: MemorySaver,
    settings: AppSettings,
    /// What the engine was started with.
    engine_settings: AppSettings,
    stats: ShieldStats,
    pending_ui: RefCell<feed::PendingUi>,
    pending_stats: feed::PendingStats,
    unsaved: feed::Unsaved,
    /// Open tabs changed since the session was last written.
    session_dirty: Cell<bool>,
    /// Windows of the previous run, until restored or cleared.
    previous_session: Vec<SessionWindow>,
    /// Processes are currently running in Windows' efficiency mode.
    pace: gaming::Pace,
    gaming: gaming::Gaming,
    shared_wallpaper_file: Arc<RwLock<Option<String>>>,
    wallpaper_version: u64,
    weather: Option<homepage::CachedWeather>,
    timers: mpsc::Sender<(Instant, Job)>,
    pool: WebViewProfilePool,
    spares: HashMap<WindowId, pages::Spare>,
    /// Numbers that pages had before they got the tab they are in now.
    renamed: HashMap<TabId, TabId>,
    /// What pages reported before they had a tab.
    late_reports: Vec<(TabId, PageEvent)>,
    proxy: EventLoopProxy<AppEvent>,
    windows: HashMap<WindowId, BrowserWindow>,
    /// Kept out of sight so that opening the browser again takes no time.
    standby: Option<(WindowId, BrowserWindow)>,
    is_ticking: bool,
    tao_to_win: HashMap<tao::window::WindowId, WindowId>,
    downloads: downloads::Downloads,
    extensions: extensions::Extensions,
    asked: Vec<privacy::Ask>,
    logins: logins::LoginState,
    cpu: webview::CpuMeter,
    /// New for every run, so sites cannot link one session to the next.
    fingerprint_salt: u64,
    instance_guard: Option<instance::Guard>,
    next_window_id: u64,
    next_tab_id: u64,
    next_group_id: u64,
    /// The session is saved and every window is on its way out.
    is_exiting: bool,
    is_done: bool,
    started_at: Instant,
    ui_crashes: Vec<Instant>,
    /// Looked up when the first window is there.
    engine_info: OnceCell<EngineInfo>,
    /// When the user was told that closing stops running downloads.
    warned_at: Option<Instant>,
    updates: updates::Updates,
}

impl BrowserApp {
    fn new(
        config: AppConfig,
        Prepared {
            storage,
            is_first_start,
            repair,
            merged,
            settings,
            mut pool,
            shields,
        }: Prepared,
        proxy: EventLoopProxy<AppEvent>,
        timers: mpsc::Sender<(Instant, Job)>,
    ) -> Self {
        webview::set_shortcuts(Keymap::new(&settings.shortcuts));
        shields.set_default_level(settings.shields_level());
        shields.set_own_rules(&settings.own_filters);
        shields.set_rules(storage.list_site_rules().unwrap_or_default());
        let guard = Guard::new(
            shields.clone(),
            storage.list_site_permissions().unwrap_or_default(),
        );
        guard.apply(&settings);

        pool.set_theme(PageTheme::from_setting(&settings.theme));
        let downloads = downloads::Downloads::new(
            storage.list_downloads().unwrap_or_default(),
            &config.downloads_dir(),
        );

        Self {
            memory_saver: MemorySaver::from_settings(&settings),
            shared_wallpaper_file: Arc::new(RwLock::new(settings.custom_wallpaper_file.clone())),
            stats: storage.get_stats().unwrap_or_default(),
            is_first_start,
            merged,
            repair,
            lists: shields_ui::Lists::default(),
            keeps_lists: false,
            // Those of a browser that was closed with the site still open.
            to_forget: shields
                .forgotten_sites()
                .iter()
                .flat_map(|site| [format!("https://{site}"), format!("http://{site}")])
                .collect(),
            previous_session: storage.get_session().unwrap_or_default(),
            icons: Icons::new(&config.data_dir),
            site_icons: icons::SiteIcons::new(storage.list_site_icons().unwrap_or_default()),
            fingerprint_salt: RandomState::new().build_hasher().finish(),
            engine_settings: settings.clone(),
            config,
            storage,
            shields,
            guard,
            settings,
            pending_ui: RefCell::default(),
            pending_stats: feed::PendingStats::default(),
            unsaved: feed::Unsaved::default(),
            session_dirty: Cell::new(false),
            pace: gaming::Pace::default(),
            gaming: gaming::Gaming::default(),
            wallpaper_version: 1,
            weather: None,
            timers,
            pool,
            spares: HashMap::new(),
            renamed: HashMap::new(),
            late_reports: Vec::new(),
            standby: None,
            is_ticking: false,
            proxy,
            windows: HashMap::new(),
            tao_to_win: HashMap::new(),
            downloads,
            extensions: extensions::Extensions::default(),
            asked: Vec::new(),
            logins: logins::LoginState::default(),
            cpu: webview::CpuMeter::default(),
            instance_guard: None,
            next_window_id: 1,
            next_tab_id: 1,
            next_group_id: 1,
            is_exiting: false,
            is_done: false,
            started_at: Instant::now(),
            ui_crashes: Vec::new(),
            engine_info: OnceCell::new(),
            warned_at: None,
            updates: updates::Updates::default(),
        }
    }

    // ---- Work that finishes later --------------------------------------------------

    /// Run `job` on the event loop once `delay` has passed.
    fn after(&self, delay: Duration, job: impl FnOnce(&mut Self) + Send + 'static) {
        let _ = self.timers.send((Instant::now() + delay, Box::new(job)));
    }

    /// A callback for the engine or another thread that continues on the event loop.
    fn then<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Self, T) + Send + 'static,
    ) -> impl FnOnce(T) + Send + 'static {
        let proxy = self.proxy.clone();
        move |value| {
            let _ = proxy.send_event(AppEvent::Run(Box::new(move |app| job(app, value))));
        }
    }

    /// Do something slow on a thread of its own and carry on with its result.
    fn work<T: Send + 'static>(
        &self,
        slow: impl FnOnce() -> T + Send + 'static,
        job: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        let done = self.then(job);
        std::thread::spawn(move || done(slow()));
    }

    // ---- Small helpers -------------------------------------------------------------

    fn emit_to(&self, window_id: WindowId, event: &UiEvent) {
        if let Some(win) = self.windows.get(&window_id) {
            win.emit(event);
        }
    }

    fn emit_to_all(&self, event: &UiEvent) {
        for win in self.windows.values() {
            win.emit(event);
        }
    }

    fn say(&self, window_id: WindowId, message: impl Into<String>) {
        let message = message.into();
        self.emit_to(window_id, &UiEvent::Toast { message });
    }

    /// Whether the database took a change. If not, the user has to know: what they see
    /// would otherwise not be what is kept.
    fn stored<T>(&self, result: rusqlite::Result<T>) -> bool {
        if let Err(e) = &result {
            log_error!("the database refused a change: {e}");
            self.emit_to_all(&UiEvent::Toast {
                message: "That could not be saved. Is the disk full?".to_string(),
            });
        }
        result.is_ok()
    }

    fn window_ids(&self) -> Vec<WindowId> {
        let mut ids: Vec<_> = self.windows.keys().copied().collect();
        ids.sort_unstable_by_key(|id| id.0);
        ids
    }

    fn is_private(&self, window_id: WindowId) -> bool {
        self.windows.get(&window_id).is_some_and(|w| w.is_private)
    }

    /// Any window of the normal profile, preferring the one in use.
    fn normal_window(&self) -> Option<(WindowId, &BrowserWindow)> {
        self.windows
            .iter()
            .filter(|(_, w)| !w.is_private && !w.is_closing)
            .max_by_key(|(id, w)| (w.is_focused, id.0))
            .map(|(id, w)| (*id, w))
    }

    fn active_view(&self, window_id: WindowId) -> Option<&ChildWebView> {
        self.windows.get(&window_id)?.active_view()
    }

    fn active_tab_id(&self, window_id: WindowId) -> Option<TabId> {
        self.windows.get(&window_id)?.tabs.active
    }

    fn window_of(&self, tab_id: TabId) -> Option<WindowId> {
        self.windows
            .iter()
            .find(|(_, w)| w.tabs.get(tab_id).is_some())
            .map(|(id, _)| *id)
    }

    fn tab_mut(&mut self, tab_id: TabId) -> Option<&mut TabState> {
        self.windows
            .values_mut()
            .find_map(|w| w.tabs.get_mut(tab_id))
    }

    fn alloc_tab_id(&mut self) -> TabId {
        self.next_tab_id += 1;
        TabId(self.next_tab_id - 1)
    }

    fn layout_prefs(&self) -> LayoutPrefs {
        LayoutPrefs {
            corner: self.settings.corner_radius(),
            bookmarks_bar: self.settings.show_bookmarks_bar,
            vertical_tabs: self.settings.uses_vertical_tabs(),
            sidebar_collapsed: self.settings.sidebar_collapsed,
        }
    }

    // ---- Windows -------------------------------------------------------------------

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
        let tint = self.settings.tint.then(|| self.settings.accent_rgb(dark));
        Appearance {
            dark: dark || is_private,
            is_private,
            shades: look::for_window(&self.settings.look, dark, is_private, tint),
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
            win.bar.set_look(look);
            for view in win.tabs.iter().filter_map(|t| t.view.as_ref()) {
                view.web.set_theme(theme, win.is_private, webview::PAGE_WHITE);
            }
        }
    }

    fn create_window(
        &mut self,
        target: &Target,
        is_private: bool,
        first: FirstTab,
    ) -> Result<WindowId, String> {
        let window_id = WindowId(self.next_window_id);
        self.next_window_id += 1;

        let is_seen = !matches!(first, FirstTab::Unseen);
        let fills_screen = self.settings.start_maximized && is_seen && !matches!(first, FirstTab::Detached);
        let builder = WindowBuilder::new()
            .with_title(if is_private {
                "Brave Rust — Private"
            } else {
                "Brave Rust"
            })
            .with_decorations(false)
            .with_theme(self.native_theme(is_private))
            .with_resizable(true)
            .with_visible(is_seen)
            .with_maximized(fills_screen)
            .with_inner_size(LogicalSize::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT))
            .with_min_inner_size(LogicalSize::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT));
        let window = builder
            .build(target)
            .map_err(|e| format!("failed to build window: {e}"))?;

        let appearance = self.appearance_of(&window, is_private);
        webview::apply_window_polish(&window, appearance);
        let logical: LogicalSize<f64> = window
            .inner_size()
            .to_logical(window.scale_factor().max(0.5));
        let shows_ntp = matches!(first, FirstTab::Open(None)) && !is_private;
        let wanted_picture = is_seen.then(|| self.sketch_window(&window, appearance, logical, shows_ntp)).flatten();
        timeline::mark("window");
        // The engine has no need of this thread while it makes the page of the interface.
        let bar = webview::Meanwhile::new(&window, self.plan_bar(window_id, &window, appearance, &first));

        let pictures = self.picture_loader();
        let (ipc, keys) = (self.proxy.clone(), self.proxy.clone());
        let boot: Arc<Mutex<String>> = Arc::default();
        let (page, state) = (ui::render_chrome_page(&self.settings, is_private, wanted_picture.is_some()), Arc::clone(&boot));
        let chrome = ChildWebView::create_chrome(
            &window,
            &mut self.pool,
            || bar.start(),
            appearance,
            webview::make_logical_rect(0.0, 0.0, logical.width, logical.height),
            move || {
                let state = state.lock().map(|mut s| std::mem::take(&mut *s));
                ui::with_boot_state(&page, &state.unwrap_or_default())
            },
            pictures,
            move |raw| {
                let _ = ipc.send_event(AppEvent::Ipc { window_id, raw });
            },
            move |shortcut| {
                let _ = keys.send_event(AppEvent::Shortcut {
                    window_id,
                    shortcut,
                });
            },
        )
        .map_err(|e| format!("failed to build the browser UI: {e}"))?;
        let bar = bar.finish()?;
        self.watch_ui(window_id, &chrome);

        self.tao_to_win.insert(window.id(), window_id);
        self.windows.insert(
            window_id,
            BrowserWindow {
                tao_id: window.id(),
                last_maximized: window.is_maximized(),
                bar,
                window,
                is_private,
                chrome,
                tabs: TabStrip::default(),
                popup: None,
                popup_closed: None,
                side_panel: SidePanelKind::None,
                overlays: Vec::new(),
                closed_tabs: Vec::new(),
                is_fullscreen: false,
                page_fullscreen: false,
                is_focused: true,
                is_closing: false,
                modifiers: ModifiersState::empty(),
                ui_page: RefCell::new(UiPage::Loading(Vec::new())),
                boot,
                wanted_picture,
            },
        );
        if let FirstTab::Open(input) = first {
            self.open_tab(window_id, input, true);
        }
        self.prepare_boot(window_id);
        Ok(window_id)
    }

    fn new_window(&mut self, target: &Target, is_private: bool, input: Option<String>) {
        if !is_private && self.wake_standby(input.clone()).is_some() {
            return;
        }
        if let Err(e) = self.create_window(target, is_private, FirstTab::Open(input)) {
            log_error!("{e}");
        }
    }

    fn close_window(&mut self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        if win.is_closing {
            return;
        }
        let is_private = win.is_private;
        if self.windows.len() == 1 && self.warn_about_downloads(window_id) {
            return;
        }
        self.flush_stats();
        self.save_stats();

        // The last normal window is the session to come back to; any other window
        // that closes simply leaves it.
        let last_normal =
            !is_private && self.windows.values().filter(|w| !w.is_private).count() == 1;
        if last_normal && !self.is_exiting {
            self.save_session();
        } else {
            self.session_dirty.set(true);
        }

        let kinds = &self.settings.privacy.clear_on_exit;
        if last_normal && !kinds.is_empty() {
            let has = |kind: &str| kinds.iter().any(|k| k == kind);
            let (history, cache, cookies) = (has("history"), has("cache"), has("cookies"));
            if history {
                self.stored(self.storage.clear_history(None));
                self.stored(self.storage.forget_reports(None));
                self.forget_icons(None);
                safety::forget_damaged(&self.config.db_path());
                self.forget_sessions();
            }
            if let Some(win) = self.windows.get_mut(&window_id) {
                win.is_closing = true;
                win.window.set_visible(false);
            }
            let done = self.then(move |app, result: Result<(), String>| {
                if let Err(e) = result {
                    log_error!("data could not be cleared on exit: {e}");
                }
                app.remove_window(window_id);
            });
            if let Some(win) = self.windows.get(&window_id) {
                win.chrome.clear_browsing_data(history, cache, cookies, None, done);
            }
            self.after(MAX_CLEANUP_TIME, move |app| app.remove_window(window_id));
            return;
        }
        self.remove_window(window_id);
    }

    fn remove_window(&mut self, window_id: WindowId) {
        let Some(win) = self.windows.remove(&window_id) else {
            return;
        };
        self.drop_spare(window_id);
        for tab in win.tabs.iter() {
            self.withdraw_permissions(tab.id);
        }
        if win.is_private && !self.windows.values().any(|w| w.is_private) {
            self.guard.forget_private();
            self.icons.forget_private();
            self.forget_private_downloads();
        }
        let tao_id = win.tao_id;
        let is_last = self.windows.is_empty() && self.standby.is_none();
        if !(is_last && self.stand_by(window_id, win)) {
            self.tao_to_win.remove(&tao_id);
        }
        self.is_done = self.windows.is_empty() && (self.standby.is_none() || self.is_exiting);
    }

    /// Close everything, keeping the open tabs for next time.
    fn exit(&mut self) {
        self.flush_stats();
        self.save_session();
        self.is_exiting = true;
        self.forget_copied();
        let mut ids = self.window_ids();
        // Normal windows last, so that what is cleared on exit goes with them.
        ids.sort_by_key(|id| !self.is_private(*id));
        for id in ids {
            self.close_window(id);
        }
    }

    /// Start again with the same tabs, to apply settings that the engine reads once.
    fn restart(&mut self, window_id: WindowId) {
        self.flush_stats();
        self.save_session();
        let pid = std::process::id();
        let args = ["--restore".to_string(), format!("--wait-for={pid}")];
        match self.launch(&args) {
            Ok(()) => self.is_done = true,
            Err(e) => {
                log_error!("restart failed: {e}");
                self.say(window_id, "Please close and open the browser yourself");
            }
        }
    }

    fn toggle_fullscreen(&mut self, window_id: WindowId) {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        if win.page_fullscreen {
            // The page follows up with its own "left fullscreen" event.
            win.is_fullscreen = false;
            if let Some(web) = win.active_view() {
                let _ = web.evaluate_script("document.exitFullscreen && document.exitFullscreen();");
            }
            return;
        }
        win.is_fullscreen = !win.is_fullscreen;
        self.apply_fullscreen(window_id);
    }

    /// A page can only stay fullscreen while it is the one being shown.
    fn leave_page_fullscreen(&mut self, window_id: WindowId) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            if std::mem::take(&mut win.page_fullscreen) {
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
            win.emit(&UiEvent::FullscreenChanged { is_fullscreen: on });
        }
    }

    fn window_resized(&mut self, window_id: WindowId) {
        let prefs = self.layout_prefs();
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.popup = None;
            win.sync_layout(prefs);
            let is_maximized = win.window.is_maximized();
            if is_maximized != win.last_maximized {
                win.last_maximized = is_maximized;
                webview::update_window_corners(&win.window, is_maximized || win.covers_screen());
                win.emit(&UiEvent::WindowStateChanged { is_maximized });
            }
        }
        self.update_power_state();
    }

    fn toggle_side_panel(&mut self, window_id: WindowId, panel: SidePanelKind) {
        let prefs = self.layout_prefs();
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        win.side_panel = if win.side_panel == panel {
            SidePanelKind::None
        } else {
            panel
        };
        win.sync_layout(prefs);
        let panel = win.side_panel;
        win.emit(&UiEvent::SidePanelChanged { panel });
        match panel {
            SidePanelKind::Tabs => self.push_tab_history(window_id),
            SidePanelKind::Bookmarks => self.push_bookmarks(window_id),
            SidePanelKind::None => {}
        }
    }

    fn launched(&mut self, request: Request, target: &Target) {
        match request {
            Request::QuitIfIdle => self.is_done |= self.windows.is_empty(),
            Request::NewWindow { private: false } if self.standby.is_some() => {
                if let Err(e) = self.open_first_windows(target) {
                    log_error!("{e}");
                }
            }
            Request::NewWindow { private } => self.new_window(target, private, None),
            Request::Open(url) => match self.normal_window().map(|(id, _)| id) {
                Some(id) => {
                    self.open_tab(id, Some(url), true);
                    if let Some(win) = self.windows.get(&id) {
                        webview::bring_window_to_foreground(&win.window);
                    }
                }
                None => self.new_window(target, false, Some(url)),
            },
        }
    }

    // ---- Settings ------------------------------------------------------------------

    /// Merge `patch` into the settings and apply whatever it changed.
    fn update_settings(&mut self, window_id: WindowId, patch: &serde_json::Value) {
        match self.settings.merged_with(patch) {
            Some(settings) => self.set_settings(window_id, settings),
            None => log_error!("a settings change was not understood"),
        }
    }

    /// Everything goes back to how it was at first, apart from what the user made: the
    /// shortcuts and widgets of the new tab page and the extensions in the toolbar.
    fn reset_settings(&mut self, window_id: WindowId) {
        let old = &self.settings;
        let mut new = AppSettings::default();
        new.ntp.links.clone_from(&old.ntp.links);
        let own = |s: &&NtpSection| matches!(s.kind.as_str(), "note" | "todo" | "countdown");
        new.ntp.sections.extend(old.ntp.sections.iter().filter(own).cloned());
        new.pinned_extensions.clone_from(&old.pinned_extensions);
        self.set_settings(window_id, new);
        self.say(window_id, "Settings are back to their defaults");
    }

    fn push_default_browser(&self, window_id: WindowId) {
        let is_default = setup::is_default_browser();
        self.emit_to(window_id, &UiEvent::DefaultBrowser { is_default });
    }

    fn set_settings(&mut self, window_id: WindowId, settings: AppSettings) {
        if settings == self.settings {
            return;
        }
        let old = std::mem::replace(&mut self.settings, settings);
        let new = &self.settings;

        let layout_changed = new.tab_layout != old.tab_layout
            || new.show_bookmarks_bar != old.show_bookmarks_bar
            || new.sidebar_collapsed != old.sidebar_collapsed
            || new.corners != old.corners;
        let wallpaper_changed = new.wallpaper_preset != old.wallpaper_preset
            || new.wallpaper_dim != old.wallpaper_dim
            || new.custom_wallpaper_file != old.custom_wallpaper_file;
        let shields_changed = new.shields_level != old.shields_level;
        let lists_changed = new.filter_lists != old.filter_lists;
        let scripts_changed = shields_changed || new.privacy != old.privacy;
        let theme_changed = new.theme != old.theme
            || new.look != old.look
            || new.tint != old.tint
            || (new.tint && (new.accent != old.accent || new.own_accent != old.own_accent));
        let games_changed = new.games != old.games
            || new.game_mode != old.game_mode
            || new.gaming_auto != old.gaming_auto;
        let zoom_changed = new.zoom_percent != old.zoom_percent;
        let addons_changed = new.enabled_builtin_extensions != old.enabled_builtin_extensions;
        let login_changed = new.ready_at_login != old.ready_at_login;
        let updates_changed = new.auto_update && !old.auto_update;
        let weather_changed = new.ntp.weather_place != old.ntp.weather_place
            || new.ntp.weather_unit != old.ntp.weather_unit;

        if let Ok(mut file) = self.shared_wallpaper_file.write() {
            file.clone_from(&new.custom_wallpaper_file);
        }
        self.shields.set_default_level(new.shields_level());
        if new.own_filters != old.own_filters {
            self.shields.set_own_rules(&new.own_filters);
        }
        self.guard.apply(new);
        self.memory_saver = MemorySaver::from_settings(new);
        if new.shortcuts != old.shortcuts {
            webview::set_shortcuts(Keymap::new(&new.shortcuts));
        }
        if let Err(e) = self.storage.save_settings(&self.settings) {
            log_error!("settings could not be saved: {e}");
            self.say(window_id, "The setting could not be saved");
        }

        if login_changed {
            self.apply_login_start(window_id);
        }
        if layout_changed {
            let prefs = self.layout_prefs();
            for win in self.windows.values() {
                win.sync_layout(prefs);
            }
        }
        if theme_changed {
            self.apply_theme();
        }
        if zoom_changed {
            self.apply_zoom();
        }
        if updates_changed {
            self.update_if_wanted();
        }
        if addons_changed {
            self.apply_addons();
            self.push_extensions(None);
        }
        self.emit_to_all(&self.settings_event());
        if scripts_changed {
            self.apply_start_scripts();
        }
        if lists_changed {
            self.update_lists(false);
        }
        if shields_changed {
            for id in self.window_ids() {
                self.push_tabs(id);
                self.push_active_shields(id);
            }
        }
        if wallpaper_changed {
            self.emit_to_all(&self.wallpaper_event());
        }
        if weather_changed {
            self.weather = None;
            self.refresh_weather(false);
        }
        if games_changed {
            self.check_for_game();
        }
        self.apply_speed_limit();
        self.start_queued_downloads();
    }

    /// Tell Windows whether to start us when the user signs in.
    fn apply_login_start(&mut self, window_id: WindowId) {
        let wanted = self.settings.ready_at_login;
        if (!self.config.portable && setup::start_with_windows(wanted)) || !wanted {
            return;
        }
        self.settings.ready_at_login = false;
        self.stored(self.storage.save_settings(&self.settings));
        self.say(window_id, "Only the installed Brave Rust can start with Windows");
    }

    fn settings_event(&self) -> UiEvent {
        UiEvent::SettingsUpdated {
            settings: self.settings.clone(),
            restart_needed: self.restart_needed(),
        }
    }

    fn restart_needed(&self) -> bool {
        engine_prefs::needs_restart(&self.engine_settings, &self.settings)
    }

    fn change_zoom(&mut self, window_id: WindowId, delta: i16) {
        let percent = match delta {
            0 => 100,
            _ => (self.settings.zoom_percent as i16 + delta).clamp(50, 200),
        };
        self.update_settings(window_id, &serde_json::json!({ "zoom_percent": percent }));
    }

    fn apply_zoom(&self) {
        let zoom_percent = self.settings.zoom_percent;
        for win in self.windows.values() {
            for view in win.tabs.iter().filter_map(|t| t.view.as_ref()) {
                view.web.set_zoom(zoom_percent);
            }
            win.emit(&UiEvent::ZoomChanged { zoom_percent });
        }
    }

    // ---- Commands ------------------------------------------------------------------

    fn focus_ui(&self, window_id: WindowId, event: &UiEvent) {
        if let Some(win) = self.windows.get(&window_id) {
            let _ = win.chrome.focus();
            win.emit(event);
        }
    }

    fn handle_shortcut(&mut self, window_id: WindowId, shortcut: BrowserShortcut, target: &Target) {
        use BrowserShortcut as B;
        let active = self.active_tab_id(window_id);
        match (shortcut, active) {
            (B::NewTab, _) => {
                self.open_tab(window_id, None, true);
            }
            (B::CloseTab, Some(id)) => self.close_tab(window_id, id),
            (B::NewWindow, _) => self.new_window(target, false, None),
            (B::NewPrivateWindow, _) => self.new_window(target, true, None),
            (B::ReopenClosedTab, _) => self.reopen_closed(window_id, 0),
            (B::SelectTab(index), _) => self.select_nth(window_id, index),
            (B::SelectLastTab, _) => self.select_nth(window_id, usize::MAX),
            (B::NextTab, _) => self.cycle_tab(window_id, 1),
            (B::PrevTab, _) => self.cycle_tab(window_id, -1),
            (B::LastUsedTab, _) => self.select_last_used(window_id),
            (B::MoveTabBack, Some(id)) => self.change_strip(window_id, |tabs| tabs.shift(id, false)),
            (B::MoveTabOn, Some(id)) => self.change_strip(window_id, |tabs| tabs.shift(id, true)),
            (B::DuplicateTab, Some(id)) => self.duplicate_tab(window_id, id),
            (B::PinTab, Some(id)) => self.toggle_pin(window_id, id),
            (B::CloseWindow, _) => self.close_window(window_id),
            (B::Home, _) => self.navigate(window_id, crate::types::NEWTAB_URL),
            (B::SearchTabs, _) => {
                let open = self
                    .windows
                    .get(&window_id)
                    .is_some_and(|w| w.side_panel == SidePanelKind::Tabs);
                if let (false, Some(win)) = (open, self.windows.get(&window_id)) {
                    let _ = win.chrome.focus();
                }
                self.toggle_side_panel(window_id, SidePanelKind::Tabs);
            }
            (B::GroupTab, Some(id)) => self.toggle_group(window_id, id),
            (B::SplitView, Some(_)) => self.toggle_split(window_id),
            (B::SwitchPane, Some(id)) => {
                let other = self.windows.get(&window_id).and_then(|w| w.tabs.partner(id));
                if let Some(other) = other {
                    self.select_tab(window_id, other);
                }
            }
            (B::ToggleMute, Some(id)) => self.toggle_mute(window_id, id),
            (B::ToggleBookmark, _) => self.toggle_current_bookmark(window_id),
            (B::ToggleBookmarks, _) => self.toggle_side_panel(window_id, SidePanelKind::Bookmarks),
            (B::OpenHistory, _) => self.open_builtin(window_id, "history", ""),
            (B::OpenDownloads, _) => self.open_builtin(window_id, "downloads", ""),
            (B::ToggleSidebar, _) => {
                let patch = serde_json::json!({
                    "sidebar_collapsed": !self.settings.sidebar_collapsed
                });
                self.update_settings(window_id, &patch);
            }
            (B::CommandPalette, _) => self.focus_ui(window_id, &UiEvent::OpenCommandPalette),
            (B::Performance, _) => self.focus_ui(window_id, &UiEvent::OpenPerformance),
            (B::FocusOmnibox, _) => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.bar.focus_address();
                }
            }
            (B::FindInPage, _) => self.focus_ui(window_id, &UiEvent::OpenFindBar),
            (B::FindNext | B::FindPrevious, _) => {
                self.emit_to(window_id, &UiEvent::FindAgain { forward: shortcut == B::FindNext });
            }
            (B::SiteShields, _) => self.focus_ui(window_id, &UiEvent::OpenShields),
            (B::OpenPrivacy, _) => self.open_builtin(window_id, "privacy", ""),
            (B::OpenShortcuts, _) => self.open_settings(window_id, "shortcuts"),
            (B::ZoomIn, _) => self.change_zoom(window_id, 10),
            (B::ZoomOut, _) => self.change_zoom(window_id, -10),
            (B::ZoomReset, _) => self.change_zoom(window_id, 0),
            (B::ToggleFullscreen, _) => self.toggle_fullscreen(window_id),
            (B::OpenSettings, _) => self.open_settings(window_id, ""),
            (B::OpenClearBrowsingData, _) => self.open_settings(window_id, "data"),
            (B::Reload | B::HardReload, _) => self.reload(window_id, shortcut == B::HardReload),
            (B::GoBack, _) => self.go_through_history(window_id, true),
            (B::GoForward, _) => self.go_through_history(window_id, false),
            (B::Print, _) => {
                if let Some(web) = self.active_view(window_id) {
                    web.show_print_ui();
                }
            }
            (B::OpenDevTools, _) => {
                if let Some(web) = self.active_view(window_id) {
                    web.open_devtools();
                }
            }
            (
                B::CloseTab
                | B::GroupTab
                | B::SplitView
                | B::SwitchPane
                | B::ToggleMute
                | B::MoveTabBack
                | B::MoveTabOn
                | B::DuplicateTab
                | B::PinTab,
                None,
            ) => {}
        }
    }

    fn handle_ipc(&mut self, window_id: WindowId, raw: &str, target: &Target) {
        let cmd = match serde_json::from_str::<IpcCommand>(raw) {
            Ok(cmd) => cmd,
            Err(e) => {
                // Only the position: the message itself may hold what was typed.
                log_error!("the UI sent something unknown (column {})", e.column());
                return;
            }
        };
        if self.standby.as_ref().is_some_and(|(id, _)| *id == window_id) {
            if matches!(cmd, IpcCommand::UiReady { .. }) {
                self.standby_ready();
            }
            return;
        }
        self.run_command(window_id, cmd, target);
    }

    fn run_command(&mut self, window_id: WindowId, cmd: IpcCommand, target: &Target) {
        use IpcCommand as C;
        match cmd {
            C::StartWindowDrag => {
                if let Some(win) = self.windows.get(&window_id) {
                    let _ = win.window.drag_window();
                }
            }
            C::StartWindowResize { edge } => {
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
            C::MinimizeWindow => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.window.set_minimized(true);
                }
            }
            C::ToggleMaximizeWindow => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let next = !win.window.is_maximized();
                    win.window.set_maximized(next);
                    win.last_maximized = next;
                    webview::update_window_corners(&win.window, next);
                    win.emit(&UiEvent::WindowStateChanged { is_maximized: next });
                }
            }
            C::CloseWindow => self.close_window(window_id),
            C::NewWindow => self.new_window(target, false, None),
            C::NewPrivateWindow => self.new_window(target, true, None),
            C::ExitApp => {
                if !self.warn_about_downloads(window_id) {
                    self.exit();
                }
            }
            C::RestartBrowser => {
                if !self.warn_about_downloads(window_id) {
                    self.restart(window_id);
                }
            }
            C::CheckForUpdates => self.check_for_updates(true),
            C::InstallUpdate => self.install_update(),
            C::RecordKeys { on: true } => webview::set_shortcuts(Keymap::empty()),
            C::RecordKeys { on: false } => {
                webview::set_shortcuts(Keymap::new(&self.settings.shortcuts));
            }

            C::NewTab { url: Some(url), index: Some(index), .. } => {
                let url = self.address(&url);
                self.open_page(window_id, url, true, index);
            }
            C::NewTab { url, background, .. } => self.open_or_switch(window_id, url, !background),
            C::OpenInTab { tab_id, url } => {
                let url = self.address(&url);
                self.go_to(window_id, tab_id, url);
                self.select_tab(window_id, tab_id);
            }
            C::CloseTab { tab_id } => self.close_tab(window_id, tab_id),
            C::SelectTab { tab_id } => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.bar.choice_heard(tab_id);
                }
                self.select_tab(window_id, tab_id);
            }
            C::TogglePinTab { tab_id } => self.toggle_pin(window_id, tab_id),
            C::ToggleLockTab { tab_id } => self.change_strip(window_id, |tabs| {
                if let Some(tab) = tabs.get_mut(tab_id) {
                    tab.is_locked = !tab.is_locked;
                }
            }),
            C::ToggleMuteTab { tab_id } => self.toggle_mute(window_id, tab_id),
            C::DuplicateTab { tab_id } => self.duplicate_tab(window_id, tab_id),
            C::MoveTab {
                tab_id,
                to_index,
                group,
            } => self.change_strip(window_id, |tabs| tabs.move_tab(tab_id, to_index, group)),
            C::MoveTabToNewWindow { tab_id } => {
                self.move_tab_to_new_window(window_id, tab_id, target);
            }
            C::SleepTab { tab_id } => self.sleep_tab(window_id, tab_id),
            C::CreateGroup {
                tab_ids,
                name,
                color,
            } => self.create_group(window_id, &tab_ids, &name, &color),
            C::UpdateGroup { group } => {
                self.change_strip(window_id, |tabs| tabs.update_group(&group));
            }
            C::MoveGroup { group_id, to_index } => {
                self.change_strip(window_id, |tabs| tabs.move_group(group_id, to_index));
            }
            C::SetTabGroup { tab_id, group_id } => {
                self.change_strip(window_id, |tabs| tabs.set_group(tab_id, group_id));
            }
            C::Ungroup { group_id } => {
                self.change_strip(window_id, |tabs| tabs.ungroup(group_id));
            }
            C::CloseGroup { group_id } => self.close_group(window_id, group_id),
            C::SplitWith { tab_id } => self.split_with(window_id, tab_id),
            C::Unsplit => self.unsplit(window_id),
            C::SwapSplit => self.change_split(window_id, TabStrip::swap_split),
            C::SetSplitRatio { ratio } => {
                self.change_split(window_id, |tabs| tabs.set_ratio(ratio));
            }
            C::CloseOtherTabs { tab_id } => self.close_others(window_id, tab_id, 0),
            C::CloseTabsAfter { tab_id } => {
                let index = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| w.tabs.position(tab_id));
                if let Some(index) = index {
                    self.close_others(window_id, tab_id, index + 1);
                }
            }
            C::CloseDuplicateTabs => self.close_duplicates(window_id),
            C::ReopenClosedTab => self.reopen_closed(window_id, 0),
            C::ReopenClosed { index } => self.reopen_closed(window_id, index),
            C::RestoreSession => self.restore_previous_session(window_id, target),
            C::ListTabHistory => self.push_tab_history(window_id),
            C::SaveSession { name } => self.keep_session(window_id, &name),
            C::OpenSavedSession { id } => self.open_saved_session(window_id, id, target),
            C::DeleteSavedSession { id } => {
                self.stored(self.storage.delete_saved_session(id));
                self.push_tab_history(window_id);
            }
            C::CaptureTab { tab_id } => self.capture_tab(window_id, tab_id),
            C::ListTabResources => self.measure_tabs(window_id),

            C::SetGaming { on } => self.set_gaming(on),
            C::ListPrograms => self.list_programs(window_id),
            C::ListBookmarkSources => self.list_bookmark_sources(window_id),
            C::ImportBookmarks { source } => self.import_bookmarks(window_id, source),
            C::DeleteFormerProfiles => self.delete_former_profiles(window_id),

            C::Navigate { input } => self.navigate(window_id, &input),
            C::GoBack => self.go_through_history(window_id, true),
            C::GoForward => self.go_through_history(window_id, false),
            C::Reload => self.reload(window_id, false),
            C::StopLoading => self.stop_loading(window_id),
            C::AutocompleteQuery { query } => {
                let suggestions = self.storage.autocomplete(&query, 8).unwrap_or_default();
                let event = UiEvent::AutocompleteResults { query, suggestions };
                self.emit_to(window_id, &event);
            }
            C::SetOverlay { mut rects, open } => {
                rects.truncate(MAX_OVERLAYS);
                rects.retain(|r| r.w > 0 && r.h > 0);
                let prefs = self.layout_prefs();
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.bar.set_open(&open);
                    if win.overlays != rects {
                        win.overlays = rects;
                        win.sync_overlays(prefs);
                    }
                }
            }
            C::FocusPage => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.focus_content();
                }
            }
            C::FocusAddress => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.bar.focus_address();
                }
            }
            C::CarryLink { url, title, x, y, phase } => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.bar.carry(&url, &title, (x, y), &phase);
                }
            }
            C::ToggleSidePanel { panel } => self.toggle_side_panel(window_id, panel),

            C::SetSiteShields { domain, change } => self.set_site_shields(window_id, &domain, &change),
            C::PrivacyReport { days } => self.push_privacy_report(window_id, days),
            C::SiteReport { host } => self.push_site_report(window_id, host),
            C::ForgetReport { host } => self.forget_report(window_id, host),
            C::ListCookies { site } => self.push_cookies(window_id, site),
            C::DeleteCookies { site, cookie } => self.delete_cookies(window_id, site, cookie),
            C::ListBlocked => self.push_blocked_hosts(window_id),
            C::UpdateFilterLists => self.update_lists(true),
            C::AnswerPermission {
                id,
                allow,
                remember,
            } => self.answer_permission(window_id, id, allow, remember),
            C::ListSitePermissions => self.push_site_permissions(window_id),
            C::SetSitePermission {
                origin,
                kind,
                allowed,
            } => self.set_site_permission(window_id, &origin, &kind, allowed),
            C::ClearSiteData => self.clear_site_data(window_id),
            C::OpenInsecure { url } => self.open_insecure(window_id, &url),

            C::FindPlace { query } => self.find_place(window_id, query),
            C::RefreshWeather => self.refresh_weather(true),

            C::AddBookmark { title, url, folder } => {
                if !self.is_private(window_id) && !webview::is_internal_or_chrome_url(&url) {
                    self.stored(self.storage.add_bookmark(&title, &url, folder.as_deref()));
                }
                self.bookmarks_changed(window_id);
            }
            C::RemoveBookmark { id } => {
                if !self.is_private(window_id) {
                    self.stored(self.storage.remove_bookmark(id));
                }
                self.bookmarks_changed(window_id);
            }
            C::MoveBookmark { id, after } => {
                if !self.is_private(window_id) {
                    self.stored(self.storage.move_bookmark(id, after));
                }
                self.bookmarks_changed(window_id);
            }
            C::ToggleCurrentBookmark => self.toggle_current_bookmark(window_id),
            C::ListBookmarks => self.push_bookmarks(window_id),
            C::ListHistory { query } => self.push_history(window_id, query),
            C::DeleteVisits { ids } => {
                if !self.is_private(window_id) {
                    self.stored(self.storage.delete_visits(&ids));
                }
                self.push_ntp_data(window_id);
                self.history_changed();
            }
            C::DeleteBrowsingData {
                clear_history,
                clear_cache,
                clear_cookies,
                hours,
            } => self.delete_browsing_data(
                window_id,
                clear_history,
                clear_cache,
                clear_cookies,
                hours,
            ),

            C::UpdateSettings { settings } => self.update_settings(window_id, &settings),
            C::ResetSettings => self.reset_settings(window_id),
            C::MakeDefaultBrowser => setup::choose_default_browser(),
            C::SleepInactiveTabs => self.sleep_inactive_tabs(),
            C::SetWallpaperPreset { preset } => {
                let patch = serde_json::json!({ "wallpaper_preset": preset });
                self.update_settings(window_id, &patch);
            }
            C::UploadCustomWallpaper { data_base64, .. } => {
                self.upload_wallpaper(window_id, &data_base64);
            }
            C::ResetWallpaper => {
                let patch = serde_json::json!({
                    "wallpaper_preset": "none", "custom_wallpaper_file": null, "wallpaper_dim": 30
                });
                self.update_settings(window_id, &patch);
            }
            C::SetZoom { delta } => self.change_zoom(window_id, delta),
            C::ToggleFullscreen => self.toggle_fullscreen(window_id),
            C::PrintPage => self.handle_shortcut(window_id, BrowserShortcut::Print, target),
            C::OpenDevTools => {
                self.handle_shortcut(window_id, BrowserShortcut::OpenDevTools, target);
            }
            C::FindInPage { query, forward } => {
                if let Some(web) = self.active_view(window_id) {
                    if query.is_empty() {
                        web.stop_find();
                    } else {
                        web.find(&query, forward);
                    }
                }
            }
            C::StopFindInPage => {
                if let Some(web) = self.active_view(window_id) {
                    web.stop_find();
                }
            }

            C::ListDownloads => self.list_downloads(window_id),
            C::ClearDownloads => self.clear_downloads(window_id),
            C::ControlDownload { id, action } => self.control_download(window_id, id, action),
            C::ControlAllDownloads { action } => self.control_all_downloads(window_id, action),
            C::DownloadAddresses { urls } => self.download_addresses(window_id, &urls),
            C::RenameDownload { id, name } => self.rename_download(window_id, id, &name),
            C::HashDownload { id } => self.hash_download(window_id, id),
            C::OpenDownloadDir => self.open_download_dir(window_id),
            C::PickDownloadDir => {
                let picked = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| webview::pick_download_folder(&w.window));
                if let Some(folder) = picked {
                    let patch = serde_json::json!({ "download_dir": folder });
                    self.update_settings(window_id, &patch);
                }
            }

            C::ListExtensions => self.push_extensions(None),
            C::LoadUnpackedExtension { path } => self.load_unpacked(window_id, path),
            C::InstallExtension { source } => self.install_from_store(window_id, &source),
            C::BrowseStore { text, category } => self.browse_store(window_id, text, category),
            C::InstallExtensionFile => self.install_from_file(window_id),
            C::AnswerInstall { accept } => self.answer_install(window_id, accept),
            C::UpdateExtensions => self.update_extensions(window_id),
            C::OpenExtensionPopup { id, x, y } => self.open_popup(window_id, &id, (x, y)),
            C::CloseExtensionPopup => self.close_popup(window_id),
            C::OpenExtensionOptions { id } => self.open_extension_options(window_id, &id),
            C::ToggleExtension { id, enabled } => self.toggle_extension(window_id, &id, enabled),
            C::RemoveExtension { id } => self.remove_extension(window_id, &id),

            C::OpenBuiltin { page, section } => self.open_builtin(window_id, &page, &section),
            C::SettingsReady => {
                self.push_extensions(None);
                self.push_passwords();
                self.push_memory();
                self.push_former_profiles();
                self.push_lists();
                self.push_gaming();
                self.push_site_permissions(window_id);
                self.push_update_status();
                self.push_default_browser(window_id);
            }
            C::ListPasswords => self.push_passwords(),
            C::ImportPasswords => self.import_passwords(window_id),
            C::DeleteImportFile => self.delete_import_file(window_id),
            C::AddPassword {
                url,
                username,
                password,
                note,
            } => self.add_password(window_id, &url, username, &password, &note),
            C::EditPassword { id, url, username, password, note } => {
                self.edit_password(window_id, id, &url, username, &password, &note);
            }
            C::ExportPasswords => self.request_secret(window_id, logins::SecretAction::Export),
            C::CheckPasswords => self.check_passwords(window_id, false),
            C::CheckLeaks => self.check_passwords(window_id, true),
            C::GeneratePassword { recipe } => {
                let password = passwords::generate(recipe);
                self.emit_to(window_id, &UiEvent::PasswordGenerated { password });
            }
            C::CopyMadePassword { password } => self.copy_password(window_id, &password),
            C::UseSuggestedPassword => self.use_suggestion(window_id),
            C::DeletePassword { id } => {
                self.stored(self.storage.delete_login(id));
                safety::forget_copy(&self.config.db_path());
                self.push_passwords();
            }
            C::DeleteAllPasswords => {
                self.stored(self.storage.delete_all_logins());
                safety::forget_copy(&self.config.db_path());
                self.push_passwords();
            }
            C::RevealPassword { id } => {
                self.request_secret(window_id, logins::SecretAction::Reveal(id));
            }
            C::CopyPassword { id } => {
                self.request_secret(window_id, logins::SecretAction::Copy(id));
            }
            C::FillPassword { id } => self.fill_password(window_id, id),
            C::AdoptIcons { icons } => self.adopt_icons(window_id, icons),
            C::FindIcons { urls } => self.find_icons(window_id, urls),
            C::ListPageLogins => self.push_page_logins(window_id),
            C::AnswerSavePassword { answer } => self.answer_save_offer(window_id, answer),
            C::AllowPasswordSite { origin } => {
                self.stored(self.storage.set_never_save(&origin, false));
                self.push_passwords();
            }

            C::UiReady { booted } => {
                timeline::finish();
                self.ui_ready(window_id, booted);
                self.hand_over(window_id);
                // The rest can wait until the window has been drawn.
                self.after(AFTER_FIRST_PAINT, move |app| {
                    app.hand_over(window_id);
                    app.end_sketch(window_id);
                    app.settle_in(window_id);
                });
            }
            C::Posed => self.keep_start_picture(window_id),
            C::NtpReady => {
                self.push_ntp_data(window_id);
                self.refresh_weather(false);
            }
            C::ReachFor { tab_id } => self.reach_for(window_id, tab_id),
            C::WarmUp { url } => {
                let win = self.windows.get(&window_id);
                let tab = win.and_then(|w| w.tabs.active_tab());
                match url {
                    _ if tab.is_none_or(|t| t.view.is_some()) => {}
                    Some(url) => self.start_early(window_id, url),
                    None => self.warm_up(window_id),
                }
            }
        }
    }

    fn handle_event(&mut self, event: AppEvent, target: &Target) {
        match event {
            AppEvent::Page { tab_id, event } => self.handle_page_event(tab_id, event, target),
            AppEvent::Ipc { window_id, raw } => self.handle_ipc(window_id, &raw, target),
            AppEvent::Bar { window_id, .. } if !self.windows.contains_key(&window_id) => {}
            AppEvent::Bar { window_id, say } => match say {
                Say::Do(command) => self.run_command(window_id, command, target),
                Say::Ui(event, true) => self.focus_ui(window_id, &event),
                Say::Ui(event, false) => self.emit_to(window_id, &event),
                Say::Shortcut(shortcut) => self.handle_shortcut(window_id, shortcut, target),
            },
            AppEvent::Shortcut {
                window_id,
                shortcut,
            } => self.handle_shortcut(window_id, shortcut, target),
            AppEvent::Launch(request) => self.launched(request, target),
            AppEvent::Run(job) => job(self),
        }
        for (tab_id, event) in std::mem::take(&mut self.late_reports) {
            self.handle_page_event(tab_id, event, target);
        }
    }

    fn handle_window_event(&mut self, window_id: WindowId, event: WindowEvent, target: &Target) {
        match event {
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.window_resized(window_id);
            }
            WindowEvent::ThemeChanged(_) if self.settings.theme == "system" => self.apply_theme(),
            WindowEvent::Focused(focused) => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.is_focused = focused;
                    // Windows gives the keyboard to the window itself.
                    if focused && !win.bar.came_to_front() && win.active_view().is_some() {
                        win.focus_content();
                    }
                }
                self.update_power_state();
                if focused {
                    self.came_to_front();
                }
            }
            WindowEvent::CloseRequested => self.close_window(window_id),
            WindowEvent::ModifiersChanged(mods) => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.modifiers = mods;
                }
            }
            WindowEvent::KeyboardInput { event: key, .. } if key.state == ElementState::Pressed => {
                let mods = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.modifiers)
                    .unwrap_or_default();
                if let Some(shortcut) = match_tao_shortcut(key.physical_key, mods) {
                    self.handle_shortcut(window_id, shortcut, target);
                }
            }
            _ => {}
        }
    }

    /// All that can wait until a window is there.
    fn settle_in(&mut self, window_id: WindowId) {
        // After the word about the new version.
        self.after(Duration::from_secs(4), move |app| app.announce_merge(window_id));
        self.after(Duration::from_secs(1), move |app| app.announce_repair(window_id));
        if !std::mem::replace(&mut self.keeps_lists, true) {
            let data_dir = self.config.data_dir.clone();
            std::thread::spawn(move || {
                webview::read_ahead::learn(&data_dir, &webview::engine_version());
            });
            self.keep_lists_fresh();
            self.watch_foreground();
            self.apply_speed_limit();
            self.forget_closed_sites();
        }
        self.schedule_updates();
        self.refresh_weather(false);
        if !self.is_private(window_id) {
            self.load_extensions(window_id);
        }
    }

    fn open_first_windows(&mut self, target: &Target) -> Result<(), String> {
        let mut urls = std::mem::take(&mut self.config.startup_urls).into_iter();
        let first = urls.next();
        if self.config.new_private_window {
            self.create_window(target, true, FirstTab::Open(first))?;
            return Ok(());
        }
        let mode = self.settings.startup_mode.clone();
        let restore = self.config.restore_session || (first.is_none() && mode == "restore");
        let mut pages: Vec<String> = Vec::new();
        if first.is_none() && !restore && mode == "pages" {
            pages.clone_from(&self.settings.startup_pages);
        }
        pages.extend(urls);
        let greets = self.is_first_start && !self.config.skip_welcome;
        let first = first
            .or_else(|| (!pages.is_empty()).then(|| pages.remove(0)))
            .or_else(|| greets.then(|| "brave://welcome".to_string()));
        let window_id = match self.wake_standby(first.clone()) {
            Some(window_id) => window_id,
            None => self.create_window(target, false, FirstTab::Open(first))?,
        };
        if restore {
            self.restore_previous_session(window_id, target);
        }
        for page in pages {
            self.open_tab(window_id, Some(page), false);
        }
        Ok(())
    }
}

/// What the browser needs before it can show a window.
struct Prepared {
    storage: Storage,
    repair: Option<Repair>,
    is_first_start: bool,
    merged: Vec<String>,
    settings: AppSettings,
    pool: WebViewProfilePool,
    shields: ShieldsEngine,
}

/// Read the settings and get the engine and the filter lists going. Both take far
/// longer than all else, so they run while the window is being made.
fn prepare(config: &AppConfig) -> Result<Prepared, String> {
    let is_first_start = !config.db_path().exists();
    let (storage, repair) = safety::open(&config.db_path())
        .map_err(|e| format!("failed to open SQLite database: {e}"))?;
    let merged = crate::former::merge(&config.data_dir, &storage);
    let mut settings = storage.get_settings().unwrap_or_else(|e| {
        log_error!("settings could not be read, using the defaults: {e}");
        AppSettings::default()
    });
    settings.sanitize();
    if let Err(e) = engine_prefs::apply(&config.webview_data_dir(), &settings) {
        log_error!("engine preferences could not be written: {e}");
    }
    Ok(Prepared {
        storage,
        is_first_start: is_first_start || repair == Some(Repair::Empty),
        repair,
        merged,
        settings,
        pool: WebViewProfilePool::start(config.webview_data_dir()),
        shields: ShieldsEngine::load_in_background(config.adblock_cache_path()),
    })
}

/// Run the browser until its last window closes.
pub fn run(config: AppConfig) -> Result<(), String> {
    if let Some(pid) = config.wait_for {
        webview::wait_for_exit(pid);
    }
    webview::read_ahead::begin(config.data_dir.clone());
    let requests: Vec<Request> = match config.startup_urls.as_slice() {
        [] => vec![Request::NewWindow {
            private: config.new_private_window,
        }],
        urls => urls.iter().cloned().map(Request::Open).collect(),
    };
    // There is one process: hand over to the one that is already running.
    let requests = if config.waits_unseen { Vec::new() } else { requests };
    if config.wait_for.is_none() && instance::forward(&config.data_dir, &requests) {
        return Ok(());
    }
    config
        .ensure_dirs()
        .map_err(|e| format!("failed to initialize data directory: {e}"))?;
    crate::logging::init(&config.data_dir);
    log_info!("version {} starting", env!("CARGO_PKG_VERSION"));
    // Without an engine no version starts, whichever it is.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !webview::engine_version().is_empty() && setup::trial::begin(&args) {
        releases::refuse(&config.data_dir, env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    timeline::mark("alone");
    draw::paint::warm_up();
    let prepared = prepare(&config)?;
    timeline::mark("settings");
    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let (timers, due) = mpsc::channel();
    let data_dir = config.data_dir.clone();
    let mut app = BrowserApp::new(config, prepared, proxy.clone(), timers);

    let launches = proxy.clone();
    app.instance_guard = instance::listen(&data_dir, move |request| {
        let _ = launches.send_event(AppEvent::Launch(request));
    });
    if std::mem::take(&mut app.config.waits_unseen) {
        app.wait_unseen(&event_loop)?;
    } else {
        app.open_first_windows(&event_loop)?;
    }
    app.schedule_tick();
    let _ = std::thread::Builder::new()
        .name("timers".to_string())
        .spawn(move || run_timers(&due, &proxy));

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                window_id, event, ..
            } => {
                if let Some(&id) = app.tao_to_win.get(&window_id) {
                    app.handle_window_event(id, event, target);
                }
            }
            Event::UserEvent(event) => app.handle_event(event, target),
            Event::MainEventsCleared => app.flush_ui(),
            Event::LoopDestroyed => {
                app.stop_parts();
                app.flush_stats();
                app.save_stats();
                app.instance_guard.take();
                log_info!("closed");
            }
            _ => {}
        }
        if app.is_done {
            *control_flow = ControlFlow::Exit;
        }
    });
}

/// Hand each job to the event loop when its time has come.
fn run_timers(due: &mpsc::Receiver<(Instant, Job)>, proxy: &EventLoopProxy<AppEvent>) {
    let mut waiting: Vec<(Instant, Job)> = Vec::new();
    loop {
        let next = waiting.iter().map(|(at, _)| *at).min();
        let received = match next {
            Some(at) => due.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => due.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match received {
            Ok(job) => waiting.push(job),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        let now = Instant::now();
        let (ready, rest): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|(at, _)| *at <= now);
        waiting = rest;
        for (_, job) in ready {
            if proxy.send_event(AppEvent::Run(job)).is_err() {
                return;
            }
        }
    }
}

/// Keys the native window sees itself, when no WebView has focus.
fn match_tao_shortcut(code: KeyCode, mods: ModifiersState) -> Option<BrowserShortcut> {
    let name = format!("{code:?}");
    let key = match name.as_str() {
        "Equal" | "NumpadAdd" => "Plus",
        "NumpadSubtract" => "Minus",
        name => ["Key", "Digit", "Numpad", "Arrow"]
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix))
            .unwrap_or(name),
    };
    let vk = shortcuts::key_code(key)?;
    webview::match_shortcut(vk, mods.control_key(), mods.shift_key(), mods.alt_key())
}

/// The two halves of a split view, with a gap to drag between them.
fn split_area((x, y, w, h): Area, ratio: u16) -> (Area, Area) {
    let gap = f64::from(PAGE_INSET);
    let usable = (w - gap).max(0.0);
    let left = (usable * f64::from(ratio) / 1000.0).round();
    ((x, y, left, h), (x + left + gap, y, usable - left, h))
}

/// Logical page bounds: what is left after the toolbar, the tab sidebar or tab strip,
/// an open side panel and, in a restored window, the frame that doubles as the resize
/// border.
fn compute_content_bounds(
    win_w: f64,
    win_h: f64,
    prefs: LayoutPrefs,
    side_panel_open: bool,
    maximized: bool,
) -> Area {
    let inset = if maximized { 0.0 } else { f64::from(PAGE_INSET) };
    let (left, top) = match (prefs.vertical_tabs, prefs.sidebar_collapsed) {
        (true, false) => (f64::from(SIDEBAR_WIDTH), f64::from(TOOLBAR_HEIGHT)),
        (true, true) => (f64::from(SIDEBAR_COLLAPSED_WIDTH), f64::from(TOOLBAR_HEIGHT)),
        (false, _) => (inset, f64::from(TOOLBAR_HEIGHT + TOP_TABS_HEIGHT)),
    };
    let top = if prefs.bookmarks_bar {
        top + f64::from(BOOKMARKS_BAR_HEIGHT)
    } else {
        top
    };
    let right = if side_panel_open {
        f64::from(SIDE_PANEL_WIDTH)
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
                corner: 8.0,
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
        assert_eq!(bounds(false, true, false, false), (6.0, 84.0, 1268.0, 730.0));
        // Maximized: the page runs to the screen edges.
        assert_eq!(bounds(false, false, false, true), (0.0, 84.0, 1280.0, 736.0));

        // The bookmarks bar takes its height off the top.
        let prefs = LayoutPrefs {
                corner: 8.0,
            bookmarks_bar: true,
            vertical_tabs: false,
            sidebar_collapsed: false,
        };
        assert_eq!(
            compute_content_bounds(1280.0, 820.0, prefs, false, false),
            (6.0, 116.0, 1268.0, 698.0)
        );

        // A tiny window clamps instead of going negative.
        let prefs = LayoutPrefs {
                corner: 8.0,
            bookmarks_bar: false,
            vertical_tabs: true,
            sidebar_collapsed: false,
        };
        let (_, _, w, h) = compute_content_bounds(200.0, 40.0, prefs, true, false);
        assert_eq!((w, h), (0.0, 0.0));
    }

    #[test]
    fn split_views_share_the_page_area() {
        let (left, right) = split_area((10.0, 80.0, 1006.0, 700.0), 400);
        assert_eq!(left, (10.0, 80.0, 400.0, 700.0));
        assert_eq!(right, (416.0, 80.0, 600.0, 700.0));
    }
}
