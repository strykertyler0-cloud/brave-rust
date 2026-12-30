//! Cross-platform child WebView abstraction over `wry::WebView`.
//!
//! All Windows-specific WebView2 COM logic (Shields `WebResourceRequested`,
//! `TrySuspend`/`Resume`, `IsDocumentPlayingAudio`, HWND z-order, DWM polish,
//! Chrome WebView hardening, process-tree RAM telemetry, working-set trim,
//! EcoQoS, real Chromium Manifest V3 extensions, downloads, print UI, find in
//! page, window regions, browsing data clearing, folder picker, and accelerator
//! hooks) lives in [`windows`] so future macOS/Linux ports stay clean.

#[cfg(target_os = "windows")]
mod windows;

use std::borrow::Cow;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tao::window::Window;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::http::{Response, StatusCode};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

#[cfg(target_os = "windows")]
use wry::{Theme, WebViewBuilderExtWindows, WebViewExtWindows};

use crate::shields::{self, BlockKind, ShieldsEngine};
use crate::types::{
    DownloadItem, ExtensionInfo, FieldRect, OverlayRect, CHROME_UI_ORIGIN, NEWTAB_URL, SETTINGS_URL,
};
use crate::ui;

/// Appearance shared by the native window frame and every WebView in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Appearance {
    pub dark: bool,
    pub is_private: bool,
}

impl Appearance {
    /// Window frame colour; matches `--frame` in `chrome.css`.
    pub fn frame_rgba(self) -> (u8, u8, u8, u8) {
        match self {
            Self { is_private: true, .. } => (0x28, 0x1c, 0x39, 255),
            Self { dark: true, .. } => (0x20, 0x20, 0x2b, 255),
            Self { dark: false, .. } => (0xec, 0xee, 0xf5, 255),
        }
    }

    /// Hairline colour around the window; matches `--line` in `chrome.css`.
    pub fn border_rgb(self) -> (u8, u8, u8) {
        match self {
            Self { is_private: true, .. } => (0x45, 0x35, 0x60),
            Self { dark: true, .. } => (0x37, 0x37, 0x48),
            Self { dark: false, .. } => (0xb8, 0xbb, 0xcc),
        }
    }

    /// Colour behind a page until its first load finishes.
    pub fn page_rgba(self) -> (u8, u8, u8, u8) {
        match self {
            Self { is_private: true, .. } => (0x1f, 0x16, 0x30, 255),
            Self { dark: true, .. } => (0x1a, 0x1a, 0x23, 255),
            Self { dark: false, .. } => (255, 255, 255, 255),
        }
    }
}

/// Chromium flags for the single shared `ICoreWebView2Environment`:
/// - no crash reporter, telemetry upload, sync or first-run work
/// - one renderer per site, and hard timer throttling in background tabs
/// - a bounded 512 MB disk cache, so revisits stay fast
/// - no prerendering, spare renderer, casting or Edge-only overlays
///
/// Component updates stay on (WebView2 needs them to fetch Widevine for DRM
/// playback) and so do SmartScreen, native occlusion and the GPU shader cache.
#[cfg(target_os = "windows")]
const BROWSER_ARGS: &str = concat!(
    "--disable-breakpad ",
    "--disable-domain-reliability ",
    "--disable-sync ",
    "--metrics-recording-only ",
    "--no-first-run ",
    "--process-per-site ",
    "--disk-cache-size=536870912 ",
    "--enable-features=IntensiveWakeUpThrottling ",
    "--disable-features=SpareRendererForSitePerProcess,Prerender2,OptimizationHints,MediaRouter,DialMediaRouteProvider,msEdgeMouseGestureSupported,msEdgeMiniMenu,msWebOOUI,msPdfOOUI,Translate"
);

/// Middle-clicks open links in the background, but WebView2's new-window request
/// does not say which button was used. This tells the host just before it happens.
const MIDDLE_CLICK_SCRIPT: &str = "addEventListener('mousedown',e=>{if(e.button===1&&window.ipc)window.ipc.postMessage('middle-click')},true);";
const MIDDLE_CLICK_MESSAGE: &str = "middle-click";
const MAX_LOGIN_HINT: usize = 8 * 1024;

/// What a page says about its login form. Not `Debug`: it can hold a password.
#[derive(serde::Deserialize)]
#[serde(untagged)]
pub enum LoginHint {
    Sent { username: String, password: String },
    Field { field: Option<FieldRect> },
}

#[derive(serde::Deserialize)]
struct LoginMessage {
    login: LoginHint,
}
const MIDDLE_CLICK_WINDOW: Duration = Duration::from_millis(1500);
pub const PAGE_WHITE: (u8, u8, u8, u8) = (255, 255, 255, 255);
const FILL_SCRIPT: &str = include_str!("fill.js");

