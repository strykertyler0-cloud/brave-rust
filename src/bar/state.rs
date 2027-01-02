//! What the bar knows about its window, and the words and icons it makes of it.

use std::collections::HashMap;

use url::Url;

use super::layout::Spot;
use crate::shields::rules::Level;
use crate::types::{
    AppSettings, AutocompleteSuggestion, Bookmark, DownloadState, ExtensionInfo, GroupId, IpcCommand, SearchEngine, SidePanelKind, Split, TabGroup, TabId,
    TabSleepState, TabSummary, UiEvent, UpdateStage, NEWTAB_URL,
};

/// As many bookmarks as the bar has at most.
const MOST_MARKS: usize = 40;
/// Extensions beside the address bar.
const MOST_EXTENSIONS: usize = 6;
/// Longest name of a site that is shown in full.
const MAX_HOST: usize = 50;
const MOST_SUGGESTIONS: usize = 8;
const INSECURE: &str = "brave://insecure/";

/// A small picture beside a name.
#[derive(Debug, Clone, PartialEq)]
pub enum Icon {
    /// One of the symbols in `chrome.html`.
    Glyph(&'static str),
    /// The address of a picture, and what to draw if it cannot be read.
    Picture(String, char, usize),
    /// The first letter, in one of the accent colours.
    Letter(char, usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub icon: Icon,
    pub main: String,
    pub sub: String,
    /// What the address bar says while it is chosen.
    pub fill: Option<String>,
    pub goal: Goal,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Goal {
    Go(String),
    Switch(TabId),
}

pub struct State {
    pub is_private: bool,
    pub is_maximized: bool,
    pub is_fullscreen: bool,
    pub tabs: Vec<TabSummary>,
    pub groups: Vec<TabGroup>,
    splits: Vec<Split<TabId>>,
    pub active: Option<TabId>,
    pub is_bookmarked: bool,
    pub panel: SidePanelKind,
    pub settings: AppSettings,
    zoom: u16,
    keys: Vec<(String, String, Vec<String>)>,
    /// Those of the bar, the oldest first.
    pub marks: Vec<Bookmark>,
    pub has_downloads: bool,
    /// How far they are, while there are some.
    pub loaded: Option<f32>,
    pub extensions: Vec<ExtensionInfo>,
    can_extend: bool,
    /// The extension that is being fetched from the store.
    adding: String,
    pub has_logins: bool,
    pub is_gaming: bool,
    update: Option<String>,
    icons: HashMap<String, String>,
    /// By the site below it, for websites that have no icon themselves.
    icons_below: HashMap<String, String>,
    pub shots: HashMap<TabId, String>,
    costs: HashMap<TabId, f32>,
    /// The popups of the page below that are open.
    pub open: Vec<String>,
}

/// What an event changed.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Changed {
    pub anything: bool,
    /// Another tab is the one in use.
    pub switched: bool,
    pub look: bool,
}

const SAME: Changed = Changed { anything: false, switched: false, look: false };
const MORE: Changed = Changed { anything: true, ..SAME };

impl State {
    pub fn new(is_private: bool, settings: AppSettings) -> Self {
        Self {
            is_private,
            is_maximized: false,
            is_fullscreen: false,
            tabs: Vec::new(),
            groups: Vec::new(),
            splits: Vec::new(),
            active: None,
            is_bookmarked: false,
            panel: SidePanelKind::None,
            zoom: settings.zoom_percent,
            settings,
            keys: crate::shortcuts::catalog(),
            marks: Vec::new(),
            has_downloads: false,
            loaded: None,
            extensions: Vec::new(),
            can_extend: false,
            adding: String::new(),
            has_logins: false,
            is_gaming: false,
            update: None,
            icons: HashMap::new(),
            icons_below: HashMap::new(),
            shots: HashMap::new(),
            costs: HashMap::new(),
            open: Vec::new(),
        }
    }

    pub fn take(&mut self, event: &UiEvent) -> Changed {
        use UiEvent as E;
        match event {
            E::InitState {
                is_maximized, tabs, groups, splits, active_tab_id, side_panel, settings, site_icons, zoom_percent, is_fullscreen,
                is_current_bookmarked, ..
            } => {
                self.is_maximized = *is_maximized;
                self.is_fullscreen = *is_fullscreen;
                self.zoom = *zoom_percent;
                self.panel = *side_panel;
                self.settings = settings.clone();
                self.icons = site_icons.clone();
                self.find_below();
                let switched = self.take_tabs(tabs, groups, splits, *active_tab_id, *is_current_bookmarked);
                Changed { anything: true, switched, look: true }
            }
            E::TabsUpdated { tabs, groups, splits, active_tab_id, is_current_bookmarked } => {
                let same_tabs = self.tabs.len() == tabs.len() && self.tabs.iter().zip(tabs).all(|(old, new)| *old == named(new));
                let about = (groups, splits, *active_tab_id, *is_current_bookmarked);
                if same_tabs && about == (&self.groups, &self.splits, self.active, self.is_bookmarked) {
                    return SAME;
                }
                let switched = self.take_tabs(tabs, groups, splits, *active_tab_id, *is_current_bookmarked);
                Changed { switched, ..MORE }
            }
            E::TabUpdated { tab, is_current_bookmarked } => {
                let is_bookmarked = is_current_bookmarked.unwrap_or(self.is_bookmarked);
                let was_bookmarked = std::mem::replace(&mut self.is_bookmarked, is_bookmarked);
                match self.tabs.iter_mut().find(|t| t.id == tab.id) {
                    Some(old) => {
                        let tab = named(tab);
                        let is_same = *old == tab && is_bookmarked == was_bookmarked;
                        *old = tab;
                        if is_same { SAME } else { MORE }
                    }
                    None => SAME,
                }
            }
            E::ShieldsUpdated { tab_id, domain, level, tab_blocked, .. } => match self.tabs.iter_mut().find(|t| t.id == *tab_id) {
                Some(tab) => {
                    tab.shields_blocked = *tab_blocked;
                    if !domain.is_empty() {
                        tab.shields_enabled = *level != Level::Off;
                    }
                    MORE
                }
                None => SAME,
            },
            E::IconKept { host, icon } => {
                self.icons.insert(host.clone(), icon.clone());
                self.find_below();
                MORE
            }
            E::SiteIcons { icons } => {
                self.icons = icons.clone();
                self.find_below();
                MORE
            }
            E::BookmarksList { bookmarks, is_current_bookmarked } => {
                self.marks = bookmarks.iter().rev().take(MOST_MARKS).cloned().collect();
                self.is_bookmarked = *is_current_bookmarked;
                MORE
            }
            E::SidePanelChanged { panel } => {
                self.panel = *panel;
                MORE
            }
            E::SettingsUpdated { settings, .. } => {
                self.settings = settings.clone();
                Changed { look: true, ..MORE }
            }
            E::WindowStateChanged { is_maximized } => {
                self.is_maximized = *is_maximized;
                MORE
            }
            E::FullscreenChanged { is_fullscreen } => {
                self.is_fullscreen = *is_fullscreen;
                MORE
            }
            E::ZoomChanged { zoom_percent } => {
                self.zoom = *zoom_percent;
                MORE
            }
            E::DownloadsList { downloads } => {
                self.has_downloads = !downloads.is_empty();
                let busy = || downloads.iter().filter(|d| d.state == DownloadState::InProgress);
                let (done, all) = busy()
                    .filter(|d| d.total_bytes > 0)
                    .fold((0, 0), |(done, all), d| (done + d.received_bytes, all + d.total_bytes));
                let share = if all > 0 { (done as f32 / all as f32).clamp(0.05, 1.0) } else { 1.0 };
                self.loaded = busy().next().map(|_| share);
                MORE
            }
            E::ExtensionsList { extensions, webview_extensions_supported, .. } => {
                self.extensions = extensions.iter().filter(|x| !x.is_builtin).cloned().collect();
                self.can_extend = *webview_extensions_supported;
                self.adding.clear();
                MORE
            }
            E::AskInstall { .. } => {
                self.adding.clear();
                MORE
            }
            E::PageLogins { tab_id, logins } if Some(*tab_id) == self.active => {
                self.has_logins = !logins.is_empty();
                MORE
            }
            E::Gaming { is_on, .. } => {
                self.is_gaming = *is_on;
                MORE
            }
            E::UpdateStatus { status } => {
                let version = status.version.clone().unwrap_or_default();
                self.update = match status.stage {
                    UpdateStage::Available => Some(format!("Version {version} is here")),
                    UpdateStage::Ready => Some(format!("Version {version} is ready").replace("  ", " ")),
                    _ => None,
                };
                MORE
            }
            E::TabCaptured { tab_id, image } => {
                self.shots.insert(*tab_id, image.clone());
                SAME
            }
            E::TabResources { tabs, .. } => {
                self.costs = tabs.iter().map(|t| (t.tab_id, t.memory_mb)).collect();
                SAME
            }
            _ => SAME,
        }
    }

    fn take_tabs(&mut self, tabs: &[TabSummary], groups: &[TabGroup], splits: &[Split<TabId>], active: Option<TabId>, is_bookmarked: bool) -> bool {
        let switched = self.active != active;
        self.tabs = tabs.iter().map(named).collect();
        self.groups = groups.to_vec();
        self.splits = splits.to_vec();
        self.active = active;
        self.is_bookmarked = is_bookmarked;
        self.shots.retain(|id, _| tabs.iter().any(|t| t.id == *id));
        switched
    }

    fn find_below(&mut self) {
        self.icons_below.clear();
        for (known, icon) in &self.icons {
            for (at, _) in known.match_indices('.') {
                self.icons_below.entry(known[at + 1..].to_string()).or_insert_with(|| icon.clone());
            }
        }
    }

    // ------------------------------------------------------------------ tabs

    pub fn tab(&self, id: TabId) -> Option<&TabSummary> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn current(&self) -> Option<&TabSummary> {
        self.tab(self.active?)
    }

    pub fn url(&self) -> &str {
        self.current().map_or(NEWTAB_URL, |t| &t.url)
    }

    pub fn group(&self, id: GroupId) -> Option<&TabGroup> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn members(&self, id: GroupId) -> impl Iterator<Item = &TabSummary> {
        self.tabs.iter().filter(move |t| t.group == Some(id))
    }

    /// Hidden behind the label of its group.
    pub fn is_folded(&self, tab: &TabSummary) -> bool {
        Some(tab.id) != self.active && tab.group.and_then(|g| self.group(g)).is_some_and(|g| g.collapsed)
    }

    pub fn split(&self) -> Option<&Split<TabId>> {
        let active = self.active?;
        self.splits.iter().find(|s| s.left == active || s.right == active)
    }

    pub fn is_split(&self, id: TabId) -> bool {
        self.splits.iter().any(|s| s.left == id || s.right == id)
    }

    /// The tabs whose pages are on screen.
    pub fn shown(&self) -> Vec<TabId> {
        self.split().map_or_else(|| self.active.into_iter().collect(), |s| vec![s.left, s.right])
    }

    /// A website rather than a page of the browser.
    pub fn is_on_page(&self) -> bool {
        !is_builtin(self.url())
    }

    // ------------------------------------------------------------------ icons

    fn known_icon(&self, host: &str) -> Option<&String> {
        self.icons.get(host).or_else(|| self.icons_below.get(host))
    }

    pub fn site_icon(&self, url: &str, own: Option<&str>) -> Icon {
        let host = host_of(url);
        let (letter, color) = (first_letter(&host), color_of(&host));
        if let Some(picture) = own.or_else(|| self.known_icon(&host).map(String::as_str)) {
            return Icon::Picture(picture.to_string(), letter, color);
        }
        mark_of(&host).map_or(Icon::Letter(letter, color), Icon::Glyph)
    }

    /// Nothing but the letter is known for it.
    pub fn lacks_icon(&self, url: &str) -> bool {
        is_web(url) && matches!(self.site_icon(url, None), Icon::Letter(..))
    }

    pub fn tab_icon(&self, tab: &TabSummary) -> Icon {
        let url = tab.url.as_str();
        if is_newtab(url) {
            Icon::Glyph("i-window")
        } else if let Some(glyph) = page_icon(url) {
            Icon::Glyph(glyph)
        } else if url.starts_with(INSECURE) {
            Icon::Glyph("i-warning")
        } else {
            self.site_icon(url, tab.favicon.as_deref())
        }
    }

    pub fn extension_icon(&self, x: &ExtensionInfo) -> Icon {
        let letter = first_letter(&x.name);
        x.icon.as_ref().map_or(Icon::Letter(letter, 0), |icon| Icon::Picture(icon.clone(), letter, 0))
    }

    /// Those with a button of their own.
    pub fn pinned_extensions(&self) -> Vec<&ExtensionInfo> {
        let is_shown = |x: &&ExtensionInfo| !self.is_private && x.enabled && self.settings.pinned_extensions.contains(&x.id);
        self.extensions.iter().filter(is_shown).take(MOST_EXTENSIONS).collect()
    }

    // ------------------------------------------------------------------ the address

    /// The name of the website and what comes after it, which is less important.
    pub fn address(&self) -> (String, String) {
        let is_loading = self.current().is_some_and(|t| t.is_loading);
        address_parts(self.url(), is_loading)
    }

    /// What there is to change when the address bar is pressed.
    pub fn full_address(&self) -> String {
        let url = self.url();
        if is_newtab(url) || (url == "about:blank" && self.current().is_some_and(|t| t.is_loading)) {
            return String::new();
        }
        url.strip_prefix(INSECURE).unwrap_or(url).to_string()
    }

    pub fn hint(&self) -> String {
        format!("Search {} or enter an address", self.engine_name())
    }

    fn engine_name(&self) -> &'static str {
        match self.settings.search_engine {
            SearchEngine::Brave => "Brave Search",
            SearchEngine::DuckDuckGo => "DuckDuckGo",
            SearchEngine::Bing => "Bing",
            SearchEngine::Ecosia => "Ecosia",
            SearchEngine::Startpage => "Startpage",
            SearchEngine::Custom(_) => "your search engine",
            SearchEngine::Google => "Google",
        }
    }

    fn engine_icon(&self) -> &'static str {
        match self.settings.search_engine {
            SearchEngine::Brave => "e-brave",
            SearchEngine::DuckDuckGo => "e-duck_duck_go",
            SearchEngine::Bing => "e-bing",
            SearchEngine::Ecosia => "e-ecosia",
            SearchEngine::Startpage => "e-startpage",
            SearchEngine::Custom(_) => "i-globe",
            SearchEngine::Google => "e-google",
        }
    }

