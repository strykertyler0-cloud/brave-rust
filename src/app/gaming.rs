//! Stepping aside: how hard the browser works while it is not in front, and what else
//! it gives up while a game runs.

use super::*;
use crate::fetch;
use crate::memory_saver::SleepAction;
use crate::types::TabSleepState;
use crate::webview::Game;

/// Programs come and go in front while a game starts.
const SETTLE: Duration = Duration::from_millis(1200);
/// Reading here with the game behind does not end it, for a while.
const GAME_STAYS: Duration = Duration::from_secs(10 * 60);
const QUIET_AFTER: Duration = Duration::from_secs(10);
/// A tab that was used this recently is paused but keeps its page.
const KEPT_WARM: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pace {
    #[default]
    Full,
    /// Another program is in front: work on slow, efficient cores.
    Quiet,
    /// Out of sight: also hand memory back.
    Hidden,
}

#[derive(Default)]
pub struct Gaming {
    pub is_on: bool,
    /// The user switched it on, whatever is running.
    is_asked: bool,
    game: Option<Game>,
    /// When the game, or some program other than this one, was last seen in front.
    game_seen: Option<Instant>,
    away_since: Option<Instant>,
    is_checking: bool,
    freed_mb: Option<f32>,
}

impl BrowserApp {
    pub(super) fn watch_foreground(&self) {
        let proxy = self.proxy.clone();
        webview::watch_foreground(move || {
            let _ = proxy.send_event(AppEvent::Run(Box::new(Self::foreground_changed)));
        });
    }

    fn foreground_changed(&mut self) {
        self.gaming.away_since.get_or_insert_with(Instant::now);
        self.look_soon();
    }

    /// The user is back here: maybe the game has ended.
    pub(super) fn came_to_front(&mut self) {
        if self.gaming.game.is_some() {
            self.look_soon();
        }
    }

    fn look_soon(&mut self) {
        if !std::mem::replace(&mut self.gaming.is_checking, true) {
            self.after(SETTLE, |app| {
                app.gaming.is_checking = false;
                app.check_for_game();
            });
        }
    }

    /// See whether a game runs, then settle on how hard to work.
    pub(super) fn check_for_game(&mut self) {
        let now = Instant::now();
        let found = self.settings.gaming_auto.then(webview::game_in_front).flatten();
        let gaming = &mut self.gaming;
        if found.is_some() {
            gaming.game = found;
            gaming.game_seen = Some(now);
        } else {
            let is_recent = gaming.game_seen.is_some_and(|at| now - at < GAME_STAYS);
            let stays = self.settings.gaming_auto && is_recent;
            gaming.game = gaming.game.take().filter(|g| stays && g.is_open());
        }
        self.update_gaming();
        self.update_power_state();
    }

    pub(super) fn set_gaming(&mut self, on: bool) {
        self.gaming.is_asked = on;
        if !on {
            // Switched off by hand, it stays off until the next game.
            self.gaming.game = None;
        }
        self.update_gaming();
        self.update_power_state();
    }

    fn update_gaming(&mut self) {
        let on = self.gaming.is_asked || self.gaming.game.is_some();
        if on == self.gaming.is_on {
            return;
        }
        self.gaming.is_on = on;
        self.gaming.freed_mb = None;
        self.apply_speed_limit();
        if on {
            log_info!("gaming mode on");
            let before = webview::sample_process_tree_memory().1;
            self.pause_background_tabs();
            // Pages need a moment to put their things away.
            self.after(Duration::from_secs(3), move |app| {
                if app.gaming.is_on {
                    webview::trim_process_tree_memory();
                    app.after(Duration::from_secs(2), move |app| {
                        let after = webview::sample_process_tree_memory().1;
                        app.gaming.freed_mb = Some((before - after).max(0.0));
                        app.push_gaming();
                        app.push_memory();
                    });
                }
            });
        } else {
            log_info!("gaming mode off");
        }
        self.push_gaming();
    }

    fn pause_background_tabs(&mut self) {
        let now = Instant::now();
        let tabs = self.tab_activities();
        let actions: Vec<SleepAction> = MemorySaver::unload_all(&tabs)
            .into_iter()
            .filter_map(|action| {
                let SleepAction::Unload(id) = action else { return None };
                let tab = tabs.iter().find(|t| t.id == id)?;
                let is_warm = tab.has_input || now - tab.last_active < KEPT_WARM;
                match is_warm {
                    true if tab.state == TabSleepState::Active => Some(SleepAction::Suspend(id)),
                    true => None,
                    false => Some(action),
                }
            })
            .collect();
        self.put_to_sleep(&actions, false);
    }

    pub(super) fn apply_speed_limit(&self) {
        let set = &self.settings.downloads;
        let usual = set.download_limit_kb;
        let limit = match self.gaming.is_on {
            true if set.game_limit_kb > 0 && usual > 0 => usual.min(set.game_limit_kb),
            true if set.game_limit_kb > 0 => set.game_limit_kb,
            _ => usual,
        };
        fetch::set_speed_limit(u64::from(limit) * 1024);
    }

    /// Work as hard as the moment allows. Nothing is slowed that somebody watches,
    /// hears or waits for, unless a game needs the processor more.
    pub(super) fn update_power_state(&mut self) {
        if self.windows.is_empty() {
            return;
        }
        let is_in_front = webview::is_in_front();
        if is_in_front {
            self.gaming.away_since = None;
        } else {
            self.gaming.away_since.get_or_insert_with(Instant::now);
        }
        let is_hidden = self
            .windows
            .values()
            .all(|w| w.window.is_minimized() || w.window.inner_size().width == 0);
        let is_busy = self.downloads.any_running()
            || self.windows.values().any(|w| w.tabs.iter().any(|t| t.is_audible));
        let is_away = self.gaming.away_since.is_some_and(|at| at.elapsed() >= QUIET_AFTER);
        let pace = if is_hidden && !is_busy {
            Pace::Hidden
        } else if !is_in_front && (self.gaming.is_on || (is_away && !is_busy && self.settings.quiet_in_background)) {
            Pace::Quiet
        } else {
            Pace::Full
        };
        self.set_pace(pace);
    }

    pub(super) fn set_pace(&mut self, pace: Pace) {
        let old = std::mem::replace(&mut self.pace, pace);
        if pace == old {
            return;
        }
        let is_slow = pace != Pace::Full;
        if is_slow != (old != Pace::Full) {
            self.apply_pace();
        }
        if pace == Pace::Hidden {
            webview::trim_process_tree_memory();
        }
    }

    /// Again now and then, because the engine starts new processes as it needs them.
    pub(super) fn apply_pace(&self) {
        let is_slow = self.pace != Pace::Full;
        webview::set_process_eco_qos(is_slow);
        webview::set_memory_priority_low(is_slow);
    }

    pub(super) fn push_gaming(&self) {
        self.emit_to_all(&UiEvent::Gaming {
            is_on: self.gaming.is_on,
            is_asked: self.gaming.is_asked,
            game: self.gaming.game.as_ref().map(|g| g.name.clone()),
            freed_mb: self.gaming.freed_mb,
        });
    }
}
