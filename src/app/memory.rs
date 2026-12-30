//! Memory and processor use: putting tabs to sleep, stepping aside while the browser
//! is out of sight, and showing what each tab costs.

use super::strip::TabState;
use super::*;
use crate::memory_saver::{SleepAction, TabActivity};
use crate::types::{MemoryInfo, ProcessResources, TabResources, TabSleepState};
use crate::webview::EngineProcess;

const TICK: Duration = Duration::from_secs(15);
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
    tab.note = None;
    tab.is_asked = false;
    tab.has_input = false;
    tab.is_loading = false;
    tab.is_audible = false;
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
            if app.session_dirty.get() {
                app.save_session();
            }
            app.save_memory(true);
            app.schedule_tick();
        });
    }

    fn tab_activities(&mut self) -> Vec<TabActivity> {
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
                    is_pinned: tab.is_pinned || stays_awake,
                    has_input: tab.has_input,
                });
            }
        }
        out
    }

    fn put_to_sleep(&mut self, actions: &[SleepAction], is_asked_for: bool) {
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
        let is_short = webview::memory_in_use_percent() >= SCARCE_PERCENT;
        let actions = self.memory_saver.evaluate(Instant::now(), &tabs, is_short);
        self.put_to_sleep(&actions, false);
        let settings_shown = || {
            let mut active = self.windows.values().filter_map(|w| w.tabs.active_tab());
            active.any(|t| webview::builtin_page_title(&t.url) == Some("Settings"))
        };
        if !actions.is_empty() || (is_tick && settings_shown()) {
            self.push_memory();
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

    /// Once every window is minimised and nothing is playing or downloading, run in
    /// efficiency mode and hand memory back.
    pub(super) fn update_power_state(&mut self) {
        let idle = !self.windows.is_empty()
            && !self.downloads.any_running()
            && self.windows.values().all(|w| {
                (w.window.is_minimized() || w.window.inner_size().width == 0)
                    && !w.tabs.iter().any(|t| t.is_audible)
            });
        if idle != self.eco_mode {
            self.eco_mode = idle;
            webview::set_process_eco_qos(idle);
            if idle {
                webview::trim_process_tree_memory();
            }
        }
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

        let frames: HashMap<u32, TabId> = self
            .windows
            .values()
            .flat_map(|w| w.tabs.iter())
            .filter_map(|t| Some((t.view.as_ref()?.web.main_frame()?, t.id)))
            .collect();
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
        self.emit_to(window_id, &UiEvent::TabResources { tabs, other });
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
