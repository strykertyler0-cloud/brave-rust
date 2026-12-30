//! What Shields do for the open pages: the rules for single sites, empty ad boxes,
//! the panel's list and the filter lists.

use std::collections::HashSet;

use super::*;
use crate::passwords::origin_of;
use crate::shields::rules::Level;
use crate::shields::{updater, BlockKind};
use crate::types::BlockedHost;

const MAX_BLOCKED_HOSTS: usize = 100;
/// A browser that stays open for days still gets new filter lists.
const LOOK_AT_LISTS: Duration = Duration::from_secs(4 * 3600);
const LOOK_AFTER_GAME: Duration = Duration::from_secs(20 * 60);
const MAX_NAMES: usize = 5000;

/// How the filter lists are doing.
#[derive(Default)]
pub struct Lists {
    is_busy: bool,
    has_failed: bool,
}

/// What Shields know about the page in a tab.
#[derive(Default)]
pub struct PageShields {
    pub blocked: u64,
    hosts: Vec<BlockedHost>,
    /// Names that must not be hidden here; `None` when the general rules do not apply.
    except: Option<HashSet<String>>,
}

impl PageShields {
    pub fn note(&mut self, host: &str, kind: BlockKind) {
        self.blocked += 1;
        if let Some(known) = self.hosts.iter_mut().find(|h| h.host == host) {
            known.count += 1;
        } else if self.hosts.len() < MAX_BLOCKED_HOSTS {
            self.hosts.push(BlockedHost {
                host: host.to_string(),
                is_ad: kind == BlockKind::Ad,
                count: 1,
            });
        }
    }

    pub fn clear(&mut self) {
        self.blocked = 0;
        self.hosts = Vec::new();
    }
}

impl BrowserApp {
    /// Change the rule for one site. What is `None` stays.
    pub(super) fn set_site_shields(
        &mut self,
        window_id: WindowId,
        domain: &str,
        level: Option<String>,
        block_scripts: Option<bool>,
        forget: Option<bool>,
    ) {
        self.flush_stats();
        let old = self.shields.rule(domain);
        let mut rule = old;
        if let Some(level) = level.as_deref().and_then(Level::from_name) {
            // A site that is treated like all others needs no rule.
            rule.level = Some(level).filter(|l| *l != self.shields.default_level());
        }
        rule.block_scripts = block_scripts.unwrap_or(rule.block_scripts);
        rule.forget = forget.unwrap_or(rule.forget);
        self.shields.set_rule(domain, rule);
        self.apply_start_scripts();
        if !self.is_private(window_id) {
            self.stored(self.storage.set_site_rule(domain, rule));
        }
        let affected = self
            .windows
            .get(&window_id)
            .and_then(|w| w.tabs.active_tab())
            .and_then(|t| shields::extract_domain(&t.url))
            .is_some_and(|d| d.eq_ignore_ascii_case(domain));
        if affected && (rule.level, rule.block_scripts) != (old.level, old.block_scripts) {
            self.allow_scripts(window_id);
            self.reload(window_id, false);
        }
        self.note_open_sites();
        for id in self.window_ids() {
            self.push_tabs(id);
            self.push_active_shields(id);
        }
    }

    /// The active page is about to be loaded again, maybe under another rule.
    fn allow_scripts(&self, window_id: WindowId) {
        let tab = self.windows.get(&window_id).and_then(|w| w.tabs.active_tab());
        if let Some((view, tab)) = tab.and_then(|t| Some((t.view.as_ref()?, t))) {
            view.web.set_scripts_allowed(!self.shields.rule(&tab.url).block_scripts);
        }
    }

