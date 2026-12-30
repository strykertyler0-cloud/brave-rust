//! Page views: creating them, sending them places and following what they report.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::strip::{page_key, TabState, Visit};
use super::*;
use crate::guard::Route;
use crate::icons::MAX_BYTES;
use crate::shields::BlockKind;
use crate::passwords::origin_of;
use crate::types::TabSleepState;

/// How long a page keeps an address and a title before both go into the history.
const VISIT_DELAY: Duration = Duration::from_millis(1200);
/// Long enough for the page that used the spare to get going first.
const SPARE_REFILL_DELAY: Duration = Duration::from_millis(1500);
/// A spare page costs about 40 MB, so one that nobody needed does not stay.
const SPARE_LASTS: Duration = Duration::from_secs(45);
/// A press that takes longer was no click on the link.
const CLICK_LASTS: Duration = Duration::from_secs(2);
/// How long a site may take to answer over `https` before `http` is tried.
const UPGRADE_PATIENCE: Duration = Duration::from_secs(4);
/// As many as versions before 0.8 remembered.
const MAX_ADOPTED: usize = 120;
const ICON_PATIENCE: Duration = Duration::from_secs(6);
const INSECURE_URL: &str = "brave://insecure/";

/// A page and the tab it belongs to. A spare page gets its tab when it is used.
pub struct PageView {
    pub web: ChildWebView,
    pub tab: Rc<Cell<TabId>>,
    pub is_shown: bool,
}

/// A page made before a tab needs it: creating a view and starting its process takes
/// far longer than sending an existing one somewhere.
pub struct Spare {
    view: PageView,
    wanted_at: Instant,
    /// The address it loads already, as the user is pressing a link to it.
    head_start: Option<String>,
    /// What it reported meanwhile, for the tab that will take it.
    reports: Vec<PageEvent>,
}

/// Nobody is there to hear what a page asks for.
fn decline(event: PageEvent) {
    match event {
        PageEvent::DownloadOffered(offer) => webview::refuse_download(offer.id),
        PageEvent::PermissionAsked { id, .. } => webview::answer_permission(id, false),
        PageEvent::NewWindow { id, .. } => webview::refuse_new_window(id),
        _ => {}
    }
}

impl BrowserApp {
    fn start_script(&self, is_private: bool) -> String {
        let salt = if is_private {
            !self.fingerprint_salt
        } else {
            self.fingerprint_salt
        };
        let privacy = &self.settings.privacy;
        shields::fingerprint::script(
            &self.shields,
            privacy.fingerprint_protection,
            privacy.send_gpc,
            salt,
        )
    }

    /// Bring every page view in line with the Shields switches; loads use it next.
    pub(super) fn apply_start_scripts(&self) {
        for (id, win) in &self.windows {
            let script = self.start_script(win.is_private);
            let views = win.tabs.iter().filter_map(|t| t.view.as_ref());
            for view in views.chain(self.spares.get(id).map(|s| &s.view)) {
                view.web.set_start_script(&script);
            }
        }
    }

    /// A website is likely to be opened in a moment: the user types an address or
    /// points at a link.
    pub(super) fn warm_up(&mut self, window_id: WindowId) {
        let now = Instant::now();
        if let Some(spare) = self.spares.get_mut(&window_id) {
            spare.wanted_at = now;
            return;
        }
        let usable = self
            .windows
            .get(&window_id)
            .is_some_and(|w| !w.is_closing && !w.window.is_minimized());
        if !usable {
            return;
        }
        if let Some(view) = self.create_page(window_id) {
            let spare = Spare {
                view,
                wanted_at: now,
                head_start: None,
                reports: Vec::new(),
            };
            self.spares.insert(window_id, spare);
            self.expire_spare(window_id, SPARE_LASTS);
        }
    }

