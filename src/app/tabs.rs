//! Opening, showing and closing tabs, split views, and sessions.

use super::pages::PageView;
use super::strip::{TabState, GROUP_COLORS};
use super::*;
use crate::types::{ClosedTabInfo, GroupId, TabSleepState};

const MAX_CLOSED_TABS: usize = 25;
const MAX_SESSION_NAME: usize = 60;

impl BrowserApp {
    /// Change the order or look of the tabs and tell the UI.
    pub(super) fn change_strip(&mut self, window_id: WindowId, change: impl FnOnce(&mut TabStrip)) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            change(&mut win.tabs);
        }
        self.push_tabs(window_id);
    }

    // ---- Opening -------------------------------------------------------------------

    /// Open what the user typed or chose; `None` is a new tab page.
    pub(super) fn open_tab(
        &mut self,
        window_id: WindowId,
        input: Option<String>,
        activate: bool,
    ) -> Option<TabId> {
        let input = input.filter(|i| !i.trim().is_empty());
        let url = input.as_deref().map_or_else(|| NEWTAB_URL.to_string(), |i| self.address(i));
        let typed_as = input.and_then(|i| config::plain_form(&i, &url));
        let tab_id = self.open_page(window_id, url, activate, usize::MAX);
        self.note_typed(tab_id, typed_as);
        tab_id
    }

    /// Like [`Self::open_tab`], but goes to the tab that already has the page if the
    /// user prefers that.
    pub(super) fn open_or_switch(
        &mut self,
        window_id: WindowId,
        input: Option<String>,
        activate: bool,
    ) {
        if let (true, Some(input)) = (self.settings.tabs.reuse_open_tabs, &input) {
            let url = self.address(input);
            let open = self
                .windows
                .get(&window_id)
                .and_then(|w| w.tabs.find_page(&url, None));
            if let Some(tab_id) = open.filter(|_| !webview::is_newtab_url(&url)) {
                self.select_tab(window_id, tab_id);
                return;
            }
        }
        self.open_tab(window_id, input, activate);
    }

    /// Open `url`, which is used as it is.
    pub(super) fn open_page(
        &mut self,
        window_id: WindowId,
        url: String,
        activate: bool,
        index: usize,
    ) -> Option<TabId> {
        let tab_id = self.alloc_tab_id();
        let title = match webview::builtin_page_title(&url) {
            Some(title) => title.to_string(),
            None => shields::extract_domain(&url).unwrap_or_else(|| url.clone()),
        };
        let win = self.windows.get_mut(&window_id)?;
        win.tabs.insert(TabState::new(tab_id, url, title), index);
        if activate || win.tabs.active.is_none() {
            self.select_tab(window_id, tab_id);
        } else {
            self.load(window_id, tab_id);
            self.save_memory(false);
            self.push_tabs(window_id);
        }
        Some(tab_id)
    }

    /// Open a link next to the page it came from, in the same group.
    pub(super) fn open_link(
        &mut self,
        window_id: WindowId,
        from: TabId,
        url: String,
        activate: bool,
    ) {
        let Some((index, group)) = self.place_after(window_id, from) else {
            return;
        };
        if let Some(id) = self.open_page(window_id, url, activate, index) {
            self.join(window_id, id, index, group);
            if let Some(tab) = self.tab_mut(id) {
                tab.opener = Some(from);
            }
        }
    }

    fn place_after(&self, window_id: WindowId, tab_id: TabId) -> Option<(usize, Option<GroupId>)> {
        let tabs = &self.windows.get(&window_id)?.tabs;
        let index = tabs.position(tab_id)?;
        Some((index + 1, tabs.at(index)?.group))
    }

    fn join(&mut self, window_id: WindowId, id: TabId, index: usize, group: Option<GroupId>) {
        if group.is_some() {
            self.change_strip(window_id, |tabs| tabs.move_tab(id, index, group));
        }
    }

    /// Give a window that a page opened its tab. The engine is already loading it.
    pub(super) fn add_opened_window(
        &mut self,
        window_id: WindowId,
        from: TabId,
        url: String,
        view: PageView,
        activate: bool,
    ) {
        let tab_id = self.alloc_tab_id();
        view.tab.set(tab_id);
        let title = shields::extract_domain(&url).unwrap_or_else(|| "New Tab".to_string());
        // Until the site is there, the page that opened the window can write into it. The
        // address must not name the site before that.
        let mut tab = TabState::new(tab_id, webview::BLANK_URL.to_string(), title);
        tab.is_loading = true;
        tab.view = Some(view);
        tab.opener = Some(from);
        let (index, group) = self
            .place_after(window_id, from)
            .unwrap_or((usize::MAX, None));
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.tabs.insert(tab, index);
        }
        self.join(window_id, tab_id, index, group);
        if activate {
            self.select_tab(window_id, tab_id);
        } else {
            self.push_tabs(window_id);
        }
    }

    /// Add a tab that loads only once it is selected.
    fn add_sleeping_tab(&mut self, window_id: WindowId, saved: SessionTab, index: usize) -> TabId {
        let tab_id = self.alloc_tab_id();
        if let Some(win) = self.windows.get_mut(&window_id) {
            let mut tab = TabState::new(tab_id, saved.url, saved.title);
            tab.favicon = saved.favicon.filter(|f| crate::icons::is_address(f));
            tab.is_pinned = saved.is_pinned;
            tab.is_locked = saved.is_locked;
            tab.group = saved.group;
            tab.sleep_state = TabSleepState::Unloaded;
            win.tabs.insert(tab, index);
        }
        self.push_tabs(window_id);
        tab_id
    }

    pub(super) fn duplicate_tab(&mut self, window_id: WindowId, tab_id: TabId) {
        let url = self.tab_mut(tab_id).map(|t| t.url.clone());
        if let Some(url) = url {
            self.open_link(window_id, tab_id, url, true);
        }
    }

    pub(super) fn open_settings(&mut self, window_id: WindowId, section: &str) {
        self.open_builtin(window_id, "settings", section);
    }

    /// Show one of the browser's own pages, in the tab that has it if there is one.
    pub(super) fn open_builtin(&mut self, window_id: WindowId, page: &str, section: &str) {
        let mut url = format!("brave://{page}");
        let Some(title) = webview::builtin_page_title(&url) else {
            return;
        };
        if !section.is_empty() {
            url = format!("{url}/{section}");
        }
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let open = win.tabs.iter().find(|t| webview::builtin_page_title(&t.url) == Some(title));
        let blank = win.tabs.active_tab().filter(|t| webview::is_newtab_url(&t.url));
        match open.or(blank).map(|t| t.id) {
            Some(id) => {
                self.select_tab(window_id, id);
                self.go_to(window_id, id, url);
            }
            None => {
                self.open_page(window_id, url, true, usize::MAX);
            }
        }
    }

    // ---- Showing -------------------------------------------------------------------

    pub(super) fn select_tab(&mut self, window_id: WindowId, tab_id: TabId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(group) = win.tabs.get(tab_id).map(|t| t.group) else {
            return;
        };
        if win.tabs.active != Some(tab_id) {
            self.leave_page_fullscreen(window_id);
        }
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.tabs.activate(tab_id);
            win.overlays.clear();
            win.popup = None;
            if let Some(group) = win.tabs.groups.iter_mut().find(|g| Some(g.id) == group) {
                group.collapsed = false;
            }
        }
        self.refresh(window_id);
        if let Some(win) = self.windows.get(&window_id) {
            win.focus_content();
        }
    }

    /// The user turned to the other half of a split view.
    pub(super) fn focus_pane(&mut self, window_id: WindowId, tab_id: TabId) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            if win.tabs.active != Some(tab_id) && win.tabs.is_shown(tab_id) {
                win.tabs.active = Some(tab_id);
                self.push_tabs(window_id);
                self.push_active_shields(window_id);
                self.push_permission_prompt(window_id);
            }
        }
    }

    /// Bring the pages on screen in line with the tab strip: put away what is no
    /// longer shown, wake or load what now is, and place it.
    pub(super) fn refresh(&mut self, window_id: WindowId) {
        let zoom = self.settings.zoom_percent;
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        let shown = win.tabs.shown();
        let mut to_load = Vec::new();
        for tab in win.tabs.iter_mut().filter(|t| shown.contains(&t.id)) {
            tab.last_active = Instant::now();
            if tab.view.is_none() && !tab.is_builtin() {
                to_load.push(tab.id);
            }
        }
        if !to_load.is_empty() {
            // The engine takes a moment to make a page, and the tab bar need not wait for it.
            self.push_tabs(window_id);
            self.flush_ui();
        }
        for id in &to_load {
            self.load(window_id, *id);
        }
        let prefs = self.layout_prefs();
        if let Some(win) = self.windows.get_mut(&window_id) {
            // In place before they are seen, or they would jump.
            win.sync_layout(prefs);
            for tab in win.tabs.iter_mut().filter(|t| shown.contains(&t.id)) {
                bring_up(tab, zoom);
            }
            // Only now, so that there is a page to be seen all the time.
            for tab in win.tabs.iter_mut().filter(|t| !shown.contains(&t.id)) {
                put_away(tab);
            }
        }
        if !to_load.is_empty() {
            self.save_memory(false);
        }
        self.push_tabs(window_id);
        self.push_active_shields(window_id);
        self.push_permission_prompt(window_id);
    }

    pub(super) fn select_nth(&mut self, window_id: WindowId, index: usize) {
        let id = self.windows.get(&window_id).and_then(|w| {
            let last = w.tabs.len().checked_sub(1)?;
            let index = if index == usize::MAX { last } else { index };
            w.tabs.at(index).map(|t| t.id)
        });
        if let Some(id) = id {
            self.select_tab(window_id, id);
        }
    }

    pub(super) fn toggle_pin(&mut self, window_id: WindowId, tab_id: TabId) {
        self.change_strip(window_id, |tabs| {
            if let Some(pinned) = tabs.get(tab_id).map(|t| t.is_pinned) {
                tabs.set_pinned(tab_id, !pinned);
            }
        });
    }

    /// Back to the tab that was on screen before, and with the same keys back again.
    pub(super) fn select_last_used(&mut self, window_id: WindowId) {
        let before = self.windows.get(&window_id).and_then(|win| {
            let active = win.tabs.active?;
            let hidden = win.tabs.iter().filter(|t| t.id != active && win.tabs.partner(active) != Some(t.id));
            hidden.max_by_key(|t| t.last_active).map(|t| t.id)
        });
        if let Some(id) = before {
            self.select_tab(window_id, id);
        }
    }

    pub(super) fn cycle_tab(&mut self, window_id: WindowId, delta: isize) {
        let next = self.windows.get(&window_id).and_then(|win| {
            let current = win.tabs.position(win.tabs.active?)? as isize;
            let next = (current + delta).rem_euclid(win.tabs.len() as isize) as usize;
            win.tabs.at(next).map(|t| t.id)
        });
        if let Some(id) = next {
            self.select_tab(window_id, id);
        }
    }

    /// Switch to a page that is already open, closing the blank tab this came from.
    pub(super) fn leave_blank_tab(&mut self, window_id: WindowId, to: TabId) {
        let blank = self
            .windows
            .get(&window_id)
            .and_then(|w| w.tabs.active_tab())
            .filter(|t| webview::is_newtab_url(&t.url) && !t.is_locked)
            .map(|t| t.id);
        self.select_tab(window_id, to);
        if let Some(blank) = blank {
            self.change_strip(window_id, |tabs| drop(tabs.remove(blank)));
        }
    }

    pub(super) fn toggle_mute(&mut self, window_id: WindowId, tab_id: TabId) {
        if let Some(tab) = self.tab_mut(tab_id) {
            tab.is_muted = !tab.is_muted;
            if let Some(view) = &tab.view {
                view.web.set_muted(tab.is_muted);
            }
        }
        self.push_tab(window_id, tab_id);
    }

    pub(super) fn sleep_tab(&mut self, window_id: WindowId, tab_id: TabId) {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        if win.tabs.is_shown(tab_id) {
            self.say(window_id, "Switch to another tab first");
            return;
        }
        self.unload_tab(tab_id, true);
    }

    // ---- Groups and split views ----------------------------------------------------

    pub(super) fn create_group(
        &mut self,
        window_id: WindowId,
        tabs: &[TabId],
        name: &str,
        color: &str,
    ) {
        let id = GroupId(self.next_group_id);
        self.next_group_id += 1;
        self.change_strip(window_id, |strip| {
            // Pinned tabs have no group, so grouping one unpins it.
            for tab in tabs {
                if strip.get(*tab).is_some_and(|t| t.is_pinned) {
                    strip.set_pinned(*tab, false);
                }
            }
            strip.create_group(id, tabs, name, color);
        });
    }

    /// Put a tab in a new group, or take it out of the one it is in.
    pub(super) fn toggle_group(&mut self, window_id: WindowId, tab_id: TabId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        if win.tabs.get(tab_id).is_some_and(|t| t.group.is_some()) {
            self.change_strip(window_id, |tabs| tabs.set_group(tab_id, None));
        } else {
            let color = GROUP_COLORS[win.tabs.groups.len() % GROUP_COLORS.len()];
            self.create_group(window_id, &[tab_id], "", color);
        }
    }

    pub(super) fn close_group(&mut self, window_id: WindowId, group: GroupId) {
        let members = self
            .windows
            .get(&window_id)
            .map(|w| w.tabs.members(group))
            .unwrap_or_default();
        self.close_tabs(window_id, members);
    }

    /// Show `tab_id`, or a new tab, to the right of the active one.
    pub(super) fn split_with(&mut self, window_id: WindowId, tab_id: Option<TabId>) {
        let Some(active) = self.active_tab_id(window_id) else {
            return;
        };
        let is_builtin = |app: &Self, id| {
            let win = app.windows.get(&window_id);
            win.and_then(|w| w.tabs.get(id)).is_some_and(TabState::is_builtin)
        };
        let other = match tab_id {
            Some(id) => id,
            None => {
                // The browser draws its own pages once, so only one half can be one.
                if is_builtin(self, active) {
                    self.say(window_id, "Open a website first, then split the view");
                    return;
                }
                let index = self.place_after(window_id, active).map_or(usize::MAX, |p| p.0);
                match self.open_page(window_id, NEWTAB_URL.to_string(), false, index) {
                    Some(id) => id,
                    None => return,
                }
            }
        };
        if is_builtin(self, active) && is_builtin(self, other) {
            self.say(window_id, "One half of a split view has to be a website");
            return;
        }
        self.leave_page_fullscreen(window_id);
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.tabs.split(active, other, 500);
        }
        self.select_tab(window_id, other);
    }

    pub(super) fn toggle_split(&mut self, window_id: WindowId) {
        let split = self
            .windows
            .get(&window_id)
            .is_some_and(|w| w.tabs.shown().len() > 1);
        if split {
            self.unsplit(window_id);
        } else {
            self.split_with(window_id, None);
        }
    }

    pub(super) fn unsplit(&mut self, window_id: WindowId) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            if let Some(active) = win.tabs.active {
                win.tabs.unsplit(active);
            }
        }
        self.refresh(window_id);
    }

    pub(super) fn change_split(&mut self, window_id: WindowId, change: impl FnOnce(&mut TabStrip)) {
        let prefs = self.layout_prefs();
        if let Some(win) = self.windows.get_mut(&window_id) {
            change(&mut win.tabs);
            win.sync_layout(prefs);
        }
        self.push_tabs(window_id);
    }

    pub(super) fn move_tab_to_new_window(
        &mut self,
        window_id: WindowId,
        tab_id: TabId,
        target: &Target,
    ) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        if win.tabs.len() < 2 {
            return;
        }
        let next = next_after(&win.tabs, tab_id);
        let new_id = match self.create_window(target, win.is_private, FirstTab::Detached) {
            Ok(id) => id,
            Err(e) => {
                log_error!("{e}");
                return;
            }
        };
        if self.active_tab_id(window_id) == Some(tab_id) {
            if let Some(next) = next {
                self.select_tab(window_id, next);
            }
        }
        let moved = self
            .windows
            .get_mut(&window_id)
            .and_then(|w| w.tabs.remove(tab_id));
        if let (Some((_, mut tab)), Some(new)) = (moved, self.windows.get_mut(&new_id)) {
            put_away(&mut tab);
            let follows = tab.view.as_ref().is_none_or(|v| v.web.move_to(&new.window));
            if !follows {
                // The page cannot move, so it is loaded again in the new window.
                memory::unload(&mut tab);
            }
            tab.group = None;
            new.tabs.insert(tab, 0);
        }
        self.refresh(window_id);
        self.select_tab(new_id, tab_id);
    }

    // ---- Closing -------------------------------------------------------------------

    pub(super) fn close_tab(&mut self, window_id: WindowId, tab_id: TabId) {
        self.flush_stats();
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        match win.tabs.get(tab_id) {
            None => return,
            Some(tab) if tab.is_locked => {
                self.say(window_id, "This tab is locked. Unlock it to close it.");
                return;
            }
            Some(_) => {}
        }
        if win.tabs.len() == 1 && self.windows.len() == 1 && self.warn_about_downloads(window_id) {
            return;
        }
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        let next = next_after(&win.tabs, tab_id);
        let was_shown = win.tabs.is_shown(tab_id);
        let was_active = win.tabs.active == Some(tab_id);
        if was_active {
            win.page_fullscreen = false;
        }
        if let Some((index, tab)) = win.tabs.remove(tab_id) {
            if let Some(saved) = tab.to_session() {
                win.closed_tabs.insert(0, ClosedTab { tab: saved, index });
                win.closed_tabs.truncate(MAX_CLOSED_TABS);
            }
            self.keep_for_downloads(tab);
        }
        self.withdraw_permissions(tab_id);
        self.forget_closed_sites();

        let Some(next) = next else {
            self.close_window(window_id);
            return;
        };
        if was_active {
            self.apply_fullscreen(window_id);
            self.select_tab(window_id, next);
        } else if was_shown {
            self.refresh(window_id);
        } else {
            self.push_tabs(window_id);
        }
        self.push_tab_history(window_id);
    }

    /// Close several tabs, sparing locked ones.
    fn close_tabs(&mut self, window_id: WindowId, mut doomed: Vec<TabId>) -> usize {
        if let Some(win) = self.windows.get(&window_id) {
            doomed.retain(|id| win.tabs.get(*id).is_some_and(|t| !t.is_locked));
            // End on a tab that stays instead of loading each one on the way.
            let stays = win.tabs.iter().find(|t| !doomed.contains(&t.id)).map(|t| t.id);
            let active = win.tabs.active;
            if let (true, Some(stays)) = (active.is_some_and(|a| doomed.contains(&a)), stays) {
                self.select_tab(window_id, stays);
            }
        }
        let count = doomed.len();
        for id in doomed {
            self.close_tab(window_id, id);
        }
        count
    }

    /// Close the unpinned tabs from `first` on, except `keep`.
    pub(super) fn close_others(&mut self, window_id: WindowId, keep: TabId, first: usize) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let doomed: Vec<TabId> = win
            .tabs
            .iter()
            .skip(first)
            .filter(|t| t.id != keep && !t.is_pinned)
            .map(|t| t.id)
            .collect();
        if win.tabs.active.is_some_and(|id| doomed.contains(&id)) {
            self.select_tab(window_id, keep);
        }
        self.close_tabs(window_id, doomed);
    }

    pub(super) fn close_duplicates(&mut self, window_id: WindowId) {
        let doomed = self
            .windows
            .get(&window_id)
            .map(|w| w.tabs.duplicates())
            .unwrap_or_default();
        let message = match self.close_tabs(window_id, doomed) {
            0 => "No tab is open twice".to_string(),
            1 => "Closed 1 duplicate tab".to_string(),
            n => format!("Closed {n} duplicate tabs"),
        };
        self.say(window_id, message);
    }

    pub(super) fn reopen_closed(&mut self, window_id: WindowId, index: usize) {
        let Some(win) = self.windows.get_mut(&window_id) else {
            return;
        };
        if index >= win.closed_tabs.len() {
            return;
        }
        let closed = win.closed_tabs.remove(index);
        let id = self.add_sleeping_tab(window_id, closed.tab, closed.index);
        self.select_tab(window_id, id);
        self.push_tab_history(window_id);
    }

    pub(super) fn push_tab_history(&self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let closed = win
            .closed_tabs
            .iter()
            .enumerate()
            .map(|(index, c)| ClosedTabInfo {
                index,
                title: c.tab.title.clone(),
                url: c.tab.url.clone(),
                favicon: c.tab.favicon.clone(),
            })
            .collect();
        let sessions = if win.is_private {
            Vec::new()
        } else {
            self.storage.list_saved_sessions().unwrap_or_default()
        };
        win.emit(&UiEvent::TabHistory { closed, sessions });
    }

    // ---- Sessions ------------------------------------------------------------------

    /// Fill a window with a saved one's tabs, replacing a blank new tab page.
    fn restore_into(&mut self, window_id: WindowId, mut saved: SessionWindow) {
        let blank = self
            .windows
            .get(&window_id)
            .and_then(|w| w.tabs.active_tab())
            .filter(|t| webview::is_newtab_url(&t.url))
            .map(|t| t.id);
        // Group numbers start afresh in every run.
        let mut groups = HashMap::new();
        for mut group in std::mem::take(&mut saved.groups) {
            let id = GroupId(self.next_group_id);
            self.next_group_id += 1;
            groups.insert(std::mem::replace(&mut group.id, id), id);
            if let Some(win) = self.windows.get_mut(&window_id) {
                win.tabs.groups.push(group);
            }
        }
        let mut ids = Vec::new();
        for mut tab in saved.tabs {
            tab.group = tab.group.and_then(|g| groups.get(&g).copied());
            ids.push(self.add_sleeping_tab(window_id, tab, usize::MAX));
        }
        if let Some(win) = self.windows.get_mut(&window_id) {
            for split in saved.splits {
                if let (Some(left), Some(right)) = (ids.get(split.left), ids.get(split.right)) {
                    win.tabs.split(*left, *right, split.ratio);
                }
            }
        }
        let Some(&active) = ids.get(saved.active).or(ids.last()) else {
            return;
        };
        self.select_tab(window_id, active);
        if let Some(blank) = blank {
            self.change_strip(window_id, |tabs| drop(tabs.remove(blank)));
        }
    }

    fn restore_all(&mut self, window_id: WindowId, saved: Vec<SessionWindow>, target: &Target) {
        let mut saved = saved.into_iter();
        if let Some(first) = saved.next() {
            self.restore_into(window_id, first);
        }
        for window in saved {
            match self.create_window(target, false, FirstTab::Nothing) {
                Ok(id) => self.restore_into(id, window),
                Err(e) => log_error!("{e}"),
            }
        }
    }

    pub(super) fn restore_previous_session(&mut self, window_id: WindowId, target: &Target) {
        if self.is_private(window_id) {
            return;
        }
        let saved = std::mem::take(&mut self.previous_session);
        self.restore_all(window_id, saved, target);
        self.push_ntp_data(window_id);
    }

    /// The open tabs of all normal windows.
    fn open_session(&self) -> Vec<SessionWindow> {
        self.window_ids()
            .iter()
            .filter_map(|id| self.windows.get(id))
            .filter(|w| !w.is_private)
            .filter_map(|w| w.tabs.to_session())
            .collect()
    }

    /// Remember the open tabs. A run in which nothing was opened keeps the last ones.
    pub(super) fn save_session(&self) {
        self.session_dirty.set(false);
        let windows = self.open_session();
        if !windows.is_empty() {
            if let Err(e) = self.storage.save_session(&windows) {
                log_error!("the session could not be saved: {e}");
            }
        }
    }

    /// Drop everything that could bring visited pages back. `false` if some is left.
    pub(super) fn forget_sessions(&mut self) -> bool {
        self.previous_session.clear();
        for win in self.windows.values_mut() {
            win.closed_tabs.clear();
        }
        let is_gone = self.stored(self.storage.clear_session());
        for id in self.window_ids() {
            self.push_ntp_data(id);
            self.push_tab_history(id);
        }
        is_gone
    }

    /// Save the open tabs under a name.
    pub(super) fn keep_session(&mut self, window_id: WindowId, name: &str) {
        let windows = self.open_session();
        if self.is_private(window_id) || windows.is_empty() {
            self.say(window_id, "There are no websites to save");
            return;
        }
        let mut name: String = name.trim().chars().take(MAX_SESSION_NAME).collect();
        if name.is_empty() {
            let first = windows[0].tabs.first().map(|t| t.title.clone());
            name = first.unwrap_or_default();
        }
        let saved = self.storage.add_saved_session(&name, &windows).is_ok();
        self.say(
            window_id,
            if saved { "Session saved" } else { "The session could not be saved" },
        );
        self.push_tab_history(window_id);
    }

    /// Open a saved session in windows of its own, leaving the current tabs alone.
    pub(super) fn open_saved_session(&mut self, window_id: WindowId, id: i64, target: &Target) {
        if self.is_private(window_id) {
            return;
        }
        let saved = self.storage.get_saved_session(id).unwrap_or_default();
        let is_blank = self.windows.get(&window_id).is_some_and(|w| {
            w.tabs.len() == 1 && w.tabs.iter().all(|t| webview::is_newtab_url(&t.url))
        });
        if saved.is_empty() {
            self.say(window_id, "That session has no tabs");
        } else if is_blank {
            self.restore_all(window_id, saved, target);
        } else if let Ok(new) = self.create_window(target, false, FirstTab::Nothing) {
            self.restore_all(new, saved, target);
        }
    }
}