    /// The icon in front of the address, whether it warns, and whether it is the engine's.
    pub fn address_icon(&self, typed: Option<&str>) -> (&'static str, bool, bool) {
        let url = self.url();
        if let Some(typed) = typed.filter(|t| !t.trim().is_empty()) {
            return if looks_like_address(typed) { ("i-globe", false, false) } else { (self.engine_icon(), false, true) };
        }
        if is_newtab(url) {
            (self.engine_icon(), false, true)
        } else if !self.is_on_page() {
            (page_icon(url).unwrap_or("i-warning"), false, false)
        } else if url.starts_with("http:") {
            ("i-warning", true, false)
        } else {
            ("i-lock", false, false)
        }
    }

    /// What to offer for `text`. The engine's own list is in `found`.
    pub fn suggest(&self, text: &str, found: &[AutocompleteSuggestion]) -> Vec<Suggestion> {
        let words = text.split_once(' ').filter(|(word, rest)| !word.is_empty() && !rest.trim().is_empty());
        let keyword = words.and_then(|(word, rest)| {
            let known = self.settings.search_keywords.iter().find(|k| k.keyword.eq_ignore_ascii_case(word))?;
            Some((known, rest))
        });
        let first = |icon, main: &str, sub| Suggestion { icon, main: main.to_string(), sub, fill: None, goal: Goal::Go(text.to_string()) };
        let mut items = vec![match keyword {
            Some((known, rest)) => first(self.site_icon(&known.url, None), rest, format!("Search {}", known.name)),
            None if looks_like_address(text) => first(Icon::Glyph("i-globe"), text, "Go to address".to_string()),
            None => first(Icon::Glyph(self.engine_icon()), text, format!("Search {}", self.engine_name())),
        }];
        let needle = text.to_lowercase();
        let mut known = Vec::new();
        for tab in &self.tabs {
            if items.len() > 2 || Some(tab.id) == self.active || is_newtab(&tab.url) {
                continue;
            }
            if format!("{} {}", tab.title, tab.url).to_lowercase().contains(&needle) {
                known.push(tab.url.as_str());
                items.push(Suggestion {
                    icon: self.site_icon(&tab.url, tab.favicon.as_deref()),
                    main: tab.title.clone(),
                    sub: "Switch to this tab".to_string(),
                    fill: None,
                    goal: Goal::Switch(tab.id),
                });
            }
        }
        for s in found {
            if items.len() >= MOST_SUGGESTIONS {
                break;
            }
            if s.url == text || known.contains(&s.url.as_str()) {
                continue;
            }
            known.push(&s.url);
            items.push(Suggestion {
                icon: self.site_icon(&s.url, None),
                main: s.title.clone(),
                sub: short_url(&s.url).to_string(),
                fill: Some(s.url.clone()),
                goal: Goal::Go(s.url.clone()),
            });
        }
        items
    }

