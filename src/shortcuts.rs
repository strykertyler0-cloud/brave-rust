//! Keyboard shortcuts: the commands, their default keys and the user's changes.

use std::collections::{BTreeMap, HashMap};

/// Browser-level commands reached from the keyboard, wherever the focus is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserShortcut {
    NewTab,
    CloseTab,
    ReopenClosedTab,
    NewWindow,
    NewPrivateWindow,
    FocusOmnibox,
    NextTab,
    PrevTab,
    /// The tab that was on screen before this one.
    LastUsedTab,
    MoveTabBack,
    MoveTabOn,
    DuplicateTab,
    PinTab,
    CloseWindow,
    Home,
    /// Zero-based tab index.
    SelectTab(usize),
    SelectLastTab,
    SearchTabs,
    GroupTab,
    SplitView,
    SwitchPane,
    ToggleMute,
    Reload,
    HardReload,
    GoBack,
    GoForward,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleFullscreen,
    Print,
    FindInPage,
    FindNext,
    FindPrevious,
    SiteShields,
    OpenPrivacy,
    OpenShortcuts,
    ToggleBookmark,
    ToggleBookmarks,
    OpenHistory,
    OpenDownloads,
    ToggleSidebar,
    CommandPalette,
    Performance,
    OpenSettings,
    OpenDevTools,
    OpenClearBrowsingData,
}

use BrowserShortcut as B;

/// `(id, label, command, default keys)` in the order the settings page shows them.
const COMMANDS: &[(&str, &str, BrowserShortcut, &[&str])] = &[
    ("new_tab", "New tab", B::NewTab, &["Ctrl+T"]),
    ("close_tab", "Close tab", B::CloseTab, &["Ctrl+W", "Ctrl+F4"]),
    ("reopen_tab", "Reopen closed tab", B::ReopenClosedTab, &["Ctrl+Shift+T"]),
    ("next_tab", "Next tab", B::NextTab, &["Ctrl+Tab", "Ctrl+PageDown"]),
    ("previous_tab", "Previous tab", B::PrevTab, &["Ctrl+Shift+Tab", "Ctrl+PageUp"]),
    ("last_used_tab", "The tab before", B::LastUsedTab, &["Alt+Q"]),
    ("last_tab", "Last tab", B::SelectLastTab, &["Ctrl+9"]),
    ("move_tab_back", "Move tab back", B::MoveTabBack, &["Ctrl+Shift+PageUp"]),
    ("move_tab_on", "Move tab on", B::MoveTabOn, &["Ctrl+Shift+PageDown"]),
    ("duplicate_tab", "Duplicate tab", B::DuplicateTab, &["Ctrl+Shift+K"]),
    ("pin_tab", "Pin or unpin tab", B::PinTab, &["Alt+P"]),
    ("search_tabs", "Search tabs", B::SearchTabs, &["Ctrl+Shift+A"]),
    ("group_tab", "Group this tab", B::GroupTab, &["Ctrl+Shift+G"]),
    ("split_view", "Split view on or off", B::SplitView, &["Ctrl+Shift+E"]),
    ("switch_pane", "Other side of a split view", B::SwitchPane, &["F6"]),
    ("mute_tab", "Mute tab", B::ToggleMute, &["Ctrl+M"]),
    ("new_window", "New window", B::NewWindow, &["Ctrl+N"]),
    ("private_window", "New private window", B::NewPrivateWindow, &["Ctrl+Shift+N"]),
    ("close_window", "Close window", B::CloseWindow, &["Ctrl+Shift+W"]),
    ("address_bar", "Address bar", B::FocusOmnibox, &["Ctrl+L", "Alt+D"]),
    ("commands", "Search commands", B::CommandPalette, &["Ctrl+Shift+P"]),
    ("performance", "Performance", B::Performance, &["Ctrl+Shift+M"]),
    ("shields", "Shields for this site", B::SiteShields, &["Alt+S"]),
    ("privacy", "Privacy report", B::OpenPrivacy, &["Alt+Shift+S"]),
    ("home", "New tab page", B::Home, &["Alt+Home"]),
    ("back", "Back", B::GoBack, &["Alt+Left"]),
    ("forward", "Forward", B::GoForward, &["Alt+Right"]),
    ("reload", "Reload", B::Reload, &["Ctrl+R", "F5"]),
    ("hard_reload", "Reload without the cache", B::HardReload, &["Ctrl+Shift+R", "Ctrl+F5"]),
    ("find", "Find in page", B::FindInPage, &["Ctrl+F"]),
    ("find_next", "Find the next one", B::FindNext, &["F3", "Ctrl+G"]),
    ("find_previous", "Find the one before", B::FindPrevious, &["Shift+F3"]),
    ("print", "Print", B::Print, &["Ctrl+P"]),
    ("zoom_in", "Zoom in", B::ZoomIn, &["Ctrl+Plus", "Ctrl+Shift+Plus"]),
    ("zoom_out", "Zoom out", B::ZoomOut, &["Ctrl+Minus", "Ctrl+Shift+Minus"]),
    ("zoom_reset", "Actual size", B::ZoomReset, &["Ctrl+0"]),
    ("fullscreen", "Full screen", B::ToggleFullscreen, &["F11"]),
    ("bookmark", "Bookmark this page", B::ToggleBookmark, &["Ctrl+D"]),
    ("bookmarks", "Bookmarks", B::ToggleBookmarks, &["Ctrl+Shift+O"]),
    ("history", "History", B::OpenHistory, &["Ctrl+H"]),
    ("downloads", "Downloads", B::OpenDownloads, &["Ctrl+J"]),
    ("sidebar", "Show or hide tab names", B::ToggleSidebar, &["Ctrl+Shift+B"]),
    ("settings", "Settings", B::OpenSettings, &["Ctrl+Comma"]),
    ("shortcuts", "Keyboard shortcuts", B::OpenShortcuts, &["Ctrl+Slash"]),
    ("clear_data", "Delete browsing data", B::OpenClearBrowsingData, &["Ctrl+Shift+Delete"]),
    ("dev_tools", "Developer tools", B::OpenDevTools, &["F12", "Ctrl+Shift+I"]),
];