    /// The user presses the button on a link to `url`: load it now, a tenth of a second
    /// before the click is complete.
    pub(super) fn start_early(&mut self, window_id: WindowId, url: String) {
        let is_open = self.settings.tabs.reuse_open_tabs
            && self
                .windows
                .get(&window_id)
                .is_some_and(|w| w.tabs.find_page(&url, w.tabs.active).is_some());
        if !url.starts_with("http") || is_open || !self.guard.loads_as_is(&url) {
            return;
        }
        if self.spares.get(&window_id).is_some_and(|s| s.head_start.is_some()) {
            self.drop_spare(window_id);
        }
        self.warm_up(window_id);
        let Some(spare) = self.spares.get_mut(&window_id) else {
            return;
        };
        if spare.view.web.load_url(&url).is_ok() {
            spare.head_start = Some(url);
            let tab_id = spare.view.tab.get();
            self.after(CLICK_LASTS, move |app| {
                let is_same = |s: &Spare| s.view.tab.get() == tab_id;
                if app.spares.get(&window_id).is_some_and(is_same) {
                    app.drop_spare(window_id);
                }
            });
        }
    }

    pub(super) fn drop_spare(&mut self, window_id: WindowId) {
        if let Some(spare) = self.spares.remove(&window_id) {
            spare.reports.into_iter().for_each(decline);
        }
    }

    /// The page that is on its way to `url` already, if there is one.
    fn take_early(&mut self, window_id: WindowId, tab_id: TabId, url: &str) -> Option<PageView> {
        if self.spares.get(&window_id)?.head_start.as_deref() != Some(url) {
            return None;
        }
        let Spare { view, reports, .. } = self.spares.remove(&window_id)?;
        // Reports still on their way carry the number the page had until now.
        let open: HashSet<TabId> =
            self.windows.values().flat_map(|w| w.tabs.iter().map(|t| t.id)).collect();
        self.renamed.retain(|_, now| open.contains(now));
        self.renamed.insert(view.tab.replace(tab_id), tab_id);
        self.late_reports.extend(reports.into_iter().map(|event| (tab_id, event)));
        self.update_spare(window_id, &view);
        Some(view)
    }

    fn expire_spare(&self, window_id: WindowId, after: Duration) {
        self.after(after, move |app| {
            let Some(age) = app.spares.get(&window_id).map(|s| s.wanted_at.elapsed()) else {
                return;
            };
            match SPARE_LASTS.checked_sub(age).filter(|left| !left.is_zero()) {
                Some(left) => app.expire_spare(window_id, left),
                None => app.drop_spare(window_id),
            }
        });
    }

    fn create_page(&mut self, window_id: WindowId) -> Option<PageView> {
        let prefs = self.layout_prefs();
        let own_id = self.alloc_tab_id();
        let win = self.windows.get(&window_id)?;
        let (x, y, w, h) = win.content_bounds(prefs).unwrap_or((
            0.0,
            0.0,
            DEFAULT_WINDOW_WIDTH,
            DEFAULT_WINDOW_HEIGHT,
        ));
        let appearance = self.appearance_of(&win.window, win.is_private);
        let tab = Rc::new(Cell::new(own_id));

        let (proxy, reporter) = (self.proxy.clone(), Rc::clone(&tab));
        let report = Rc::new(move |event| {
            let tab_id = reporter.get();
            let _ = proxy.send_event(AppEvent::Page { tab_id, event });
        });
        let created = ChildWebView::create_content(
            &win.window,
            &mut self.pool,
            appearance,
            webview::make_logical_rect(x, y, w, h),
            &self.guard,
            report,
        );
        match created {
            Ok(web) => {
                web.set_zoom(self.settings.zoom_percent);
                web.set_start_script(&self.start_script(appearance.is_private));
                Some(PageView {
                    web,
                    tab,
                    is_shown: false,
                })
            }
            Err(e) => {
                log_error!("a page view could not be created: {e}");
                None
            }
        }
    }

