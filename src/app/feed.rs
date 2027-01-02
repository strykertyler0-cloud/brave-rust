//! What the browser UI is told, and how often. A page load raises half a dozen events
//! and a busy page blocks hundreds of requests; the UI hears about them once.

use super::*;
use crate::shields::BlockKind;
use crate::storage::SiteCount;
use crate::types::HistoryQuery;

const FLUSH_AFTER: Duration = Duration::from_millis(150);
/// Some pages change their title or address many times a second. Drawing that more often
/// than this is work nobody sees.
const TAB_NEWS_GAP: Duration = Duration::from_millis(120);

/// Updates collected during one pass of the event loop.
#[derive(Default)]
pub struct PendingUi {
    /// Windows whose whole tab list changed.
    tab_lists: HashSet<WindowId>,
    single_tabs: HashSet<(WindowId, TabId)>,
    shields: HashSet<(WindowId, TabId)>,
    /// When something about a single tab was delivered last.
    delivered: Option<Instant>,
    is_scheduled: bool,
}

impl PendingUi {
    fn forget(&mut self, window_id: WindowId) {
        self.tab_lists.remove(&window_id);
        self.single_tabs.retain(|(id, _)| *id != window_id);
        self.shields.retain(|(id, _)| *id != window_id);
    }
}

/// Counters collected over a slightly longer time.
#[derive(Default)]
pub struct PendingStats {
    tabs: HashSet<(WindowId, TabId)>,
    totals_changed: bool,
    downloads_changed: bool,
    is_scheduled: bool,
}

/// What the database does not know yet. It is told now and then: a page can have hundreds of
/// requests stopped within a second, and each change of the database is a write to the disk.
#[derive(Default)]
pub struct Unsaved {
    ads: u64,
    trackers: u64,
    upgrades: u64,
    sites: HashMap<String, SiteCount>,
}

impl BrowserApp {
    /// The website a tab is on, if there may be a report about it.
    fn reported_site(&mut self, window_id: WindowId, tab_id: TabId) -> Option<&mut SiteCount> {
        if self.is_private(window_id) || !self.settings.privacy.keep_reports {
            return None;
        }
        let tab = self.windows.get(&window_id)?.tabs.get(tab_id)?;
        if self.shields.rule(&tab.url).forget {
            return None;
        }
        let host = shields::extract_domain(&tab.url).filter(|_| tab.url.starts_with("http"))?;
        Some(self.unsaved.sites.entry(host).or_default())
    }

    /// Write down what was counted.
    pub(super) fn save_stats(&mut self) {
        let unsaved = std::mem::take(&mut self.unsaved);
        let saved = self
            .storage
            .increment_stats(unsaved.ads, unsaved.trackers, unsaved.upgrades)
            .and_then(|_| self.storage.add_to_reports(&unsaved.sites, unix_now()));
        // Only counters, and this runs often: not worth a message.
        if let Err(e) = saved {
            log_error!("the counters could not be saved: {e}");
        }
    }

    fn schedule_flush(&mut self) {
        if !std::mem::replace(&mut self.pending_stats.is_scheduled, true) {
            self.after(FLUSH_AFTER, |app| {
                app.pending_stats.is_scheduled = false;
                app.flush_stats();
            });
        }
    }

    pub(super) fn count_upgrade(&mut self, window_id: WindowId, tab_id: TabId) {
        self.stats.https_upgrades += 1;
        self.unsaved.upgrades += u64::from(!self.is_private(window_id));
        if let Some(site) = self.reported_site(window_id, tab_id) {
            site.upgrades += 1;
        }
        self.stats_changed(window_id, tab_id);
    }

    pub(super) fn count_blocked(&mut self, window_id: WindowId, tab_id: TabId, kind: BlockKind, host: &str) {
        if let Some(tab) = self.tab_mut(tab_id) {
            tab.shields.note(host, kind);
        }
        let kept = u64::from(!self.is_private(window_id));
        match kind {
            BlockKind::Ad => {
                self.stats.ads_blocked += 1;
                self.unsaved.ads += kept;
            }
            BlockKind::Tracker => {
                self.stats.trackers_blocked += 1;
                self.unsaved.trackers += kept;
            }
            BlockKind::Script => {}
        }
        let report = if kind == BlockKind::Script { None } else { self.reported_site(window_id, tab_id) };
        if let Some(site) = report {
            let is_ad = kind == BlockKind::Ad;
            *(if is_ad { &mut site.ads } else { &mut site.trackers }) += 1;
            match site.blocked.get_mut(host) {
                Some((_, count)) => *count += 1,
                None => drop(site.blocked.insert(host.to_string(), (is_ad, 1))),
            }
        }
        self.stats.total_blocked += 1;
        self.stats_changed(window_id, tab_id);
    }

