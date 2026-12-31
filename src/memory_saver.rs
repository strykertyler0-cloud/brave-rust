//! When background tabs pause, and when they give their memory back. This only decides;
//! `app/memory.rs` carries it out.
//!
//! A paused tab keeps its page and stops running. An unloaded one keeps its address and
//! title. Tabs on screen, pinned, playing sound, in a call or built in are left alone.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::types::{AppSettings, TabId, TabSleepState};

/// How long a tab may stay loaded while the computer is short of memory.
const SCARCE_UNLOAD_AFTER: Duration = Duration::from_secs(120);

/// Going back and forth between tabs must not load them again each time. So those in use
/// stay beyond the user's limit for a moment, while the computer has memory to spare.
const IN_USE: Duration = Duration::from_secs(120);

/// How much memory the computer has left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Room {
    Ample,
    Enough,
    Scarce,
}

/// What is known about a tab when deciding.
#[derive(Debug, Clone)]
pub struct TabActivity {
    pub id: TabId,
    pub url: String,
    pub state: TabSleepState,
    pub last_active: Instant,
    pub is_active: bool,
    pub is_audible: bool,
    pub is_in_call: bool,
    pub is_pinned: bool,
    /// Something was typed there that unloading would lose.
    pub has_input: bool,
    /// What its page held when it was last measured.
    pub weight_mb: Option<f32>,
}

impl TabActivity {
    /// Built-in pages have no page view of their own.
    fn is_loaded(&self) -> bool {
        self.state != TabSleepState::Unloaded && !is_internal_url(&self.url)
    }

    /// How much sooner than an ordinary page it should give its memory back. A video site
    /// holds as much as five articles, so it goes long before them.
    fn urgency(&self) -> f32 {
        const ORDINARY_MB: f32 = 160.0;
        self.weight_mb.map_or(1.0, |mb| (mb / ORDINARY_MB).clamp(0.6, 4.0))
    }

