//! Installing, showing and removing extensions. The engine runs them; the browser
//! supplies the parts of Chrome around them that WebView2 leaves out.

use super::*;
use crate::extensions::{self, Unpacked};
use crate::types::ExtensionInfo;
use crate::webview::{EngineExtension, ExtensionChange, PopupEvent};

const POPUP_SCRIPT: &str = include_str!("popup_tabs.js");
const POPUP_WIDTH: f64 = 320.0;
const POPUP_HEIGHT: f64 = 120.0;
/// Chrome's own limits.
const MAX_POPUP: (f64, f64) = (800.0, 600.0);
/// Focus still moves around while a popup opens.
const POPUP_SETTLES: Duration = Duration::from_millis(400);

/// Parts of the engine itself that it lists as extensions; turning them off breaks
/// PDF files and copying in some web apps.
const ENGINE_PARTS: [&str; 2] = [
    "mhjfbmdgcfjbbpaeojofohoefgiehjai",
    "dgiklkfkllikcanfonkcabmbdfmgleag",
];

struct Pending {
    window_id: WindowId,
    unpacked: Unpacked,
    /// The folder is the user's own, not one unpacked from a package.
    is_theirs: bool,
}

#[derive(Default)]
pub struct Extensions {
    installed: Vec<ExtensionInfo>,
    pending: Option<Pending>,
    is_loaded: bool,
    is_supported: bool,
}

pub struct Popup {
    id: String,
    web: ChildWebView,
    /// Its top right corner.
    anchor: (f64, f64),
    opened_at: Instant,
}

impl Extensions {
    /// Whether one of them, such as a VPN, may send connections through another server.
    pub fn may_use_proxy(&self) -> bool {
        let asks = |x: &&ExtensionInfo| x.permissions.iter().any(|p| p == extensions::USES_PROXY);
        self.installed.iter().filter(asks).any(|x| x.enabled)
    }
}

impl BrowserApp {
    // ---- Startup -------------------------------------------------------------------

    /// Once per run: compare what the engine has with what was installed.
    pub(super) fn load_extensions(&mut self, window_id: WindowId) {
        if std::mem::replace(&mut self.extensions.is_loaded, true) {
            return;
        }
        self.import_engine_permissions(window_id);
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        self.extensions.is_supported = win.chrome.supports_extensions();
        let packages = self.config.extensions_dir();
        let saved = self.storage.list_unpacked_extensions().unwrap_or_default();
        for (path, enabled) in &saved {
            let folder = Path::new(path);
            if let Some(mut info) = extensions::describe(folder, &packages) {
                info.id = extensions::id_of(folder);
                info.enabled = *enabled;
                self.extensions.installed.push(info);
            }
        }
        let done = self.then(|app, result: Result<Vec<EngineExtension>, String>| match result {
            Ok(list) => app.sync_extensions(&list),
            Err(e) => log_error!("{e}"),
        });
        win.chrome.list_extensions(done);

        self.work(move || remove_leftovers(&packages, &saved), |_, ()| {});
    }

    fn sync_extensions(&mut self, running: &[EngineExtension]) {
        for ext in self.extensions.installed.clone() {
            match running.iter().find(|r| r.id == ext.id) {
                Some(r) if r.enabled != ext.enabled => self.set_enabled(ext.id, ext.enabled),
                Some(_) => {}
                None => self.add_to_engine(None, ext),
            }
        }
        for r in running {
            let known = self.extensions.installed.iter().any(|e| e.id == r.id);
            if !known && !ENGINE_PARTS.contains(&r.id.as_str()) {
                // Left over from a folder that is no longer there.
                self.extensions.installed.push(ExtensionInfo {
                    id: r.id.clone(),
                    name: r.name.clone(),
                    version: String::new(),
                    description: "Its folder has been moved or deleted".to_string(),
                    enabled: r.enabled,
                    is_builtin: false,
                    path: None,
                    source: "folder".to_string(),
                    icon: None,
                    has_popup: false,
                    has_options: false,
                    permissions: Vec::new(),
                });
            }
        }
        self.push_extensions(None);
    }