    fn stats_changed(&mut self, window_id: WindowId, tab_id: TabId) {
        self.pending_stats.tabs.insert((window_id, tab_id));
        self.pending_stats.totals_changed = true;
        self.schedule_flush();
    }

    pub(super) fn downloads_changed(&mut self) {
        self.pending_stats.downloads_changed = true;
        self.schedule_flush();
    }

    pub(super) fn flush_stats(&mut self) {
        let is_scheduled = self.pending_stats.is_scheduled;
        let pending = std::mem::take(&mut self.pending_stats);
        self.pending_stats.is_scheduled = is_scheduled;
        self.pending_ui.borrow_mut().shields.extend(pending.tabs);
        if pending.totals_changed {
            self.emit_to_all(&UiEvent::StatsUpdated { stats: self.stats });
        }
        if pending.downloads_changed {
            self.push_downloads();
        }
    }

    /// Queue the tab list of a window.
    pub(super) fn push_tabs(&self, window_id: WindowId) {
        self.session_dirty.set(true);
        self.pending_ui.borrow_mut().tab_lists.insert(window_id);
    }

    pub(super) fn push_tab(&self, window_id: WindowId, tab_id: TabId) {
        let mut pending = self.pending_ui.borrow_mut();
        pending.single_tabs.insert((window_id, tab_id));
    }

    pub(super) fn push_active_shields(&self, window_id: WindowId) {
        if let Some(tab_id) = self.active_tab_id(window_id) {
            let mut pending = self.pending_ui.borrow_mut();
            pending.shields.insert((window_id, tab_id));
        }
    }

    /// Deliver what was queued during this pass of the event loop.
    pub(super) fn flush_ui(&self) {
        let tab_lists = std::mem::take(&mut self.pending_ui.borrow_mut().tab_lists);
        for id in &tab_lists {
            if let Some(win) = self.windows.get(id) {
                win.emit(&UiEvent::TabsUpdated {
                    tabs: win.tabs.summaries(&self.shields),
                    groups: win.tabs.groups.clone(),
                    splits: win.tabs.splits.clone(),
                    active_tab_id: win.tabs.active,
                    is_current_bookmarked: self.is_bookmarked(win.active_url()),
                });
            }
        }
        let mut pending = self.pending_ui.borrow_mut();
        pending.single_tabs.retain(|(id, _)| !tab_lists.contains(id));
        if pending.is_scheduled || (pending.single_tabs.is_empty() && pending.shields.is_empty()) {
            return;
        }
        let wait = pending.delivered.and_then(|at| TAB_NEWS_GAP.checked_sub(at.elapsed()));
        if let Some(wait) = wait {
            pending.is_scheduled = true;
            self.after(wait, |app| {
                let mut pending = app.pending_ui.borrow_mut();
                pending.is_scheduled = false;
                pending.delivered = None;
            });
            return;
        }
        pending.delivered = Some(Instant::now());
        let single_tabs = std::mem::take(&mut pending.single_tabs);
        let changed_shields = std::mem::take(&mut pending.shields);
        drop(pending);
        for (window_id, tab_id) in single_tabs {
            let Some(win) = self.windows.get(&window_id) else {
                continue;
            };
            if let Some(tab) = win.tabs.summary(tab_id, &self.shields) {
                let is_current_bookmarked =
                    tab.is_active.then(|| self.is_bookmarked(win.active_url()));
                win.emit(&UiEvent::TabUpdated {
                    tab,
                    is_current_bookmarked,
                });
            }
        }
        for (window_id, tab_id) in changed_shields {
            self.emit_shields(window_id, tab_id);
        }
    }

    fn emit_shields(&self, window_id: WindowId, tab_id: TabId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(tab) = win.tabs.get(tab_id) else {
            return;
        };
        let domain = match tab.is_internal() {
            true => String::new(),
            false => shields::extract_domain(&tab.url).unwrap_or_default(),
        };
        let rule = self.shields.rule(&domain);
        let default_level = self.shields.default_level();
        win.emit(&UiEvent::ShieldsUpdated {
            tab_id,
            domain,
            level: rule.level.unwrap_or(default_level),
            default_level,
            rule,
            tab_blocked: tab.shields.blocked,
            stats: self.stats,
        });
    }

    /// What a window with these tabs is like.
    pub(super) fn init_event(
        &self,
        window_id: WindowId,
        (window, is_private): (&Window, bool),
        tabs: &TabStrip,
        (side_panel, is_fullscreen): (SidePanelKind, bool),
        engine: EngineInfo,
    ) -> UiEvent {
        let active = tabs.active_tab().map_or(NEWTAB_URL, |t| &t.url);
        UiEvent::InitState {
            window_id,
            is_private,
            is_maximized: window.is_maximized(),
            tabs: tabs.summaries(&self.shields),
            groups: tabs.groups.clone(),
            splits: tabs.splits.clone(),
            active_tab_id: tabs.active,
            side_panel,
            stats: self.stats,
            settings: self.settings.clone(),
            site_icons: self.site_icons.known().clone(),
            restart_needed: self.restart_needed(),
            zoom_percent: self.settings.zoom_percent,
            is_fullscreen,
            wallpaper_url: self.wallpaper_url(),
            is_portable: self.config.portable,
            data_dir: self.config.data_dir.display().to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            engine,
            is_current_bookmarked: self.is_bookmarked(active),
            shortcuts: shortcuts::catalog(),
        }
    }