    /// A view for `tab_id`, ready to load.
    pub(super) fn take_page(&mut self, window_id: WindowId, tab_id: TabId) -> Option<PageView> {
        if self.spares.get(&window_id).is_some_and(|s| s.head_start.is_some()) {
            self.drop_spare(window_id);
        }
        let view = match self.spares.remove(&window_id) {
            Some(Spare { view, .. }) => {
                self.update_spare(window_id, &view);
                view
            }
            None => self.create_page(window_id)?,
        };
        view.tab.set(tab_id);
        Some(view)
    }

    /// The theme or zoom may have changed since the spare was made.
    fn update_spare(&self, window_id: WindowId, view: &PageView) {
        if let Some(win) = self.windows.get(&window_id) {
            let look = self.appearance_of(&win.window, win.is_private);
            let theme = PageTheme::from_setting(&self.settings.theme);
            view.web.set_theme(theme, look.is_private, look.page_rgba());
            view.web.set_zoom(self.settings.zoom_percent);
        }
    }

    // ---- Going places --------------------------------------------------------------

    /// What typed text leads to: a site's own search, an address or a web search.
    pub(super) fn address(&self, input: &str) -> String {
        config::keyword_search(input, &self.settings.search_keywords)
            .unwrap_or_else(|| config::normalize_omnibox_input(input, &self.settings.search_engine))
    }

    pub(super) fn navigate(&mut self, window_id: WindowId, input: &str) {
        let url = self.address(input);
        if self.settings.tabs.reuse_open_tabs {
            let open = self
                .windows
                .get(&window_id)
                .and_then(|w| w.tabs.find_page(&url, w.tabs.active));
            if let Some(tab_id) = open {
                self.leave_blank_tab(window_id, tab_id);
                return;
            }
        }
        let typed_as = config::plain_form(input, &url);
        let tab_id = match self.active_tab_id(window_id) {
            Some(tab_id) => {
                self.go_to(window_id, tab_id, url);
                Some(tab_id)
            }
            None => self.open_page(window_id, url, true, usize::MAX),
        };
        self.note_typed(tab_id, typed_as);
    }

    pub(super) fn note_typed(&mut self, tab_id: Option<TabId>, typed_as: Option<String>) {
        if let Some(tab) = tab_id.and_then(|id| self.tab_mut(id)) {
            tab.typed_as = typed_as;
        }
    }

    /// Point a tab at `url`, which is used as it is.
    pub(super) fn go_to(&mut self, window_id: WindowId, tab_id: TabId, url: String) {
        self.flush_stats();
        self.leave_page_fullscreen(window_id);
        self.remember_step(tab_id, &url);
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        let Some(tab) = win.tabs.get_mut(tab_id) else {
            return;
        };
        if shields::extract_domain(&tab.url) != shields::extract_domain(&url) {
            tab.favicon = None;
        }
        tab.url = url;
        tab.last_active = Instant::now();
        win.overlays.clear();
        self.load(window_id, tab_id);
        let is_shown = self.windows.get_mut(&window_id).is_some_and(|win| {
            // The browser draws its own pages once, so they cannot fill both halves.
            let is_ours = |id| win.tabs.get(id).is_some_and(TabState::is_builtin);
            if win.tabs.partner(tab_id).is_some_and(is_ours) && is_ours(tab_id) {
                win.tabs.unsplit(tab_id);
            }
            win.tabs.is_shown(tab_id)
        });
        if is_shown {
            self.refresh(window_id);
            if let Some(win) = self.windows.get(&window_id) {
                win.focus_content();
            }
        } else {
            self.push_tabs(window_id);
        }
    }

