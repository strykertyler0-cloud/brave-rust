//! The tabs of one window: their order, groups and split views. No engine calls in
//! here, so all of it can be tested.

use std::collections::HashSet;
use std::time::Instant;

use super::pages::PageView;
use super::trail::{Note, Trail};
use super::shields_ui::PageShields;
use crate::shields::rules::Level;
use crate::shields::ShieldsEngine;
use crate::types::{
    GroupId, SessionTab, SessionWindow, Split, TabGroup, TabId, TabSleepState, TabSummary,
};
use crate::webview;

const MIN_RATIO: u16 = 200;
const MAX_RATIO: u16 = 800;
const MAX_GROUP_NAME: usize = 40;
pub const GROUP_COLORS: [&str; 8] = [
    "iris", "oxide", "amber", "fern", "tide", "plum", "rose", "slate",
];

/// What the history says about the page in a tab.
pub struct Visit {
    pub url: String,
    pub title: String,
    /// Later titles of the same page, such as counters, are not worth writing down.
    pub is_final: bool,
}

pub struct TabState {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub favicon: Option<String>,
    /// The icon is the one the website had last time, until the page is there.
    pub is_icon_old: bool,
    pub is_loading: bool,
    pub is_audible: bool,
    /// It was let use the microphone or the camera, and may be silent in a call.
    pub is_in_call: bool,
    pub is_muted: bool,
    pub is_pinned: bool,
    pub is_locked: bool,
    pub group: Option<GroupId>,
    /// The tab this one was opened from, until the user goes elsewhere.
    pub opener: Option<TabId>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub sleep_state: TabSleepState,
    pub last_active: Instant,
    /// What its page holds, and when that was measured.
    pub weight: Option<(f32, Instant)>,
    pub shields: PageShields,
    /// The unencrypted address behind an upgrade that has not succeeded yet.
    pub upgraded_from: Option<String>,
    /// The `http` form of a typed address that did not say `https`; used when nothing
    /// answers there.
    pub typed_as: Option<String>,
    /// `None` for pages the browser draws itself and for unloaded tabs.
    pub view: Option<PageView>,
    /// The page before this one, until it has told where it came from.
    pub leaving: Option<PageView>,
    pub trail: Trail,
    /// Taken when the page was paused. It is still true, as nothing runs there.
    pub note: Option<Note>,
    /// The page was asked for its note and has not answered yet.
    pub is_asked: bool,
    /// Something was typed there and not sent, so the page must stay.
    pub has_input: bool,
    /// An unloaded page and how far it was scrolled.
    pub scroll_to: Option<(String, (f64, f64))>,
    pub visit: Option<Visit>,
    /// Its address and title are given a moment to settle before the next visit.
    pub is_settling: bool,
}

impl TabState {
    pub fn new(id: TabId, url: String, title: String) -> Self {
        Self {
            id,
            title,
            url,
            favicon: None,
            is_icon_old: false,
            opener: None,
            is_loading: false,
            is_audible: false,
            is_in_call: false,
            is_muted: false,
            is_pinned: false,
            is_locked: false,
            group: None,
            can_go_back: false,
            can_go_forward: false,
            sleep_state: TabSleepState::Active,
            last_active: Instant::now(),
            weight: None,
            shields: PageShields::default(),
            upgraded_from: None,
            typed_as: None,
            view: None,
            leaving: None,
            trail: Trail::default(),
            note: None,
            is_asked: false,
            has_input: false,
            scroll_to: None,
            visit: None,
            is_settling: false,
        }
    }

    /// Show the icon a website had before while its page is on its way.
    pub fn expect_icon(&mut self, icon: Option<String>) {
        self.is_icon_old = icon.is_some();
        self.favicon = icon;
    }

    pub fn is_builtin(&self) -> bool {
        webview::is_builtin_page(&self.url)
    }

    /// Anything without a website behind it.
    pub fn is_internal(&self) -> bool {
        webview::is_internal_or_chrome_url(&self.url)
    }