    pub(super) fn push_extensions(&self, error: Option<String>) {
        self.emit_to_all(&self.extensions_event(error));
    }

    pub(super) fn extensions_event(&self, error: Option<String>) -> UiEvent {
        let enabled = &self.settings.enabled_builtin_extensions;
        let mut extensions = webview::builtin_extensions_catalog(enabled);
        extensions.extend(self.extensions.installed.iter().cloned());
        UiEvent::ExtensionsList {
            extensions,
            webview_extensions_supported: self.extensions.is_supported,
            error,
        }
    }

    // ---- Installing ----------------------------------------------------------------

    /// Extensions belong to the normal profile, which only its own windows can reach.
    fn can_install(&self, window_id: WindowId) -> bool {
        let problem = if self.normal_window().is_none() || self.is_private(window_id) {
            "Extensions are managed in a normal window"
        } else if !self.extensions.is_supported {
            "The installed WebView2 runtime is too old for extensions"
        } else {
            return true;
        };
        self.say(window_id, problem);
        false
    }

    pub(super) fn load_unpacked(&mut self, window_id: WindowId, path: Option<String>) {
        if !self.can_install(window_id) {
            return;
        }
        let path = path.filter(|p| !p.trim().is_empty()).or_else(|| {
            let win = self.windows.get(&window_id)?;
            webview::pick_extension_folder(&win.window)
        });
        let Some(folder) = path.map(PathBuf::from) else {
            return;
        };
        match extensions::describe(&folder, &self.config.extensions_dir()) {
            Some(info) => {
                let id = Some(extensions::id_of(&folder));
                self.ask_install(window_id, Unpacked { folder, id, info }, true);
            }
            None => self.push_extensions(Some(
                "That folder has no manifest.json, so it is not an extension".to_string(),
            )),
        }
    }

    pub(super) fn install_from_store(&mut self, window_id: WindowId, source: &str) {
        if !self.can_install(window_id) {
            return;
        }
        let Some(id) = extensions::store_id(source) else {
            let help = "Paste the address of an extension's page in the Chrome Web Store";
            self.push_extensions(Some(help.to_string()));
            return;
        };
        let (engine, parent) = (webview::engine_version(), self.config.extensions_dir());
        self.work(
            move || extensions::fetch_from_store(&id, &engine, &parent),
            move |app, result| app.package_ready(window_id, result),
        );
    }

    pub(super) fn browse_store(&mut self, window_id: WindowId, text: String, category: String) {
        let (words, kind) = (text.clone(), category.clone());
        self.work(
            move || crate::store::browse(&words, &kind),
            move |app, result| {
                let (offers, error) = match result {
                    Ok(offers) => (offers, None),
                    Err(message) => (Vec::new(), Some(message)),
                };
                let event = UiEvent::StoreOffers { text, category, offers, error };
                app.emit_to(window_id, &event);
            },
        );
    }

    pub(super) fn install_from_file(&mut self, window_id: WindowId) {
        if !self.can_install(window_id) {
            return;
        }
        let file = self
            .windows
            .get(&window_id)
            .and_then(|w| webview::pick_extension_file(&w.window));
        if let Some(file) = file {
            let parent = self.config.extensions_dir();
            self.work(
                move || extensions::read_package(Path::new(&file), &parent),
                move |app, result| app.package_ready(window_id, result),
            );
        }
    }

    fn package_ready(&mut self, window_id: WindowId, result: Result<Unpacked, String>) {
        match result {
            Ok(unpacked) => self.ask_install(window_id, unpacked, false),
            Err(message) => self.push_extensions(Some(message)),
        }
    }