    // ------------------------------------------------------------------ the toolbar

    /// The extension whose page in the store is open, and what the button for it says.
    pub fn add_this(&self) -> Option<(String, &'static str, bool)> {
        if self.is_private || !self.can_extend {
            return None;
        }
        let url = Url::parse(self.url()).ok().filter(|u| u.host_str() == Some("chromewebstore.google.com"))?;
        let path = url.path().strip_prefix("/detail/")?;
        let id = path.split('/').find(|part| part.len() == 32 && part.bytes().all(|b| (b'a'..=b'p').contains(&b)))?;
        let (label, is_ready) = if self.extensions.iter().any(|x| x.id == id) {
            ("Added", false)
        } else if self.adding == id {
            ("Fetching…", false)
        } else {
            ("Add to Brave Rust", true)
        };
        Some((id.to_string(), label, is_ready))
    }

    pub fn start_adding(&mut self, id: &str) {
        self.adding = id.to_string();
    }

    pub fn zoom_label(&self) -> Option<String> {
        (self.zoom != 100 || self.is_open("zoom")).then(|| format!("{}%", self.zoom))
    }

    pub fn is_open(&self, popup: &str) -> bool {
        self.open.iter().any(|o| o == popup)
    }

    /// Whether the Shields are there and up, and how much they stopped.
    pub fn shields(&self) -> Option<(bool, String)> {
        let tab = self.current().filter(|t| is_web(&t.url))?;
        let count = match tab.shields_blocked {
            0 => String::new(),
            n if n > 999 => "999+".to_string(),
            n => n.to_string(),
        };
        Some((tab.shields_enabled, if tab.shields_enabled { count } else { String::new() }))
    }