/// Metadata for a real Chromium extension registered inside WebView2.
#[derive(Debug, Clone)]
pub struct WebViewExtension {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

/// Loader callback used by the `chrome-ui` custom protocol to serve `/wallpaper`.
pub type WallpaperLoader = Arc<dyn Fn() -> Option<(&'static str, Vec<u8>)> + Send + Sync + 'static>;

/// Browser-level keyboard shortcuts intercepted from WebView2 controllers or `tao`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserShortcut {
    NewTab,
    CloseTab,
    ReopenClosedTab,
    NewWindow,
    NewPrivateWindow,
    FocusOmnibox,
    NextTab,
    PrevTab,
    /// Zero-based tab index.
    SelectTab(usize),
    SelectLastTab,
    ToggleMute,
    Reload,
    HardReload,
    GoBack,
    GoForward,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleFullscreen,
    Print,
    FindInPage,
    ToggleBookmark,
    ToggleBookmarks,
    ToggleHistory,
    ToggleDownloads,
    ToggleSidebar,
    CommandPalette,
    OpenDevTools,
    OpenClearBrowsingData,
}

/// Map a Win32 virtual-key code and modifiers to a browser command. Used by both
/// the WebView2 accelerator hook and the native window's own key events.
pub fn match_shortcut(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<BrowserShortcut> {
    use BrowserShortcut::*;

    const TAB: u32 = 0x09;
    const LEFT: u32 = 0x25;
    const RIGHT: u32 = 0x27;
    const DELETE: u32 = 0x2E;
    const NUMPAD_0: u32 = 0x60;
    const NUMPAD_ADD: u32 = 0x6B;
    const NUMPAD_SUBTRACT: u32 = 0x6D;
    const F4: u32 = 0x73;
    const F5: u32 = 0x74;
    const F11: u32 = 0x7A;
    const F12: u32 = 0x7B;
    const OEM_PLUS: u32 = 0xBB;
    const OEM_MINUS: u32 = 0xBD;
    const fn key(c: char) -> u32 {
        c as u32
    }
    const A: [u32; 14] = [
        key('T'), key('W'), key('N'), key('L'), key('R'), key('P'), key('F'),
        key('D'), key('B'), key('O'), key('H'), key('J'), key('I'), key('M'),
    ];
    let [t, w, n, l, r, p, f, d, b, o, h, j, i, m] = A;

    match (ctrl, alt, shift) {
        (true, false, false) => match vk {
            k if k == t => Some(NewTab),
            k if k == w || k == F4 => Some(CloseTab),
            k if k == n => Some(NewWindow),
            k if k == l => Some(FocusOmnibox),
            k if k == r => Some(Reload),
            k if k == p => Some(Print),
            k if k == f => Some(FindInPage),
            k if k == d => Some(ToggleBookmark),
            k if k == h => Some(ToggleHistory),
            k if k == j => Some(ToggleDownloads),
            k if k == m => Some(ToggleMute),
            F5 => Some(HardReload),
            TAB => Some(NextTab),
            0x31..=0x38 => Some(SelectTab((vk - 0x31) as usize)),
            0x39 => Some(SelectLastTab),
            0x30 | NUMPAD_0 => Some(ZoomReset),
            OEM_PLUS | NUMPAD_ADD => Some(ZoomIn),
            OEM_MINUS | NUMPAD_SUBTRACT => Some(ZoomOut),
            _ => None,
        },
        (true, false, true) => match vk {
            k if k == t => Some(ReopenClosedTab),
            k if k == n => Some(NewPrivateWindow),
            k if k == p => Some(CommandPalette),
            k if k == r => Some(HardReload),
            k if k == b => Some(ToggleSidebar),
            k if k == o => Some(ToggleBookmarks),
            k if k == i => Some(OpenDevTools),
            DELETE => Some(OpenClearBrowsingData),
            TAB => Some(PrevTab),
            OEM_PLUS | NUMPAD_ADD => Some(ZoomIn),
            OEM_MINUS | NUMPAD_SUBTRACT => Some(ZoomOut),
            _ => None,
        },
        (false, true, false) => match vk {
            k if k == d => Some(FocusOmnibox),
            LEFT => Some(GoBack),
            RIGHT => Some(GoForward),
            _ => None,
        },
        (false, false, false) => match vk {
            F5 => Some(Reload),
            F11 => Some(ToggleFullscreen),
            F12 => Some(OpenDevTools),
            _ => None,
        },
        _ => None,
    }
}

/// Deterministic child HWND stacking order for sibling WebViews.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZOrder {
    Bottom,
    Top,
}

/// Style the frameless window: shadow, rounded corners, hairline border and icons.
pub fn apply_window_polish(window: &Window, appearance: Appearance) {
    #[cfg(target_os = "windows")]
    windows::apply_window_polish(window);
    apply_window_appearance(window, appearance);
}

/// Recolour the native window after a theme change.
pub fn apply_window_appearance(window: &Window, appearance: Appearance) {
    window.set_background_color(Some(appearance.frame_rgba()));
    #[cfg(target_os = "windows")]
    windows::apply_window_appearance(window, appearance);
}

/// Update OS-native window corner rounding when maximize/restore state changes.
pub fn update_window_corners(window: &Window, is_maximized: bool) {
    #[cfg(target_os = "windows")]
    windows::update_window_corners(window, is_maximized);
    #[cfg(not(target_os = "windows"))]
    let _ = (window, is_maximized);
}

/// Restore (if minimized) and bring an existing browser window to the foreground.
pub fn bring_window_to_foreground(window: &Window) {
    #[cfg(target_os = "windows")]
    windows::bring_window_to_foreground(window);
    #[cfg(not(target_os = "windows"))]
    {
        window.set_minimized(false);
        window.set_focus();
    }
}

/// Open a native OS folder picker for selecting an unpacked Chrome/Brave extension directory.
pub fn pick_extension_folder(owner: &Window) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        windows::pick_extension_folder(owner)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = owner;
        None
    }
}

/// Ask for the password file another browser exported.
pub fn pick_password_file(owner: &Window) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        windows::pick_password_file(owner)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = owner;
        None
    }
}

/// Have the operating system confirm who is at the PC before showing a password.
pub fn verify_user(owner: &Window, message: &str, on_done: impl FnOnce(bool) + Send + 'static) {
    #[cfg(target_os = "windows")]
    windows::verify_user(owner, message, on_done);
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (owner, message);
        on_done(false);
    }
}

pub fn copy_secret(owner: &Window, text: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::copy_secret(owner, text)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (owner, text);
        false
    }
}

/// Reveal a downloaded file in the OS file manager (`explorer.exe /select,<path>` on Windows).
pub fn open_download_folder(path: &str) {
    #[cfg(target_os = "windows")]
    windows::open_download_folder(path);
    #[cfg(not(target_os = "windows"))]
    let _ = path;
}

/// Sample `(process_count, total_working_set_mb, total_private_mb)` for this
/// browser process tree (host + WebView2 children).
pub fn sample_process_tree_memory() -> (u32, f32, f32) {
    #[cfg(target_os = "windows")]
    {
        windows::sample_process_tree_memory()
    }
    #[cfg(not(target_os = "windows"))]
    {
        (1, 0.0, 0.0)
    }
}

/// Trim unused working-set pages across this process tree back to the OS.
pub fn trim_process_tree_memory() {
    #[cfg(target_os = "windows")]
    windows::trim_process_tree_memory();
}

