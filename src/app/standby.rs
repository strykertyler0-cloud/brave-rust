//! "Keep ready": the last window stays behind when it is closed, empty, out of sight and
//! asleep. Opening the browser again shows that one instead of starting everything anew.

use super::gaming::Pace;
use super::*;

impl BrowserApp {
    /// Windows has started us: get a window ready that nobody has asked for yet.
    pub(super) fn wait_unseen(&mut self, target: &Target) -> Result<(), String> {
        let window_id = self.create_window(target, false, FirstTab::Unseen)?;
        if let Some(win) = self.windows.remove(&window_id) {
            self.rest(window_id, win);
        }
        Ok(())
    }

    /// The last window has closed. `true` if it stays behind.
    pub(super) fn stand_by(&mut self, window_id: WindowId, win: BrowserWindow) -> bool {
        // A new version that is in place should be the one that opens next.
        let is_outdated = self.updates.is_ready();
        if !self.settings.keep_ready || self.is_exiting || win.is_private || is_outdated {
            return false;
        }
        // What the UI held goes with the page that held it.
        win.ui_page.replace(UiPage::Loading(Vec::new()));
        win.chrome.reload_chrome();
        self.rest(window_id, win);
        true
    }

    fn rest(&mut self, window_id: WindowId, mut win: BrowserWindow) {
        win.window.set_visible(false);
        win.window.set_fullscreen(None);
        win.tabs = TabStrip::default();
        // Nothing in the bar has to keep moving.
        win.bar.take(&UiEvent::TabsUpdated {
            tabs: Vec::new(),
            groups: Vec::new(),
            splits: Vec::new(),
            active_tab_id: None,
            is_current_bookmarked: false,
        });
        win.bar.set_open(&[]);
        win.popup = None;
        win.side_panel = SidePanelKind::None;
        win.overlays.clear();
        win.closed_tabs.clear();
        win.is_fullscreen = false;
        win.page_fullscreen = false;
        win.is_closing = false;
        self.logins = logins::LoginState::default();
        self.previous_session = self.storage.get_session().unwrap_or_default();
        self.fingerprint_salt = RandomState::new().build_hasher().finish();
        self.standby = Some((window_id, win));
    }

    /// The window that waits has loaded its page: let it rest.
    pub(super) fn standby_ready(&mut self) {
        if let Some((_, win)) = &self.standby {
            // All that a new version has to show has worked.
            crate::setup::trial::passed();
            win.ui_page.replace(UiPage::Ready);
            win.chrome.suspend();
            self.set_pace(Pace::Hidden);
        }
    }

    /// Bring the waiting window back, if there is one, with `first` or a new tab page.
    pub(super) fn wake_standby(&mut self, first: Option<String>) -> Option<WindowId> {
        let (window_id, win) = self.standby.take()?;
        self.set_pace(Pace::Full);
        win.chrome.resume();
        self.windows.insert(window_id, win);
        self.open_tab(window_id, first, true);
        let win = self.windows.get(&window_id)?;
        for event in self.full_state(win, window_id) {
            win.emit(&event);
        }
        if !self.keeps_lists && self.settings.start_maximized {
            // It was made at sign-in and has never been seen.
            win.window.set_maximized(true);
        }
        win.window.set_visible(true);
        webview::bring_window_to_foreground(&win.window);
        self.schedule_tick();
        if !self.keeps_lists {
            self.settle_in(window_id);
        }
        Some(window_id)
    }
}
