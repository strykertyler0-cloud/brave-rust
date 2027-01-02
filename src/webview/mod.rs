//! Page and browser UI views on top of `wry` and WebView2. The WebView2 calls
//! themselves live in the submodules.

mod downloads;
mod engine;
mod extensions;
mod games;
mod holder;
pub mod read_ahead;
mod resources;
mod security;
mod site_scripts;
mod meanwhile;
pub mod sketch;
mod windows;

pub use downloads::{
    begin_download, control_download, mark_as_downloaded, refuse_download, release_download,
    saved_at, set_last_download_id, uses_proxy, DownloadControl, DownloadOffer, DownloadProgress, EngineState,
};
pub use engine::Crash;
pub use extensions::{EngineExtension, ExtensionChange};
pub use games::{
    game_in_front, is_in_front, open_programs, set_memory_priority_low, watch_foreground, Game, OpenProgram,
};
pub use holder::{free_engine_folder, Holder};
pub use resources::{process_cost, CpuMeter, EngineProcess};
pub use security::{answer_permission, is_for_calls, random_below, random_token, sha1, sha256, sha256_of_file, verify_rsa};
pub use meanwhile::Meanwhile;
pub use windows::{
    engine_version, hide_window_outline, match_shortcut, notify, refuse_new_window, set_shortcuts,
    show_taskbar_progress, wait_for_exit,
};

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use tao::window::Window;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;
use windows_core::HSTRING;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::http::{Response, StatusCode};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

use wry::{Theme, WebViewBuilderExtWindows, WebViewExtWindows};

use crate::guard::{Guard, Route};
use crate::shields::BlockKind;
use crate::shortcuts::BrowserShortcut;
use crate::types::{Cookie, CookieKey};
use crate::types::{
    EngineInfo, ExtensionInfo, FieldRect, OverlayRect, CHROME_UI_ORIGIN, NEWTAB_URL,
};
use crate::ui::look::{self, Shades};
use crate::{scenery, timeline, ui};
use site_scripts::SiteScripts;

/// Appearance shared by the native window frame and every WebView in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Appearance {
    pub dark: bool,
    pub is_private: bool,
    pub shades: Shades,
}

fn rgba(color: u32) -> (u8, u8, u8, u8) {
    let [_, r, g, b] = color.to_be_bytes();
    (r, g, b, 255)
}

impl Appearance {
    /// Window frame colour, `--frame` in the style sheet.
    pub fn frame_rgba(self) -> (u8, u8, u8, u8) {
        rgba(self.shades.frame)
    }

    /// Hairline around the window. On light desktops it has to be a little stronger than
    /// the lines inside.
    pub fn border_rgb(self) -> (u8, u8, u8) {
        let strength = if self.dark || self.is_private { 0 } else { 14 };
        let (r, g, b, _) = rgba(look::mixed(self.shades.line, 0, strength));
        (r, g, b)
    }

    /// Colour behind a page until its first load finishes.
    pub fn page_rgba(self) -> (u8, u8, u8, u8) {
        if self.dark || self.is_private { rgba(self.shades.surface) } else { PAGE_WHITE }
    }
}

/// Chromium flags for the single shared `ICoreWebView2Environment`:
/// - no crash reporter, telemetry upload, sync or first-run work
/// - one renderer per site, and hard timer throttling in background tabs
/// - a bounded 512 MB disk cache, so revisits stay fast
/// - no advertising interfaces (Topics, Protected Audience and the like), no link pings
/// - no prerendering, spare renderer, casting or Edge-only overlays
/// - the older of the engine's two ways to draw, which needs 60 to 100 MB less
///
/// Component updates stay on (WebView2 needs them to fetch Widevine for DRM
/// playback) and so do SmartScreen, native occlusion and the GPU shader cache.
const BROWSER_ARGS: &str = concat!(
    "--disable-breakpad ",
    "--disable-domain-reliability ",
    "--disable-sync ",
    "--metrics-recording-only ",
    "--no-first-run ",
    "--no-pings ",
    "--process-per-site ",
    // Collect garbage soon after a page has settled, not only when more is needed.
    "--js-flags=--gc-memory-reducer-start-delay-ms=1500 ",
    "--disk-cache-size=536870912 ",
    "--enable-features=IntensiveWakeUpThrottling ",
    "--disable-features=SpareRendererForSitePerProcess,Prerender2,OptimizationHints,BrowsingTopics,PrivacySandboxAdsAPIs,AdInterestGroupAPI,Fledge,AttributionReporting,SharedStorageAPI,PrivateAggregationApi,FencedFrames,MediaRouter,DialMediaRouteProvider,msEdgeMouseGestureSupported,msEdgeMiniMenu,msWebOOUI,msPdfOOUI,Translate,SkiaGraphite"
);