/// Toggle OS power/EcoQoS throttling for the browser process tree when unfocused.
pub fn set_process_eco_qos(enabled: bool) {
    #[cfg(target_os = "windows")]
    windows::set_process_eco_qos(enabled);
    #[cfg(not(target_os = "windows"))]
    let _ = enabled;
}

/// Single shared WebView context + `ICoreWebView2Environment` pool for all
/// Chrome UI, Normal, and InPrivate WebViews (guarantees one process tree with
/// browser extensions enabled).
pub struct WebViewProfilePool {
    normal_context: WebContext,
    theme: PageTheme,
    #[cfg(target_os = "windows")]
    shared_env: Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment>,
}

impl WebViewProfilePool {
    pub fn new(webview_data_dir: PathBuf) -> Self {
        Self {
            normal_context: WebContext::new(Some(webview_data_dir)),
            theme: PageTheme::System,
            #[cfg(target_os = "windows")]
            shared_env: None,
        }
    }

    /// Colour scheme that pages opened from now on should prefer.
    pub fn set_theme(&mut self, theme: PageTheme) {
        self.theme = theme;
    }

    fn builder(&mut self, is_private: bool, background: (u8, u8, u8, u8)) -> WebViewBuilder<'_> {
        #[cfg(target_os = "windows")]
        let theme = self.theme.for_window(is_private);
        #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
        let mut builder = WebViewBuilder::new_with_web_context(&mut self.normal_context)
            .with_incognito(is_private)
            .with_background_color(background);

        #[cfg(target_os = "windows")]
        {
            builder = builder
                .with_theme(theme.into())
                .with_browser_extensions_enabled(true)
                .with_additional_browser_args(BROWSER_ARGS);
            if let Some(env) = &self.shared_env {
                builder = builder.with_environment(env.clone());
            }
        }

        builder
    }

    fn capture_shared_env(&mut self, webview: &WebView) {
        #[cfg(target_os = "windows")]
        {
            if self.shared_env.is_none() {
                self.shared_env = Some(webview.environment());
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = webview;
    }
}

/// Colour scheme reported to pages through `prefers-color-scheme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageTheme {
    System,
    Light,
    Dark,
}

impl PageTheme {
    pub fn from_setting(value: &str) -> Self {
        match value {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }

    /// Private windows are always dark.
    fn for_window(self, is_private: bool) -> Self {
        if is_private {
            Self::Dark
        } else {
            self
        }
    }
}

#[cfg(target_os = "windows")]
impl From<PageTheme> for Theme {
    fn from(value: PageTheme) -> Self {
        match value {
            PageTheme::System => Theme::Auto,
            PageTheme::Light => Theme::Light,
            PageTheme::Dark => Theme::Dark,
        }
    }
}

/// Callbacks wired from a Content WebView back to the `tao` event loop.
pub struct ContentCallbacks {
    /// `(matches, active)` where `active` is the 1-based highlighted match.
    pub on_find_result: Rc<dyn Fn(u32, u32) + 'static>,
    /// The page entered (`true`) or left HTML fullscreen.
    pub on_page_fullscreen: Box<dyn Fn(bool) + 'static>,
    pub on_title_changed: Box<dyn Fn(String) + 'static>,
    pub on_page_load: Box<dyn Fn(PageLoadEvent, String) + 'static>,
    pub on_source_changed: Box<dyn Fn(String) + 'static>,
    pub on_history_changed: Box<dyn Fn(bool, bool) + 'static>,
    pub on_audio_changed: Box<dyn Fn(bool) + 'static>,
    pub on_favicon_changed: Box<dyn Fn(Option<String>) + 'static>,
    pub on_zoom_changed: Box<dyn Fn(u16) + 'static>,
    pub on_download_update: Box<dyn Fn(DownloadItem) + 'static>,
    pub on_shield_blocked: Box<dyn Fn(BlockKind) + 'static>,
    pub on_https_upgrade: Box<dyn Fn(String) + 'static>,
    /// `(url, open_in_background)`
    pub on_new_tab_requested: Box<dyn Fn(String, bool) + 'static>,
    pub on_shortcut: Box<dyn Fn(BrowserShortcut) + 'static>,
    /// `(page address, hint)`
    pub on_login_hint: Box<dyn Fn(String, LoginHint) + 'static>,
}

/// Thin wrapper over a child `wry::WebView` with platform-isolated browser hooks.
pub struct ChildWebView {
    inner: WebView,
    #[cfg(target_os = "windows")]
    find: windows::FindSession,
    #[cfg(target_os = "windows")]
    start_script: windows::StartScript,
}

impl ChildWebView {
    /// Build the Chrome UI child WebView occupying `(0, 0, w, h)` at bottom z-order.
    #[allow(clippy::too_many_arguments)]
    pub fn create_chrome<FIpc, FShortcut>(
        window: &Window,
        pool: &mut WebViewProfilePool,
        appearance: Appearance,
        bounds: Rect,
        page: String,
        wallpaper_loader: WallpaperLoader,
        on_ipc: FIpc,
        on_shortcut: FShortcut,
    ) -> wry::Result<Self>
    where
        FIpc: Fn(String) + 'static,
        FShortcut: Fn(BrowserShortcut) + 'static,
    {
        let builder = pool.builder(appearance.is_private, appearance.frame_rgba());
        // InPrivate profiles upgrade http to https before the request reaches the
        // handler, so private windows are served over https from the start. Normal
        // windows keep the http origin, where saved shortcuts live.
        #[cfg(target_os = "windows")]
        let builder = builder.with_https_scheme(appearance.is_private);
        let mut builder = builder
            .with_bounds(bounds)
            .with_visible(true)
            .with_focused(false)
            .with_devtools(cfg!(debug_assertions))
            .with_hotkeys_zoom(false)
            .with_url(CHROME_UI_ORIGIN)
            .with_custom_protocol("chrome-ui".to_string(), move |_id, request| {
                let uri = request.uri().to_string();
                if is_wallpaper_route(&uri) {
                    return match wallpaper_loader() {
                        Some((mime, bytes)) => build_asset_response(mime, Cow::Owned(bytes)),
                        None => build_not_found_response(),
                    };
                }
                if ui::is_chrome_page(&uri) {
                    let html = Cow::Owned(page.clone().into_bytes());
                    return build_asset_response("text/html; charset=utf-8", html);
                }
                build_not_found_response()
            })
            .with_navigation_handler(|url| is_chrome_ui_url(&url))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_ipc_handler(move |request| {
                // Defense-in-depth: only honor Chrome IPC from our exact Chrome UI origin.
                let origin = request.uri().to_string();
                if is_chrome_ui_url(&origin) {
                    on_ipc(request.into_body());
                }
            });

        #[cfg(target_os = "windows")]
        {
            builder = builder.with_default_context_menus(false);
        }

        let webview = builder.build_as_child(window)?;
        pool.capture_shared_env(&webview);

        #[cfg(target_os = "windows")]
        {
            windows::configure_chrome_settings(&webview);
            windows::configure_z_order(&webview, ZOrder::Bottom);
            windows::attach_accelerator_hook(&webview, on_shortcut);
        }
        #[cfg(not(target_os = "windows"))]
        let _ = on_shortcut;

        Ok(Self {
            inner: webview,
            #[cfg(target_os = "windows")]
            find: windows::FindSession::default(),
            #[cfg(target_os = "windows")]
            start_script: Rc::default(),
        })
    }