    fn to_summary(&self, is_active: bool, shields: &ShieldsEngine) -> TabSummary {
        let shields_enabled = if webview::is_internal_or_chrome_url(&self.url) {
            shields.default_level() != Level::Off
        } else {
            shields.is_up(&self.url)
        };
        TabSummary {
            id: self.id,
            title: self.title.clone(),
            url: self.url.clone(),
            favicon: self.favicon.clone(),
            is_active,
            is_loading: self.is_loading,
            is_audible: self.is_audible,
            is_muted: self.is_muted,
            is_pinned: self.is_pinned,
            is_locked: self.is_locked,
            group: self.group,
            can_go_back: self.can_go_back,
            can_go_forward: self.can_go_forward,
            sleep_state: self.sleep_state,
            shields_blocked: self.shields.blocked,
            shields_enabled,
        }
    }

    /// Whether the history does not know this page yet, or not by this name. Pages that
    /// only rewrite their address, like maps, keep their title.
    pub fn is_news(&self) -> bool {
        self.visit.as_ref().filter(|_| !self.is_loading).is_some_and(|visit| {
            let is_same = page_key(&visit.url) == page_key(&self.url);
            visit.title != self.title && !(is_same && visit.is_final)
        })
    }

    /// What a session stores for this tab, or `None` for pages not worth restoring.
    pub fn to_session(&self) -> Option<SessionTab> {
        if webview::is_internal_or_chrome_url(&self.url) {
            return None;
        }
        Some(SessionTab {
            url: self.url.clone(),
            title: self.title.clone(),
            // Inline icons can be large; they come back with the page anyway.
            favicon: self.favicon.clone(),
            is_pinned: self.is_pinned,
            is_locked: self.is_locked,
            group: self.group,
        })
    }
}

/// The part of an address that decides whether two tabs show the same page.
pub fn page_key(url: &str) -> &str {
    let url = url.split('#').next().unwrap_or(url);
    url.strip_suffix('/').unwrap_or(url)
}

#[derive(Default)]
pub struct TabStrip {
    list: Vec<TabState>,
    pub groups: Vec<TabGroup>,
    pub splits: Vec<Split<TabId>>,
    pub active: Option<TabId>,
}