/// Middle-clicks open links in the background, but WebView2's new-window request
/// does not say which button was used. This tells the host just before it happens.
///
/// The buttons at the side of a mouse go through the engine's history, which is empty
/// for a page that was asleep, so the host hears about them as well.
const MOUSE_SCRIPT: &str = "addEventListener('mousedown',e=>{if(e.button===1&&window.ipc)window.ipc.postMessage('middle-click')},true);\
addEventListener('mouseup',e=>{const m={3:'mouse-back',4:'mouse-forward'}[e.button];if(m&&e.isTrusted&&window.ipc)window.ipc.postMessage(m)},true);";
const MIDDLE_CLICK_MESSAGE: &str = "middle-click";
const MAX_LOGIN_HINT: usize = 8 * 1024;
const MAX_NAMES: usize = 512 * 1024;

/// See `shields/hide.js`.
#[derive(serde::Deserialize)]
struct NamesMessage {
    hide: Names,
}

#[derive(serde::Deserialize)]
struct Names {
    classes: Vec<String>,
    ids: Vec<String>,
}

/// Not `Debug`: it holds a password.
#[derive(serde::Deserialize)]
pub struct Login {
    pub username: String,
    pub password: String,
}

/// What a page says about its login form. Not `Debug`: it can hold a password.
#[derive(serde::Deserialize)]
#[serde(untagged)]
pub enum LoginHint {
    Sent { username: String, password: String },
    /// The form is being sent. Whether that worked shows when the page goes away, but a page
    /// that goes away may not get to say so.
    Tried { tried: Login },
    /// The first of two steps, before the page asks for the password.
    Name { first_step: String },
    Field {
        field: Option<FieldRect>,
        /// The field is for a password that does not exist yet.
        #[serde(default)]
        is_new: bool,
        /// The most characters it takes, if it says so.
        #[serde(default)]
        most: Option<usize>,
        #[serde(default)]
        name: String,
    },
}

#[derive(serde::Deserialize)]
struct LoginMessage {
    login: LoginHint,
}

/// Tells the host how large an extension's popup wants to be.
const POPUP_SIZE_SCRIPT: &str = include_str!("popup.js");

pub enum PopupEvent {
    Size(f64, f64),
    Open(String),
    /// The user turned to something else.
    Blurred,
    /// The popup closed itself.
    Close,
}

const MIDDLE_CLICK_WINDOW: Duration = Duration::from_millis(1500);
/// What a window shows before anything has loaded.
pub const BLANK_URL: &str = "about:blank";
pub const PAGE_WHITE: (u8, u8, u8, u8) = (255, 255, 255, 255);
const FILL_SCRIPT: &str = include_str!("fill.js");

/// Finds the wallpaper or website icon that an address of the UI stands for.
pub type PictureLoader = Arc<dyn Fn(&str) -> Option<(&'static str, Vec<u8>)> + Send + Sync + 'static>;

/// Deterministic child HWND stacking order for sibling WebViews.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZOrder {
    Bottom,
    Top,
}

/// Style the frameless window: shadow, rounded corners, hairline border and icons.
pub fn apply_window_polish(window: &Window, appearance: Appearance) {
    sketch::tame_window(window);
    windows::apply_window_polish(window);
    apply_window_appearance(window, appearance);
}

/// Recolour the native window after a theme change.
pub fn apply_window_appearance(window: &Window, appearance: Appearance) {
    window.set_background_color(Some(appearance.frame_rgba()));
    windows::apply_window_appearance(window, appearance);
}

/// Update OS-native window corner rounding when maximize/restore state changes.
pub fn update_window_corners(window: &Window, is_maximized: bool) {
    windows::update_window_corners(window, is_maximized);
}

/// Restore (if minimized) and bring an existing browser window to the foreground.
pub fn bring_window_to_foreground(window: &Window) {
    windows::bring_window_to_foreground(window);
}

/// Open a native OS folder picker for selecting an unpacked Chrome/Brave extension directory.
pub fn pick_extension_folder(owner: &Window) -> Option<String> {
    windows::pick(owner, windows::Pick::Folder("Choose the extension's folder"))
}

pub fn pick_extension_file(owner: &Window) -> Option<String> {
    let kinds = ("Extension package", "*.crx;*.zip");
    windows::pick(owner, windows::Pick::File("Install an extension", kinds))
}

pub fn pick_download_folder(owner: &Window) -> Option<String> {
    windows::pick(owner, windows::Pick::Folder("Choose where downloads are saved"))
}

/// Ask where to save a file, starting from `suggested`.
pub fn pick_save_path(owner: &Window, suggested: &std::path::Path) -> Option<String> {
    windows::pick(owner, windows::Pick::Save(suggested))
}