    /// The first key that runs a command, as it is shown.
    fn key_of(&self, id: &str) -> Option<String> {
        let own = &self.settings.shortcuts;
        let keys = match own.get(id) {
            Some(keys) => Some(keys.as_str()).filter(|k| !k.is_empty()),
            None => {
                let (.., keys) = self.keys.iter().find(|(known, ..)| known == id)?;
                keys.iter().map(String::as_str).find(|k| !own.values().any(|taken| taken == k))
            }
        }?;
        let name = |key: &str| match key {
            "Plus" => "+".to_string(),
            "Comma" => ",".to_string(),
            "Minus" => "−".to_string(),
            "Period" => ".".to_string(),
            "Slash" => "/".to_string(),
            "Left" => "←".to_string(),
            "Right" => "→".to_string(),
            "Up" => "↑".to_string(),
            "Down" => "↓".to_string(),
            _ => key.to_string(),
        };
        Some(keys.split('+').map(name).collect::<Vec<_>>().join("+"))
    }

    /// What a thing is called, and its key if it has one.
    pub fn label(&self, spot: Spot) -> (String, Option<String>) {
        let current = self.current();
        let is_loading = current.is_some_and(|t| t.is_loading);
        let (name, key) = match spot {
            Spot::Tab(id) => return (self.tab(id).map(title_of).unwrap_or_default(), None),
            Spot::CloseTab(id) if self.tab(id).is_some_and(|t| t.is_locked) => ("Locked. Click to unlock", ""),
            Spot::CloseTab(_) => ("Close tab", ""),
            Spot::Sound(id) if self.tab(id).is_some_and(|t| t.is_muted) => ("Unmute tab", ""),
            Spot::Sound(_) => ("Mute tab", ""),
            Spot::Group(id) => {
                let count = self.members(id).count();
                let name = self.group(id).map(|g| g.name.as_str()).filter(|n| !n.is_empty()).unwrap_or("Group");
                return (format!("{name}, {count} {}", if count == 1 { "tab" } else { "tabs" }), None);
            }
            Spot::NewTab => ("New tab", "new_tab"),
            Spot::TabSearch | Spot::Foot(0) => ("Tabs and sessions", "search_tabs"),
            Spot::Foot(1) => ("Bookmarks", "bookmarks"),
            Spot::Foot(2) => ("History", "history"),
            Spot::Foot(3) => ("Downloads", "downloads"),
            Spot::Foot(_) => ("Settings", "settings"),
            Spot::Sidebar if self.settings.sidebar_collapsed => ("Expand sidebar", "sidebar"),
            Spot::Sidebar => ("Collapse sidebar", "sidebar"),
            Spot::Back => ("Back", "back"),
            Spot::Forward => ("Forward", "forward"),
            Spot::Home => ("Home", ""),
            Spot::Reload if is_loading => ("Stop loading", "reload"),
            Spot::Reload => ("Reload", "reload"),
            Spot::Star if self.is_bookmarked => ("Remove bookmark", "bookmark"),
            Spot::Star => ("Bookmark this page", "bookmark"),
            Spot::Address => ("Search or enter an address", ""),
            Spot::Engine => ("Change search engine", ""),
            Spot::AddThis => (self.add_this().map_or("", |(_, label, _)| label), ""),
            Spot::Zoom => ("Page zoom", ""),
            Spot::Shields => {
                let here = current.map_or(0, |t| t.shields_blocked);
                let is_up = current.is_some_and(|t| t.shields_enabled);
                let name = if is_up { format!("Shields: {here} blocked on this page") } else { "Shields are off for this site".to_string() };
                return (name, None);
            }
            Spot::Split => ("Split view", ""),
            Spot::Logins => ("Saved logins for this site", ""),
            Spot::Downloads => ("Downloads", "downloads"),
            Spot::Extension(at) => {
                let name = self.pinned_extensions().get(usize::from(at)).map(|x| x.name.clone());
                return (name.unwrap_or_default(), None);
            }
            Spot::Extensions => ("Extensions", ""),
            Spot::Gaming => ("Gaming mode is on", ""),
            Spot::Menu => match &self.update {
                Some(news) => return (format!("Menu. {news}"), None),
                None => ("Menu", ""),
            },
            Spot::Minimize => ("Minimize", ""),
            Spot::Maximize if self.is_maximized => ("Restore", ""),
            Spot::Maximize => ("Maximize", ""),
            Spot::Close => ("Close", ""),
            Spot::Bookmark(id) => {
                let title = self.marks.iter().find(|b| b.id == id).map(|b| b.title.clone());
                return (title.unwrap_or_default(), None);
            }
            Spot::AllBookmarks => ("All bookmarks", "bookmarks"),
        };
        (name.to_string(), self.key_of(key))
    }