    pub(super) fn push_blocked_hosts(&self, window_id: WindowId) {
        let tab = self.windows.get(&window_id).and_then(|w| w.tabs.active_tab());
        if let Some(tab) = tab {
            let mut hosts = tab.shields.hosts.clone();
            hosts.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.host.cmp(&b.host)));
            self.emit_to(window_id, &UiEvent::BlockedHosts { tab_id: tab.id, hosts });
        }
    }

    // ---- Empty ad boxes ------------------------------------------------------------

    /// A page begins to load.
    pub(super) fn hide_ad_space(&mut self, tab_id: TabId) {
        if !self.settings.hide_ad_space {
            return;
        }
        let shields = self.shields.clone();
        let Some(tab) = self.tab_mut(tab_id) else {
            return;
        };
        tab.shields.except = None;
        if let (Some(view), Some((script, except))) = (&tab.view, shields.hide_script(&tab.url)) {
            let _ = view.web.evaluate_script(&script);
            tab.shields.except = except;
        }
    }

    /// The page told which names it uses.
    pub(super) fn hide_named(&mut self, tab_id: TabId, mut classes: Vec<String>, mut ids: Vec<String>) {
        classes.truncate(MAX_NAMES);
        ids.truncate(MAX_NAMES);
        let shields = self.shields.clone();
        let Some(tab) = self.tab_mut(tab_id) else {
            return;
        };
        if let (Some(view), Some(except)) = (&tab.view, &tab.shields.except) {
            if let Some(script) = shields.hide_named(&classes, &ids, except) {
                let _ = view.web.evaluate_script(&script);
            }
        }
    }

    // ---- Sites to forget -----------------------------------------------------------

    /// Remember which open sites are to be forgotten once they are closed.
    pub(super) fn note_open_sites(&mut self) {
        let tabs = self.windows.values().filter(|w| !w.is_private).flat_map(|w| w.tabs.iter());
        let marked: Vec<String> = tabs
            .filter(|t| self.shields.rule(&t.url).forget)
            .filter_map(|t| origin_of(&t.url))
            .collect();
        self.to_forget.extend(marked);
        self.forget_closed_sites();
    }

    /// Delete the data of sites that asked for it and are open no more.
    pub(super) fn forget_closed_sites(&mut self) {
        if self.to_forget.is_empty() {
            return;
        }
        let tabs = self.windows.values().filter(|w| !w.is_private).flat_map(|w| w.tabs.iter());
        let open: HashSet<String> = tabs.filter_map(|t| shields::extract_domain(&t.url)).collect();
        let Some(win) = self.windows.values().find(|w| !w.is_private) else {
            return;
        };
        self.to_forget.retain(|origin| {
            let is_open = shields::extract_domain(origin).is_some_and(|site| open.contains(&site));
            // Unmarked again while it was open.
            if !is_open && self.shields.rule(origin).forget {
                win.chrome.clear_site_data(origin, |_| {});
            }
            is_open
        });
    }

    // ---- Filter lists --------------------------------------------------------------

    /// Fetch the lists if they are old, now and then again.
    pub(super) fn keep_lists_fresh(&mut self) {
        // A game needs the processor and the connection more.
        let is_playing = self.gaming.is_on;
        if !is_playing {
            self.update_lists(false);
        }
        self.after(if is_playing { LOOK_AFTER_GAME } else { LOOK_AT_LISTS }, Self::keep_lists_fresh);
    }

    pub(super) fn update_lists(&mut self, asked: bool) {
        if self.lists.is_busy {
            return;
        }
        let (path, shields) = (self.config.adblock_cache_path(), self.shields.clone());
        let lists = self.settings.filter_lists.clone();
        if !asked && !updater::is_stale(&path, &lists) {
            self.push_lists();
            return;
        }
        self.lists.is_busy = true;
        self.push_lists();
        let fetched = lists.clone();
        self.work(
            move || updater::refresh(&path, &shields, &fetched),
            move |app, result| {
                app.lists.is_busy = false;
                app.lists.has_failed = result.is_err();
                if let Err(e) = result {
                    log_error!("the filter lists could not be updated: {e}");
                } else if app.settings.filter_lists != lists {
                    // Chosen differently in the meantime.
                    app.update_lists(false);
                }
                app.push_lists();
            },
        );
    }

    pub(super) fn push_lists(&self) {
        let path = self.config.adblock_cache_path();
        self.emit_to_all(&UiEvent::FilterLists {
            updated_at: updater::updated_at(&path, &self.settings.filter_lists),
            is_busy: self.lists.is_busy,
            has_failed: self.lists.has_failed,
        });
    }
}
