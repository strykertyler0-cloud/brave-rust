//! "Keep ready": the last window stays behind when it is closed, empty, out of sight and
//! asleep. Opening the browser again shows that one instead of starting everything anew.

use super::*;

impl BrowserApp {
    /// The last window has closed. `true` if it stays behind.
    pub(super) fn stand_by(&mut self, window_id: WindowId, mut win: BrowserWindow) -> bool {
        // A new version that is in place should be the one that opens next.
        let is_outdated = self.updates.is_ready();
        if !self.settings.keep_ready || self.is_exiting || win.is_private || is_outdated {
            return false;
        }
        win.window.set_visible(false);
        win.window.set_fullscreen(None);
        win.tabs = TabStrip::default();
        win.popup = None;
        win.side_panel = SidePanelKind::None;
        win.overlays.clear();
        win.closed_tabs.clear();
        win.is_fullscreen = false;
        win.page_fullscreen = false;
        win.is_closing = false;
        // What the UI held goes with the page that held it.
        win.ui_page.replace(UiPage::Loading(Vec::new()));
        win.chrome.reload_chrome();
        self.logins = logins::LoginState::default();
        self.previous_session = self.storage.get_session().unwrap_or_default();
        self.fingerprint_salt = RandomState::new().build_hasher().finish();
        self.standby = Some((window_id, win));
        true
    }

    /// The window that waits has loaded its page: let it rest.
    pub(super) fn standby_ready(&mut self) {
        if let Some((_, win)) = &self.standby {
            win.ui_page.replace(UiPage::Ready);
            win.chrome.suspend();
            webview::set_process_eco_qos(true);
            webview::trim_process_tree_memory();
            self.eco_mode = true;
        }
    }

    /// Bring the waiting window back, if there is one, with `first` or a new tab page.
    pub(super) fn wake_standby(&mut self, first: Option<String>) -> Option<WindowId> {
        let (window_id, win) = self.standby.take()?;
        if std::mem::take(&mut self.eco_mode) {
            webview::set_process_eco_qos(false);
        }
        win.chrome.resume();
        self.windows.insert(window_id, win);
        self.open_tab(window_id, first, true);
        let win = self.windows.get(&window_id)?;
        for event in self.full_state(win, window_id) {
            win.emit(&event);
        }
        win.window.set_visible(true);
        webview::bring_window_to_foreground(&win.window);
        self.push_profiles();
        self.schedule_tick();
        Some(window_id)
    }
}
