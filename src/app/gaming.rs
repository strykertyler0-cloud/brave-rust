//! Stepping aside: how hard the browser works while it is not in front, and what else
//! it gives up while a game runs.

use super::*;
use crate::fetch;
use crate::memory_saver::SleepAction;
use crate::settings::{GameRule, StepAside};
use crate::types::TabSleepState;
use crate::webview::Game;

/// Programs come and go in front while a game starts, and some take a while to fill the
/// screen. Without a game, it is looked for again after each of these.
const LOOKS: [Duration; 4] = [
    Duration::from_millis(1200),
    Duration::from_secs(4),
    Duration::from_secs(12),
    Duration::from_secs(30),
];
/// Changing how it is shown can cost a game its window for a moment.
const WINDOW_RETURNS: Duration = Duration::from_secs(20);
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
    /// How far the browser steps aside now.
    how: StepAside,
    /// Tabs that only sleep because of the game.
    paused: Vec<TabId>,
    /// The user switched it on, whatever is running.
    is_asked: bool,
    watch: Watch,
    away_since: Option<Instant>,
    /// Counts the changes in front, so that only the last one is followed up.
    change: u64,
    freed_mb: Option<f32>,
}

/// Which game is being played.
#[derive(Default)]
struct Watch {
    game: Option<Game>,
    /// When it was last seen in front.
    seen: Option<Instant>,
    /// The user ended gaming mode while this one ran.
    declined: Option<Game>,
}

/// What is left of a game that is not in front.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Left {
    Window,
    /// It runs, but has no window.
    Program,
    Nothing,
}

fn what_is_left(game: &Game) -> Left {
    if game.has_window() {
        Left::Window
    } else if game.is_running() {
        Left::Program
    } else {
        Left::Nothing
    }
}

impl Watch {
    fn look(&mut self, found: Option<Game>, now: Instant, left: impl Fn(&Game) -> Left) {
        self.declined = self.declined.take().filter(|g| left(g) != Left::Nothing);
        if let Some(found) = found {
            if self.declined.as_ref().is_some_and(|d| d.is_same(&found)) {
                self.game = None;
            } else {
                self.game = Some(found);
                self.seen = Some(now);
            }
            return;
        }
        let away = self.seen.map_or(GAME_STAYS, |at| now.saturating_duration_since(at));
        self.game = self.game.take().filter(|g| match left(g) {
            Left::Window => away < GAME_STAYS,
            Left::Program => away < WINDOW_RETURNS,
            Left::Nothing => false,
        });
    }

    /// The user said that this is no game.
    fn forget(&mut self, is_none: impl Fn(&str) -> bool) {
        self.game = self.game.take().filter(|g| !is_none(&g.program));
    }

    fn decline(&mut self) {
        if let Some(game) = self.game.take() {
            self.declined = Some(game);
        }
    }
}

impl Gaming {
    /// Whether tabs in the background have to give way.
    pub fn needs_room(&self) -> bool {
        self.how >= StepAside::Usual
    }