    /// What appears beside the pointer after a while.
    pub fn tip(&self, spot: Spot) -> Option<String> {
        match spot {
            Spot::Tab(_) if self.settings.tabs.tab_previews => None,
            Spot::Bookmark(id) => self.marks.iter().find(|b| b.id == id).map(|b| b.url.clone()),
            Spot::Address => {
                let is_open = self.is_on_page() && self.url().starts_with("http:");
                is_open.then(|| "Not secure: others on the network can read this page".to_string())
            }
            Spot::AddThis => None,
            _ => Some(match self.label(spot) {
                (name, Some(key)) => format!("{name} ({key})"),
                (name, None) => name,
            }),
        }
        .filter(|t| !t.is_empty())
    }

    pub fn has_news(&self) -> bool {
        self.update.is_some()
    }

    pub fn is_off(&self, spot: Spot) -> bool {
        let current = self.current();
        match spot {
            Spot::Back => !current.is_some_and(|t| t.can_go_back),
            Spot::Forward => !current.is_some_and(|t| t.can_go_forward),
            Spot::Reload => !self.is_on_page(),
            Spot::AddThis => self.add_this().is_some_and(|(.., is_ready)| !is_ready),
            _ => false,
        }
    }

    /// Looks pressed, as what it opens is open.
    pub fn is_on(&self, spot: Spot) -> bool {
        match spot {
            Spot::TabSearch | Spot::Foot(0) => self.panel == SidePanelKind::Tabs,
            Spot::Foot(1) => self.panel == SidePanelKind::Bookmarks,
            Spot::Star => self.is_bookmarked,
            _ => popup_of(spot).is_some_and(|name| self.is_open(name)),
        }
    }

    /// What pressing a button tells the browser right away. The rest opens something.
    pub fn command(&self, spot: Spot) -> Option<IpcCommand> {
        use IpcCommand as C;
        let page = |page: &str| C::OpenBuiltin { page: page.to_string(), section: String::new() };
        let panel = |panel| C::ToggleSidePanel { panel };
        Some(match spot {
            Spot::NewTab => C::NewTab { url: None, background: false, index: None },
            Spot::TabSearch | Spot::Foot(0) => panel(SidePanelKind::Tabs),
            Spot::Foot(1) | Spot::AllBookmarks => panel(SidePanelKind::Bookmarks),
            Spot::Foot(2) => page("history"),
            Spot::Foot(3) => page("downloads"),
            Spot::Foot(_) => page("settings"),
            Spot::Sidebar => C::UpdateSettings {
                settings: serde_json::json!({ "sidebar_collapsed": !self.settings.sidebar_collapsed }),
            },
            Spot::Back => C::GoBack,
            Spot::Forward => C::GoForward,
            Spot::Reload if self.current().is_some_and(|t| t.is_loading) => C::StopLoading,
            Spot::Reload => C::Reload,
            Spot::Star => C::ToggleCurrentBookmark,
            Spot::Minimize => C::MinimizeWindow,
            Spot::Maximize => C::ToggleMaximizeWindow,
            Spot::Close => C::CloseWindow,
            Spot::CloseTab(id) if self.tab(id).is_some_and(|t| t.is_locked) => C::ToggleLockTab { tab_id: id },
            Spot::CloseTab(id) => C::CloseTab { tab_id: id },
            Spot::Sound(id) => C::ToggleMuteTab { tab_id: id },
            _ => return None,
        })
    }

