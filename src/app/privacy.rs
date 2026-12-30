//! Site permissions, Shields switches and clearing data.

use super::*;
use crate::passwords::origin_of;

/// A page waiting to hear whether it may use something.
pub struct Ask {
    id: u64,
    tab_id: TabId,
    origin: String,
    kind: String,
}

impl BrowserApp {
    pub(super) fn permission_asked(
        &mut self,
        window_id: WindowId,
        tab_id: TabId,
        id: u64,
        origin: String,
        kind: String,
    ) {
        self.asked.push(Ask {
            id,
            tab_id,
            origin,
            kind,
        });
        self.push_permission_prompt(window_id);
    }

    /// Show the first open request of the active page. Background pages have to wait.
    pub(super) fn push_permission_prompt(&self, window_id: WindowId) {
        let active = self.active_tab_id(window_id);
        let ask = self.asked.iter().find(|a| Some(a.tab_id) == active);
        let event = match ask {
            Some(ask) => UiEvent::AskPermission {
                id: ask.id,
                origin: ask.origin.clone(),
                kind: ask.kind.clone(),
            },
            None => UiEvent::PermissionWithdrawn { id: 0 },
        };
        self.emit_to(window_id, &event);
    }

    pub(super) fn answer_permission(
        &mut self,
        window_id: WindowId,
        id: u64,
        allow: bool,
        remember: bool,
    ) {
        let Some(index) = self.asked.iter().position(|a| a.id == id) else {
            return;
        };
        let ask = self.asked.remove(index);
        webview::answer_permission(id, allow);
        if remember {
            self.set_site_permission(window_id, &ask.origin, &ask.kind, Some(allow));
            // The same question from other tabs of the site is answered as well.
            self.asked.retain(|a| {
                let same = a.origin == ask.origin && a.kind == ask.kind;
                if same {
                    webview::answer_permission(a.id, allow);
                }
                !same
            });
        }
        self.push_permission_prompt(window_id);
    }

    /// The page has gone, so nobody waits for an answer.
    pub(super) fn withdraw_permissions(&mut self, tab_id: TabId) {
        let before = self.asked.len();
        self.asked.retain(|a| {
            if a.tab_id == tab_id {
                webview::answer_permission(a.id, false);
            }
            a.tab_id != tab_id
        });
        if self.asked.len() != before {
            if let Some(window_id) = self.window_of(tab_id) {
                self.push_permission_prompt(window_id);
            }
        }
    }

    pub(super) fn set_site_permission(
        &mut self,
        window_id: WindowId,
        origin: &str,
        kind: &str,
        allowed: Option<bool>,
    ) {
        let private = self.is_private(window_id);
        self.guard.set_permission(origin, kind, allowed, private);
        if !private {
            if let Err(e) = self.storage.set_site_permission(origin, kind, allowed) {
                log_error!("a site permission could not be saved: {e}");
            }
        }
        for id in self.window_ids() {
            self.push_site_permissions(id);
        }
    }

    pub(super) fn push_site_permissions(&self, window_id: WindowId) {
        let entries = self.guard.permissions(self.is_private(window_id));
        self.emit_to(window_id, &UiEvent::SitePermissions { entries });
    }

    /// Take over the answers that versions before 0.5 left with the engine.
    pub(super) fn import_engine_permissions(&self, window_id: WindowId) {
        if let Some(win) = self.windows.get(&window_id) {
            let done = self.then(|app, found: Vec<crate::types::SitePermission>| {
                for p in found {
                    app.guard.set_permission(&p.origin, &p.kind, Some(p.allowed), false);
                    app.stored(app.storage.set_site_permission(&p.origin, &p.kind, Some(p.allowed)));
                }
            });
            win.chrome.take_engine_permissions(done);
        }
    }

    pub(super) fn toggle_site_shields(&mut self, window_id: WindowId, domain: &str, enabled: bool) {
        self.flush_stats();
        self.shields.set_site_shields(domain, enabled);
        self.apply_start_scripts();
        if !self.is_private(window_id) {
            self.stored(self.storage.set_site_shields(domain, enabled));
        }
        let affected = self
            .windows
            .get(&window_id)
            .and_then(|w| w.tabs.active_tab())
            .and_then(|t| shields::extract_domain(&t.url))
            .is_some_and(|d| d.eq_ignore_ascii_case(domain));
        if affected {
            self.reload(window_id, false);
        }
        for id in self.window_ids() {
            self.push_tabs(id);
            self.push_active_shields(id);
        }
    }

    /// Delete what the active site has stored, and start it afresh.
    pub(super) fn clear_site_data(&mut self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(tab) = win.tabs.active_tab() else {
            return;
        };
        if let (Some(view), Some(origin)) = (&tab.view, origin_of(&tab.url)) {
            let done = self.then(move |app, ok: bool| {
                if ok {
                    app.reload(window_id, false);
                }
                app.say(
                    window_id,
                    if ok { "Site data deleted" } else { "The site's data could not be deleted" },
                );
            });
            view.web.clear_site_data(&origin, done);
        }
    }

    /// Delete what is newer than `hours`, or everything.
    pub(super) fn delete_browsing_data(
        &mut self,
        window_id: WindowId,
        history: bool,
        cache: bool,
        cookies: bool,
        hours: Option<u32>,
    ) {
        let since = hours.map(|h| unix_now() - i64::from(h) * 3600);
        let mut is_history_gone = true;
        if history && !self.is_private(window_id) {
            is_history_gone = self.stored(self.storage.clear_history(since));
            is_history_gone &= self.forget_sessions();
            self.history_changed();
        }
        let chosen = [(history, "history"), (cache, "cache"), (cookies, "cookies")];
        let names: Vec<_> = chosen.iter().filter(|(on, _)| *on).map(|(_, n)| *n).collect();
        if names.is_empty() {
            self.say(window_id, "Nothing selected to delete");
            return;
        }
        let when = match hours {
            None => String::new(),
            Some(1) => " from the last hour".to_string(),
            Some(h) if h <= 48 => format!(" from the last {h} hours"),
            Some(h) => format!(" from the last {} days", h / 24),
        };
        let cleared = format!("Deleted {}{when}", names.join(", "));
        let done = self.then(move |app, result: Result<(), String>| {
            let message = match result {
                Ok(()) if is_history_gone => cleared,
                Ok(()) => "The history could not be deleted".to_string(),
                Err(e) => format!("Not everything could be deleted ({e})"),
            };
            app.emit_to(window_id, &UiEvent::BrowsingDataCleared { message });
        });
        if let Some(win) = self.windows.get(&window_id) {
            win.chrome.clear_browsing_data(history, cache, cookies, since, done);
        }
    }
}