    /// Build a tab Content child WebView with Brave Shields, HTTPS auto-upgrade,
    /// downloads, Memory Saver hooks, and keyboard shortcuts.
    #[allow(clippy::too_many_arguments)]
    pub fn create_content(
        window: &Window,
        pool: &mut WebViewProfilePool,
        appearance: Appearance,
        initial_url: &str,
        bounds: Rect,
        visible: bool,
        zoom_percent: u16,
        shields: ShieldsEngine,
        https_upgrade_enabled: Arc<AtomicBool>,
        callbacks: ContentCallbacks,
        start_script: &str,
    ) -> wry::Result<Self> {
        let shields_for_nav = shields.clone();
        let on_https_upgrade = callbacks.on_https_upgrade;
        let last_middle_click: Rc<Cell<Option<Instant>>> = Rc::default();
        let middle_click = Rc::clone(&last_middle_click);
        let on_title_changed = callbacks.on_title_changed;
        let on_page_load = callbacks.on_page_load;
        let on_new_tab_requested = callbacks.on_new_tab_requested;
        let on_login_hint = callbacks.on_login_hint;

        let builder = pool
            .builder(appearance.is_private, appearance.page_rgba())
            .with_bounds(bounds)
            .with_visible(visible)
            .with_focused(visible)
            .with_clipboard(true)
            .with_hotkeys_zoom(true)
            .with_initialization_script(MIDDLE_CLICK_SCRIPT)
            .with_initialization_script(include_str!("login.js"))
            .with_ipc_handler(move |request| {
                // Pages are untrusted: these two hints are all they can send, and
                // the page's address comes from WebView2, not from the message.
                let body = request.body();
                if body == MIDDLE_CLICK_MESSAGE {
                    last_middle_click.set(Some(Instant::now()));
                } else if body.len() <= MAX_LOGIN_HINT {
                    if let Ok(hint) = serde_json::from_str::<LoginMessage>(body) {
                        on_login_hint(request.uri().to_string(), hint.login);
                    }
                }
            })
            .with_document_title_changed_handler(move |title| {
                on_title_changed(title);
            })
            .with_on_page_load_handler(move |event, url| {
                on_page_load(event, url);
            })
            .with_navigation_handler(move |url| {
                if is_internal_or_chrome_url(&url) {
                    return true;
                }
                if https_upgrade_enabled.load(Ordering::Relaxed) {
                    let site_enabled = shields_for_nav.is_shields_enabled_for(&url);
                    if let Some(upgraded) = shields::maybe_upgrade_https(&url, site_enabled) {
                        on_https_upgrade(upgraded);
                        return false;
                    }
                }
                true
            })
            .with_new_window_req_handler(move |url, _features| {
                if !url.is_empty() && url != "about:blank" {
                    let middle = middle_click
                        .take()
                        .is_some_and(|at| at.elapsed() < MIDDLE_CLICK_WINDOW);
                    on_new_tab_requested(url, middle || ctrl_click_in_progress());
                }
                NewWindowResponse::Deny
            });

        // Built empty: the scripts and hooks below must be in place before the
        // first page loads.
        let webview = builder.build_as_child(window)?;
        pool.capture_shared_env(&webview);

        #[cfg(target_os = "windows")]
        {
            windows::configure_content_zoom_settings(&webview);
            windows::attach_fullscreen_hook(&webview, callbacks.on_page_fullscreen);
            windows::configure_z_order(&webview, ZOrder::Top);
            if !visible {
                windows::set_memory_usage_low(&webview, true);
            }
            if zoom_percent != 100 {
                windows::set_zoom_factor(&webview, (zoom_percent.clamp(50, 200) as f64) / 100.0);
            }
            windows::attach_zoom_changed_hook(&webview, callbacks.on_zoom_changed);
            windows::attach_media_permission_hook(&webview);
            windows::attach_shields_hook(&webview, shields, callbacks.on_shield_blocked);
            windows::attach_download_hook(&webview, callbacks.on_download_update);
            windows::attach_content_state_hooks(
                &webview,
                callbacks.on_source_changed,
                callbacks.on_history_changed,
                callbacks.on_audio_changed,
                callbacks.on_favicon_changed,
            );
            windows::attach_accelerator_hook(&webview, callbacks.on_shortcut);
        }
        #[cfg(not(target_os = "windows"))]
        {
            if zoom_percent != 100 {
                let _ = webview.zoom((zoom_percent.clamp(50, 200) as f64) / 100.0);
            }
            let _ = (
                shields,
                callbacks.on_zoom_changed,
                callbacks.on_shield_blocked,
                callbacks.on_download_update,
                callbacks.on_source_changed,
                callbacks.on_history_changed,
                callbacks.on_audio_changed,
                callbacks.on_favicon_changed,
                callbacks.on_shortcut,
                callbacks.on_page_fullscreen,
                callbacks.on_find_result,
            );
        }

        let page = Self {
            inner: webview,
            #[cfg(target_os = "windows")]
            find: windows::FindSession::new(callbacks.on_find_result),
            #[cfg(target_os = "windows")]
            start_script: Rc::default(),
        };
        page.set_start_script(start_script);
        if !initial_url.is_empty() {
            page.load_url(initial_url)?;
        }
        Ok(page)
    }

