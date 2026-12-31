//! Memory and processor use: putting tabs to sleep, stepping aside while the browser
//! is out of sight, and showing what each tab costs.

use super::strip::TabState;
use super::gaming::Pace;
use super::*;
use crate::memory_saver::{Room, SleepAction, TabActivity};
use crate::types::{MemoryInfo, ProcessResources, TabResources, TabSleepState};
use crate::webview::EngineProcess;

const TICK: Duration = Duration::from_secs(15);
/// Below this the computer has memory to spare for tabs that were just used.
const AMPLE_PERCENT: u32 = 60;
/// Whoever comes back to a tab this soon finds it as it was, down to the last picture.
const LEAN_AFTER: Duration = Duration::from_secs(20);
/// A page that nobody looks at does not change much.
const WEIGHT_LASTS: Duration = Duration::from_secs(90);
/// So long a tab that was woken for the pointer waits to be chosen.
const REACH_LASTS: Duration = Duration::from_secs(20);
/// From here on the computer itself is short of memory.
const SCARCE_PERCENT: u32 = 85;

fn keeps_awake(sites: &[String], url: &str) -> bool {
    !sites.is_empty()
        && shields::extract_domain(url).is_some_and(|host| {
            sites.iter().any(|site| {
                host.strip_suffix(site.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
            })
        })
}

pub fn unload(tab: &mut TabState) {
    tab.view = None;
    tab.weight = None;
    tab.note = None;
    tab.is_asked = false;
    tab.has_input = false;
    tab.is_loading = false;
    tab.is_audible = false;
    tab.is_in_call = false;
    if !tab.is_builtin() {
        tab.sleep_state = TabSleepState::Unloaded;
    }
}

impl BrowserApp {
    pub(super) fn schedule_tick(&mut self) {
        if std::mem::replace(&mut self.is_ticking, true) {
            return;
        }
        self.after(TICK, |app| {
            app.is_ticking = false;
            if app.windows.is_empty() {
                return; // Waiting out of sight, see `standby.rs`.
            }
            app.flush_stats();
            app.save_stats();
            if app.session_dirty.get() {
                app.save_session();
            }
            app.save_memory(true);
            app.check_for_game();
            if app.pace != Pace::Full {
                app.apply_pace();
            }
            app.schedule_tick();
        });
    }

    pub(super) fn tab_activities(&mut self) -> Vec<TabActivity> {
        let now = Instant::now();
        let mut out = Vec::new();
        let awake_sites = &self.settings.awake_sites;
        for win in self.windows.values_mut() {
            let shown = win.tabs.shown();
            for tab in win.tabs.iter_mut() {
                let is_active = shown.contains(&tab.id);
                let stays_awake = keeps_awake(awake_sites, &tab.url);
                let web = tab.view.as_ref().map(|v| &v.web);
                tab.is_audible = web.is_some_and(ChildWebView::is_playing_audio);
                if is_active {
                    tab.last_active = now;
                }
                out.push(TabActivity {
                    id: tab.id,
                    url: tab.url.clone(),
                    state: tab.sleep_state,
                    last_active: tab.last_active,
                    is_active,
                    is_audible: tab.is_audible,
                    is_in_call: tab.is_in_call,
                    is_pinned: tab.is_pinned || stays_awake,
                    has_input: tab.has_input,
                    weight_mb: tab.weight.map(|(mb, _)| mb),
                });
            }
        }
        out
    }

    pub(super) fn put_to_sleep(&mut self, actions: &[SleepAction], is_asked_for: bool) {
        for action in actions {
            match *action {
                SleepAction::Suspend(id) => self.pause_tab(id),
                SleepAction::Unload(id) => self.unload_tab(id, is_asked_for),
            }
        }
    }

    /// Put background tabs to sleep as the settings say.
    pub(super) fn save_memory(&mut self, is_tick: bool) {
        let tabs = self.tab_activities();
        let in_use = webview::memory_in_use_percent();
        let is_short = self.gaming.needs_room() || in_use >= SCARCE_PERCENT;
        let room = match in_use {
            _ if is_short => Room::Scarce,
            0..AMPLE_PERCENT => Room::Ample,
            _ => Room::Enough,
        };
        let mut actions = self.memory_saver.evaluate(Instant::now(), &tabs, room);
        let limit = self.settings.memory_limit_mb;
        if actions.is_empty() && limit > 0 && webview::sample_process_tree_memory().2 > limit as f32 {
            // One at a time: the next tick sees what it brought.
            actions.extend(MemorySaver::least_missed(Instant::now(), &tabs));
        }
        self.put_to_sleep(&actions, false);
        self.make_lean(is_short);
        if is_tick {
            self.weigh_tabs();
        }
        let settings_shown = || self.windows.values().any(|w| w.shows_builtin("Settings"));
        if !actions.is_empty() || (is_tick && settings_shown()) {
            self.push_memory();
        }
    }

    /// Find out what the tabs in the background hold, now and then.
    fn weigh_tabs(&self) {
        let is_due = |t: &TabState| {
            let is_waiting = t.view.as_ref().is_some_and(|v| !v.is_shown);
            is_waiting && t.weight.is_none_or(|(_, at)| at.elapsed() >= WEIGHT_LASTS)
        };
        let Some(win) = self.windows.values().find(|w| w.tabs.iter().any(is_due)) else {
            return;
        };
        win.chrome.list_processes(self.then(|app, list: Vec<EngineProcess>| {
            let frames = app.page_frames();
            let now = Instant::now();
            for process in &list {
                let of_tabs: Vec<TabId> =
                    process.main_frames.iter().filter_map(|f| frames.get(f).copied()).collect();
                let Some((mb, _)) = webview::process_cost(process.pid).filter(|_| !of_tabs.is_empty()) else {
                    continue;
                };
                for id in &of_tabs {
                    if let Some(tab) = app.tab_mut(*id) {
                        tab.weight = Some((mb / of_tabs.len() as f32, now));
                    }
                }
            }
        }));
    }

    fn page_frames(&self) -> HashMap<u32, TabId> {
        self.windows
            .values()
            .flat_map(|w| w.tabs.iter())
            .filter_map(|t| Some((t.view.as_ref()?.web.main_frame()?, t.id)))
            .collect()
    }

    /// The pointer rests on a sleeping tab, so it will probably be chosen: wake it now.
    /// The time until the click is time that nobody has to wait afterwards.
    pub(super) fn reach_for(&mut self, window_id: WindowId, tab_id: TabId) {
        let Some(tab) = self.windows.get(&window_id).and_then(|w| w.tabs.get(tab_id)) else {
            return;
        };
        let (state, last_used) = (tab.sleep_state, tab.last_active);
        match (state, &tab.view) {
            (TabSleepState::Suspended, Some(view)) => {
                view.web.wake();
                if let Some(tab) = self.tab_mut(tab_id) {
                    tab.sleep_state = TabSleepState::Active;
                    tab.note = None;
                }
            }
            (TabSleepState::Unloaded, None) if self.may_load_ahead() => self.load(window_id, tab_id),
            _ => return,
        }
        self.push_tab(window_id, tab_id);
        self.after(REACH_LASTS, move |app| {
            let is_unused = |t: &mut TabState| {
                t.last_active == last_used && t.view.as_ref().is_some_and(|v| !v.is_shown)
            };
            match app.tab_mut(tab_id).is_some_and(is_unused) {
                true if state == TabSleepState::Suspended => app.pause_tab(tab_id),
                true => app.unload_tab(tab_id, false),
                false => {}
            }
        });
    }

    /// Only with memory to spare, and one at a time: the pointer may be passing by.
    fn may_load_ahead(&self) -> bool {
        let is_busy = |t: &TabState| t.is_loading && t.view.as_ref().is_some_and(|v| !v.is_shown);
        self.pace == Pace::Full
            && webview::memory_in_use_percent() < AMPLE_PERCENT
            && !self.windows.values().flat_map(|w| w.tabs.iter()).any(is_busy)
    }

    /// Have the engine hold less for tabs in the background.
    fn make_lean(&mut self, is_short: bool) {
        let tabs = self.windows.values_mut().flat_map(|w| w.tabs.iter_mut());
        for tab in tabs.filter(|t| !t.is_audible && (is_short || t.last_active.elapsed() >= LEAN_AFTER)) {
            if let Some(view) = tab.view.as_mut().filter(|v| !v.is_shown && !v.web.is_playing_audio()) {
                view.save_memory(true);
            }
        }
    }

    pub(super) fn sleep_inactive_tabs(&mut self) {
        let tabs = self.tab_activities();
        let actions = MemorySaver::unload_all(&tabs);
        self.put_to_sleep(&actions, true);
        self.after(Duration::from_secs(1), |app| {
            webview::trim_process_tree_memory();
            app.push_memory();
        });
        let message = match actions.len() {
            0 => "No background tabs to put to sleep".to_string(),
            1 => "Put 1 tab to sleep".to_string(),
            n => format!("Put {n} tabs to sleep"),
        };
        self.emit_to_all(&UiEvent::Toast { message });
    }

    pub(super) fn push_memory(&self) {
        let (process_count, total_working_set_mb, total_private_mb) =
            webview::sample_process_tree_memory();
        let count = |state| {
            let tabs = self.windows.values().flat_map(|w| w.tabs.iter());
            tabs.filter(|t| t.sleep_state == state).count() as u32
        };
        self.emit_to_all(&UiEvent::MemoryUpdated {
            memory: MemoryInfo {
                total_working_set_mb,
                total_private_mb,
                process_count,
                active_tabs: count(TabSleepState::Active),
                suspended_tabs: count(TabSleepState::Suspended),
                unloaded_tabs: count(TabSleepState::Unloaded),
            },
        });
    }

    // ---- What each tab costs -------------------------------------------------------

    /// Ask the engine which process draws which tab. The UI asks again while it shows
    /// the numbers, so nothing is measured when nobody looks.
    pub(super) fn measure_tabs(&self, window_id: WindowId) {
        if let Some(win) = self.windows.get(&window_id) {
            let done = self.then(move |app, list: Vec<EngineProcess>| {
                app.push_resources(window_id, &list);
            });
            win.chrome.list_processes(done);
        }
    }

    fn push_resources(&mut self, window_id: WindowId, processes: &[EngineProcess]) {
        let own = std::process::id();
        let costs: HashMap<u32, (f32, u64)> = processes
            .iter()
            .map(|p| p.pid)
            .chain([own])
            .filter_map(|pid| Some((pid, webview::process_cost(pid)?)))
            .collect();
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let times = costs.iter().map(|(pid, (_, time))| (*pid, *time)).collect();
        let cpu = self.cpu.measure(Instant::now(), times, cores);
        let cost = |pid: u32| {
            let memory = costs.get(&pid).map_or(0.0, |c| c.0);
            (memory, cpu.get(&pid).copied().unwrap_or(0.0))
        };

        let frames = self.page_frames();
        let ui_frames: HashSet<u32> = self
            .windows
            .values()
            .filter_map(|w| w.chrome.main_frame())
            .collect();

        let (memory_mb, cpu_percent) = cost(own);
        let mut other = vec![ProcessResources {
            kind: "Brave Rust itself".to_string(),
            memory_mb,
            cpu_percent,
        }];
        let mut tabs = Vec::new();
        for process in processes {
            let (memory_mb, cpu_percent) = cost(process.pid);
            let of_tabs: Vec<TabId> = process
                .main_frames
                .iter()
                .filter_map(|f| frames.get(f).copied())
                .collect();
            for tab_id in &of_tabs {
                tabs.push(TabResources {
                    tab_id: *tab_id,
                    memory_mb,
                    cpu_percent,
                    shared_with: of_tabs.len() as u32 - 1,
                });
            }
            if !of_tabs.is_empty() {
                continue;
            }
            let kind = if process.main_frames.iter().any(|f| ui_frames.contains(f)) {
                "Toolbar, tabs and settings"
            } else {
                process.kind
            };
            match other.iter_mut().find(|p| p.kind == kind) {
                Some(p) => {
                    p.memory_mb += memory_mb;
                    p.cpu_percent += cpu_percent;
                }
                None => other.push(ProcessResources {
                    kind: kind.to_string(),
                    memory_mb,
                    cpu_percent,
                }),
            }
        }
        let pc_memory_percent = webview::memory_in_use_percent();
        self.emit_to(window_id, &UiEvent::TabResources { tabs, other, pc_memory_percent });
    }

    /// A picture of a tab for its preview; only pages on screen have one.
    pub(super) fn capture_tab(&self, window_id: WindowId, tab_id: TabId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let shown = win.tabs.is_shown(tab_id);
        if let Some(view) = win.tabs.get(tab_id).and_then(|t| t.view.as_ref()).filter(|_| shown) {
            let done = self.then(move |app, jpeg: Vec<u8>| {
                let image = format!("data:image/jpeg;base64,{}", config::encode_base64(&jpeg));
                app.emit_to(window_id, &UiEvent::TabCaptured { tab_id, image });
            });
            view.web.capture(done);
        }
    }
}