    fn program(&self) -> Option<&str> {
        self.watch.game.as_ref().map(|g| g.program.as_str())
    }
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
        if self.gaming.watch.game.is_some() {
            self.look_soon();
        }
    }

    fn look_soon(&mut self) {
        self.gaming.change += 1;
        self.look_after(self.gaming.change, 0);
    }

    fn look_after(&mut self, change: u64, look: usize) {
        let Some(delay) = LOOKS.get(look) else {
            return;
        };
        self.after(*delay, move |app| {
            if app.gaming.change != change {
                return;
            }
            app.check_for_game();
            if app.settings.gaming_auto && app.gaming.watch.game.is_none() && !webview::is_in_front() {
                app.look_after(change, look + 1);
            }
        });
    }

    /// See whether a game runs, then settle on how hard to work.
    pub(super) fn check_for_game(&mut self) {
        if self.settings.gaming_auto {
            let settings = &self.settings;
            let is_none = |program: &str| settings.step_aside(Some(program)) == StepAside::Off;
            let found = webview::game_in_front(|program| {
                let rule = settings.game_rule(program)?;
                match rule.mode.as_str() {
                    "off" => Some(false),
                    _ => rule.is_added.then_some(true),
                }
            });
            self.gaming.watch.look(found, Instant::now(), what_is_left);
            self.gaming.watch.forget(is_none);
            self.remember_game();
        } else {
            self.gaming.watch = Watch::default();
        }
        self.update_gaming();
        self.update_power_state();
    }

    /// Keep the games that ran, the last one first, so that each can have its own rule.
    fn remember_game(&mut self) {
        let Some(game) = &self.gaming.watch.game else {
            return;
        };
        let games = &mut self.settings.games;
        match games.iter().position(|g| g.program == game.program) {
            Some(0) => return,
            Some(at) => games[..=at].rotate_right(1),
            None => games.insert(0, GameRule {
                program: game.program.clone(),
                name: game.name.clone(),
                ..GameRule::default()
            }),
        }
        self.settings.sanitize();
        if let Err(e) = self.storage.save_settings(&self.settings) {
            log_error!("the game could not be remembered: {e}");
        }
        self.emit_to_all(&self.settings_event());
    }

    pub(super) fn set_gaming(&mut self, on: bool) {
        self.gaming.is_asked = on;
        if !on {
            // Switched off by hand, it stays off until the next game.
            self.gaming.watch.decline();
        }
        self.update_gaming();
        self.update_power_state();
    }

    /// Step aside as far as the settings say for what runs now, or stop doing so.
    pub(super) fn update_gaming(&mut self) {
        let on = self.gaming.is_asked || self.gaming.watch.game.is_some();
        let how = if on { self.settings.step_aside(self.gaming.program()) } else { StepAside::Off };
        let old = std::mem::replace(&mut self.gaming.how, how);
        self.gaming.is_on = on;
        self.apply_speed_limit();
        if how == old {
            return;
        }
        self.gaming.freed_mb = None;
        if self.gaming.needs_room() && how > old {
            log_info!("gaming mode on");
            let before = webview::sample_process_tree_memory().1;
            self.pause_background_tabs();
            // Pages need a moment to put their things away.
            self.after(Duration::from_secs(3), move |app| {
                if app.gaming.needs_room() {
                    webview::trim_process_tree_memory();
                    app.after(Duration::from_secs(2), move |app| {
                        let after = webview::sample_process_tree_memory().1;
                        app.gaming.freed_mb = Some((before - after).max(0.0));
                        app.push_gaming();
                        app.push_memory();
                    });
                }
            });
        } else if !self.gaming.needs_room() {
            log_info!("gaming mode off or light");
            self.wake_paused_tabs();
        }
        self.push_gaming();
    }

    /// Tabs that were at work when the game began go on where they were.
    fn wake_paused_tabs(&mut self) {
        for id in std::mem::take(&mut self.gaming.paused) {
            let Some(tab) = self.tab_mut(id).filter(|t| t.sleep_state == TabSleepState::Suspended) else {
                continue;
            };
            let Some(view) = &tab.view else { continue };
            view.web.wake();
            tab.sleep_state = TabSleepState::Active;
            tab.note = None;
            // Otherwise it would sleep again at once.
            tab.last_active = Instant::now();
            let of_window = self.windows.iter().find(|(_, w)| w.tabs.get(id).is_some()).map(|(id, _)| *id);
            if let Some(window_id) = of_window {
                self.push_tab(window_id, id);
            }
        }
    }

    fn pause_background_tabs(&mut self) {
        let now = Instant::now();
        let is_strong = self.gaming.how == StepAside::Strong;
        let tabs = self.tab_activities();
        let actions: Vec<SleepAction> = MemorySaver::unload_all(&tabs)
            .into_iter()
            .filter_map(|action| {
                let SleepAction::Unload(id) = action else { return None };
                let tab = tabs.iter().find(|t| t.id == id)?;
                let is_warm = tab.has_input || (!is_strong && now - tab.last_active < KEPT_WARM);
                match is_warm {
                    true if tab.state == TabSleepState::Active => Some(SleepAction::Suspend(id)),
                    true => None,
                    false => Some(action),
                }
            })
            .collect();
        self.gaming.paused.extend(actions.iter().filter_map(|action| match action {
            SleepAction::Suspend(id) => Some(*id),
            SleepAction::Unload(_) => None,
        }));
        self.put_to_sleep(&actions, false);
    }

    pub(super) fn apply_speed_limit(&self) {
        let set = &self.settings.downloads;
        let usual = set.download_limit_kb;
        let playing = self.settings.game_limit(self.gaming.program());
        let limit = match self.gaming.is_on {
            true if playing > 0 && usual > 0 => usual.min(playing),
            true if playing > 0 => playing,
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
            || self.windows.values().any(|w| w.tabs.iter().any(|t| t.is_audible || t.is_in_call));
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

    pub(super) fn list_programs(&self, window_id: WindowId) {
        let mut programs = webview::open_programs();
        programs.retain(|p| self.settings.game_rule(&p.program).is_none());
        self.emit_to(window_id, &UiEvent::Programs { programs });
    }

    pub(super) fn push_gaming(&self) {
        self.emit_to_all(&UiEvent::Gaming {
            is_on: self.gaming.is_on,
            is_asked: self.gaming.is_asked,
            game: self.gaming.watch.game.as_ref().map(|g| g.name.clone()),
            program: self.gaming.program().map(String::from),
            has_room: self.gaming.needs_room(),
            freed_mb: self.gaming.freed_mb,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn follows_a_game_from_start_to_end() {
        let start = Instant::now();
        let mut watch = Watch::default();
        watch.look(None, start, |_| Left::Nothing);
        assert!(watch.game.is_none());
        watch.look(Some(Game::made_up(1)), start, |_| Left::Window);
        assert!(watch.game.is_some());
        watch.look(None, start + SECOND * 300, |_| Left::Window);
        assert!(watch.game.is_some(), "reading something with the game behind");
        watch.look(None, start + SECOND * 601, |_| Left::Window);
        assert!(watch.game.is_none(), "it is left alone");

        watch.look(Some(Game::made_up(1)), start, |_| Left::Window);
        watch.look(None, start + SECOND, |_| Left::Nothing);
        assert!(watch.game.is_none(), "it was closed");
    }

    #[test]
    fn what_is_no_game_ends_at_once() {
        let mut watch = Watch::default();
        watch.look(Some(Game::made_up(1)), Instant::now(), |_| Left::Window);
        watch.forget(|program| program == "game2");
        assert!(watch.game.is_some());
        watch.forget(|program| program == "game1");
        assert!(watch.game.is_none());
    }

    #[test]
    fn a_game_may_lose_its_window_for_a_moment() {
        let start = Instant::now();
        let mut watch = Watch::default();
        watch.look(Some(Game::made_up(1)), start, |_| Left::Window);
        watch.look(None, start + SECOND * 5, |_| Left::Program);
        assert!(watch.game.is_some());
        watch.look(None, start + SECOND * 30, |_| Left::Program);
        assert!(watch.game.is_none(), "only its helper stays");
    }

    #[test]
    fn no_means_no_until_the_next_game() {
        let start = Instant::now();
        let mut watch = Watch::default();
        watch.look(Some(Game::made_up(1)), start, |_| Left::Window);
        watch.decline();
        watch.look(Some(Game::made_up(1)), start, |_| Left::Window);
        assert!(watch.game.is_none());
        watch.look(Some(Game::made_up(2)), start, |_| Left::Window);
        assert!(watch.game.is_some(), "another game");
        watch.look(None, start, |_| Left::Nothing);
        watch.look(Some(Game::made_up(1)), start, |_| Left::Window);
        assert!(watch.game.is_some(), "the first one, started again");
    }
}