    /// Load the address a tab has, in its view or a new one.
    pub(super) fn load(&mut self, window_id: WindowId, tab_id: TabId) {
        let Some(url) = self.windows.get(&window_id).and_then(|w| Some(w.tabs.get(tab_id)?.url.clone()))
        else {
            return;
        };
        let url = self.guard.clean(&url).unwrap_or(url);
        let (url, upgraded_from) = match self.guard.route(&url) {
            Route::Load => (url, None),
            Route::Upgrade(secure) => {
                self.count_upgrade(window_id, tab_id);
                self.watch_upgrade(tab_id, url.clone());
                (secure, Some(url))
            }
            Route::Warn => (format!("{INSECURE_URL}{url}"), None),
        };
        let builtin = webview::builtin_page_title(&url);
        let has_view = self.tab_mut(tab_id).is_some_and(|t| t.view.is_some());
        let needs_view = builtin.is_none() && !has_view;
        let early = needs_view.then(|| self.take_early(window_id, tab_id, &url)).flatten();
        let is_early = early.is_some();
        let new_view = match early {
            None if needs_view => self.take_page(window_id, tab_id),
            view => view,
        };
        let Some(tab) = self.tab_mut(tab_id) else {
            return;
        };
        tab.shields.clear();
        tab.sleep_state = TabSleepState::Active;
        tab.upgraded_from = upgraded_from;
        tab.typed_as = None;
        tab.is_loading = builtin.is_none();
        if let Some(title) = builtin {
            tab.view = None;
            tab.title = title.to_string();
            tab.favicon = None;
            tab.is_audible = false;
            tab.set_history(false, false);
        }
        if let Some(view) = new_view {
            view.web.set_muted(tab.is_muted);
            tab.view = Some(view);
        }
        if let Some(view) = &tab.view {
            view.web.set_memory_usage_low(false);
            let started = if is_early { Ok(()) } else { view.web.load_url(&url) };
            if let Err(e) = started {
                log_error!("a page could not be loaded: {e}");
                tab.is_loading = false;
            }
        }
        tab.url = url;
        self.withdraw_permissions(tab_id);
    }

    // ---- http and https ------------------------------------------------------------

    fn watch_upgrade(&self, tab_id: TabId, from: String) {
        self.after(UPGRADE_PATIENCE, move |app| {
            let silent = app.tab_mut(tab_id).is_some_and(|t| {
                t.is_loading && t.upgraded_from.as_deref() == Some(from.as_str())
            });
            if silent {
                app.upgrade_failed(tab_id);
            }
        });
    }

    /// The site does not answer over `https`: use `http`, or ask first.
    fn upgrade_failed(&mut self, tab_id: TabId) {
        let from = self.tab_mut(tab_id).and_then(|t| t.upgraded_from.take());
        let (Some(from), Some(window_id)) = (from, self.window_of(tab_id)) else {
            return;
        };
        if self.guard.https_only() {
            self.go_to(window_id, tab_id, format!("{INSECURE_URL}{from}"));
        } else {
            self.guard.allow_plain(&from);
            self.go_to(window_id, tab_id, from);
        }
    }

    pub(super) fn open_insecure(&mut self, window_id: WindowId, url: &str) {
        let Some(tab_id) = self.active_tab_id(window_id) else {
            return;
        };
        if url.starts_with("http://") {
            self.guard.allow_plain(url);
            self.go_to(window_id, tab_id, url.to_string());
        }
    }

    // ---- What pages report ---------------------------------------------------------