    /// The lines of the small view of a tab: its title, its website, and how it is.
    pub fn preview(&self, id: TabId) -> Option<[String; 3]> {
        let tab = self.tab(id)?;
        let site = if is_builtin(&tab.url) { String::new() } else { host_of(&tab.url) };
        let cost = self.costs.get(&id).filter(|_| self.panel == SidePanelKind::Tabs && tab.sleep_state != TabSleepState::Unloaded);
        let parts = [
            (tab.sleep_state != TabSleepState::Active).then(|| "Asleep".to_string()),
            (tab.is_audible && !tab.is_muted).then(|| "Playing sound".to_string()),
            tab.is_muted.then(|| "Muted".to_string()),
            tab.is_locked.then(|| "Locked".to_string()),
            cost.map(|mb| if *mb >= 1000.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") }),
        ];
        let state = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        Some([tab.title.clone(), site, state])
    }
}

/// What opens below a button, as `chrome.html` calls it.
pub fn popup_of(spot: Spot) -> Option<&'static str> {
    Some(match spot {
        Spot::Menu => "menu",
        Spot::Shields => "shields",
        Spot::Zoom => "zoom",
        Spot::Logins => "logins",
        Spot::Extensions => "extensions",
        Spot::Downloads => "downloads",
        Spot::Gaming => "performance",
        Spot::Split => "split",
        Spot::Engine => "engine",
        _ => return None,
    })
}

fn named(tab: &TabSummary) -> TabSummary {
    let mut tab = tab.clone();
    if is_newtab(&tab.url) {
        tab.title = "New tab".to_string();
    }
    tab
}

pub fn title_of(tab: &TabSummary) -> String {
    if tab.title.is_empty() { short_url(&tab.url).to_string() } else { tab.title.clone() }
}

pub fn is_web(url: &str) -> bool {
    let start = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    start.starts_with("http://") || start == "https://"
}

fn is_newtab(url: &str) -> bool {
    url.is_empty() || url == NEWTAB_URL
}

fn page_icon(url: &str) -> Option<&'static str> {
    let page = url.strip_prefix("brave://")?.split('/').next()?;
    Some(match page.to_ascii_lowercase().as_str() {
        "settings" => "i-settings",
        "history" => "i-history",
        "downloads" => "i-download",
        "extensions" => "i-puzzle",
        "passwords" => "i-key",
        "privacy" => "i-shield",
        "welcome" => "i-star",
        _ => return None,
    })
}

pub fn is_builtin(url: &str) -> bool {
    is_newtab(url) || url.starts_with(INSECURE) || page_icon(url).is_some()
}

pub fn host_of(url: &str) -> String {
    let host = Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
    host.strip_prefix("www.").map(str::to_string).unwrap_or(host)
}

pub fn short_url(url: &str) -> &str {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let rest = if rest.len() == url.len() { rest } else { rest.strip_prefix("www.").unwrap_or(rest) };
    rest.strip_suffix('/').unwrap_or(rest)
}

fn first_letter(name: &str) -> char {
    name.chars().next().unwrap_or('?').to_uppercase().next().unwrap_or('?')
}

/// Always the same one of the accent colours for the same text, as in `core.js`.
fn color_of(text: &str) -> usize {
    (text.chars().fold(7u32, |sum, c| sum.wrapping_mul(31).wrapping_add(c as u32)) % 8) as usize
}

/// Websites with a mark of their own in `chrome.html`.
fn mark_of(host: &str) -> Option<&'static str> {
    let known = |host: &str| {
        Some(match host {
            "youtube.com" => "m-youtube",
            "github.com" => "m-github",
            "wikipedia.org" => "m-wikipedia",
            "rust-lang.org" => "m-rust",
            "search.brave.com" => "e-brave",
            "google.com" => "e-google",
            "duckduckgo.com" => "e-duck_duck_go",
            _ => return None,
        })
    };
    known(host).or_else(|| {
        let (part, rest) = host.split_once('.')?;
        let is_same = ["www", "m", "doc", "docs"].contains(&part) || (part.len() == 2 && part.bytes().all(|b| b.is_ascii_lowercase()));
        known(rest).filter(|_| is_same && !rest.starts_with("google"))
    })
}

