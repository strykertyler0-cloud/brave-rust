//! The first moments of a window: what its page shows before the engine can draw, what is
//! pressed there until then, and keeping its picture for the next start.

use std::hash::Hash;

use tao::platform::windows::WindowExtWindows;
use windows::Win32::Foundation::HWND;

use super::*;
use crate::start_picture::{self, Key};

const MOST_ICON_BYTES: usize = 4 << 20;

fn number_of(what: impl Hash) -> u64 {
    // Unlike `RandomState`, the same in every run of this version.
    let mut hasher = std::hash::DefaultHasher::new();
    what.hash(&mut hasher);
    hasher.finish()
}

impl BrowserApp {
    /// Show the browser at once; its UI takes the engine's start to draw. Returns how the
    /// page should begin: with a `pose` for a new picture, or by just showing itself.
    pub(super) fn sketch_window(
        &self,
        window: &Window,
        look: Appearance,
        size: LogicalSize<f64>,
        shows_ntp: bool,
    ) -> Option<Key> {
        let prefs = self.layout_prefs();
        let (w, h) = (size.width, size.height);
        let page = compute_content_bounds(w, h, prefs, false, window.is_maximized());
        let (day, hour) = webview::local_day_and_hour();
        let scene = self.settings.scene(day, hour).filter(|_| shows_ntp && !look.is_private);

        let mut wanted = None;
        let mut picture = None;
        if shows_ntp {
            let key = self.start_key(window, look, scene);
            let size = window.inner_size();
            picture = start_picture::load(&self.config.data_dir, key, (size.width, size.height));
            wanted = picture.is_none().then_some(key);
        }
        match picture {
            Some(picture) => webview::sketch::begin_picture(window, picture),
            None => {
                let accent = self.settings.accent_rgb(true);
                let scene = scene.map(|s| crate::scenery::outline(s, accent));
                let corner = if window.is_maximized() { 0.0 } else { prefs.corner };
                webview::sketch::begin(window, look, page, scene, corner);
            }
        }
        wanted
    }

    /// The bar is the first thing that can be used. It starts with the tab that the window
    /// is going to have. This says how to make it, for a moment in which there is time.
    pub(super) fn plan_bar(
        &self,
        window_id: WindowId,
        window: &Window,
        look: Appearance,
        first: &FirstTab,
    ) -> impl FnOnce() -> Result<Bar, String> + 'static {
        let (icons, proxy) = (self.icons.clone(), self.proxy.clone());
        let load = move |address: &str| -> Option<Arc<[u8]>> {
            if address.starts_with("data:") {
                return Some(config::decode_base64_image(address, MOST_ICON_BYTES).ok()?.into());
            }
            Some(icons.load(address)?.1)
        };
        let say = move |say| {
            let _ = proxy.send_event(AppEvent::Bar { window_id, say });
        };
        let root = HWND(window.hwnd() as *mut std::ffi::c_void);
        let mut tabs = TabStrip::default();
        if let FirstTab::Open(None) = first {
            let id = TabId(self.next_tab_id);
            tabs.insert(TabState::new(id, NEWTAB_URL.to_string(), String::new()), 0);
            tabs.activate(id);
        }
        let is_private = look.is_private;
        let about = (SidePanelKind::None, false);
        let events = [
            self.init_event(window_id, (window, is_private), &tabs, about, EngineInfo::default()),
            self.bookmarks_event(NEWTAB_URL),
            self.extensions_event(None),
            self.downloads_event(is_private),
        ];
        let (size, scale, is_maximized) = (window.inner_size(), window.scale_factor().max(0.5), window.is_maximized());
        let settings = self.settings.clone();
        move || {
            let bar = Bar::new(root, look, &settings, is_private, Rc::new(load), say)
                .map_err(|e| format!("failed to draw the browser: {e}"))?;
            bar.take_all(&events);
            bar.place((size.width, size.height), scale, is_maximized, false);
            timeline::mark("bar");
            Ok(bar)
        }
    }

    fn start_key(&self, window: &Window, look: Appearance, scene: Option<&str>) -> Key {
        let settings = serde_json::to_string(&self.settings).unwrap_or_default();
        let own_picture = self.settings.custom_wallpaper_file.as_ref().and_then(|name| {
            let file = std::fs::metadata(self.config.wallpaper_path(name)).ok()?;
            Some((file.len(), file.modified().ok()?))
        });
        let links = self.settings.ntp.links.iter().flatten();
        let icons: Vec<_> = links.map(|l| self.site_icons.shown_for(&l.url)).collect();
        number_of((
            env!("CARGO_PKG_VERSION"),
            settings,
            (window.scale_factor().to_bits(), window.is_maximized()),
            (look.dark, scene, own_picture),
            icons,
        ))
    }

    /// The page stands still without the parts that change: take its picture.
    pub(super) fn keep_start_picture(&mut self, window_id: WindowId) {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        let size = win.window.inner_size();
        let Some(key) = win.wanted_picture.take() else {
            win.emit(&UiEvent::PoseOver);
            return;
        };
        let data_dir = self.config.data_dir.clone();
        let done = self.then(move |app, file: Vec<u8>| {
            app.emit_to(window_id, &UiEvent::PoseOver);
            std::thread::spawn(move || {
                // The window may have changed its size in between.
                let picture = crate::png::read(&file)
                    .filter(|p| (p.width, p.height) == (size.width, size.height));
                if let Some(Err(e)) = picture.map(|p| start_picture::save(&data_dir, key, &p)) {
                    log_error!("the picture for the next start could not be kept: {e}");
                }
            });
        });
        if let Some(win) = self.windows.get(&window_id) {
            win.chrome.picture(done);
        }
    }

    /// Hand the keyboard to the page, and what was pressed before it could listen.
    pub(super) fn hand_over(&self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        if win.active_view().is_none() && win.is_focused && !win.bar.is_typing() {
            let _ = win.chrome.focus();
        }
        if let Some((x, y)) = webview::sketch::take_press(&win.window) {
            if webview::is_newtab_url(win.active_url()) {
                win.emit(&UiEvent::EarlyPress { x, y });
            }
        }
    }
}
