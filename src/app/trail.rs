//! What a tab keeps when its page is unloaded: the pages before and after it, how far
//! it was scrolled, and whether something was typed that must not be lost.
//!
//! The engine forgets a page's history together with the page. So the addresses are
//! kept here, and Back and Forward use them where the engine has nothing to go to.

use super::strip::TabState;
use super::*;
use crate::types::TabSleepState;
use crate::webview::EngineHistory;

/// Longer histories lose their oldest pages.
const LONGEST: usize = 50;

/// The pages before and after those the engine knows about.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Trail {
    past: Vec<String>,
    future: Vec<String>,
}

/// Taken from a page before it is paused or unloaded.
#[derive(Debug, Clone)]
pub struct Note {
    history: EngineHistory,
    scroll: (f64, f64),
    /// Something was typed and not sent yet.
    pub has_input: bool,
}

impl Trail {
    /// The whole history as one list, and which page of it is shown.
    fn merged(&self, engine: &EngineHistory) -> (Vec<String>, usize) {
        let mut all = self.past.clone();
        let current = all.len() + engine.current;
        all.extend(engine.urls.iter().cloned());
        // Following a link leaves the pages that were ahead behind.
        if engine.urls.len() == 1 {
            all.extend(self.future.iter().cloned());
        }
        (all, current)
    }

    fn around(mut all: Vec<String>, current: usize) -> Self {
        let mut future = all.split_off((current + 1).min(all.len()));
        all.pop();
        future.truncate(LONGEST);
        let too_many = all.len().saturating_sub(LONGEST);
        all.drain(..too_many);
        Self { past: all, future }
    }

    /// Go on to a page the engine will not know, from the one that `engine` shows.
    fn go_on(&mut self, engine: &EngineHistory) {
        if engine.current < engine.urls.len() {
            let (mut all, current) = self.merged(engine);
            all.truncate(current + 1);
            all.drain(..all.len().saturating_sub(LONGEST));
            *self = Self { past: all, future: Vec::new() };
        }
    }

    fn absorb(&mut self, engine: &EngineHistory) {
        if engine.current < engine.urls.len() {
            let (all, current) = self.merged(engine);
            *self = Self::around(all, current);
        }
    }
}

impl TabState {
    /// Show what Back and Forward can do, given what the engine can.
    pub fn set_history(&mut self, back: bool, forward: bool) {
        self.can_go_back = back || !self.trail.past.is_empty();
        self.can_go_forward = forward || (!back && !self.trail.future.is_empty());
    }

    /// What the engine would say about a page that the browser draws itself.
    fn own_history(&self) -> EngineHistory {
        EngineHistory { urls: vec![self.url.clone()], current: 0 }
    }

    /// Keep what `note` says and give the page's memory back.
    fn unload_with(&mut self, note: &Note) {
        self.trail.absorb(&note.history);
        self.scroll_to = (note.scroll != (0.0, 0.0)).then(|| (self.url.clone(), note.scroll));
        memory::unload(self);
        self.set_history(false, false);
    }

    /// Scroll a page that was loaded again to where it was, as soon as it is there.
    pub fn restore_scroll(&mut self) {
        let Some((url, (x, y))) = self.scroll_to.take_if(|_| self.view.is_some()) else {
            return;
        };
        if let Some(view) = self.view.as_ref().filter(|_| url == self.url) {
            let script = include_str!("scroll_back.js");
            let _ = view.web.evaluate_script(&format!("({})({x},{y})", script.trim()));
        }
    }
}

impl BrowserApp {
    /// Ask the page of a tab out of sight what to keep, then go on with `job`. A page
    /// that does not answer stays as it is.
    fn take_note(
        &mut self,
        tab_id: TabId,
        job: impl FnOnce(&mut Self, WindowId, &Note) + Send + 'static,
    ) {
        let Some(tab) = self.tab_mut(tab_id).filter(|t| t.view.is_some() && !t.is_asked) else {
            return;
        };
        if let Some(note) = tab.note.clone() {
            if let Some(window_id) = self.window_of(tab_id) {
                job(self, window_id, &note);
            }
            return;
        }
        let url = tab.url.clone();
        tab.is_asked = true;
        let finish = self.then(move |app, (history, state): (EngineHistory, String)| {
            let Some(window_id) = app.window_of(tab_id) else {
                return;
            };
            let is_shown = app.windows.get(&window_id).is_some_and(|w| w.tabs.is_shown(tab_id));
            let Some(tab) = app.tab_mut(tab_id) else {
                return;
            };
            tab.is_asked = false;
            let Ok((x, y, has_input)) = serde_json::from_str(&state) else {
                return;
            };
            if is_shown || tab.url != url || tab.view.is_none() {
                return;
            }
            tab.has_input = has_input;
            let note = Note {
                history,
                scroll: (x, y),
                has_input,
            };
            job(app, window_id, &note);
        });
        if let Some(view) = self.tab_mut(tab_id).and_then(|t| t.view.as_ref()) {
            view.web.describe_page(include_str!("page_state.js").trim(), finish);
        }
    }

    pub(super) fn pause_tab(&mut self, tab_id: TabId) {
        self.take_note(tab_id, move |app, window_id, note| {
            if let Some(tab) = app.tab_mut(tab_id) {
                if let Some(view) = &tab.view {
                    view.web.suspend();
                }
                tab.note = Some(note.clone());
                tab.sleep_state = TabSleepState::Suspended;
            }
            app.push_tab(window_id, tab_id);
        });
    }