    /// Replace the script that runs before every page's own, from the next load on.
    pub fn set_start_script(&self, script: &str) {
        #[cfg(target_os = "windows")]
        windows::set_start_script(&self.inner, &self.start_script, script);
        #[cfg(not(target_os = "windows"))]
        let _ = script;
    }

    /// Cut the page's corners and open `holes` in it, through which the browser UI
    /// underneath shows. All values are physical px relative to the page.
    pub fn set_shape(&self, width: i32, height: i32, radius: i32, holes: &[OverlayRect]) {
        #[cfg(target_os = "windows")]
        windows::set_shape(&self.inner, width, height, radius, holes);
        #[cfg(not(target_os = "windows"))]
        let _ = (width, height, radius, holes);
    }

    /// Switch the preferred colour scheme and backdrop. `theme` applies to the
    /// whole WebView2 profile.
    pub fn set_theme(&self, theme: PageTheme, is_private: bool, background: (u8, u8, u8, u8)) {
        #[cfg(target_os = "windows")]
        {
            let _ = self.inner.set_theme(theme.for_window(is_private).into());
        }
        #[cfg(not(target_os = "windows"))]
        let _ = (theme, is_private);
        let _ = self.inner.set_background_color(background);
    }

    /// Pages without a background of their own are written for white. Until the
    /// first one has loaded the view keeps the theme's colour, to avoid a flash.
    pub fn use_white_background(&self) {
        let _ = self.inner.set_background_color(PAGE_WHITE);
    }

    /// Put a login into the page's form, but only if it is still on `origin`.
    pub fn fill_login(&self, origin: &str, username: &str, password: &str) {
        let args = [origin, username, password].map(|v| serde_json::Value::from(v).to_string());
        let _ = self
            .inner
            .evaluate_script(&format!("{}({})", FILL_SCRIPT.trim(), args.join(",")));
    }

    /// Highlight `query` in the page and move to the next or previous match.
    pub fn find(&self, query: &str, forward: bool) {
        #[cfg(target_os = "windows")]
        if self.find.search(&self.inner, query, forward) {
            return;
        }
        if let Ok(escaped) = serde_json::to_string(query) {
            let backwards = !forward;
            let _ = self
                .inner
                .evaluate_script(&format!("window.find({escaped}, false, {backwards}, true);"));
        }
    }

    pub fn stop_find(&self) {
        #[cfg(target_os = "windows")]
        self.find.stop();
    }

    pub fn set_muted(&self, muted: bool) {
        #[cfg(target_os = "windows")]
        windows::set_muted(&self.inner, muted);
        #[cfg(not(target_os = "windows"))]
        let _ = muted;
    }

    /// Reload the page and revalidate everything it uses.
    pub fn hard_reload(&self) {
        #[cfg(target_os = "windows")]
        windows::hard_reload(&self.inner);
        #[cfg(not(target_os = "windows"))]
        {
            let _ = self.inner.reload();
        }
    }

    pub fn set_bounds(&self, rect: Rect) -> wry::Result<()> {
        self.inner.set_bounds(rect)
    }

    pub fn set_visible(&self, visible: bool) -> wry::Result<()> {
        self.inner.set_visible(visible)
    }

    pub fn set_z_order(&self, z: ZOrder) {
        #[cfg(target_os = "windows")]
        windows::configure_z_order(&self.inner, z);
        #[cfg(not(target_os = "windows"))]
        let _ = z;
    }

    pub fn set_memory_usage_low(&self, low: bool) {
        #[cfg(target_os = "windows")]
        windows::set_memory_usage_low(&self.inner, low);
        #[cfg(not(target_os = "windows"))]
        let _ = low;
    }

    pub fn set_zoom(&self, zoom_percent: u16) {
        let factor = (zoom_percent.clamp(50, 200) as f64) / 100.0;
        #[cfg(target_os = "windows")]
        windows::set_zoom_factor(&self.inner, factor);
        #[cfg(not(target_os = "windows"))]
        {
            let _ = self.inner.zoom(factor);
        }
    }

    pub fn zoom_factor(&self) -> f64 {
        #[cfg(target_os = "windows")]
        {
            windows::zoom_factor(&self.inner)
        }
        #[cfg(not(target_os = "windows"))]
        {
            1.0
        }
    }

    pub fn show_print_ui(&self) {
        #[cfg(target_os = "windows")]
        windows::show_print_ui(&self.inner);
        #[cfg(not(target_os = "windows"))]
        {
            let _ = self.inner.evaluate_script("window.print();");
        }
    }

    pub fn open_devtools(&self) {
        #[cfg(target_os = "windows")]
        windows::open_devtools(&self.inner);
    }

    pub fn clear_browsing_data<F>(
        &self,
        clear_history: bool,
        clear_cache: bool,
        clear_cookies: bool,
        on_done: F,
    ) where
        F: FnOnce(Result<(), String>) + 'static,
    {
        #[cfg(target_os = "windows")]
        windows::clear_browsing_data(
            &self.inner,
            clear_history,
            clear_cache,
            clear_cookies,
            on_done,
        );
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (clear_history, clear_cache, clear_cookies);
            on_done(Ok(()));
        }
    }

    pub fn supports_browser_extensions(&self) -> bool {
        #[cfg(target_os = "windows")]
        {
            windows::supports_browser_extensions(&self.inner)
        }
        #[cfg(not(target_os = "windows"))]
        {
            false
        }
    }

    pub fn add_browser_extension<F>(&self, folder_path: &str, on_done: F)
    where
        F: FnOnce(Result<WebViewExtension, String>) + 'static,
    {
        #[cfg(target_os = "windows")]
        windows::add_browser_extension(&self.inner, folder_path, move |res| {
            on_done(res.map(|r| WebViewExtension {
                id: r.id,
                name: r.name,
                enabled: r.enabled,
            }));
        });
        #[cfg(not(target_os = "windows"))]
        {
            let _ = folder_path;
            on_done(Err("Browser extensions require Windows WebView2".to_string()));
        }
    }