    fn may_sleep(&self) -> bool {
        !(self.is_active || self.is_audible || self.is_in_call || self.is_pinned)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepAction {
    Suspend(TabId),
    Unload(TabId),
}

/// How long a tab has not been used, counted faster the more it holds.
fn waited(now: Instant, tab: &TabActivity) -> Duration {
    now.saturating_duration_since(tab.last_active).mul_f32(tab.urgency())
}

#[derive(Debug, Clone)]
pub struct MemorySaver {
    is_enabled: bool,
    suspend_after: Duration,
    unload_after: Duration,
    max_loaded: usize,
}

impl MemorySaver {
    pub fn from_settings(settings: &AppSettings) -> Self {
        Self {
            is_enabled: settings.memory_saver_enabled,
            suspend_after: Duration::from_secs(settings.suspend_after_secs),
            unload_after: Duration::from_secs(settings.unload_after_secs),
            max_loaded: settings.max_loaded_tabs.max(1),
        }
    }

    /// So many stay loaded for as long as they are in use: a third more.
    fn most_in_use(&self) -> usize {
        self.max_loaded + self.max_loaded.div_ceil(3)
    }

    /// Every background tab, whatever the settings say: the user asked for it.
    pub fn unload_all(tabs: &[TabActivity]) -> Vec<SleepAction> {
        tabs.iter()
            .filter(|t| t.is_loaded() && t.may_sleep())
            .map(|t| SleepAction::Unload(t.id))
            .collect()
    }

    /// The background tab to give up first when there is a limit to keep: unused for long,
    /// heavy, or both.
    pub fn least_missed(now: Instant, tabs: &[TabActivity]) -> Option<SleepAction> {
        let gain = |t: &&TabActivity| waited(now, t);
        tabs.iter()
            .filter(|t| t.is_loaded() && t.may_sleep() && !t.has_input)
            .max_by(|a, b| gain(a).cmp(&gain(b)).then(b.id.0.cmp(&a.id.0)))
            .map(|t| SleepAction::Unload(t.id))
    }

    /// Unload what has been idle for long, then the least recently used tabs for as long
    /// as too many are loaded. For a heavy page time runs faster, for a light one slower. Pause what has been idle for a while. While the computer
    /// is short of memory, tabs go much earlier.
    pub fn evaluate(&self, now: Instant, tabs: &[TabActivity], room: Room) -> Vec<SleepAction> {
        if !self.is_enabled {
            return Vec::new();
        }
        let unload_after = match room {
            Room::Scarce => self.unload_after.min(SCARCE_UNLOAD_AFTER),
            _ => self.unload_after,
        };
        let idle = |t: &TabActivity| now.saturating_duration_since(t.last_active);
        let loaded = tabs.iter().filter(|t| t.is_loaded()).count();
        let mut background: Vec<&TabActivity> = tabs
            .iter()
            .filter(|t| t.is_loaded() && t.may_sleep() && !t.has_input)
            .collect();
        background.sort_by_key(|t| (Reverse(waited(now, t)), t.id.0));

        let mut unload: HashSet<TabId> = HashSet::new();
        for tab in &background {
            let left = loaded - unload.len();
            let is_in_use = room == Room::Ample && idle(tab) <= IN_USE && left <= self.most_in_use();
            let is_over = left > self.max_loaded && !is_in_use;
            if is_over || waited(now, tab) > unload_after {
                unload.insert(tab.id);
            }
        }
        tabs.iter()
            .filter(|t| t.is_loaded() && t.may_sleep())
            .filter_map(|t| match t.state {
                _ if unload.contains(&t.id) => Some(SleepAction::Unload(t.id)),
                TabSleepState::Active if idle(t) > self.suspend_after => {
                    Some(SleepAction::Suspend(t.id))
                }
                _ => None,
            })
            .collect()
    }
}

/// Returns `true` for internal browser pages that must stay responsive and never sleep.
pub fn is_internal_url(url: &str) -> bool {
    let trimmed = url.trim();
    starts_with_ignore_ascii_case(trimmed, "brave://")
        || starts_with_ignore_ascii_case(trimmed, "brave-ntp://")
        || starts_with_ignore_ascii_case(trimmed, "chrome-ui://")
}

fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack
        .get(..prefix.len())
        .map(|head| head.eq_ignore_ascii_case(prefix))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Short, round limits, so the cases below stay easy to follow.
    fn strict_saver() -> MemorySaver {
        MemorySaver::from_settings(&strict_settings())
    }

    fn strict_settings() -> AppSettings {
        AppSettings {
            suspend_after_secs: 60,
            unload_after_secs: 300,
            max_loaded_tabs: 4,
            ..AppSettings::default()
        }
    }

    fn make_tab(
        id: u64,
        url: &str,
        state: TabSleepState,
        last_active: Instant,
        is_active: bool,
        is_audible: bool,
        is_pinned: bool,
    ) -> TabActivity {
        TabActivity {
            id: TabId(id),
            url: url.to_string(),
            state,
            last_active,
            is_active,
            is_audible,
            is_in_call: false,
            is_pinned,
            has_input: false,
            weight_mb: None,
        }
    }

    #[test]
    fn heavy_pages_give_their_memory_back_first() {
        let start = Instant::now();
        let after = |secs| start + Duration::from_secs(secs);
        let tab = |id, mb| TabActivity {
            weight_mb: Some(mb),
            ..make_tab(id, "https://bg.example", TabSleepState::Suspended, start, false, false, false)
        };
        let tabs = [tab(1, 60.0), tab(2, 640.0), tab(3, 160.0)];
        let gone = |secs| {
            let actions = strict_saver().evaluate(after(secs), &tabs, Room::Ample);
            actions.iter().map(|a| match a { SleepAction::Unload(id) | SleepAction::Suspend(id) => id.0 }).collect::<Vec<_>>()
        };
        // The limit is 300 seconds for a page of the usual size.
        assert!(gone(70).is_empty());
        assert_eq!(gone(80), [2]);
        assert_eq!(gone(301), [2, 3]);
        assert_eq!(gone(501), [1, 2, 3]);
        assert_eq!(MemorySaver::least_missed(after(10), &tabs), Some(SleepAction::Unload(TabId(2))));
    }

    #[test]
    fn a_silent_call_goes_on() {
        let start = Instant::now();
        let now = start + Duration::from_secs(60 * 60);
        let mut tab = make_tab(1, "https://chat.example.com", TabSleepState::Active, start, false, false, false);
        tab.is_in_call = true;
        assert!(strict_saver().evaluate(now, &[tab.clone()], Room::Scarce).is_empty());
        assert!(MemorySaver::unload_all(&[tab]).is_empty());
    }

    #[test]
    fn active_audible_pinned_and_internal_tabs_are_never_slept() {
        let saver = strict_saver();
        let t0 = Instant::now();
        let now = t0 + Duration::from_secs(60 * 60); // 1 hour idle

        let tabs = vec![
            make_tab(1, "https://example.com", TabSleepState::Active, t0, true, false, false),
            make_tab(2, "https://music.example.com", TabSleepState::Active, t0, false, true, false),
            make_tab(3, "https://mail.example.com", TabSleepState::Active, t0, false, false, true),
            make_tab(4, "brave://newtab", TabSleepState::Active, t0, false, false, false),
            make_tab(5, "BRAVE://settings", TabSleepState::Active, t0, false, false, false),
            make_tab(6, "brave-ntp://newtab/index.html", TabSleepState::Active, t0, false, false, false),
        ];

        let actions = saver.evaluate(now, &tabs, Room::Ample);
        assert!(actions.is_empty(), "protected tabs must never sleep: {actions:?}");
    }

    #[test]
    fn suspends_after_sixty_seconds_idle() {
        let saver = strict_saver();
        let t0 = Instant::now();

        let tabs = vec![
            make_tab(1, "https://active.example", TabSleepState::Active, t0, true, false, false),
            make_tab(2, "https://bg.example", TabSleepState::Active, t0, false, false, false),
        ];

        // Exactly 60 seconds: not yet > 60s.
        assert!(saver.evaluate(t0 + Duration::from_secs(60), &tabs, Room::Ample).is_empty());

        // 60s + 1s: transitions Active -> Suspended.
        let actions = saver.evaluate(t0 + Duration::from_secs(61), &tabs, Room::Ample);
        assert_eq!(actions, vec![SleepAction::Suspend(TabId(2))]);

        // Once already Suspended, do not emit duplicate Suspend while <= 300s.
        let suspended_tabs = vec![
            make_tab(1, "https://active.example", TabSleepState::Active, t0, true, false, false),
            make_tab(2, "https://bg.example", TabSleepState::Suspended, t0, false, false, false),
        ];
        assert!(saver.evaluate(t0 + Duration::from_secs(180), &suspended_tabs, Room::Ample).is_empty());
    }

    #[test]
    fn unloads_after_five_minutes_idle() {
        let saver = strict_saver();
        let t0 = Instant::now();

        let tabs = vec![
            make_tab(1, "https://active.example", TabSleepState::Active, t0, true, false, false),
            make_tab(2, "https://suspended.example", TabSleepState::Suspended, t0, false, false, false),
            make_tab(3, "https://long-active.example", TabSleepState::Active, t0, false, false, false),
            make_tab(4, "https://already-unloaded.example", TabSleepState::Unloaded, t0, false, false, false),
        ];

        // At exactly 5m (300s), suspended stays suspended, active background suspends.
        let actions_5m = saver.evaluate(t0 + Duration::from_secs(300), &tabs, Room::Ample);
        assert_eq!(actions_5m, vec![SleepAction::Suspend(TabId(3))]);

        // Past 5m (301s): both Suspended and Active background tabs unload; Unloaded is untouched.
        let actions_over = saver.evaluate(t0 + Duration::from_secs(301), &tabs, Room::Ample);
        assert_eq!(
            actions_over,
            vec![SleepAction::Unload(TabId(2)), SleepAction::Unload(TabId(3))]
        );
    }

    #[test]
    fn evicts_lru_background_tabs_when_live_content_tabs_exceed_four() {
        let saver = strict_saver();
        let base = Instant::now();
        let now = base + Duration::from_secs(30); // All < 60s idle, so all are in use

        // 6 live content tabs:
        // - Tab 1: active (oldest timestamp, protected)
        // - Tab 2: audible (2nd oldest, protected)
        // - Tabs 3..=6: 4 normal background tabs with increasing last_active
        // Plus Tab 7 already Unloaded and Tabs 8..=9 `brave://newtab` (0 WebView -> don't count).
        let mut tabs = vec![
            make_tab(1, "https://t1.example", TabSleepState::Active, base, true, false, false),
            make_tab(2, "https://t2.example", TabSleepState::Active, base + Duration::from_secs(1), false, true, false),
        ];
        for i in 3..=6u64 {
            tabs.push(make_tab(
                i,
                &format!("https://t{i}.example"),
                TabSleepState::Active,
                base + Duration::from_secs(i),
                false,
                false,
                false,
            ));
        }
        tabs.push(make_tab(7, "https://t7.example", TabSleepState::Unloaded, base, false, false, false));
        tabs.push(make_tab(8, "brave://newtab", TabSleepState::Active, base, false, false, false));
        tabs.push(make_tab(9, "brave://newtab", TabSleepState::Active, base, false, false, false));

        // 6 live content tabs -> excess is 2 (6 - 4) -> evict 2 oldest unprotected: Tab 3 and Tab 4,
        // at once when memory is scarce and otherwise when they are not in use any more.
        let two_oldest = vec![SleepAction::Unload(TabId(3)), SleepAction::Unload(TabId(4))];
        assert_eq!(saver.evaluate(now, &tabs, Room::Scarce), two_oldest);
        assert!(saver.evaluate(now, &tabs, Room::Ample).is_empty());
        assert_eq!(saver.evaluate(now, &tabs, Room::Enough), two_oldest);
        let mut later = saver.evaluate(base + Duration::from_secs(130), &tabs, Room::Ample);
        later.retain(|a| matches!(a, SleepAction::Unload(_)));
        assert_eq!(later, two_oldest);

        // Many more than the limit are too many even in use.
        for i in 10..=20u64 {
            tabs.push(make_tab(i, "https://more.example", TabSleepState::Active, now, false, false, false));
        }
        assert_eq!(saver.evaluate(now, &tabs, Room::Ample).len(), 17 - saver.most_in_use());
    }

    #[test]
    fn lru_eviction_upgrades_pending_suspend_to_unload_without_duplicates() {
        let saver = strict_saver();
        let base = Instant::now();
        // Tab 2 is idle 150s (would suspend), others idle 10s; total 5 live content tabs -> excess 1.
        let now = base + Duration::from_secs(150);

        let mut tabs = vec![
            make_tab(1, "https://active.example", TabSleepState::Active, now, true, false, false),
            make_tab(2, "https://oldest-bg.example", TabSleepState::Active, base, false, false, false),
        ];
        for i in 3..=5u64 {
            tabs.push(make_tab(
                i,
                &format!("https://t{i}.example"),
                TabSleepState::Active,
                now - Duration::from_secs(10),
                false,
                false,
                false,
            ));
        }

        let actions = saver.evaluate(now, &tabs, Room::Ample);
        assert_eq!(actions, vec![SleepAction::Unload(TabId(2))]);
    }

    #[test]
    fn tabs_go_earlier_when_memory_is_scarce_but_never_with_typed_text() {
        let saver = strict_saver();
        let t0 = Instant::now();
        let now = t0 + Duration::from_secs(121);
        let mut tabs = vec![
            make_tab(1, "https://a.example", TabSleepState::Active, t0, true, false, false),
            make_tab(2, "https://b.example", TabSleepState::Suspended, t0, false, false, false),
            make_tab(3, "https://c.example", TabSleepState::Suspended, t0, false, false, false),
        ];
        tabs[2].has_input = true;
        assert!(saver.evaluate(now, &tabs, Room::Ample).is_empty());
        assert_eq!(saver.evaluate(now, &tabs, Room::Scarce), vec![SleepAction::Unload(TabId(2))]);
    }

    #[test]
    fn asking_for_it_unloads_every_background_tab() {
        let now = Instant::now();

        let tabs = vec![
            make_tab(1, "https://active.example", TabSleepState::Active, now, true, false, false),
            make_tab(2, "https://audible.example", TabSleepState::Active, now, false, true, false),
            make_tab(3, "https://pinned.example", TabSleepState::Active, now, false, false, true),
            make_tab(4, "brave://newtab", TabSleepState::Active, now, false, false, false),
            make_tab(5, "https://bg-active.example", TabSleepState::Active, now, false, false, false),
            make_tab(6, "https://bg-suspended.example", TabSleepState::Suspended, now, false, false, false),
            make_tab(7, "https://bg-unloaded.example", TabSleepState::Unloaded, now, false, false, false),
        ];

        assert_eq!(
            MemorySaver::unload_all(&tabs),
            vec![SleepAction::Unload(TabId(5)), SleepAction::Unload(TabId(6))]
        );
    }

    #[test]
    fn disabled_memory_saver_emits_no_actions() {
        let saver = MemorySaver::from_settings(&AppSettings {
            memory_saver_enabled: false,
            ..strict_settings()
        });
        let t0 = Instant::now();
        let tabs = vec![make_tab(
            1,
            "https://bg.example",
            TabSleepState::Active,
            t0,
            false,
            false,
            false,
        )];
        assert!(saver.evaluate(t0 + Duration::from_secs(7200), &tabs, Room::Ample).is_empty());
    }

    #[test]
    fn follows_the_settings() {
        let mut settings = AppSettings {
            suspend_after_secs: 60,
            unload_after_secs: 120,
            max_loaded_tabs: 2,
            ..AppSettings::default()
        };

        let saver = MemorySaver::from_settings(&settings);
        let t0 = Instant::now();
        let tabs = vec![
            make_tab(1, "https://a.example", TabSleepState::Active, t0, true, false, false),
            make_tab(2, "https://b.example", TabSleepState::Active, t0, false, false, false),
        ];

        assert_eq!(
            saver.evaluate(t0 + Duration::from_secs(61), &tabs, Room::Ample),
            vec![SleepAction::Suspend(TabId(2))]
        );
        assert_eq!(
            saver.evaluate(t0 + Duration::from_secs(121), &tabs, Room::Ample),
            vec![SleepAction::Unload(TabId(2))]
        );

        settings.memory_saver_enabled = false;
        let saver = MemorySaver::from_settings(&settings);
        assert!(saver.evaluate(t0 + Duration::from_secs(121), &tabs, Room::Ample).is_empty());
    }

    #[test]
    fn tabs_in_use_are_left_alone() {
        let saver = strict_saver();
        let now = Instant::now();
        let tabs: Vec<TabActivity> = (1..=4u64)
            .map(|id| {
                make_tab(
                    id,
                    &format!("https://t{id}.example"),
                    TabSleepState::Active,
                    now,
                    id == 1,
                    false,
                    false,
                )
            })
            .collect();
        let actions = saver.evaluate(now + Duration::from_secs(30), &tabs, Room::Ample);
        assert!(actions.is_empty());
    }
}