    /// Show what the extension may do before anything of it runs.
    fn ask_install(&mut self, window_id: WindowId, mut unpacked: Unpacked, is_theirs: bool) {
        self.answer_install(window_id, false);
        unpacked.info.id = unpacked.id.clone().unwrap_or_default();
        let extension = Box::new(unpacked.info.clone());
        self.extensions.pending = Some(Pending {
            window_id,
            unpacked,
            is_theirs,
        });
        self.emit_to(window_id, &UiEvent::AskInstall { extension });
    }

    pub(super) fn answer_install(&mut self, window_id: WindowId, accept: bool) {
        let Some(pending) = self.extensions.pending.take() else {
            return;
        };
        if accept && pending.window_id == window_id {
            self.add_to_engine(Some(window_id), pending.unpacked.info);
        } else if !pending.is_theirs {
            let _ = std::fs::remove_dir_all(&pending.unpacked.folder);
        }
    }

    /// `window_id` is the window to tell; `None` at startup.
    fn add_to_engine(&mut self, window_id: Option<WindowId>, ext: ExtensionInfo) {
        let (Some((_, win)), Some(path)) = (self.normal_window(), ext.path.clone()) else {
            return;
        };
        let done = self.then(move |app, result| app.extension_added(window_id, ext, result));
        win.chrome.add_extension(&path, done);
    }

    fn extension_added(
        &mut self,
        window_id: Option<WindowId>,
        mut ext: ExtensionInfo,
        result: Result<EngineExtension, String>,
    ) {
        let added = match result {
            Ok(added) => added,
            Err(e) => {
                self.push_extensions(Some(format!("{}: {e}", ext.name)));
                return;
            }
        };
        ext.id = added.id;
        let path = ext.path.clone().unwrap_or_default();
        let is_new = window_id.is_some();
        if is_new {
            ext.enabled = true;
            let old = self.extensions.installed.iter().find(|e| e.id == ext.id);
            if let Some(old) = old.and_then(|e| e.path.clone()).filter(|old| *old != path) {
                self.stored(self.storage.remove_unpacked_extension(&old));
                self.delete_package(&old);
            }
        }
        if let Err(e) = self.storage.upsert_unpacked_extension(&path, ext.enabled) {
            log_error!("an extension could not be recorded: {e}");
        }
        let (id, enabled) = (ext.id.clone(), ext.enabled);
        if let Some(window_id) = window_id {
            self.say(window_id, format!("{} is installed", ext.name));
            if ext.has_popup {
                self.pin_extension(window_id, &id, true);
            }
        }
        match self.extensions.installed.iter_mut().find(|e| e.id == ext.id) {
            Some(known) => *known = ext,
            None => self.extensions.installed.push(ext),
        }
        if added.enabled != enabled {
            self.set_enabled(id, enabled);
        }
        self.push_extensions(None);
    }

    fn pin_extension(&mut self, window_id: WindowId, id: &str, pinned: bool) {
        let mut list = self.settings.pinned_extensions.clone();
        list.retain(|e| e != id);
        if pinned {
            list.push(id.to_string());
        }
        let patch = serde_json::json!({ "pinned_extensions": list });
        self.update_settings(window_id, &patch);
    }