/// Ask for the password file another browser exported.
pub fn pick_password_file(owner: &Window) -> Option<String> {
    let kinds = ("Password export (*.csv)", "*.csv");
    windows::pick(owner, windows::Pick::File("Import passwords", kinds))
}

/// Have the operating system confirm who is at the PC before showing a password.
pub fn verify_user(owner: &Window, message: &str, on_done: impl FnOnce(bool) + Send + 'static) {
    windows::verify_user(owner, message, on_done);
}

/// Put a password into the clipboard. Returns what [`forget_copied`] needs to know.
pub fn copy_secret(owner: &Window, text: &str) -> Option<u32> {
    windows::copy_secret(owner, text)
}

/// Empty the clipboard, unless something else was copied since.
pub fn forget_copied(owner: &Window, copy: u32) {
    windows::forget_copied(owner, copy);
}

pub fn open_file(path: &std::path::Path) -> bool {
    windows::open_file(path)
}

/// Put a file in the recycle bin.
pub fn recycle(path: &std::path::Path) -> bool {
    windows::recycle(path)
}

/// Reveal a downloaded file in the OS file manager (`explorer.exe /select,<path>` on Windows).
pub fn open_download_folder(path: &str) {
    windows::open_download_folder(path);
}

/// The number of days since 1970 and the hour, on the clock of this computer.
pub fn local_day_and_hour() -> (u64, u32) {
    windows::local_day_and_hour()
}

/// Milliseconds since Windows made this process.
pub fn process_age_ms() -> u64 {
    windows::process_age_ms()
}

/// How much of the computer's memory is taken, by whatever program.
pub fn memory_in_use_percent() -> u32 {
    windows::memory_in_use_percent()
}

/// Sample `(process_count, total_working_set_mb, total_private_mb)` for this
/// browser process tree (host + WebView2 children).
pub fn sample_process_tree_memory() -> (u32, f32, f32) {
    windows::sample_process_tree_memory()
}

/// Trim unused working-set pages across this process tree back to the OS.
pub fn trim_process_tree_memory() {
    windows::trim_process_tree_memory();
}

/// Toggle OS power/EcoQoS throttling for the browser process tree when unfocused.
pub fn set_process_eco_qos(enabled: bool) {
    windows::set_process_eco_qos(enabled);
}

/// Single shared WebView context + `ICoreWebView2Environment` pool for all
/// Chrome UI, Normal, and InPrivate WebViews (guarantees one process tree with
/// browser extensions enabled).
pub struct WebViewProfilePool {
    normal_context: WebContext,
    theme: PageTheme,
    shared_env: Option<ICoreWebView2Environment>,
    starting: Option<mpsc::Receiver<Option<ICoreWebView2Environment>>>,
}

impl WebViewProfilePool {
    /// Start the engine's process at once: it takes hundreds of milliseconds, in which
    /// the caller can do the rest. Views wait for it when they need it.
    pub fn start(webview_data_dir: PathBuf) -> Self {
        Self {
            starting: Some(windows::start_engine(&webview_data_dir, BROWSER_ARGS)),
            normal_context: WebContext::new(Some(webview_data_dir)),
            theme: PageTheme::System,
            shared_env: None,
        }
    }

    /// Colour scheme that pages opened from now on should prefer.
    pub fn set_theme(&mut self, theme: PageTheme) {
        self.theme = theme;
    }