/// The tab to show once `id` is closed.
fn next_after(tabs: &TabStrip, id: TabId) -> Option<TabId> {
    if tabs.active != Some(id) {
        return tabs.active;
    }
    let index = tabs.position(id)?;
    let opener = tabs.get(id)?.opener.filter(|o| tabs.get(*o).is_some());
    tabs.partner(id)
        .or(opener)
        .or_else(|| tabs.at(index + 1).map(|t| t.id))
        .or_else(|| tabs.at(index.checked_sub(1)?).map(|t| t.id))
}

fn put_away(tab: &mut TabState) {
    let Some(view) = tab.view.as_mut().filter(|v| v.is_shown) else {
        return;
    };
    view.is_shown = false;
    view.web.stop_find();
    let _ = view.web.set_visible(false);
    tab.last_active = Instant::now();
}

fn bring_up(tab: &mut TabState, zoom_percent: u16) {
    let was_suspended = tab.sleep_state == TabSleepState::Suspended;
    tab.sleep_state = TabSleepState::Active;
    tab.note = None;
    tab.has_input = false;
    if let Some(view) = tab.view.as_mut() {
        if was_suspended {
            view.web.resume();
        }
        if !view.is_shown {
            view.save_memory(false);
            view.web.set_zoom(zoom_percent);
            let _ = view.web.set_visible(true);
            view.is_shown = true;
        }
    }
}