/// The same rule of thumb as in `config.rs` and `toolbar.js`.
pub fn looks_like_address(text: &str) -> bool {
    if text.is_empty() || text.contains(char::is_whitespace) {
        return false;
    }
    if let Some((scheme, _)) = text.split_once("://") {
        let mut signs = scheme.chars();
        return signs.next().is_some_and(|c| c.is_ascii_alphabetic()) && signs.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    }
    let end = text.find(['/', '?', '#']).unwrap_or(text.len());
    let host = &text[..end];
    if host.contains('@') {
        return false;
    }
    let (name, port) = host.split_once(':').unwrap_or((host, "0"));
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let numbers: Vec<&str> = name.split('.').collect();
    let is_number = |n: &&str| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit());
    if name.eq_ignore_ascii_case("localhost") || (numbers.len() == 4 && numbers.iter().all(is_number)) {
        return !matches!(text[end..].chars().next(), Some('?' | '#'));
    }
    name.rsplit_once('.').is_some_and(|(before, last)| {
        !before.is_empty() && last.len() >= 2 && last.bytes().all(|b| b.is_ascii_alphabetic())
    })
}

/// Characters that cannot be seen, or that turn the others around.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || c.is_whitespace()
        || matches!(c as u32,
            0xad | 0x34f | 0x600..=0x605 | 0x61c | 0x6dd | 0x70f | 0x890..=0x891 | 0x8e2 | 0x115f..=0x1160 | 0x17b4..=0x17b5
            | 0x180b..=0x180f | 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x206f | 0x2800 | 0x3164 | 0xe000..=0xf8ff
            | 0xfe00..=0xfe0f | 0xfeff | 0xffa0 | 0xfff0..=0xffff | 0x110bd | 0x110cd | 0x13430..=0x1345f | 0x1bca0..=0x1bca3
            | 0x1d173..=0x1d17a | 0xe0000..=0x10ffff)
}

/// `%C3%A4` as `ä`, but nothing that has a meaning in an address, and nothing that could
/// push the website out of sight.
fn readable(part: &str) -> String {
    let mut bytes = Vec::with_capacity(part.len());
    let mut rest = part.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let code = (first == b'%').then(|| after.get(..2)).flatten();
        let code = code.and_then(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok());
        match code {
            Some(code) if !b";/?:@&=+$,#%".contains(&code) => {
                bytes.push(code);
                rest = &after[2..];
            }
            _ => {
                bytes.push(first);
                rest = after;
            }
        }
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return part.to_string();
    };
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) {
            let mut units = [0; 4];
            c.encode_utf8(&mut units).bytes().for_each(|b| out += &format!("%{b:02X}"));
        } else {
            out.push(c);
        }
    }
    out
}