const NAMED_KEYS: &[(&str, u32)] = &[
    ("Tab", 0x09),
    ("Space", 0x20),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Plus", 0xBB),
    ("Comma", 0xBC),
    ("Minus", 0xBD),
    ("Period", 0xBE),
    ("Slash", 0xBF),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Keys {
    pub vk: u32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Keys {
    /// `None` for anything that would swallow ordinary typing or editing.
    pub fn parse(text: &str) -> Option<Self> {
        let mut keys = Self {
            vk: 0,
            ctrl: false,
            shift: false,
            alt: false,
        };
        for part in text.split('+') {
            match part {
                "Ctrl" => keys.ctrl = true,
                "Shift" => keys.shift = true,
                "Alt" => keys.alt = true,
                _ if keys.vk == 0 => keys.vk = key_code(part)?,
                _ => return None,
            }
        }
        let function_key = (0x70..=0x7B).contains(&keys.vk);
        // Ctrl+Alt is AltGr, which types characters on many keyboards.
        let usable = keys.vk != 0 && (keys.ctrl != keys.alt || (function_key && !keys.ctrl));
        let editing = keys.ctrl && !keys.shift && matches!(keys.vk, 0x41 | 0x43 | 0x56 | 0x58..=0x5A);
        (usable && !editing).then_some(keys)
    }
}

pub fn key_code(name: &str) -> Option<u32> {
    if let [c] = name.as_bytes() {
        return (c.is_ascii_uppercase() || c.is_ascii_digit()).then_some(u32::from(*c));
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=12).contains(&n).then_some(0x6F + n);
    }
    NAMED_KEYS.iter().find(|(k, _)| *k == name).map(|(_, vk)| *vk)
}

/// Which command each key combination runs.
#[derive(Debug)]
pub struct Keymap(HashMap<Keys, BrowserShortcut>);

impl Default for Keymap {
    fn default() -> Self {
        Self::new(&BTreeMap::new())
    }
}

impl Keymap {
    /// `changed` maps command IDs to new keys; an empty string means none.
    pub fn new(changed: &BTreeMap<String, String>) -> Self {
        let mut map = HashMap::new();
        let mut add = |keys: &str, command| {
            if let Some(keys) = Keys::parse(keys) {
                map.insert(keys, command);
            }
        };
        for index in 0..8 {
            add(&format!("Ctrl+{}", index + 1), B::SelectTab(index));
        }
        for (_, _, command, defaults) in COMMANDS.iter().filter(|c| !changed.contains_key(c.0)) {
            defaults.iter().for_each(|keys| add(keys, *command));
        }
        // Last, so that the user's choice wins over a default on the same keys.
        for (id, _, command, _) in COMMANDS {
            if let Some(keys) = changed.get(*id) {
                add(keys, *command);
            }
        }
        Self(map)
    }

    pub fn empty() -> Self {
        Self(HashMap::new())
    }

    pub fn find(&self, vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<BrowserShortcut> {
        let vk = match vk {
            0x60..=0x69 => vk - 0x30, // digits on the number pad
            0x6B => 0xBB,
            0x6D => 0xBD,
            _ => vk,
        };
        let keys = Keys {
            vk,
            ctrl,
            shift,
            alt,
        };
        self.0.get(&keys).copied()
    }
}

/// `(id, label, default keys)` for the settings page.
pub fn catalog() -> Vec<(String, String, Vec<String>)> {
    let owned = |keys: &&[&str]| keys.iter().map(ToString::to_string).collect();
    COMMANDS
        .iter()
        .map(|(id, label, _, keys)| (id.to_string(), label.to_string(), owned(keys)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keys_run_their_commands_and_leave_typing_alone() {
        let map = Keymap::default();
        let ctrl = |c: char| map.find(c as u32, true, false, false);
        let ctrl_shift = |c: char| map.find(c as u32, true, true, false);
        assert_eq!(ctrl('T'), Some(B::NewTab));
        assert_eq!(ctrl_shift('T'), Some(B::ReopenClosedTab));
        assert_eq!(ctrl('1'), Some(B::SelectTab(0)));
        assert_eq!(ctrl('8'), Some(B::SelectTab(7)));
        assert_eq!(ctrl('9'), Some(B::SelectLastTab));
        assert_eq!(map.find(0x60, true, false, false), Some(B::ZoomReset));
        assert_eq!(map.find(0x6B, true, false, false), Some(B::ZoomIn));
        assert_eq!(map.find(0x74, false, false, false), Some(B::Reload));
        assert_eq!(map.find(0x74, true, false, false), Some(B::HardReload));
        assert_eq!(map.find(0x25, false, false, true), Some(B::GoBack));
        assert_eq!(map.find(0x72, false, true, false), Some(B::FindPrevious));
        assert_eq!(map.find(0x22, true, true, false), Some(B::MoveTabOn));

        for c in ['A', 'C', 'V', 'X', 'Z', 'B'] {
            assert_eq!(ctrl(c), None, "Ctrl+{c}");
        }
        assert_eq!(map.find('T' as u32, false, false, false), None);
        assert_eq!(map.find('L' as u32, true, false, true), None);
    }

    #[test]
    fn every_default_is_valid_and_unique() {
        let mut seen = HashMap::new();
        for (id, _, _, defaults) in COMMANDS {
            for keys in *defaults {
                let parsed = Keys::parse(keys).unwrap_or_else(|| panic!("{keys}"));
                assert_eq!(seen.insert(parsed, id), None, "{keys} is used twice");
            }
        }
    }

    #[test]
    fn users_can_move_and_remove_shortcuts() {
        let changed = BTreeMap::from([
            ("new_tab".to_string(), "Ctrl+J".to_string()),
            ("print".to_string(), String::new()),
        ]);
        let map = Keymap::new(&changed);
        let ctrl = |c: char| map.find(c as u32, true, false, false);
        assert_eq!(ctrl('J'), Some(B::NewTab), "wins over Downloads");
        assert_eq!((ctrl('T'), ctrl('P')), (None, None));
        for bad in ["T", "Shift+T", "Ctrl+Alt+T", "Ctrl+C", "Ctrl+", "Ctrl+T+U", ""] {
            assert_eq!(Keys::parse(bad), None, "{bad}");
        }
    }
}