    /// Everything a window's UI has to know to draw itself.
    pub(super) fn full_state(&self, win: &BrowserWindow, window_id: WindowId) -> Vec<UiEvent> {
        let engine = self.engine_info.get_or_init(|| win.chrome.engine_info()).clone();
        let now = (win.side_panel, win.covers_screen());
        vec![
            self.init_event(window_id, (&win.window, win.is_private), &win.tabs, now, engine),
            self.ntp_event(win.is_private),
            self.bookmarks_event(win.active_url()),
            self.extensions_event(None),
            self.downloads_event(win.is_private),
        ]
    }

    /// Put the state into the page that is about to load, so that the first thing it
    /// draws is right. Changes queued so far are part of it.
    pub(super) fn prepare_boot(&self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let mut state = self.full_state(win, window_id);
        win.bar.take_all(&state);
        // Where the menus go comes first.
        state.splice(0..0, win.bar.layout_event());
        match (ui::boot_state(&state), win.boot.lock()) {
            (Ok(state), Ok(mut boot)) => *boot = state,
            (Err(e), _) => {
                log_error!("could not encode the UI's first state: {e}");
                return;
            }
            (_, Err(_)) => return,
        }
        if let UiPage::Loading(waiting) = &mut *win.ui_page.borrow_mut() {
            waiting.clear();
        }
        self.pending_ui.borrow_mut().forget(window_id);
    }

    /// The UI's page can take events from now on.
    pub(super) fn ui_ready(&self, window_id: WindowId, booted: bool) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let before = win.ui_page.replace(UiPage::Ready);
        match before {
            UiPage::Loading(waiting) if booted => {
                for script in waiting {
                    let _ = win.chrome.evaluate_script(&script);
                }
            }
            _ => {
                for event in win.bar.layout_event().into_iter().chain(self.full_state(win, window_id)) {
                    win.emit(&event);
                }
            }
        }
        self.push_permission_prompt(window_id);
    }

    /// The UI has drawn itself, so the sketch below it has done its work.
    pub(super) fn end_sketch(&self, window_id: WindowId) {
        if let Some(win) = self.windows.get(&window_id) {
            let look = self.appearance_of(&win.window, win.is_private);
            let theme = PageTheme::from_setting(&self.settings.theme);
            win.chrome.set_theme(theme, win.is_private, look.frame_rgba());
            webview::sketch::end(&win.window);
        }
    }

    // ---- Bookmarks and history -----------------------------------------------------

    fn is_bookmarked(&self, url: &str) -> bool {
        !webview::is_internal_or_chrome_url(url) && self.storage.is_bookmarked(url).unwrap_or(false)
    }

    pub(super) fn toggle_current_bookmark(&mut self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(tab) = win.tabs.active_tab() else {
            return;
        };
        if !win.is_private && !tab.is_internal() {
            self.stored(if self.is_bookmarked(&tab.url) {
                self.storage.remove_bookmark_by_url(&tab.url).map(drop)
            } else {
                self.storage.add_bookmark(&tab.title, &tab.url, None).map(drop)
            });
        }
        self.bookmarks_changed(window_id);
    }

    pub(super) fn bookmarks_changed(&self, window_id: WindowId) {
        for id in self.windows.keys() {
            self.push_bookmarks(*id);
        }
        self.push_tabs(window_id);
    }

    pub(super) fn bookmarks_event(&self, url: &str) -> UiEvent {
        UiEvent::BookmarksList {
            bookmarks: self.storage.list_bookmarks().unwrap_or_default(),
            is_current_bookmarked: self.is_bookmarked(url),
        }
    }

    pub(super) fn push_bookmarks(&self, window_id: WindowId) {
        if let Some(win) = self.windows.get(&window_id) {
            win.emit(&self.bookmarks_event(win.active_url()));
        }
    }

    pub(super) fn push_history(&self, window_id: WindowId, query: HistoryQuery) {
        let entries = self.storage.find_visits(&query).unwrap_or_else(|e| {
            log_error!("history could not be read: {e}");
            Vec::new()
        });
        self.emit_to(window_id, &UiEvent::HistoryList { query, entries });
    }

    /// Tell the windows that show it.
    pub(super) fn history_changed(&self) {
        for win in self.windows.values() {
            if win.shows_builtin("History") {
                win.emit(&UiEvent::HistoryChanged);
            }
        }
    }
}