    /// Unload a tab, unless that would lose something typed. `is_asked_for` means the
    /// user wants it and should hear why it stays.
    pub(super) fn unload_tab(&mut self, tab_id: TabId, is_asked_for: bool) {
        self.take_note(tab_id, move |app, window_id, note| {
            if note.has_input {
                if is_asked_for {
                    app.say(window_id, "A tab stays awake because you typed something in it");
                }
                return;
            }
            if let Some(tab) = app.tab_mut(tab_id) {
                tab.unload_with(note);
            }
            app.push_tab(window_id, tab_id);
        });
    }

    /// The active page of a tab is about to be replaced by `next`. The engine remembers
    /// websites, but not the browser's own pages, nor anything across them.
    pub(super) fn remember_step(&mut self, tab_id: TabId, next: &str) {
        let Some(tab) = self.tab_mut(tab_id).filter(|t| t.url != next) else {
            return;
        };
        let is_ours = webview::is_builtin_page(next);
        if tab.view.is_some() && !is_ours || webview::is_warning(&tab.url) {
            return;
        }
        let before = tab.trail.clone();
        let page = tab.own_history();
        tab.trail.go_on(&page);
        let expected = tab.trail.clone();
        let Some(view) = tab.view.take() else {
            return;
        };
        // What came before that page has to be asked for, so it stays a moment longer.
        let _ = view.web.set_visible(false);
        let finish = self.then(move |app, history: EngineHistory| {
            let Some(tab) = app.tab_mut(tab_id) else {
                return;
            };
            tab.leaving = None;
            if tab.trail == expected {
                tab.trail = before;
                tab.trail.go_on(&history);
            }
        });
        view.web.history(finish);
        if let Some(tab) = self.tab_mut(tab_id) {
            tab.leaving = Some(view);
        }
    }

    pub(super) fn go_through_history(&mut self, window_id: WindowId, back: bool) {
        let Some(tab) = self.windows.get(&window_id).and_then(|w| w.tabs.active_tab()) else {
            return;
        };
        let Some(web) = tab.view.as_ref().map(|v| &v.web) else {
            if if back { tab.can_go_back } else { tab.can_go_forward } {
                let (tab_id, page) = (tab.id, tab.own_history());
                self.step_along_trail(tab_id, &page, back);
            }
            return;
        };
        if if back { web.can_go_back() } else { web.can_go_forward() } {
            let _ = if back { web.go_back() } else { web.go_forward() };
        } else if if back { tab.can_go_back } else { tab.can_go_forward } {
            let tab_id = tab.id;
            web.history(self.then(move |app, history: EngineHistory| {
                app.step_along_trail(tab_id, &history, back);
            }));
        }
    }

    fn step_along_trail(&mut self, tab_id: TabId, history: &EngineHistory, back: bool) {
        let Some(window_id) = self.window_of(tab_id) else {
            return;
        };
        let Some(tab) = self.tab_mut(tab_id).filter(|_| history.current < history.urls.len()) else {
            return;
        };
        let (all, current) = tab.trail.merged(history);
        let next = if back { current.checked_sub(1) } else { Some(current + 1) };
        let Some((next, url)) = next.and_then(|n| Some((n, all.get(n)?.clone()))) else {
            return;
        };
        // A new view, as this one would count the step as one more page.
        tab.view = None;
        self.go_to(window_id, tab_id, url);
        if let Some(tab) = self.tab_mut(tab_id) {
            tab.trail = Trail::around(all, next);
            tab.set_history(false, false);
        }
        self.push_tab(window_id, tab_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_string).collect()
    }

    fn engine(urls: &str, current: usize) -> EngineHistory {
        EngineHistory {
            urls: list(urls),
            current,
        }
    }

    fn trail(past: &str, future: &str) -> Trail {
        Trail {
            past: list(past),
            future: list(future),
        }
    }

    #[test]
    fn history_survives_being_unloaded_again_and_again() {
        let mut t = Trail::default();
        t.absorb(&engine("a b c", 1));
        assert_eq!(t, trail("a", "c"));
        // Loaded again as b, nothing opened since.
        t.absorb(&engine("b", 0));
        assert_eq!(t, trail("a", "c"));
        // A link was followed, so c is no longer ahead.
        t.absorb(&engine("b d", 1));
        assert_eq!(t, trail("a b", ""));
        // An answer that makes no sense changes nothing.
        t.absorb(&engine("", 0));
        assert_eq!(t, trail("a b", ""));
    }

    #[test]
    fn own_pages_take_their_place_among_websites() {
        // From the new tab page to a, on to b, back to a and then to the settings.
        let mut t = Trail::default();
        t.go_on(&engine("newtab", 0));
        assert_eq!(t, trail("newtab", ""));
        t.go_on(&engine("a b", 0));
        assert_eq!(t, trail("newtab a", ""));
        // One step back, which leaves the settings ahead.
        let (all, current) = t.merged(&engine("settings", 0));
        assert_eq!((all[current].as_str(), current), ("settings", 2));
        assert_eq!(Trail::around(all, 1), trail("newtab", "settings"));
    }

    #[test]
    fn very_long_histories_are_cut() {
        let all: Vec<String> = (0..200).map(|n| n.to_string()).collect();
        let t = Trail::around(all, 120);
        assert_eq!((t.past.len(), t.past.last().unwrap().as_str()), (LONGEST, "119"));
        assert_eq!((t.future.len(), t.future[0].as_str()), (LONGEST, "121"));
    }
}