    pub fn get_browser_extensions<F>(&self, on_done: F)
    where
        F: FnOnce(Result<Vec<WebViewExtension>, String>) + 'static,
    {
        #[cfg(target_os = "windows")]
        windows::get_browser_extensions(&self.inner, move |res| {
            on_done(res.map(|items| {
                items
                    .into_iter()
                    .map(|r| WebViewExtension {
                        id: r.id,
                        name: r.name,
                        enabled: r.enabled,
                    })
                    .collect()
            }));
        });
        #[cfg(not(target_os = "windows"))]
        on_done(Ok(Vec::new()));
    }

    pub fn set_browser_extension_enabled<F>(&self, ext_id: &str, enabled: bool, on_done: F)
    where
        F: FnOnce(Result<(), String>) + 'static,
    {
        #[cfg(target_os = "windows")]
        windows::set_browser_extension_enabled(&self.inner, ext_id, enabled, on_done);
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (ext_id, enabled);
            on_done(Err("Browser extensions require Windows WebView2".to_string()));
        }
    }

    pub fn remove_browser_extension<F>(&self, ext_id: &str, on_done: F)
    where
        F: FnOnce(Result<(), String>) + 'static,
    {
        #[cfg(target_os = "windows")]
        windows::remove_browser_extension(&self.inner, ext_id, on_done);
        #[cfg(not(target_os = "windows"))]
        {
            let _ = ext_id;
            on_done(Err("Browser extensions require Windows WebView2".to_string()));
        }
    }

    pub fn focus(&self) -> wry::Result<()> {
        self.inner.focus()
    }

    pub fn load_url(&self, url: &str) -> wry::Result<()> {
        self.inner.load_url(url)
    }

    pub fn reload(&self) -> wry::Result<()> {
        self.inner.reload()
    }

    pub fn stop(&self) {
        #[cfg(target_os = "windows")]
        windows::stop_loading(&self.inner);
    }

    pub fn go_back(&self) -> wry::Result<()> {
        self.inner.go_back()
    }

    pub fn go_forward(&self) -> wry::Result<()> {
        self.inner.go_forward()
    }

    pub fn can_go_back(&self) -> bool {
        self.inner.can_go_back().unwrap_or(false)
    }

    pub fn can_go_forward(&self) -> bool {
        self.inner.can_go_forward().unwrap_or(false)
    }

    pub fn url(&self) -> Option<String> {
        self.inner.url().ok()
    }

    pub fn evaluate_script(&self, js: &str) -> wry::Result<()> {
        self.inner.evaluate_script(js)
    }

    /// Soft-suspend this tab (hide + WebView2 `TrySuspend` + low memory level).
    pub fn suspend(&self) {
        #[cfg(target_os = "windows")]
        windows::suspend(&self.inner);
        #[cfg(not(target_os = "windows"))]
        {
            let _ = self.inner.set_visible(false);
        }
    }

    /// Resume a suspended tab (WebView2 `Resume` + normal memory level + show).
    pub fn resume(&self) {
        #[cfg(target_os = "windows")]
        windows::resume(&self.inner);
        #[cfg(not(target_os = "windows"))]
        {
            let _ = self.inner.set_visible(true);
        }
    }

    /// Returns `true` if this WebView is actively playing audio.
    pub fn is_playing_audio(&self) -> bool {
        #[cfg(target_os = "windows")]
        {
            windows::is_playing_audio(&self.inner)
        }
        #[cfg(not(target_os = "windows"))]
        {
            false
        }
    }

    /// Returns the page's current favicon URI from WebView2, if available.
    pub fn favicon_uri(&self) -> Option<String> {
        #[cfg(target_os = "windows")]
        {
            windows::favicon_uri(&self.inner)
        }
        #[cfg(not(target_os = "windows"))]
        {
            None
        }
    }
}

/// Built-in zero-RAM Power-Up Extensions metadata catalog.
pub fn builtin_extensions_catalog(enabled_ids: &[String]) -> Vec<ExtensionInfo> {
    const BUILTINS: &[(&str, &str, &str, &str)] = &[
        (
            "cookie-blocker",
            "Cookie Banner Blocker",
            "1.0",
            "Hides intrusive GDPR & cookie consent overlays automatically.",
        ),
        (
            "dark-reader",
            "Auto Dark Mode",
            "1.0",
            "Applies a clean smart dark theme to bright websites while preserving media.",
        ),
        (
            "yt-enhancer",
            "YouTube Ad & Sponsor Skipper",
            "1.0",
            "Auto-clicks Skip Ad buttons and fast-forwards ad slots on YouTube.",
        ),
        (
            "allow-copy",
            "Force Right-Click & Copy",
            "1.0",
            "Restores text selection, copy, and context menus on restricted pages.",
        ),
    ];

    BUILTINS
        .iter()
        .map(|&(id, name, version, desc)| ExtensionInfo {
            id: id.to_string(),
            name: name.to_string(),
            version: version.to_string(),
            description: desc.to_string(),
            enabled: enabled_ids.iter().any(|e| e == id),
            is_builtin: true,
            path: None,
        })
        .collect()
}

/// Returns `true` if `id` is one of the 4 built-in Power-Up Extension IDs.
pub fn is_builtin_extension_id(id: &str) -> bool {
    matches!(
        id,
        "cookie-blocker" | "dark-reader" | "yt-enhancer" | "allow-copy"
    )
}