    /// Fetch newer versions of everything that came from the store.
    pub(super) fn update_extensions(&mut self, window_id: WindowId) {
        if !self.can_install(window_id) {
            return;
        }
        let from_store: Vec<ExtensionInfo> = self
            .extensions
            .installed
            .iter()
            .filter(|e| e.source == "store")
            .cloned()
            .collect();
        if from_store.is_empty() {
            self.say(window_id, "No extension from the web store is installed");
            return;
        }
        let (engine, parent) = (webview::engine_version(), self.config.extensions_dir());
        self.work(
            move || {
                let fetch = |old: ExtensionInfo| {
                    let new = extensions::fetch_from_store(&old.id, &engine, &parent);
                    (old, new)
                };
                from_store.into_iter().map(fetch).collect::<Vec<_>>()
            },
            move |app, results| {
                let (mut updated, mut failed, mut asking) = (0, 0, 0);
                for (old, new) in results {
                    let Ok(new) = new else {
                        failed += 1;
                        continue;
                    };
                    let wants_more = new.info.permissions.iter().any(|p| !old.permissions.contains(p));
                    if new.info.version == old.version {
                        let _ = std::fs::remove_dir_all(&new.folder);
                    } else if wants_more {
                        // New powers need a new yes, for one extension at a time.
                        asking += 1;
                        if asking == 1 {
                            app.ask_install(window_id, new, false);
                        } else {
                            let _ = std::fs::remove_dir_all(&new.folder);
                        }
                    } else {
                        updated += 1;
                        let info = ExtensionInfo { id: old.id, ..new.info };
                        app.add_to_engine(Some(window_id), info);
                    }
                }
                if asking > 1 {
                    app.say(window_id, "Look for updates again after this one: more extensions ask for new permissions");
                    return;
                }
                if asking == 1 && updated == 0 {
                    return; // The question says it all.
                }
                let message = match (updated, failed) {
                    (0, 0) => "Your extensions are up to date".to_string(),
                    (0, _) => "The web store could not be reached for every extension".to_string(),
                    (n, _) => format!("Updated {n} of your extensions"),
                };
                app.say(window_id, message);
            },
        );
    }

    // ---- Managing ------------------------------------------------------------------

    fn set_enabled(&self, id: String, enabled: bool) {
        self.change_extension(id, ExtensionChange::Enable(enabled));
    }

    fn change_extension(&self, id: String, change: ExtensionChange) {
        if let Some((_, win)) = self.normal_window() {
            let done = self.then(|app, result: Result<(), String>| {
                if let Err(e) = result {
                    app.push_extensions(Some(e));
                }
            });
            win.chrome.change_extension(&id, change, done);
        }
    }

    pub(super) fn toggle_extension(&mut self, window_id: WindowId, id: &str, enabled: bool) {
        if webview::is_builtin_extension_id(id) {
            let mut list = self.settings.enabled_builtin_extensions.clone();
            list.retain(|e| e != id);
            if enabled {
                list.push(id.to_string());
            }
            let patch = serde_json::json!({ "enabled_builtin_extensions": list });
            self.update_settings(window_id, &patch);
            return;
        }
        if !self.can_install(window_id) {
            return;
        }
        if let Some(ext) = self.extensions.installed.iter_mut().find(|e| e.id == id) {
            ext.enabled = enabled;
            if let Some(path) = ext.path.clone() {
                self.stored(self.storage.set_unpacked_extension_enabled(&path, enabled));
            }
        }
        self.set_enabled(id.to_string(), enabled);
        self.push_extensions(None);
    }

    pub(super) fn remove_extension(&mut self, window_id: WindowId, id: &str) {
        if webview::is_builtin_extension_id(id) || !self.can_install(window_id) {
            return;
        }
        self.change_extension(id.to_string(), ExtensionChange::Remove);
        let index = self.extensions.installed.iter().position(|e| e.id == id);
        if let Some(ext) = index.map(|i| self.extensions.installed.remove(i)) {
            if let Some(path) = ext.path {
                self.stored(self.storage.remove_unpacked_extension(&path));
                self.delete_package(&path);
            }
        }
        self.pin_extension(window_id, id, false);
        self.push_extensions(None);
    }

    /// Delete an unpacked package. Folders the user loaded are theirs and stay.
    fn delete_package(&self, path: &str) {
        let (path, ours) = (PathBuf::from(path), self.config.extensions_dir());
        if path.parent() == Some(ours.as_path()) {
            self.work(move || std::fs::remove_dir_all(path), |_, _| {});
        }
    }

    // ---- Pages of extensions -------------------------------------------------------

    fn extension_page(&self, id: &str, which: &str) -> Option<String> {
        let ext = self.extensions.installed.iter().find(|e| e.id == id && e.enabled)?;
        let page = extensions::page_of(Path::new(ext.path.as_ref()?), which)?;
        Some(format!("chrome-extension://{id}/{page}"))
    }