impl TabStrip {
    pub fn iter(&self) -> std::slice::Iter<'_, TabState> {
        self.list.iter()
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, TabState> {
        self.list.iter_mut()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn at(&self, index: usize) -> Option<&TabState> {
        self.list.get(index)
    }

    pub fn position(&self, id: TabId) -> Option<usize> {
        self.list.iter().position(|t| t.id == id)
    }

    pub fn get(&self, id: TabId) -> Option<&TabState> {
        self.list.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut TabState> {
        self.list.iter_mut().find(|t| t.id == id)
    }

    pub fn active_tab(&self) -> Option<&TabState> {
        self.get(self.active?)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut TabState> {
        self.get_mut(self.active?)
    }

    pub fn summary(&self, id: TabId, shields: &ShieldsEngine) -> Option<TabSummary> {
        Some(self.get(id)?.to_summary(self.active == Some(id), shields))
    }

    pub fn summaries(&self, shields: &ShieldsEngine) -> Vec<TabSummary> {
        self.list
            .iter()
            .map(|t| t.to_summary(self.active == Some(t.id), shields))
            .collect()
    }

    fn pinned_count(&self) -> usize {
        self.list.iter().take_while(|t| t.is_pinned).count()
    }

    pub fn insert(&mut self, tab: TabState, index: usize) {
        let pinned = self.pinned_count();
        let at = if tab.is_pinned {
            index.min(pinned)
        } else {
            index.clamp(pinned, self.list.len())
        };
        self.list.insert(at, tab);
        self.tidy();
    }

    pub fn remove(&mut self, id: TabId) -> Option<(usize, TabState)> {
        let index = self.position(id)?;
        let tab = self.list.remove(index);
        self.unsplit(id);
        self.tidy();
        Some((index, tab))
    }

    /// Put a tab at `to_index`, counted without it, and into `group`.
    pub fn move_tab(&mut self, id: TabId, to_index: usize, group: Option<GroupId>) {
        let Some(from) = self.position(id) else {
            return;
        };
        let mut tab = self.list.remove(from);
        tab.group = group;
        self.insert(tab, to_index);
    }

    /// Go to a tab. Closing a tab leads back to the one it was opened from, but only if
    /// the user comes straight from there and goes nowhere else in between.
    pub fn activate(&mut self, id: TabId) {
        let before = self.active.replace(id).filter(|b| *b != id);
        if let Some(before) = before {
            for tab in &mut self.list {
                if tab.id == before || (tab.id == id && tab.opener != Some(before)) {
                    tab.opener = None;
                }
            }
        }
    }

    /// One step along the strip. At the edge of a group a step leads into it or out of it.
    pub fn shift(&mut self, id: TabId, forward: bool) {
        let Some(from) = self.position(id) else {
            return;
        };
        let tab = &self.list[from];
        let (group, is_pinned) = (tab.group, tab.is_pinned);
        let to = if forward { Some(from + 1) } else { from.checked_sub(1) };
        let next = to.and_then(|at| self.list.get(at)).filter(|t| t.is_pinned == is_pinned).map(|t| t.group);
        match (group, next) {
            (_, Some(other)) if other == group => self.move_tab(id, to.unwrap_or(from), group),
            (Some(_), _) => self.move_tab(id, from, None),
            (None, Some(other)) => self.move_tab(id, from, other),
            (None, None) => {}
        }
    }

    /// Pinning appends to the pinned tabs; unpinning puts the tab first among the rest.
    pub fn set_pinned(&mut self, id: TabId, pinned: bool) {
        let Some(from) = self.position(id) else {
            return;
        };
        let mut tab = self.list.remove(from);
        tab.is_pinned = pinned;
        self.insert(tab, if pinned { usize::MAX } else { 0 });
    }

    /// Restore the order that everything else relies on: pinned tabs first and
    /// without a group, then each group's tabs together where its first one is.
    fn tidy(&mut self) {
        let known: HashSet<GroupId> = self.groups.iter().map(|g| g.id).collect();
        for tab in &mut self.list {
            if tab.is_pinned || tab.group.is_some_and(|g| !known.contains(&g)) {
                tab.group = None;
            }
        }
        self.list.sort_by_key(|t| !t.is_pinned);
        let first_of = |group| self.list.iter().position(|t| t.group == Some(group));
        let mut keys: Vec<usize> = self
            .list
            .iter()
            .enumerate()
            .map(|(i, t)| t.group.and_then(first_of).unwrap_or(i))
            .collect();
        if !keys.is_sorted() {
            let mut keyed: Vec<_> = keys.drain(..).zip(self.list.drain(..)).collect();
            keyed.sort_by_key(|(key, _)| *key);
            self.list.extend(keyed.into_iter().map(|(_, tab)| tab));
        }
        let list = &self.list;
        self.groups
            .retain(|g| list.iter().any(|t| t.group == Some(g.id)));
    }

    /// Put unpinned tabs into a new group, where the first of them is.
    pub fn create_group(&mut self, id: GroupId, tabs: &[TabId], name: &str, color: &str) {
        self.groups.push(TabGroup {
            id,
            name: name.trim().chars().take(MAX_GROUP_NAME).collect(),
            color: known_color(color),
            collapsed: false,
        });
        for tab in self.list.iter_mut().filter(|t| tabs.contains(&t.id)) {
            tab.group = Some(id);
        }
        self.tidy();
    }

    pub fn update_group(&mut self, new: &TabGroup) {
        if let Some(group) = self.groups.iter_mut().find(|g| g.id == new.id) {
            group.name = new.name.trim().chars().take(MAX_GROUP_NAME).collect();
            group.color = known_color(&new.color);
            group.collapsed = new.collapsed;
        }
    }

    pub fn members(&self, group: GroupId) -> Vec<TabId> {
        let of_group = self.list.iter().filter(|t| t.group == Some(group));
        of_group.map(|t| t.id).collect()
    }

    /// A tab that joins goes to the end of the group; one that leaves, behind it.
    pub fn set_group(&mut self, id: TabId, group: Option<GroupId>) {
        let old = self.get(id).and_then(|t| t.group);
        let Some(anchor) = group.or(old) else {
            return;
        };
        let last = self.list.iter().rposition(|t| t.group == Some(anchor) && t.id != id);
        let from = self.position(id);
        // Positions count without the tab itself.
        let to = last.map_or(0, |i| i + 1 - usize::from(from.is_some_and(|f| f < i)));
        if last.is_some() || group.is_none() {
            self.move_tab(id, if last.is_some() { to } else { from.unwrap_or(0) }, group);
        }
    }

    pub fn ungroup(&mut self, group: GroupId) {
        for tab in self.list.iter_mut().filter(|t| t.group == Some(group)) {
            tab.group = None;
        }
        self.tidy();
    }

    /// Move a whole group to `to_index`, counted without its tabs.
    pub fn move_group(&mut self, group: GroupId, to_index: usize) {
        let (moving, rest): (Vec<_>, Vec<_>) =
            self.list.drain(..).partition(|t| t.group == Some(group));
        self.list = rest;
        let at = to_index.clamp(self.pinned_count(), self.list.len());
        self.list.splice(at..at, moving);
        self.tidy();
    }

    pub fn split_of(&self, id: TabId) -> Option<Split<TabId>> {
        let mut splits = self.splits.iter().copied();
        splits.find(|s| s.left == id || s.right == id)
    }

    pub fn partner(&self, id: TabId) -> Option<TabId> {
        self.split_of(id)
            .map(|s| if s.left == id { s.right } else { s.left })
    }

    /// The tabs on screen when `id` is the active one, from left to right.
    pub fn shown_with(&self, id: TabId) -> Vec<TabId> {
        self.split_of(id).map_or(vec![id], |s| vec![s.left, s.right])
    }

    pub fn shown(&self) -> Vec<TabId> {
        self.active.map_or(Vec::new(), |id| self.shown_with(id))
    }

    pub fn is_shown(&self, id: TabId) -> bool {
        self.shown().contains(&id)
    }

    pub fn split(&mut self, left: TabId, right: TabId, ratio: u16) {
        if left == right || self.get(left).is_none() || self.get(right).is_none() {
            return;
        }
        self.unsplit(left);
        self.unsplit(right);
        self.splits.push(Split {
            left,
            right,
            ratio: ratio.clamp(MIN_RATIO, MAX_RATIO),
        });
    }

    pub fn unsplit(&mut self, id: TabId) {
        self.splits.retain(|s| s.left != id && s.right != id);
    }

    pub fn active_split_mut(&mut self) -> Option<&mut Split<TabId>> {
        let id = self.active?;
        self.splits
            .iter_mut()
            .find(|s| s.left == id || s.right == id)
    }

    pub fn set_ratio(&mut self, ratio: u16) {
        if let Some(split) = self.active_split_mut() {
            split.ratio = ratio.clamp(MIN_RATIO, MAX_RATIO);
        }
    }

    pub fn swap_split(&mut self) {
        if let Some(split) = self.active_split_mut() {
            std::mem::swap(&mut split.left, &mut split.right);
            split.ratio = 1000 - split.ratio;
        }
    }

    /// A tab other than `except` that already shows this page.
    pub fn find_page(&self, url: &str, except: Option<TabId>) -> Option<TabId> {
        let key = page_key(url);
        let same = |t: &&TabState| page_key(&t.url) == key && Some(t.id) != except;
        self.list.iter().find(same).map(|t| t.id)
    }

    /// Tabs whose page is open in another tab as well, sparing the one worth keeping:
    /// the active tab, else a pinned or locked one, else the first.
    pub fn duplicates(&self) -> Vec<TabId> {
        let worth = |t: &TabState| (self.is_shown(t.id), t.is_pinned || t.is_locked);
        self.list
            .iter()
            .enumerate()
            .filter(|(i, tab)| {
                !webview::is_internal_or_chrome_url(&tab.url)
                    && !tab.is_pinned
                    && !tab.is_locked
                    && !self.is_shown(tab.id)
                    && self.list.iter().enumerate().any(|(j, other)| {
                        i != &j
                            && page_key(&other.url) == page_key(&tab.url)
                            && (worth(other) > worth(tab) || (worth(other) == worth(tab) && j < *i))
                    })
            })
            .map(|(_, tab)| tab.id)
            .collect()
    }

    pub fn to_session(&self) -> Option<SessionWindow> {
        let saved: Vec<_> = self
            .list
            .iter()
            .filter_map(|t| Some((t.id, t.to_session()?)))
            .collect();
        let index = |id: TabId| saved.iter().position(|(i, _)| *i == id);
        let active = self.active.and_then(index).unwrap_or(0);
        let splits = self
            .splits
            .iter()
            .filter_map(|s| {
                Some(Split {
                    left: index(s.left)?,
                    right: index(s.right)?,
                    ratio: s.ratio,
                })
            })
            .collect();
        if saved.is_empty() {
            return None;
        }
        Some(SessionWindow {
            tabs: saved.into_iter().map(|(_, tab)| tab).collect(),
            active,
            groups: self.groups.clone(),
            splits,
        })
    }
}

fn known_color(color: &str) -> String {
    let found = GROUP_COLORS.iter().find(|c| **c == color);
    (*found.unwrap_or(&GROUP_COLORS[0])).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: GroupId = GroupId(9);

    fn strip(count: u64) -> TabStrip {
        let mut s = TabStrip::default();
        for n in 1..=count {
            let url = format!("https://site{n}.example/");
            s.insert(TabState::new(TabId(n), url, n.to_string()), usize::MAX);
        }
        s.active = Some(TabId(1));
        s
    }

    fn order(s: &TabStrip) -> String {
        s.iter().map(|t| t.title.as_str()).collect()
    }

    fn ids(list: &[u64]) -> Vec<TabId> {
        list.iter().copied().map(TabId).collect()
    }

    #[test]
    fn groups_stay_together_whatever_moves() {
        let mut s = strip(6);
        s.create_group(G, &ids(&[2, 5]), "  Work ", "tide");
        assert_eq!(order(&s), "125346");
        assert_eq!((s.groups[0].name.as_str(), s.groups[0].color.as_str()), ("Work", "tide"));
        // Dropped between two members without joining them.
        s.move_tab(TabId(6), 2, None);
        assert_eq!(order(&s), "125634");
        s.move_tab(TabId(6), 2, Some(G));
        assert_eq!((order(&s).as_str(), s.members(G)), ("126534", ids(&[2, 6, 5])));
        s.set_group(TabId(2), None);
        assert_eq!((order(&s).as_str(), s.members(G)), ("165234", ids(&[6, 5])));
        s.set_group(TabId(1), Some(G));
        assert_eq!((order(&s).as_str(), s.members(G)), ("651234", ids(&[6, 5, 1])));
        s.move_group(G, usize::MAX);
        assert_eq!(order(&s), "234651");
        // Pinning takes a tab out of its group and to the front.
        s.set_pinned(TabId(5), true);
        assert_eq!((order(&s).as_str(), s.members(G)), ("523461", ids(&[6, 1])));
        s.move_group(G, 0);
        assert_eq!(order(&s), "561234");
        s.ungroup(G);
        assert!(s.groups.is_empty());
    }

    #[test]
    fn an_emptied_group_disappears() {
        let mut s = strip(3);
        s.create_group(G, &ids(&[2]), "", "nonsense");
        assert_eq!(s.groups[0].color, "iris");
        s.set_group(TabId(2), None);
        assert_eq!((order(&s).as_str(), s.groups.len()), ("123", 0));
        s.create_group(G, &ids(&[3]), "", "fern");
        s.remove(TabId(3));
        assert!(s.groups.is_empty());
    }

    #[test]
    fn split_views_pair_two_tabs() {
        let mut s = strip(4);
        s.split(TabId(1), TabId(3), 500);
        assert_eq!(s.shown(), ids(&[1, 3]));
        assert_eq!(s.partner(TabId(3)), Some(TabId(1)));
        s.set_ratio(950);
        assert_eq!(s.split_of(TabId(1)).unwrap().ratio, 800);
        s.swap_split();
        assert_eq!((s.shown(), s.splits[0].ratio), (ids(&[3, 1]), 200));
        // A tab can only be in one pair.
        s.split(TabId(3), TabId(4), 500);
        assert_eq!((s.splits.len(), s.shown()), (1, ids(&[1])));
        s.remove(TabId(4));
        assert!(s.splits.is_empty());
        s.split(TabId(1), TabId(1), 500);
        assert!(s.splits.is_empty());
    }

    #[test]
    fn duplicates_keep_the_tab_that_matters() {
        let mut s = strip(5);
        for id in [2, 3, 5] {
            s.get_mut(TabId(id)).unwrap().url = "https://same.example/a#x".to_string();
        }
        assert_eq!(s.duplicates(), ids(&[3, 5]));
        s.active = Some(TabId(3));
        assert_eq!(s.duplicates(), ids(&[2, 5]));
        s.get_mut(TabId(5)).unwrap().is_locked = true;
        assert_eq!(s.duplicates(), ids(&[2]));
        assert_eq!(s.find_page("https://same.example/a/", Some(TabId(2))), Some(TabId(3)));
    }

    #[test]
    fn a_tab_knows_where_it_came_from_until_the_user_goes_elsewhere() {
        let mut s = strip(4);
        s.activate(TabId(1));
        s.get_mut(TabId(2)).unwrap().opener = Some(TabId(1));
        s.activate(TabId(2));
        assert_eq!(s.get(TabId(2)).unwrap().opener, Some(TabId(1)));
        s.activate(TabId(4));
        s.activate(TabId(2));
        assert_eq!(s.get(TabId(2)).unwrap().opener, None);
    }

    #[test]
    fn a_tab_steps_through_the_strip_and_its_groups() {
        let mut s = strip(4);
        s.shift(TabId(1), false);
        assert_eq!(order(&s), "1234", "there is nothing before the first");
        s.shift(TabId(1), true);
        assert_eq!(order(&s), "2134");
        s.create_group(GroupId(1), &ids(&[3, 4]), "", "tide");
        let group = s.get(TabId(3)).unwrap().group;
        assert!(group.is_some());
        s.shift(TabId(1), true);
        assert_eq!((order(&s).as_str(), s.get(TabId(1)).unwrap().group), ("2134", group), "into the group");
        s.shift(TabId(1), true);
        s.shift(TabId(1), true);
        assert_eq!(order(&s), "2341");
        s.shift(TabId(1), true);
        assert_eq!((order(&s).as_str(), s.get(TabId(1)).unwrap().group), ("2341", None), "and out again");
        s.set_pinned(TabId(2), true);
        s.shift(TabId(2), true);
        assert_eq!(order(&s), "2341", "a pinned tab stays with the pinned ones");
    }

    #[test]
    fn sessions_keep_groups_locks_and_splits() {
        let mut s = strip(4);
        s.get_mut(TabId(1)).unwrap().url = "brave://newtab".to_string();
        s.get_mut(TabId(4)).unwrap().is_locked = true;
        s.create_group(G, &ids(&[3, 4]), "Trip", "rose");
        s.split(TabId(2), TabId(4), 400);
        s.active = Some(TabId(4));
        let saved = s.to_session().unwrap();
        assert_eq!((saved.tabs.len(), saved.active), (3, 2));
        assert_eq!(saved.splits, [Split { left: 0, right: 2, ratio: 400 }]);
        assert!(saved.tabs[2].is_locked && saved.tabs[1].group == Some(G));
        assert_eq!(saved.groups[0].name, "Trip");
        assert!(TabStrip::default().to_session().is_none());
    }
}