/// Build an idempotent JS snippet applying (or cleanly removing) all 4 Built-in
/// Power-Up Extensions on a live external HTTP(S) Content WebView.
pub fn builtin_extensions_sync_script(enabled_ids: &[String], page_url: &str) -> String {
    let has = |id: &str| enabled_ids.iter().any(|e| e == id);
    let cookie_on = has("cookie-blocker");
    let dark_on = has("dark-reader");
    let yt_on = has("yt-enhancer") && is_youtube_url(page_url);
    let copy_on = has("allow-copy");

    format!(
        r#"(() => {{
  const setStyle = (id, css) => {{
    let el = document.getElementById(id);
    if (!css) {{ if (el) el.remove(); return; }}
    if (!el) {{
      el = document.createElement('style');
      el.id = id;
      (document.head || document.documentElement).appendChild(el);
    }}
    if (el.textContent !== css) el.textContent = css;
  }};

  // 1. Cookie Banner Blocker
  setStyle('__brave_rust_ext_cookie', {cookie_css});

  // 2. Auto Dark Mode (skips already-dark pages & counter-inverts media)
  (() => {{
    const on = {dark_on};
    if (!on) {{ setStyle('__brave_rust_ext_dark', ''); return; }}
    const cs = getComputedStyle(document.documentElement);
    const bodyCs = document.body ? getComputedStyle(document.body) : null;
    const bg = (bodyCs && bodyCs.backgroundColor && bodyCs.backgroundColor !== 'rgba(0, 0, 0, 0)')
      ? bodyCs.backgroundColor : cs.backgroundColor;
    const m = /rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(bg || '');
    const luma = m ? (0.299 * +m[1] + 0.587 * +m[2] + 0.114 * +m[3]) : 255;
    const alreadyDark = (cs.colorScheme || '').includes('dark') || luma < 110;
    setStyle('__brave_rust_ext_dark', alreadyDark ? '' :
      'html{{filter:invert(0.92) hue-rotate(180deg) !important;background:#111 !important;}}' +
      'img,video,picture,canvas,svg,iframe{{filter:invert(1) hue-rotate(180deg) !important;}}'
    );
  }})();

  // 3. YouTube Ad & Sponsor Skipper
  (() => {{
    if (window.__braveRustYtTimer) {{ clearInterval(window.__braveRustYtTimer); window.__braveRustYtTimer = null; }}
    if (!{yt_on}) return;
    const tick = () => {{
      const skip = document.querySelector('.ytp-ad-skip-button, .ytp-ad-skip-button-modern, .ytp-skip-ad-button');
      if (skip) skip.click();
      const player = document.querySelector('.html5-video-player.ad-showing');
      const vid = player && player.querySelector('video');
      if (vid && isFinite(vid.duration) && vid.duration > 0) {{
        vid.muted = true;
        vid.currentTime = vid.duration;
      }}
    }};
    tick();
    window.__braveRustYtTimer = setInterval(tick, 600);
  }})();

  // 4. Force Right-Click & Copy
  (() => {{
    setStyle('__brave_rust_ext_copy', {copy_on} ? '*{{user-select:text !important;-webkit-user-select:text !important;}}' : '');
    if ({copy_on} && !window.__braveRustAllowCopy) {{
      window.__braveRustAllowCopy = true;
      for (const ev of ['contextmenu', 'copy', 'cut', 'selectstart']) {{
        window.addEventListener(ev, (e) => e.stopPropagation(), true);
      }}
    }}
  }})();
}})();"#,
        cookie_css = if cookie_on {
            "'#onetrust-banner-sdk,#onetrust-consent-sdk,.cc-window,.cc-banner,[id*=\"cookie-banner\"],[class*=\"cookie-banner\"],[id*=\"cookie-consent\"],[class*=\"cookie-consent\"],[aria-label*=\"cookie\" i][role=\"dialog\"]{display:none !important;visibility:hidden !important;pointer-events:none !important;}'"
        } else {
            "''"
        },
        dark_on = dark_on,
        yt_on = yt_on,
        copy_on = copy_on,
    )
}

fn is_youtube_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    host.eq_ignore_ascii_case("youtube.com")
        || host.to_ascii_lowercase().ends_with(".youtube.com")
}

/// Build a logical-pixel `wry::Rect` (automatically scaled to physical pixels by `wry`).
pub fn make_logical_rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(x, y).into(),
        size: LogicalSize::new(width.max(0.0), height.max(0.0)).into(),
    }
}

fn ctrl_click_in_progress() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::ctrl_click_in_progress()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Returns `true` when a `chrome-ui` request targets the custom wallpaper route (`/wallpaper`).
pub fn is_wallpaper_route(uri: &str) -> bool {
    let without_query = uri.split(['?', '#']).next().unwrap_or(uri);
    let path = if let Some(idx) = without_query.find("://") {
        let after = &without_query[idx + 3..];
        match after.find('/') {
            Some(slash) => &after[slash..],
            None => "/",
        }
    } else {
        without_query
    };
    let clean = path.trim_start_matches('/');
    let clean = clean.strip_prefix("app/").unwrap_or(clean);
    clean == "wallpaper"
}

/// Strictly validates that `url` belongs to the embedded Chrome UI origin
/// (`chrome-ui://app/...`, `chrome-ui://localhost/...`, or Windows WebView2's
/// `http(s)://chrome-ui.{app,localhost}/...`), rejecting spoofed lookalike domains.
pub fn is_chrome_ui_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    if parsed.port().is_some() || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    match parsed.scheme() {
        "chrome-ui" => host.eq_ignore_ascii_case("app") || host.eq_ignore_ascii_case("localhost"),
        "http" | "https" => {
            host.eq_ignore_ascii_case("chrome-ui.app")
                || host.eq_ignore_ascii_case("chrome-ui.localhost")
        }
        _ => false,
    }
}

/// Returns `true` for `brave://newtab`, which the browser UI draws itself.
pub fn is_newtab_url(url: &str) -> bool {
    url.trim()
        .trim_end_matches('/')
        .eq_ignore_ascii_case(NEWTAB_URL)
}

/// Title of a page the browser UI draws itself, or `None` for web pages.
pub fn builtin_page_title(url: &str) -> Option<&'static str> {
    let url = url.trim();
    let is_settings = url
        .get(..SETTINGS_URL.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(SETTINGS_URL))
        && matches!(url.as_bytes().get(SETTINGS_URL.len()), None | Some(b'/'));
    if is_newtab_url(url) {
        Some("New Tab")
    } else if is_settings {
        Some("Settings")
    } else {
        None
    }
}

