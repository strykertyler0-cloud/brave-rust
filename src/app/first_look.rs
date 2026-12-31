//! The first moments of a window: what it shows before the engine can draw, what is typed
//! until then, and keeping its picture for the next start.

use std::hash::Hash;

use super::*;
use crate::start_picture::{self, Key};

/// As many bookmarks as the bar draws.
const BAR_LENGTH: usize = 40;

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
            let kept = start_picture::load(&self.config.data_dir, key.look, (size.width, size.height));
            if kept.as_ref().is_none_or(|(old, _)| *old != key) {
                wanted = Some(key);
            }
            picture = kept.map(|(old, picture)| (picture, old.bookmarks == key.bookmarks));
        }
        let tabs_height = if prefs.vertical_tabs { 0.0 } else { f64::from(TOP_TABS_HEIGHT) };
        let toolbar = tabs_height + f64::from(TOOLBAR_HEIGHT);
        let bar = prefs.bookmarks_bar.then(|| (toolbar, f64::from(BOOKMARKS_BAR_HEIGHT)));
        match picture {
            Some((picture, is_same)) => {
                webview::sketch::begin_picture(window, look, picture, bar.filter(|_| !is_same));
            }
            None => {
                let accent = self.settings.accent_rgb(true);
                let scene = scene.map(|s| crate::scenery::outline(s, accent));
                let corner = if window.is_maximized() { 0.0 } else { prefs.corner };
                webview::sketch::begin(window, look, tabs_height, page, scene, corner);
            }
        }
        wanted
    }

    fn start_key(&self, window: &Window, look: Appearance, scene: Option<&str>) -> Key {
        let settings = serde_json::to_string(&self.settings).unwrap_or_default();
        let own_picture = self.settings.custom_wallpaper_file.as_ref().and_then(|name| {
            let file = std::fs::metadata(self.config.wallpaper_path(name)).ok()?;
            Some((file.len(), file.modified().ok()?))
        });
        let bookmarks = self.storage.list_bookmarks().unwrap_or_default();
        let first: Vec<_> = bookmarks.iter().rev().take(BAR_LENGTH).collect();
        let named: Vec<_> = first.iter().map(|b| (b.id, &b.title, &b.url)).collect();
        let icons = |urls: &mut dyn Iterator<Item = &String>| -> Vec<_> {
            urls.map(|url| self.site_icons.shown_for(url)).collect()
        };
        let mut links = self.settings.ntp.links.iter().flatten().map(|l| &l.url);
        Key {
            look: number_of((
                env!("CARGO_PKG_VERSION"),
                settings,
                (window.scale_factor().to_bits(), window.is_maximized()),
                (look.dark, scene, own_picture),
                icons(&mut links),
            )),
            bookmarks: number_of((named, icons(&mut first.iter().map(|b| &b.url)))),
        }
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

    /// Hand the keyboard to the page, and what was typed and pressed before it could listen.
    pub(super) fn hand_over(&self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        if win.active_view().is_none() && win.is_focused {
            let _ = win.chrome.focus();
        }
        let Some(early) = webview::sketch::take_early(&win.window) else {
            return;
        };
        if webview::is_newtab_url(win.active_url()) {
            win.emit(&UiEvent::EarlyInput {
                text: early.text,
                is_sent: early.is_sent,
                press: early.press,
            });
        }
    }
}