    pub(super) fn handle_page_event(&mut self, tab_id: TabId, event: PageEvent, target: &Target) {
        let tab_id = self.renamed.get(&tab_id).copied().unwrap_or(tab_id);
        // Downloads can outlive their tab or run in a view without one.
        let event = match event {
            PageEvent::DownloadProgress(progress) => {
                self.download_progressed(progress);
                return;
            }
            PageEvent::DownloadContinues(id) => {
                self.download_continues(id);
                return;
            }
            event if self.downloads.is_fetcher(tab_id) => {
                self.fetcher_reported(tab_id, event);
                return;
            }
            event => event,
        };
        let Some(window_id) = self.window_of(tab_id) else {
            let mut spares = self.spares.values_mut();
            match spares.find(|s| s.head_start.is_some() && s.view.tab.get() == tab_id) {
                Some(spare) => spare.reports.push(event),
                None => decline(event),
            }
            return;
        };
        // The last words of a page that the tab has left.
        let has_page = self.tab_mut(tab_id).is_some_and(|t| t.view.is_some());
        if !has_page && !matches!(event, PageEvent::DownloadOffered(_)) {
            decline(event);
            return;
        }
        match event {
            PageEvent::Title(title) => {
                if let Some(tab) = self.tab_mut(tab_id).filter(|_| !title.trim().is_empty()) {
                    tab.title = title;
                    tab.restore_scroll();
                }
                self.await_visit(window_id, tab_id);
                self.push_tab(window_id, tab_id);
            }
            PageEvent::LoadStarted(url) => self.load_started(window_id, tab_id, url),
            PageEvent::LoadFinished(url) => self.load_finished(window_id, tab_id, url),
            PageEvent::LoadFailed { url, has_bad_certificate } => {
                let failed_upgrade = self.tab_mut(tab_id).is_some_and(|t| {
                    t.is_loading = false;
                    let typed = t.typed_as.take();
                    // A wrong certificate may be an attack: the page saying so stays.
                    t.upgraded_from = t.upgraded_from.take().or(typed.filter(|_| !has_bad_certificate));
                    let secure = t.upgraded_from.as_deref().and_then(|u| shields::maybe_upgrade_https(u, true));
                    secure.is_some_and(|s| page_key(&s) == page_key(&url))
                });
                if failed_upgrade {
                    self.upgrade_failed(tab_id);
                } else {
                    self.push_tab(window_id, tab_id);
                }
            }
            PageEvent::Cleaned(url) => {
                self.count_blocked(window_id, tab_id, BlockKind::Tracker, "");
                if let Some(view) = self.tab_mut(tab_id).and_then(|t| t.view.as_ref()) {
                    let _ = view.web.load_url(&url);
                }
            }
            PageEvent::Names { classes, ids } => self.hide_named(tab_id, classes, ids),
            PageEvent::PlainHttp { url, secure } => {
                let next = match secure {
                    Some(secure) => {
                        self.count_upgrade(window_id, tab_id);
                        self.watch_upgrade(tab_id, url.clone());
                        if let Some(tab) = self.tab_mut(tab_id) {
                            tab.upgraded_from = Some(url);
                            tab.is_loading = true;
                            if let Some(view) = &tab.view {
                                let _ = view.web.load_url(&secure);
                            }
                        }
                        return;
                    }
                    None => format!("{INSECURE_URL}{url}"),
                };
                self.go_to(window_id, tab_id, next);
            }
            PageEvent::Source(url) => {
                let zoom = self.settings.zoom_percent;
                if let Some(tab) = self.tab_mut(tab_id) {
                    if tab.url != url {
                        leave_site(tab, &url);
                        tab.url = url;
                    }
                    keep_zoom(tab, zoom);
                }
                self.await_visit(window_id, tab_id);
                self.tab_changed(window_id, tab_id);
            }
            PageEvent::History { back, forward } => {
                if let Some(tab) = self.tab_mut(tab_id) {
                    tab.set_history(back, forward);
                }
                self.push_tab(window_id, tab_id);
            }
            PageEvent::Audio(is_audible) => {
                if let Some(tab) = self.tab_mut(tab_id) {
                    tab.is_audible = is_audible;
                }
                self.push_tab(window_id, tab_id);
                self.update_power_state();
            }
            PageEvent::IconAddress(address) => self.show_icon(window_id, tab_id, address),
            PageEvent::Zoom(percent) => self.page_zoomed(window_id, tab_id, percent),
            PageEvent::Fullscreen(on) => {
                let changed = self
                    .windows
                    .get(&window_id)
                    .is_some_and(|w| w.tabs.is_shown(tab_id) && w.page_fullscreen != on);
                if changed {
                    if on {
                        self.focus_pane(window_id, tab_id);
                    }
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.page_fullscreen = on;
                    }
                    self.apply_fullscreen(window_id);
                }
            }
            PageEvent::Found { total, active } => {
                if self.active_tab_id(window_id) == Some(tab_id) {
                    self.emit_to(window_id, &UiEvent::FindResult { active, total });
                }
            }
            PageEvent::Blocked(kind, host) => self.count_blocked(window_id, tab_id, kind, &host),
            PageEvent::NewWindow {
                id,
                url,
                background,
                is_wanted,
            } => {
                if webview::is_off_limits(&url) {
                    webview::refuse_new_window(id);
                    return;
                }
                if !is_wanted {
                    webview::refuse_new_window(id);
                    self.emit_to(window_id, &UiEvent::PopupBlocked { url });
                    return;
                }
                let Some(view) = self.take_page(window_id, tab_id) else {
                    webview::refuse_new_window(id);
                    return;
                };
                if view.web.become_window(id) {
                    self.add_opened_window(window_id, tab_id, url, view, !background);
                }
                // Links are often opened several in a row.
                self.after(SPARE_REFILL_DELAY, move |app| app.warm_up(window_id));
            }
            PageEvent::MouseStep { back } => {
                // Where the engine has pages to go to it has done so already.
                let is_engines = self.tab_mut(tab_id).and_then(|t| t.view.as_ref()).is_some_and(|v| {
                    if back { v.web.can_go_back() } else { v.web.can_go_forward() }
                });
                if !is_engines && self.active_tab_id(window_id) == Some(tab_id) {
                    self.go_through_history(window_id, back);
                }
            }
            PageEvent::CloseRequested => self.close_tab(window_id, tab_id),
            PageEvent::Crashed => self.page_crashed(window_id, tab_id),
            PageEvent::Focused => {
                self.focus_pane(window_id, tab_id);
                self.emit_to(window_id, &UiEvent::PageFocused);
            }
            PageEvent::Login { page, hint } => {
                self.handle_login_hint(window_id, tab_id, &page, hint);
            }
            PageEvent::Shortcut(shortcut) => self.handle_shortcut(window_id, shortcut, target),
            PageEvent::DownloadOffered(offer) => {
                self.download_came_from(window_id, tab_id, offer.id);
                self.download_offered(window_id, offer);
            }
            PageEvent::InCall => {
                if let Some(tab) = self.tab_mut(tab_id) {
                    tab.is_in_call = true;
                }
            }
            PageEvent::PermissionAsked { id, origin, kind } => {
                self.permission_asked(window_id, tab_id, id, origin, kind);
            }
            PageEvent::DownloadProgress(_) | PageEvent::DownloadContinues(_) => {}
        }
    }

    fn load_started(&mut self, window_id: WindowId, tab_id: TabId, url: String) {
        self.withdraw_permissions(tab_id);
        let zoom = self.settings.zoom_percent;
        if let Some(tab) = self.tab_mut(tab_id) {
            if let Some(view) = &tab.view {
                view.web.stop_find();
            }
            tab.is_loading = true;
            tab.is_in_call = false;
            leave_site(tab, &url);
            tab.url.clone_from(&url);
            keep_zoom(tab, zoom);
        }
        self.hide_ad_space(tab_id);
        self.note_open_sites();
        self.tab_changed(window_id, tab_id);
    }

    fn load_finished(&mut self, window_id: WindowId, tab_id: TabId, url: String) {
        let zoom = self.settings.zoom_percent;
        let (mut title, mut icon) = (String::new(), None);
        if let Some(tab) = self.tab_mut(tab_id) {
            tab.is_loading = false;
            tab.upgraded_from = None;
            tab.typed_as = None;
            tab.url.clone_from(&url);
            keep_zoom(tab, zoom);
            if let Some(view) = &tab.view {
                view.web.use_white_background();
                let (back, forward) = (view.web.can_go_back(), view.web.can_go_forward());
                if !tab.is_internal() {
                    if tab.favicon.is_none() {
                        icon = view.web.icon_address();
                    }
                }
                tab.set_history(back, forward);
                tab.restore_scroll();
            }
            title.clone_from(&tab.title);
        }
        if let Some(tab) = self.windows.get(&window_id).and_then(|w| w.tabs.get(tab_id)) {
            self.apply_addons_to(tab);
        }
        if let Some(icon) = icon {
            self.show_icon(window_id, tab_id, icon);
        }
        self.record_visit(window_id, tab_id, url, title);
        self.session_dirty.set(true);
        self.flush_stats();
        self.tab_changed(window_id, tab_id);
    }

    fn record_visit(&mut self, window_id: WindowId, tab_id: TabId, url: String, title: String) {
        if self.is_private(window_id) || origin_of(&url).is_none() {
            return;
        }
        let name = match shields::extract_domain(&url) {
            Some(domain) if title.is_empty() => domain,
            _ => title.clone(),
        };
        if let Err(e) = self.storage.record_visit(&name, &url) {
            log_error!("a visit could not be recorded: {e}");
        }
        if let Some(tab) = self.tab_mut(tab_id) {
            tab.visit = Some(Visit { url, title, is_final: false });
        }
        self.history_changed();
    }

    /// Many sites go from page to page without loading anything.
    fn await_visit(&mut self, window_id: WindowId, tab_id: TabId) {
        if let Some(tab) = self.tab_mut(tab_id).filter(|t| t.is_news() && !t.is_settling) {
            tab.is_settling = true;
            self.after(VISIT_DELAY, move |app| app.settle_visit(window_id, tab_id));
        }
    }

    fn settle_visit(&mut self, window_id: WindowId, tab_id: TabId) {
        let Some(tab) = self.tab_mut(tab_id) else {
            return;
        };
        tab.is_settling = false;
        if !tab.is_news() {
            return;
        }
        let (url, title) = (tab.url.clone(), tab.title.clone());
        let same = tab.visit.as_mut().filter(|v| page_key(&v.url) == page_key(&url));
        let Some(visit) = same else {
            self.record_visit(window_id, tab_id, url, title);
            if let Some(visit) = self.tab_mut(tab_id).and_then(|t| t.visit.as_mut()) {
                visit.is_final = true;
            }
            return;
        };
        visit.is_final = true;
        visit.title.clone_from(&title);
        let recorded = visit.url.clone();
        if let Err(e) = self.storage.rename_page(&recorded, &title) {
            log_error!("a title could not be recorded: {e}");
        }
        self.history_changed();
    }

    /// The page zoomed itself, for example with Ctrl and the mouse wheel.
    fn page_zoomed(&mut self, window_id: WindowId, tab_id: TabId, percent: u16) {
        let wanted = self.settings.zoom_percent;
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(tab) = win.tabs.get(tab_id).filter(|_| win.tabs.is_shown(tab_id)) else {
            return;
        };
        if tab.is_loading && percent == 100 {
            // The engine resets the zoom on its way to another site.
            keep_zoom(tab, wanted);
        } else if percent != wanted {
            self.update_settings(window_id, &serde_json::json!({ "zoom_percent": percent }));
        }
    }

    pub(super) fn tab_changed(&self, window_id: WindowId, tab_id: TabId) {
        self.session_dirty.set(true);
        self.push_tab(window_id, tab_id);
        if self.active_tab_id(window_id) == Some(tab_id) {
            self.push_active_shields(window_id);
        }
    }

    /// Give a tab the icon that is at `address`.
    fn show_icon(&mut self, window_id: WindowId, tab_id: TabId, address: String) {
        let is_private = self.is_private(window_id);
        if let Some(icon) = self.icons.known(&address, is_private) {
            self.set_icon(window_id, tab_id, icon);
            return;
        }
        let site = self.tab_mut(tab_id).and_then(|t| origin_of(&t.url));
        // The tab may be somewhere else by the time it is there.
        let done = self.then(move |app, picture: Vec<u8>| {
            let Some(icon) = app.icons.keep(&address, &picture, is_private) else {
                return;
            };
            if app.tab_mut(tab_id).is_some_and(|t| origin_of(&t.url) == site) {
                app.set_icon(window_id, tab_id, icon);
            }
        });
        if let Some(view) = self.tab_mut(tab_id).and_then(|t| t.view.as_ref()) {
            view.web.fetch_icon(done);
        }
    }

    fn set_icon(&mut self, window_id: WindowId, tab_id: TabId, icon: String) {
        let Some(tab) = self.tab_mut(tab_id).filter(|t| !t.is_internal()) else {
            return;
        };
        if tab.favicon.as_ref() != Some(&icon) {
            tab.favicon = Some(icon);
            self.push_tab(window_id, tab_id);
        }
    }

    /// Fetch icons that so far were loaded from their websites again and again, once.
    pub(super) fn adopt_icons(&self, window_id: WindowId, found: HashMap<String, String>) {
        // These requests would not go through the proxy of an extension.
        if self.is_private(window_id) || self.uses_proxy() {
            return;
        }
        let icons = self.icons.clone();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            for (host, url) in found.into_iter().take(MAX_ADOPTED) {
                if !url.starts_with("https://") {
                    continue;
                }
                let picture = crate::net::get(&url, MAX_BYTES as u64, ICON_PATIENCE);
                if let Some(icon) = picture.ok().and_then(|p| icons.keep(&url, &p, false)) {
                    let event = UiEvent::IconKept { host, icon };
                    let _ = proxy.send_event(AppEvent::Run(Box::new(move |app: &mut Self| {
                        app.emit_to(window_id, &event);
                    })));
                }
            }
        });
    }

    // ---- Commands for the active page ----------------------------------------------

    pub(super) fn reload(&mut self, window_id: WindowId, without_cache: bool) {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        let Some(tab) = win.tabs.active_tab_mut() else {
            return;
        };
        tab.shields.clear();
        match &tab.view {
            Some(view) if without_cache => view.web.hard_reload(),
            Some(view) => {
                let _ = view.web.reload();
            }
            None => {}
        }
    }

    pub(super) fn stop_loading(&mut self, window_id: WindowId) {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        if let Some(tab) = win.tabs.active_tab_mut() {
            tab.is_loading = false;
            tab.upgraded_from = None;
            tab.typed_as = None;
            if let Some(view) = &tab.view {
                view.web.stop();
            }
            let tab_id = tab.id;
            self.push_tab(window_id, tab_id);
        }
    }

    /// The small built-in tools that run as scripts in the page.
    pub(super) fn apply_addons(&self) {
        for tab in self.windows.values().flat_map(|w| w.tabs.iter()) {
            self.apply_addons_to(tab);
        }
    }

    fn apply_addons_to(&self, tab: &TabState) {
        if let Some(view) = tab.view.as_ref().filter(|_| origin_of(&tab.url).is_some()) {
            let enabled = &self.settings.enabled_builtin_extensions;
            let script = webview::builtin_extensions_sync_script(enabled, &tab.url);
            let _ = view.web.evaluate_script(&script);
        }
    }
}

fn leave_site(tab: &mut TabState, next: &str) {
    if shields::extract_domain(&tab.url) != shields::extract_domain(next) {
        tab.shields.clear();
        tab.favicon = None;
    }
}

/// The engine goes back to 100% whenever a page of another site loads.
fn keep_zoom(tab: &TabState, zoom_percent: u16) {
    if let Some(view) = tab.view.as_ref().filter(|_| zoom_percent != 100) {
        view.web.set_zoom(zoom_percent);
    }
}