pub fn is_builtin_page(url: &str) -> bool {
    builtin_page_title(url).is_some()
}

/// Returns `true` for internal UI, New Tab Page, or non-network schemes that
/// Shields/HTTPS-upgrade/History must never touch.
pub fn is_internal_or_chrome_url(url: &str) -> bool {
    let trimmed = url.trim();
    if is_newtab_url(trimmed) || is_chrome_ui_url(trimmed) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("brave://")
        || lower.starts_with("about:")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("javascript:")
        || lower.starts_with("file://")
}

fn build_asset_response(mime: &'static str, body: Cow<'static, [u8]>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", mime)
        .header("Cache-Control", "no-store")
        .body(body)
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(&[])))
}

fn build_not_found_response() -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header("Content-Type", "text/plain; charset=utf-8")
        .body(Cow::Borrowed(b"Not Found".as_slice()))
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(&[])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_newtab_and_internal_urls_cleanly() {
        assert!(is_newtab_url("brave://newtab"));
        assert!(is_newtab_url(" BRAVE://newtab/ "));
        assert!(!is_newtab_url("https://brave.com"));
        assert!(!is_newtab_url("brave://newtab.evil.com"));
        assert!(is_builtin_page("brave://settings"));
        assert!(is_builtin_page("Brave://settings/passwords"));
        assert!(!is_builtin_page("brave://settings.evil.com"));
        assert!(!is_builtin_page("https://brave.com/settings"));

        assert!(is_internal_or_chrome_url("http://chrome-ui.app/index.html"));
        assert!(is_internal_or_chrome_url("about:blank"));
        assert!(!is_internal_or_chrome_url("https://example.com"));

        assert!(is_wallpaper_route("chrome-ui://app/wallpaper?v=123"));
        assert!(is_wallpaper_route("http://chrome-ui.app/wallpaper"));
        assert!(!is_wallpaper_route("chrome-ui://app/index.html"));
    }

    #[test]
    fn chrome_ui_origin_check_rejects_spoofed_hosts() {
        assert!(is_chrome_ui_url("chrome-ui://app/index.html"));
        assert!(is_chrome_ui_url("http://chrome-ui.app/index.html"));
        assert!(is_chrome_ui_url("http://chrome-ui.localhost/index.html"));
        assert!(is_chrome_ui_url("https://chrome-ui.localhost/chrome.js"));
        assert!(!is_chrome_ui_url("http://chrome-ui.localhost.evil.com/index.html"));
        assert!(!is_chrome_ui_url("http://chrome-ui.app.evil.com/index.html"));
        assert!(!is_chrome_ui_url("https://chrome-ui.evil.com/"));
        assert!(!is_chrome_ui_url("http://chrome-ui.localhost:8080/index.html"));
        assert!(!is_chrome_ui_url("https://example.com/?next=chrome-ui://app/"));
        assert!(!is_chrome_ui_url("javascript:alert(1)"));

        assert!(!is_internal_or_chrome_url("http://chrome-ui.localhost.evil.com/"));
    }

    #[test]
    fn shortcuts_map_to_commands() {
        use BrowserShortcut::*;
        let ctrl = |c: char| match_shortcut(c as u32, true, false, false);
        let ctrl_shift = |c: char| match_shortcut(c as u32, true, true, false);
        assert_eq!(ctrl('T'), Some(NewTab));
        assert_eq!(ctrl_shift('T'), Some(ReopenClosedTab));
        assert_eq!(ctrl('1'), Some(SelectTab(0)));
        assert_eq!(ctrl('8'), Some(SelectTab(7)));
        assert_eq!(ctrl('9'), Some(SelectLastTab));
        assert_eq!(ctrl('0'), Some(ZoomReset));
        assert_eq!(ctrl('D'), Some(ToggleBookmark));
        assert_eq!(ctrl_shift('P'), Some(CommandPalette));
        assert_eq!(match_shortcut(0x74, false, false, false), Some(Reload));
        assert_eq!(match_shortcut(0x74, true, false, false), Some(HardReload));

        // Editing keys, plain typing and AltGr (Ctrl+Alt) must reach the page.
        for c in ['A', 'C', 'V', 'X', 'Z', 'B'] {
            assert_eq!(ctrl(c), None, "Ctrl+{c}");
        }
        assert_eq!(match_shortcut('T' as u32, false, false, false), None);
        assert_eq!(match_shortcut('T' as u32, true, false, true), None);
        assert_eq!(match_shortcut('L' as u32, true, false, true), None);
    }

    #[test]
    fn private_windows_ignore_the_light_theme() {
        assert_eq!(PageTheme::from_setting("light").for_window(true), PageTheme::Dark);
        assert_eq!(PageTheme::from_setting("light").for_window(false), PageTheme::Light);
        let light_private = Appearance { dark: false, is_private: true };
        assert_ne!(light_private.page_rgba(), (255, 255, 255, 255));
    }

    #[test]
    fn builtin_extensions_catalog_and_scripts_work() {
        let enabled = vec!["cookie-blocker".to_string(), "yt-enhancer".to_string()];
        let catalog = builtin_extensions_catalog(&enabled);
        assert_eq!(catalog.len(), 4);
        assert!(catalog.iter().find(|e| e.id == "cookie-blocker").unwrap().enabled);
        assert!(!catalog.iter().find(|e| e.id == "dark-reader").unwrap().enabled);
        assert!(is_builtin_extension_id("allow-copy"));
        assert!(!is_builtin_extension_id("some-unpacked-id"));

        let script = builtin_extensions_sync_script(&enabled, "https://www.youtube.com/watch?v=1");
        assert!(script.contains("__brave_rust_ext_cookie"));
        assert!(script.contains("__braveRustYtTimer"));
    }

    #[test]
    fn process_tree_memory_sample_returns_nonzero_host_metrics() {
        let (procs, ws_mb, priv_mb) = sample_process_tree_memory();
        assert!(procs >= 1);
        #[cfg(target_os = "windows")]
        {
            assert!(ws_mb > 0.0);
            assert!(priv_mb > 0.0);
        }
        #[cfg(not(target_os = "windows"))]
        let _ = (ws_mb, priv_mb);
    }
}