    pub(super) fn open_extension_options(&mut self, window_id: WindowId, id: &str) {
        if let (false, Some(url)) = (self.is_private(window_id), self.extension_page(id, "options")) {
            self.open_page(window_id, url, true, usize::MAX);
        }
    }

    /// Open an extension's popup below its button, or close it if it is open.
    pub(super) fn open_popup(&mut self, window_id: WindowId, id: &str, anchor: (f64, f64)) {
        let Some(url) = self.extension_page(id, "popup") else {
            return;
        };
        let Some(win) = self.windows.get_mut(&window_id).filter(|w| !w.is_private) else {
            return;
        };
        let dismissed = win.popup_closed.take().is_some_and(|(closed, at)| {
            closed == id && at.elapsed() < POPUP_SETTLES
        });
        if win.popup.take().is_some_and(|p| p.id == id) || dismissed {
            return;
        }
        let page = win.tabs.active_tab().map(|t| (t.url.clone(), t.title.clone()));
        let (url_now, title) = page.unwrap_or_default();
        let script = format!(
            "{}({}, {});",
            POPUP_SCRIPT.trim(),
            serde_json::Value::from(url_now),
            serde_json::Value::from(title)
        );
        let proxy = self.proxy.clone();
        let on_event = Rc::new(move |event| {
            let _ = proxy.send_event(AppEvent::Run(Box::new(move |app: &mut Self| {
                app.popup_reported(window_id, event);
            })));
        });
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let appearance = self.appearance_of(&win.window, false);
        let bounds = popup_bounds(win, anchor, POPUP_WIDTH, POPUP_HEIGHT);
        let created = ChildWebView::create_popup(
            &win.window,
            &mut self.pool,
            appearance,
            bounds,
            &script,
            on_event,
        );
        match created {
            Ok(web) => {
                let _ = web.load_url(&url);
                let _ = web.focus();
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.popup = Some(Popup {
                        id: id.to_string(),
                        web,
                        anchor,
                        opened_at: Instant::now(),
                    });
                }
            }
            Err(e) => log_error!("an extension's popup could not be opened: {e}"),
        }
    }

    pub(super) fn close_popup(&mut self, window_id: WindowId) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.popup = None;
        }
    }

    fn popup_reported(&mut self, window_id: WindowId, event: PopupEvent) {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        let Some(popup) = &win.popup else {
            return;
        };
        match event {
            PopupEvent::Size(w, h) => {
                let _ = popup.web.set_bounds(popup_bounds(win, popup.anchor, w, h));
            }
            PopupEvent::Blurred if popup.opened_at.elapsed() < POPUP_SETTLES => {}
            PopupEvent::Blurred | PopupEvent::Close => {
                win.popup_closed = win.popup.take().map(|p| (p.id, Instant::now()));
            }
            PopupEvent::Open(url) => {
                let own = format!("chrome-extension://{}/", popup.id);
                let is_web = url.starts_with("https://") || url.starts_with("http://");
                win.popup = None;
                if is_web || url.starts_with(&own) {
                    self.open_page(window_id, url, true, usize::MAX);
                }
            }
        }
    }
}

fn popup_bounds(win: &BrowserWindow, (right, top): (f64, f64), w: f64, h: f64) -> Rect {
    let (win_w, win_h) = win.logical_size().unwrap_or(MAX_POPUP);
    let w = w.clamp(25.0, MAX_POPUP.0.min(win_w - 12.0));
    let h = h.clamp(25.0, MAX_POPUP.1.min(win_h - top - 6.0).max(25.0));
    let x = (right - w).clamp(6.0, (win_w - w - 6.0).max(6.0));
    webview::make_logical_rect(x, top, w, h)
}

/// Packages that were unpacked but never installed, or replaced by a newer version.
fn remove_leftovers(folder: &Path, saved: &[(String, bool)]) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if !saved.iter().any(|(p, _)| Path::new(p) == path) {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}