fn address_parts(url: &str, is_loading: bool) -> (String, String) {
    let url = url.strip_prefix(INSECURE).unwrap_or(url);
    // A window that a page has opened shows no address before its site is there.
    if url == "about:blank" && is_loading {
        return Default::default();
    }
    let parsed = if page_icon(url).is_some() { None } else { Url::parse(url).ok() };
    let Some(host) = parsed.as_ref().and_then(Url::host_str).filter(|h| !h.is_empty()) else {
        return (url.to_string(), String::new());
    };
    let host = match parsed.as_ref().and_then(Url::port) {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    let rest = url.find(&host).map_or("", |at| &url[at + host.len()..]);
    let tail = if rest == "/" { String::new() } else { readable(rest) };
    let host = host.strip_prefix("www.").unwrap_or(&host);
    // The end of a long name says whose site it is.
    let signs: Vec<char> = host.chars().collect();
    let name = match signs.len() {
        n if n > MAX_HOST => std::iter::once('…').chain(signs[n + 1 - MAX_HOST..].iter().copied()).collect(),
        _ => host.to_string(),
    };
    (name, tail)
}

/// The rest of the name of a website that begins with what was typed.
pub fn completion(typed: &str, found: &[AutocompleteSuggestion]) -> Option<String> {
    if typed.is_empty() || typed.contains(|c: char| c.is_whitespace() || c == '/') {
        return None;
    }
    let start = typed.to_lowercase();
    found.iter().map(|s| host_of(&s.url)).find_map(|host| {
        let rest = host.strip_prefix(start.as_str())?;
        (!rest.is_empty()).then(|| rest.to_string())
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::types::AutocompleteSource;

    pub fn tab(id: u64, url: &str) -> TabSummary {
        TabSummary {
            id: TabId(id),
            title: format!("Page {id}"),
            url: url.to_string(),
            favicon: None,
            is_active: false,
            is_loading: false,
            is_audible: false,
            is_muted: false,
            is_pinned: false,
            is_locked: false,
            group: None,
            can_go_back: false,
            can_go_forward: false,
            sleep_state: TabSleepState::Active,
            shields_blocked: 0,
            shields_enabled: true,
        }
    }

    pub fn state(urls: &[&str]) -> State {
        let mut state = State::new(false, AppSettings::default());
        state.take(&UiEvent::TabsUpdated {
            tabs: urls.iter().enumerate().map(|(i, url)| tab(i as u64 + 1, url)).collect(),
            groups: Vec::new(),
            splits: Vec::new(),
            active_tab_id: Some(TabId(1)),
            is_current_bookmarked: false,
        });
        state
    }

    fn found(url: &str) -> AutocompleteSuggestion {
        AutocompleteSuggestion { title: url.to_uppercase(), url: url.to_string(), source: AutocompleteSource::History, score: 1 }
    }

    #[test]
    fn hearing_the_same_again_changes_nothing() {
        let mut state = state(&["https://a.example/", NEWTAB_URL]);
        let all = |title: &str| UiEvent::TabsUpdated {
            tabs: vec![TabSummary { title: title.to_string(), ..tab(1, "https://a.example/") }, tab(2, NEWTAB_URL)],
            groups: Vec::new(),
            splits: Vec::new(),
            active_tab_id: Some(TabId(1)),
            is_current_bookmarked: false,
        };
        assert!(!state.take(&all("Page 1")).anything);
        assert!(state.take(&all("Another")).anything);
        let one = |is_current_bookmarked| UiEvent::TabUpdated { tab: tab(1, "https://a.example/"), is_current_bookmarked };
        assert!(state.take(&one(None)).anything);
        assert!(!state.take(&one(Some(false))).anything);
        assert!(state.take(&one(Some(true))).anything);
    }

    #[test]
    fn addresses_show_whose_site_it_is() {
        let shown = |url| address_parts(url, false);
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(shown("https://www.example.com/"), pair("example.com", ""));
        assert_eq!(shown("http://localhost:8080/a%20b?x=%C3%A4"), pair("localhost:8080", "/a%20b?x=ä"));
        // An address must not look like another one.
        assert_eq!(shown("https://evil.example/%E2%80%AEmoc.elgoog"), pair("evil.example", "/%E2%80%AEmoc.elgoog"));
        assert_eq!(shown("https://evil.example/%2Fgoogle.com%3F"), pair("evil.example", "/%2Fgoogle.com%3F"));
        assert_eq!(shown("https://x.example/%FF%C3%A4"), pair("x.example", "/%FF%C3%A4"));
        let long = format!("https://{}.evil.example/", "a".repeat(60));
        let (name, _) = shown(&long);
        assert!(name.chars().count() == 50 && name.starts_with('…') && name.ends_with(".evil.example"));
        assert_eq!(shown("brave://settings/privacy"), pair("brave://settings/privacy", ""));
        assert_eq!(shown("brave://insecure/http://a.example/b"), pair("a.example", "/b"));
        assert_eq!(address_parts("about:blank", true), pair("", ""));
    }

    #[test]
    fn what_is_typed_is_an_address_or_a_search() {
        for address in ["example.com", "localhost", "localhost:80/x", "1.2.3.4", "https://a", "a.example/b c".split(' ').next().unwrap(), "x.de?q"] {
            assert!(looks_like_address(address), "{address}");
        }
        for search in ["", "rust", "what is a.com", "a@b.com", "1.2", "3.14159", "node.js:", ".com", "a.b1"] {
            assert!(!looks_like_address(search), "{search}");
        }
    }

    #[test]
    fn suggestions_begin_with_what_was_typed() {
        let state = state(&["brave://newtab", "https://rust-lang.org/", "https://other.example/rust"]);
        let all = state.suggest("rust", &[found("https://rust-lang.org/"), found("https://rustup.rs/")]);
        assert_eq!(all[0].goal, Goal::Go("rust".to_string()));
        assert_eq!(all[0].sub, "Search Google");
        assert_eq!((&all[1].goal, &all[2].goal), (&Goal::Switch(TabId(2)), &Goal::Switch(TabId(3))));
        assert_eq!(all.len(), 4, "what is open already is not offered twice");
        assert_eq!(all[3].sub, "rustup.rs");
        assert_eq!(state.suggest("rustup.rs", &[])[0].sub, "Go to address");
        let many: Vec<_> = (0..20).map(|i| found(&format!("https://{i}.example/"))).collect();
        assert_eq!(state.suggest("x", &many).len(), 8);
        assert_eq!(completion("Rus", &[found("https://www.rustup.rs/")]).as_deref(), Some("tup.rs"));
        assert_eq!(completion("rustup.rs", &[found("https://rustup.rs/")]), None);
    }

    #[test]
    fn websites_have_icons_or_letters() {
        let mut state = state(&["https://docs.example.com/"]);
        assert_eq!(state.site_icon("https://docs.example.com/", None), Icon::Letter('D', color_of("docs.example.com")));
        state.take(&UiEvent::IconKept { host: "mail.example.com".to_string(), icon: "/icon/1".to_string() });
        assert!(matches!(state.site_icon("https://example.com/", None), Icon::Picture(p, 'E', _) if p == "/icon/1"));
        assert_eq!(state.site_icon("https://www.youtube.com/watch", None), Icon::Glyph("m-youtube"));
        assert_eq!(state.site_icon("https://de.wikipedia.org/", None), Icon::Glyph("m-wikipedia"));
        assert!(matches!(state.site_icon("https://docs.google.com/", None), Icon::Letter('D', _)));
    }

    #[test]
    fn buttons_name_their_keys() {
        let mut state = state(&["https://a.example/"]);
        assert_eq!(state.tip(Spot::NewTab).as_deref(), Some("New tab (Ctrl+T)"));
        state.settings.shortcuts.insert("new_tab".to_string(), "Ctrl+Plus".to_string());
        assert_eq!(state.tip(Spot::NewTab).as_deref(), Some("New tab (Ctrl++)"));
        state.settings.shortcuts.insert("new_tab".to_string(), String::new());
        assert_eq!(state.tip(Spot::NewTab).as_deref(), Some("New tab"));
        assert!(state.is_off(Spot::Back) && !state.is_off(Spot::Reload));
    }
}