    fn builder(&mut self, is_private: bool, background: (u8, u8, u8, u8)) -> WebViewBuilder<'_> {
        if let Some(engine) = self.starting.take() {
            // Without one the view starts the engine itself, or says why it cannot.
            self.shared_env = webview2_com::wait_with_pump(engine).ok().flatten();
            timeline::mark("engine");
        }
        let theme = self.theme.for_window(is_private);
        let mut builder = WebViewBuilder::new_with_web_context(&mut self.normal_context)
            .with_incognito(is_private)
            .with_background_color(background)
            .with_theme(theme.into())
            .with_browser_extensions_enabled(true)
            .with_additional_browser_args(BROWSER_ARGS);
        if let Some(env) = &self.shared_env {
            builder = builder.with_environment(env.clone());
        }
        builder
    }

    fn capture_shared_env(&mut self, webview: &WebView) {
        if self.shared_env.is_none() {
            self.shared_env = Some(webview.environment());
        }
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

impl From<PageTheme> for Theme {
    fn from(value: PageTheme) -> Self {
        match value {
            PageTheme::System => Theme::Auto,
            PageTheme::Light => Theme::Light,
            PageTheme::Dark => Theme::Dark,
        }
    }
}

/// What a page view reports to the event loop.
pub enum PageEvent {
    Title(String),
    LoadStarted(String),
    LoadFinished(String),
    /// The main page could not be reached at all.
    LoadFailed {
        url: String,
        has_bad_certificate: bool,
    },
    /// An unencrypted address was stopped; `None` when there is nothing to try instead.
    PlainHttp {
        url: String,
        secure: Option<String>,
    },
    Source(String),
    History {
        back: bool,
        forward: bool,
    },
    /// A button at the side of the mouse was pressed.
    MouseStep {
        back: bool,
    },
    Audio(bool),
    IconAddress(String),
    Zoom(u16),
    Fullscreen(bool),
    /// `active` is the 1-based highlighted match.
    Found {
        total: u32,
        active: u32,
    },
    /// A request to this host was blocked.
    Blocked(BlockKind, String),
    /// The address had something in it that follows people. This is it without.
    Cleaned(String),
    /// Names that the page's elements have, to look up which are ads.
    Names {
        classes: Vec<String>,
        ids: Vec<String>,
    },
    /// The page wants a window and waits until [`answer_new_window`] gives it a view.
    NewWindow {
        id: u64,
        url: String,
        background: bool,
        /// It follows a click or key press.
        is_wanted: bool,
    },
    CloseRequested,
    /// What drew the page is gone.
    Crashed,
    Focused,
    Login {
        page: String,
        hint: LoginHint,
    },
    Shortcut(BrowserShortcut),
    DownloadOffered(DownloadOffer),
    DownloadProgress(DownloadProgress),
    /// The engine carries on with a download after an interruption.
    DownloadContinues(u64),
    /// A rule of the user let it use the microphone or the camera.
    InCall,
    PermissionAsked {
        id: u64,
        origin: String,
        kind: String,
    },
}


/// The addresses a view has been to, and which of them it shows.
#[derive(Debug, Default, Clone)]
pub struct EngineHistory {
    pub urls: Vec<String>,
    pub current: usize,
}

/// Thin wrapper over a child `wry::WebView` with platform-isolated browser hooks.
pub struct ChildWebView {
    inner: WebView,
    find: windows::FindSession,
    start_script: windows::StartScript,
    /// Only the views of websites have them.
    site_scripts: Option<SiteScripts>,
}

impl ChildWebView {
    /// All cookies of this window, without their values.
    pub fn cookies(&self, done: impl FnOnce(Vec<Cookie>) + 'static) {
        downloads::cookies(&self.inner, done);
    }

    pub fn delete_cookie(&self, key: &CookieKey) {
        downloads::delete_cookie(&self.inner, key);
    }

    /// Cookies for `url` and the name the engine gives itself, for a request of our own.
    pub fn identity(&self, url: &str, done: impl FnOnce(String, String) + 'static) {
        downloads::identity(&self.inner, url, done);
    }

    /// Build the Chrome UI child WebView occupying `(0, 0, w, h)` at bottom z-order.
    #[allow(clippy::too_many_arguments)]
    /// `is_asked` is called when the engine is about to get to work on it.
    pub fn create_chrome<FIpc, FShortcut>(
        window: &Window,
        pool: &mut WebViewProfilePool,
        is_asked: impl FnOnce(),
        appearance: Appearance,
        bounds: Rect,
        page: impl Fn() -> String + Send + Sync + 'static,
        pictures: PictureLoader,
        on_ipc: FIpc,
        on_shortcut: FShortcut,
    ) -> wry::Result<Self>
    where
        FIpc: Fn(String) + 'static,
        FShortcut: Fn(BrowserShortcut) + 'static,
    {
        let (r, g, b, _) = appearance.frame_rgba();
        // See-through until the page has drawn itself, see `sketch.rs`.
        let builder = pool.builder(appearance.is_private, (r, g, b, 0));
        // InPrivate profiles upgrade http to https before the request reaches the
        // handler, so private windows are served over https from the start. Normal
        // windows keep the http origin, where saved shortcuts live.
        let builder = builder.with_https_scheme(appearance.is_private);
        let mut builder = builder
            .with_bounds(bounds)
            .with_visible(true)
            .with_focused(false)
            .with_devtools(cfg!(debug_assertions))
            .with_hotkeys_zoom(false)
            .with_url(CHROME_UI_ORIGIN)
            .with_asynchronous_custom_protocol("chrome-ui".to_string(), move |_id, request, answer| {
                let uri = request.uri().to_string();
                if ui::is_chrome_page(&uri) {
                    timeline::mark("asked for the page");
                    let html = Cow::Owned(page().into_bytes());
                    return answer.respond(build_asset_response("text/html; charset=utf-8", html));
                }
                let is_scene = uri.contains(scenery::ROUTE);
                let pictures = Arc::clone(&pictures);
                let find = move || match pictures(&uri) {
                    Some((mime, bytes)) => {
                        let mut response = build_asset_response(mime, Cow::Owned(bytes));
                        // An icon is named after its content, so the page can hold on to it.
                        if request.uri().path().starts_with(crate::icons::ROUTE) {
                            let forever = wry::http::HeaderValue::from_static("max-age=31536000, immutable");
                            response.headers_mut().insert("Cache-Control", forever);
                        }
                        response
                    }
                    None => build_not_found_response(),
                };
                // Painting a scene takes a tenth of a second, in which the windows must not wait.
                if is_scene {
                    std::thread::spawn(move || answer.respond(find()));
                } else {
                    answer.respond(find());
                }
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

        builder = builder.with_default_context_menus(false);

        is_asked();
        let webview = builder.build_as_child(window)?;
        timeline::mark("view");
        pool.capture_shared_env(&webview);

        windows::configure_chrome_settings(&webview);
        windows::configure_z_order(&webview, ZOrder::Bottom);
        windows::attach_accelerator_hook(&webview, on_shortcut);

        Ok(Self {
            inner: webview,
            find: windows::FindSession::default(),
            start_script: Rc::default(),
            site_scripts: None,
        })
    }

    /// Build an empty page view. Every rule and hook is in place before it can load
    /// anything; [`Self::load_url`] sends it somewhere.
    pub fn create_content(
        window: &Window,
        pool: &mut WebViewProfilePool,
        appearance: Appearance,
        bounds: Rect,
        guard: &Guard,
        report: Rc<dyn Fn(PageEvent)>,
    ) -> wry::Result<Self> {
        let last_middle_click: Rc<Cell<Option<Instant>>> = Rc::default();
        let middle_click = Rc::clone(&last_middle_click);
        let on_message = Rc::clone(&report);
        let on_title = Rc::clone(&report);
        let on_load = Rc::clone(&report);
        let on_plain = Rc::clone(&report);
        let routes = guard.clone();

        let webview = pool
            .builder(appearance.is_private, appearance.page_rgba())
            .with_bounds(bounds)
            .with_visible(false)
            .with_focused(false)
            .with_clipboard(true)
            .with_hotkeys_zoom(true)
            .with_initialization_script(MOUSE_SCRIPT)
            .with_initialization_script(include_str!("login.js"))
            .with_ipc_handler(move |request| {
                // Pages are untrusted: these hints are all they can send, and
                // the page's address comes from WebView2, not from the message.
                let body = request.body();
                if body == MIDDLE_CLICK_MESSAGE {
                    last_middle_click.set(Some(Instant::now()));
                } else if body == "mouse-back" || body == "mouse-forward" {
                    on_message(PageEvent::MouseStep {
                        back: body == "mouse-back",
                    });
                } else if body.starts_with("{\"hide\"") {
                    if body.len() <= MAX_NAMES {
                        if let Ok(NamesMessage { hide }) = serde_json::from_str(body) {
                            on_message(PageEvent::Names { classes: hide.classes, ids: hide.ids });
                        }
                    }
                } else if body.len() <= MAX_LOGIN_HINT {
                    if let Ok(hint) = serde_json::from_str::<LoginMessage>(body) {
                        on_message(PageEvent::Login {
                            page: request.uri().to_string(),
                            hint: hint.login,
                        });
                    }
                }
            })
            .with_document_title_changed_handler(move |title| on_title(PageEvent::Title(title)))
            .with_on_page_load_handler(move |event, url| {
                if matches!(event, PageLoadEvent::Started) {
                    on_load(PageEvent::LoadStarted(url));
                }
            })
            .with_navigation_handler(move |url| {
                // The browser UI's own address, where no website can be.
                if is_chrome_ui_url(&url) {
                    return false;
                }
                if let Some(cleaned) = routes.clean(&url) {
                    on_plain(PageEvent::Cleaned(cleaned));
                    return false;
                }
                let secure = match routes.route(&url) {
                    Route::Load => return true,
                    Route::Upgrade(secure) => Some(secure),
                    Route::Warn => None,
                };
                on_plain(PageEvent::PlainHttp { url, secure });
                false
            })
            .build_as_child(window)?;
        pool.capture_shared_env(&webview);
        windows::attach_new_windows(&webview, Rc::clone(&report), move || {
            let middle = middle_click
                .take()
                .is_some_and(|at| at.elapsed() < MIDDLE_CLICK_WINDOW);
            middle || windows::ctrl_click_in_progress()
        });

        windows::configure_content_zoom_settings(&webview);
        windows::configure_z_order(&webview, ZOrder::Top);
        windows::set_memory_usage_low(&webview, true);
        windows::attach_shields_hook(&webview, guard.clone(), Rc::clone(&report));
        let site_scripts = Some(site_scripts::attach(&webview, guard.clone()));
        windows::attach_state_hooks(&webview, &report);
        let on_crash = Rc::clone(&report);
        engine::on_crash(&webview, move |crash| {
            if crash == Crash::Page {
                on_crash(PageEvent::Crashed);
            }
        });
        security::attach_permissions(
            &webview,
            guard.clone(),
            appearance.is_private,
            Rc::clone(&report),
        );
        security::attach_completion(&webview, Rc::clone(&report));
        downloads::attach(&webview, Rc::clone(&report));
        let on_key = Rc::clone(&report);
        windows::attach_accelerator_hook(&webview, move |s| on_key(PageEvent::Shortcut(s)));

        Ok(Self {
            inner: webview,
            find: windows::FindSession::new(report),
            start_script: Rc::default(),
            site_scripts,
        })
    }

    /// A small view for an extension's own page, such as its toolbar popup.
    pub fn create_popup(
        window: &Window,
        pool: &mut WebViewProfilePool,
        appearance: Appearance,
        bounds: Rect,
        script: &str,
        on_event: Rc<dyn Fn(PopupEvent)>,
    ) -> wry::Result<Self> {
        let (on_size, on_window) = (Rc::clone(&on_event), Rc::clone(&on_event));
        let webview = pool
            .builder(appearance.is_private, PAGE_WHITE)
            .with_bounds(bounds)
            .with_visible(true)
            .with_focused(true)
            .with_initialization_script(script)
            .with_initialization_script(POPUP_SIZE_SCRIPT)
            .with_ipc_handler(move |request| {
                let size = request.body().split_once('x');
                if let Some((Ok(w), Ok(h))) = size.map(|(w, h)| (w.parse(), h.parse())) {
                    on_size(PopupEvent::Size(w, h));
                }
            })
            .with_new_window_req_handler(move |url, _| {
                on_window(PopupEvent::Open(url));
                NewWindowResponse::Deny
            })
            .build_as_child(window)?;
        windows::configure_z_order(&webview, ZOrder::Top);
        windows::attach_close_hooks(&webview, on_event);
        Ok(Self {
            inner: webview,
            find: windows::FindSession::default(),
            start_script: Rc::default(),
            site_scripts: None,
        })
    }

    fn profile(
        &self,
    ) -> windows_core::Result<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Profile>
    {
        windows::profile_of(&self.inner)
    }

    /// Show the window that a page asked for with [`PageEvent::NewWindow`] here.
    pub fn become_window(&self, id: u64) -> bool {
        windows::answer_new_window(id, Some(&self.inner))
    }

    /// Load the browser UI from the start, forgetting all it held.
    /// `report` hears when the engine loses this page, or itself.
    pub fn on_crash(&self, report: impl Fn(Crash) + 'static) {
        engine::on_crash(&self.inner, report);
    }

    pub fn engine_info(&self) -> EngineInfo {
        engine::info(&self.inner)
    }

    pub fn reload_chrome(&self) {
        let _ = self.inner.reload();
    }

    /// Move the view into another browser window.
    pub fn move_to(&self, window: &Window) -> bool {
        use tao::platform::windows::WindowExtWindows;
        self.inner.reparent(window.hwnd()).is_ok()
    }

    /// Replace the script that runs before every page's own, from the next load on.
    /// Holds for the next page this view loads.
    pub fn set_scripts_allowed(&self, allowed: bool) {
        windows::set_scripts_allowed(&self.inner.webview(), allowed);
    }

    pub fn set_start_script(&self, script: &str) {
        windows::set_start_script(&self.inner, &self.start_script, script);
    }

    /// Cut the page's corners and open `holes` in it, through which the browser UI
    /// underneath shows. All values are physical px relative to the page.
    pub fn set_shape(&self, width: i32, height: i32, radius: i32, holes: &[OverlayRect]) {
        windows::set_shape(&self.inner, width, height, radius, holes);
    }

    /// Switch the preferred colour scheme and backdrop. `theme` applies to the
    /// whole WebView2 profile.
    pub fn set_theme(&self, theme: PageTheme, is_private: bool, background: (u8, u8, u8, u8)) {
        {
            let _ = self.inner.set_theme(theme.for_window(is_private).into());
        }
        let _ = self.inner.set_background_color(background);
    }

    /// Pages without a background of their own are written for white. Until the
    /// first one has loaded the view keeps the theme's colour, to avoid a flash.
    pub fn use_white_background(&self) {
        let _ = self.inner.set_background_color(PAGE_WHITE);
    }

    /// Put a login into the page's form, but only if it is still on `origin`. One that
    /// `is_new` goes where the page wants a new password, twice if it asks twice.
    pub fn fill_login(&self, origin: &str, username: &str, password: &str, is_new: bool) {
        let args = [origin.into(), username.into(), password.into(), serde_json::Value::from(is_new)].map(|v| v.to_string());
        let _ = self.evaluate_script(&format!("{}({})", FILL_SCRIPT.trim(), args.join(",")));
    }

    /// Highlight `query` in the page and move to the next or previous match.
    pub fn find(&self, query: &str, forward: bool) {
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
        self.find.stop();
    }

    pub fn set_muted(&self, muted: bool) {
        windows::set_muted(&self.inner, muted);
    }

    /// Reload the page and revalidate everything it uses.
    pub fn hard_reload(&self) {
        match &self.site_scripts {
            Some(scripts) => scripts.when_ready_again(windows::hard_reload),
            None => windows::hard_reload(&self.inner.webview()),
        }
    }

    pub fn set_bounds(&self, rect: Rect) -> wry::Result<()> {
        self.inner.set_bounds(rect)
    }

    pub fn set_visible(&self, visible: bool) -> wry::Result<()> {
        self.inner.set_visible(visible)
    }

    pub fn set_z_order(&self, z: ZOrder) {
        windows::configure_z_order(&self.inner, z);
    }

    pub fn set_memory_usage_low(&self, low: bool) {
        windows::set_memory_usage_low(&self.inner, low);
    }

    pub fn set_zoom(&self, zoom_percent: u16) {
        let factor = (zoom_percent.clamp(50, 200) as f64) / 100.0;
        windows::set_zoom_factor(&self.inner, factor);
    }

    pub fn show_print_ui(&self) {
        windows::show_print_ui(&self.inner);
    }

    pub fn open_devtools(&self) {
        windows::open_devtools(&self.inner);
    }

    pub fn clear_browsing_data<F>(
        &self,
        clear_history: bool,
        clear_cache: bool,
        clear_cookies: bool,
        since: Option<i64>,
        on_done: F,
    ) where
        F: FnOnce(Result<(), String>) + 'static,
    {
        windows::clear_browsing_data(
            &self.inner,
            clear_history,
            clear_cache,
            clear_cookies,
            since,
            on_done,
        );
    }

    pub fn focus(&self) -> wry::Result<()> {
        self.inner.focus()
    }

    pub fn load_url(&self, url: &str) -> wry::Result<()> {
        let Some(scripts) = &self.site_scripts else {
            return self.inner.load_url(url);
        };
        let failed = Rc::new(RefCell::new(None));
        let (to, failure) = (HSTRING::from(url), Rc::clone(&failed));
        scripts.when_ready(url, move |core| {
            failure.replace(unsafe { core.Navigate(&to) }.err());
        });
        let failed = failed.take();
        failed.map_or(Ok(()), |e| Err(e.into()))
    }

    pub fn reload(&self) -> wry::Result<()> {
        let Some(scripts) = &self.site_scripts else {
            return self.inner.reload();
        };
        scripts.when_ready_again(|core| {
            let _ = unsafe { core.Reload() };
        });
        Ok(())
    }

    pub fn stop(&self) {
        windows::stop_loading(&self.inner);
    }

    pub fn go_back(&self) -> wry::Result<()> {
        self.inner.go_back()
    }

    pub fn go_forward(&self) -> wry::Result<()> {
        self.inner.go_forward()
    }

    /// The addresses this view has been to.
    pub fn history(&self, done: impl FnOnce(EngineHistory) + 'static) {
        windows::history(&self.inner, done);
    }

    /// The history together with what `script` finds out about the page.
    pub fn describe_page(
        &self,
        script: &str,
        done: impl FnOnce((EngineHistory, String)) + 'static,
    ) {
        let script = script.to_string();
        let page = self.inner.webview();
        windows::history(&self.inner, move |history| {
            windows::run_script(&page, &script, move |state| done((history, state)));
        });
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
        windows::run_script(&self.inner.webview(), js, |_| {});
        Ok(())
    }

    /// Soft-suspend this tab (hide + WebView2 `TrySuspend` + low memory level).
    pub fn suspend(&self) {
        windows::suspend(&self.inner);
    }

    /// Resume a suspended tab (WebView2 `Resume` + normal memory level + show).
    pub fn resume(&self) {
        windows::resume(&self.inner);
    }

    /// Let a paused page work again without showing it.
    pub fn wake(&self) {
        windows::wake(&self.inner);
    }

    /// Returns `true` if this WebView is actively playing audio.
    pub fn is_playing_audio(&self) -> bool {
        windows::is_playing_audio(&self.inner)
    }

    pub fn icon_address(&self) -> Option<String> {
        windows::icon_address(&self.inner.webview())
    }

    /// The icon of a website that is not open, or nothing.
    pub fn find_icon(&self, origin: &str, max_page: usize, done: impl FnOnce(Option<Vec<u8>>) + 'static) {
        windows::find_icon(&self.inner.webview(), origin, max_page, done);
    }

    pub fn fetch_icon(&self, done: impl FnOnce(Vec<u8>) + 'static) {
        windows::fetch_icon(&self.inner.webview(), done);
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
            source: "builtin".to_string(),
            icon: None,
            has_popup: false,
            has_options: false,
            permissions: Vec::new(),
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
            // Some sites note on the page itself that there is a banner (gamespot.com).
            "'#onetrust-banner-sdk,#onetrust-consent-sdk,.cc-window,.cc-banner,:is([id*=\"cookie-banner\"],[class*=\"cookie-banner\"],[id*=\"cookie-consent\"],[class*=\"cookie-consent\"]):not(html,body,main,article,:has(main)),[aria-label*=\"cookie\" i][role=\"dialog\"]{display:none !important;visibility:hidden !important;pointer-events:none !important;}'"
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
    let (scheme, rest) = url.trim().split_at_checked("brave://".len())?;
    if !scheme.eq_ignore_ascii_case("brave://") {
        return None;
    }
    let (page, rest) = rest.split_once('/').unwrap_or((rest, ""));
    Some(match page.to_ascii_lowercase().as_str() {
        "newtab" if rest.is_empty() => "New Tab",
        "insecure" if !rest.is_empty() => "Not encrypted",
        "welcome" if rest.is_empty() => "Welcome",
        "welcome" if rest == "bookmarks" => "Import bookmarks",
        "settings" => "Settings",
        "history" => "History",
        "downloads" => "Downloads",
        "extensions" => "Extensions",
        "passwords" => "Passwords",
        "privacy" => "Privacy",
        _ => return None,
    })
}

pub fn is_builtin_page(url: &str) -> bool {
    builtin_page_title(url).is_some()
}

/// Whether an address belongs to the browser itself, so that no website may open it.
pub fn is_off_limits(url: &str) -> bool {
    let scheme = url.trim().split_once(':').map_or("", |(scheme, _)| scheme);
    let is_ours = ["brave", "chrome", "edge", "chrome-ui"].iter().any(|s| scheme.eq_ignore_ascii_case(s));
    is_ours || is_chrome_ui_url(url)
}

/// The question that stands in for an unencrypted page. It is never gone back to.
pub fn is_warning(url: &str) -> bool {
    builtin_page_title(url) == Some("Not encrypted")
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
        .header("X-Content-Type-Options", "nosniff")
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
    fn files_go_to_the_recycle_bin() {
        let path = std::env::temp_dir().join(format!("brave_rust_bin_{}.txt", std::process::id()));
        assert!(!super::recycle(&path), "there is no such file");
        // Not on somebody's own computer, whose bin this would fill.
        if std::env::var_os("CI").is_some() {
            std::fs::write(&path, "text").unwrap();
            assert!(super::recycle(&path));
            assert!(!path.exists());
        }
    }

    #[test]
    fn maps_newtab_and_internal_urls_cleanly() {
        assert!(is_newtab_url("brave://newtab"));
        assert!(is_newtab_url(" BRAVE://newtab/ "));
        assert!(!is_newtab_url("https://brave.com"));
        assert!(!is_newtab_url("brave://newtab.evil.com"));
        assert!(is_builtin_page("brave://settings"));
        assert!(is_builtin_page("Brave://settings/passwords"));
        assert!(!is_builtin_page("brave://settings.evil.com"));
        assert_eq!(builtin_page_title("brave://history/yesterday"), Some("History"));
        assert_eq!(builtin_page_title("brave://extensions"), Some("Extensions"));
        assert_eq!(builtin_page_title("brave://newtab/"), Some("New Tab"));
        assert_eq!(builtin_page_title("brave://flags"), None);
        assert_eq!(builtin_page_title("brävé://history"), None);
        assert!(!is_builtin_page("https://brave.com/settings"));
        assert!(is_off_limits(" Brave://settings/passwords"));
        assert!(is_off_limits("http://chrome-ui.app/index.html"));
        assert!(!is_off_limits("https://brave.com/") && !is_off_limits("") && !is_off_limits("about:blank"));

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
    fn private_windows_ignore_the_light_theme() {
        assert_eq!(PageTheme::from_setting("light").for_window(true), PageTheme::Dark);
        assert_eq!(PageTheme::from_setting("light").for_window(false), PageTheme::Light);
        let light_private = Appearance { dark: false, is_private: true, shades: look::PRIVATE };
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
        assert!(script.contains(":not(html,body,main"), "never the page itself");
        assert!(script.contains("__braveRustYtTimer"));
    }

    #[test]
    fn process_tree_memory_sample_returns_nonzero_host_metrics() {
        let (procs, ws_mb, priv_mb) = sample_process_tree_memory();
        assert!(procs >= 1);
        {
            assert!(ws_mb > 0.0);
            assert!(priv_mb > 0.0);
        }
    }
}
