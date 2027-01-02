//! Going on after a part of the engine crashed.

use super::*;

/// An engine that ends sooner than this would most likely do so again.
const STABLE_AFTER: Duration = Duration::from_secs(20);
/// The UI may crash this often in a minute before it counts as broken.
const MAX_UI_CRASHES: usize = 3;

impl BrowserApp {
    /// Notice when the engine lets go of the UI of this window.
    pub(super) fn watch_ui(&self, window_id: WindowId, chrome: &ChildWebView) {
        let proxy = self.proxy.clone();
        chrome.on_crash(move |crash| {
            let _ = proxy.send_event(AppEvent::Run(Box::new(move |app: &mut Self| match crash {
                Crash::Page => app.ui_crashed(window_id),
                Crash::Engine => app.engine_ended(),
            })));
        });
    }

    fn ui_crashed(&mut self, window_id: WindowId) {
        log_error!("the browser UI crashed");
        let now = Instant::now();
        self.ui_crashes.retain(|at| now.duration_since(*at) < Duration::from_secs(60));
        self.ui_crashes.push(now);
        if self.ui_crashes.len() > MAX_UI_CRASHES {
            self.engine_ended();
            return;
        }
        let prefs = self.layout_prefs();
        let waiting = self.standby.as_mut().filter(|(id, _)| *id == window_id).map(|(_, win)| win);
        let Some(win) = self.windows.get_mut(&window_id).or(waiting) else {
            return;
        };
        // The menus and dialogs that were open went with it.
        win.popup = None;
        win.overlays.clear();
        win.sync_overlays(prefs);
        win.bar.set_open(&[]);
        win.ui_page.replace(UiPage::Loading(Vec::new()));
        win.chrome.reload_chrome();
    }

    /// Nothing can be shown any more. A new start brings the tabs back.
    fn engine_ended(&mut self) {
        if self.is_done || self.is_exiting {
            return;
        }
        log_error!("the engine ended");
        if self.windows.is_empty() {
            self.is_done = true;
        } else if self.started_at.elapsed() < STABLE_AFTER {
            self.save_session();
            self.is_done = true;
            setup::report_failed_start("WebView2, the part that shows websites, stopped working.");
        } else if let Some(window_id) = self.window_ids().first().copied() {
            self.restart(window_id);
        }
    }

    /// A page that nobody looks at loads again when somebody does. For the others the
    /// engine shows what happened, with a button to try again.
    pub(super) fn page_crashed(&mut self, window_id: WindowId, tab_id: TabId) {
        if let Some(tab) = self.tab_mut(tab_id) {
            if tab.view.as_ref().is_some_and(|v| !v.is_shown) {
                memory::unload(tab);
                self.push_tab(window_id, tab_id);
            }
        }
    }
}
