//! Everything the user can change, with the defaults and the rules that keep stored
//! values usable. The UI sees one flat object; the groups only exist on this side.

use std::collections::{BTreeMap, HashSet};

use crate::shields::rules::Level;
use crate::shields::updater::MORE_LISTS;
use crate::ui::look;
use serde::{Deserialize, Serialize};

const MAX_STARTUP_PAGES: usize = 12;
const MAX_AWAKE_SITES: usize = 200;
const MAX_KEYWORDS: usize = 40;
const MAX_PINNED_EXTENSIONS: usize = 12;

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn is_hex_color(value: &str) -> bool {
    value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn cut(text: &mut String, max: usize) {
    if let Some((at, _)) = text.char_indices().nth(max) {
        text.truncate(at);
    }
}

/// `value` if it is one of `known`, otherwise the first of them.
fn one_of(value: &mut String, known: &[&str]) {
    if !known.contains(&value.as_str()) {
        *value = known[0].to_string();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabSettings {
    /// Show a small picture of the page when the pointer rests on its tab.
    pub tab_previews: bool,
    /// Going to an address that is already open switches to that tab.
    pub reuse_open_tabs: bool,
}

impl Default for TabSettings {
    fn default() -> Self {
        Self {
            tab_previews: true,
            reuse_open_tabs: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadSettings {
    /// `None` is the Windows Downloads folder.
    pub download_dir: Option<String>,
    pub ask_where_to_save: bool,
    /// Put files in a folder for their kind, such as `Documents` or `Pictures`.
    pub sort_downloads: bool,
    pub max_parallel_downloads: u8,
    pub notify_downloads: bool,
    /// Ask before a second copy, or a file sent without encryption.
    pub check_downloads: bool,
    /// Load large files in several parts at once.
    pub fast_downloads: bool,
    /// KB per second for all downloads together, 0 for no limit.
    pub download_limit_kb: u32,
    /// The same while a game runs.
    pub game_limit_kb: u32,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self {
            download_dir: None,
            ask_where_to_save: false,
            sort_downloads: false,
            max_parallel_downloads: 3,
            notify_downloads: true,
            check_downloads: true,
            fast_downloads: true,
            download_limit_kb: 0,
            game_limit_kb: 1024,
        }
    }
}

impl DownloadSettings {
    fn sanitize(&mut self) {
        self.max_parallel_downloads = self.max_parallel_downloads.clamp(1, 10);
        self.download_dir = self.download_dir.take().filter(|d| !d.trim().is_empty());
    }
}

const MAX_GAMES: usize = 100;
const MAX_OWN_FILTERS: usize = 100_000;
const GAME_MODES: [&str; 4] = ["usual", "light", "strong", "off"];

/// How far the browser steps aside while a game runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum StepAside {
    #[default]
    Off,
    /// Slow cores and downloads held back; all tabs go on.
    Light,
    /// Tabs in the background sleep too.
    Usual,
    /// They are unloaded, even those used a moment ago.
    Strong,
}

impl StepAside {
    fn from_name(name: &str) -> Self {
        match name {
            "off" => Self::Off,
            "light" => Self::Light,
            "strong" => Self::Strong,
            _ => Self::Usual,
        }
    }
}

/// What the user wants for one game, or for a program that is none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameRule {
    /// Without `.exe`, in small letters.
    pub program: String,
    pub name: String,
    /// One of `GAME_MODES`, or empty for the same as other games.
    pub mode: String,
    /// KB per second for downloads, 0 for no limit, `None` for the same as in other games.
    pub limit_kb: Option<u32>,
    /// A game because the user says so, whatever it looks like.
    pub is_added: bool,
}

pub const PERMISSION_KINDS: [&str; 10] = [
    "camera",
    "microphone",
    "location",
    "notifications",
    "clipboard",
    "sensors",
    "downloads",
    "files",
    "fonts",
    "midi",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacySettings {
    pub fingerprint_protection: bool,
    /// Take what follows people out of links.
    pub clean_links: bool,
    /// Tell sites not to sell or share data (Global Privacy Control).
    pub send_gpc: bool,
    pub https_only: bool,
    pub block_third_party_cookies: bool,
    /// Keep WebRTC from revealing addresses inside the local network or VPN.
    pub hide_local_addresses: bool,
    /// `system`, `cloudflare`, `quad9`, `adguard` or `custom`.
    pub dns_provider: String,
    pub dns_custom: String,
    /// Keep a report of what was stopped on each website, on this computer only.
    pub keep_reports: bool,
    /// Suggestions the user does not want to see again, such as `strict:example.com`.
    pub declined_advice: Vec<String>,
    /// Ask the websites of bookmarks and shortcuts that have no icon yet for it.
    pub find_icons: bool,
    /// What to delete when the browser closes: `history`, `cache`, `cookies`.
    pub clear_on_exit: Vec<String>,
    /// Permissions that no site may ask for. Any other is asked for each site.
    pub blocked_permissions: Vec<String>,
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self {
            fingerprint_protection: true,
            clean_links: true,
            send_gpc: true,
            https_only: false,
            block_third_party_cookies: true,
            hide_local_addresses: true,
            dns_provider: "system".to_string(),
            dns_custom: String::new(),
            keep_reports: true,
            declined_advice: Vec::new(),
            find_icons: true,
            clear_on_exit: Vec::new(),
            blocked_permissions: Vec::new(),
        }
    }
}

impl PrivacySettings {
    fn sanitize(&mut self) {
        one_of(
            &mut self.dns_provider,
            &["system", "cloudflare", "quad9", "adguard", "custom"],
        );
        cut(&mut self.dns_custom, 300);
        let many = self.declined_advice.len().saturating_sub(200);
        self.declined_advice.drain(..many);
        self.declined_advice.iter_mut().for_each(|key| cut(key, 300));
        self.clear_on_exit
            .retain(|k| matches!(k.as_str(), "history" | "cache" | "cookies"));
        self.blocked_permissions
            .retain(|k| PERMISSION_KINDS.contains(&k.as_str()));
    }
}

/// A word that sends the rest of the address bar to one site's own search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchKeyword {
    pub keyword: String,
    pub name: String,
    /// Contains `{query}`.
    pub url: String,
}

impl SearchKeyword {
    fn is_usable(&self) -> bool {
        !self.keyword.is_empty()
            && self.keyword.chars().count() <= 16
            && !self.keyword.contains(char::is_whitespace)
            && is_web(&self.url)
            && self.url.contains("{query}")
    }
}

fn default_keywords() -> Vec<SearchKeyword> {
    [
        ("w", "Wikipedia", "https://en.wikipedia.org/w/index.php?search={query}"),
        ("yt", "YouTube", "https://www.youtube.com/results?search_query={query}"),
        ("gh", "GitHub", "https://github.com/search?q={query}"),
    ]
    .map(|(keyword, name, url)| SearchKeyword {
        keyword: keyword.to_string(),
        name: name.to_string(),
        url: url.to_string(),
    })
    .to_vec()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteLink {
    pub name: String,
    pub url: String,
}

/// One block of the new tab page. The built-in ones exist once each; `note`, `todo`
/// and `countdown` can be added as often as the user likes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NtpSection {
    pub id: String,
    pub kind: String,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub title: String,
    /// The note's text, the to-do list or the date counted down to.
    #[serde(default)]
    pub data: String,
}

impl NtpSection {
    fn builtin(kind: &str, visible: bool) -> Self {
        Self {
            id: kind.to_string(),
            kind: kind.to_string(),
            visible,
            title: String::new(),
            data: String::new(),
        }
    }
}

const NTP_BUILTIN: [(&str, bool); 6] = [
    ("search", true),
    ("shortcuts", true),
    ("weather", false),
    ("bookmarks", false),
    ("frequent", false),
    ("recent", false),
];
const MAX_NTP_SECTIONS: usize = 24;
const MAX_NTP_TEXT: usize = 4000;
const MAX_NTP_LINKS: usize = 24;

/// The built-in background pictures, in the order they take turns. `scenery.rs` paints them.
pub const SCENES: [&str; 12] = [
    "silk", "ridge", "nebula", "dune", "fold", "horizon", "contour", "reed",
    "borealis", "pines", "canyon", "bloom",
];

/// What became of the pictures from before 0.10.
const FORMER_SCENES: [(&str, &str); 12] = [
    ("dusk", "dune"),
    ("tide", "horizon"),
    ("moss", "contour"),
    ("clay", "dune"),
    ("polar", "nebula"),
    ("dunes", "dune"),
    ("harbor", "horizon"),
    ("mist", "ridge"),
    // These had other names before 0.3.
    ("sunset", "dune"),
    ("midnight", "horizon"),
    ("emerald", "contour"),
    ("sakura", "dune"),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NtpSettings {
    pub sections: Vec<NtpSection>,
    /// `None` until the user changes them; the UI then offers its own starting set.
    pub links: Option<Vec<SiteLink>>,
    /// `center`, `wide`, `columns` or `cover`.
    pub layout: String,
    pub show_stats: bool,
    pub show_clock: bool,
    pub show_date: bool,
    /// `auto`, `12` or `24`.
    pub clock: String,
    /// Plain background colour, used with the `color` wallpaper.
    pub color: String,
    /// A different built-in background every day.
    pub rotate: bool,
    /// The built-in background that goes with the time of day.
    pub match_time: bool,
    pub greeting: bool,
    /// Whom to greet; may be empty.
    pub name: String,
    /// `thin`, `bold` or `serif`.
    pub clock_style: String,
    /// The shape of the shortcuts: `soft`, `round` or `bare`.
    pub tiles: String,
    pub tile_names: bool,
    pub weather_place: Option<WeatherPlace>,
    /// `celsius` or `fahrenheit`.
    pub weather_unit: String,
}

// Coordinates are never NaN: `sanitize` drops a place that is out of range.
impl Eq for NtpSettings {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherPlace {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl Default for NtpSettings {
    fn default() -> Self {
        Self {
            sections: NTP_BUILTIN
                .map(|(kind, visible)| NtpSection::builtin(kind, visible))
                .to_vec(),
            links: None,
            layout: "center".to_string(),
            show_stats: true,
            show_clock: true,
            show_date: false,
            clock: "auto".to_string(),
            color: "#24304a".to_string(),
            rotate: false,
            match_time: false,
            greeting: false,
            name: String::new(),
            clock_style: "bold".to_string(),
            tiles: "soft".to_string(),
            tile_names: true,
            weather_place: None,
            weather_unit: "celsius".to_string(),
        }
    }
}

impl NtpSettings {
    fn sanitize(&mut self) {
        one_of(&mut self.layout, &["center", "wide", "columns", "cover"]);
        one_of(&mut self.clock, &["auto", "12", "24"]);
        one_of(&mut self.clock_style, &["bold", "thin", "serif"]);
        one_of(&mut self.tiles, &["soft", "round", "bare"]);
        cut(&mut self.name, 40);
        one_of(&mut self.weather_unit, &["celsius", "fahrenheit"]);
        if !is_hex_color(&self.color) {
            self.color = Self::default().color;
        }
        self.weather_place = self.weather_place.take().filter(|p| {
            (-90.0..=90.0).contains(&p.latitude) && (-180.0..=180.0).contains(&p.longitude)
        });
        let mut seen = Vec::new();
        self.sections.retain_mut(|s| {
            let builtin = NTP_BUILTIN.iter().any(|(kind, _)| *kind == s.kind);
            if builtin {
                s.id.clone_from(&s.kind);
            }
            let known = builtin || matches!(s.kind.as_str(), "note" | "todo" | "countdown");
            cut(&mut s.title, 60);
            cut(&mut s.data, MAX_NTP_TEXT);
            let keep = known && !s.id.is_empty() && !seen.contains(&s.id);
            seen.push(s.id.clone());
            keep
        });
        // A later version may know sections that this list was saved without.
        for (kind, visible) in NTP_BUILTIN {
            if !self.sections.iter().any(|s| s.kind == kind) {
                self.sections.push(NtpSection::builtin(kind, visible));
            }
        }
        self.sections.truncate(MAX_NTP_SECTIONS);
        if let Some(links) = &mut self.links {
            links.retain(|l| is_web(&l.url) && !l.name.trim().is_empty());
            links.truncate(MAX_NTP_LINKS);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", content = "url_template", rename_all = "snake_case")]
pub enum SearchEngine {
    Brave,
    DuckDuckGo,
    #[default]
    Google,
    Bing,
    Ecosia,
    Startpage,
    Custom(String),
}

fn default_wallpaper_preset() -> String {
    SCENES[0].to_string()
}

fn default_wallpaper_dim() -> u8 {
    30
}

fn default_theme() -> String {
    "system".to_string()
}

/// The accent colour that belongs to the theme.
const OWN_ACCENT_OF_LOOK: &str = "look";

fn default_accent() -> String {
    OWN_ACCENT_OF_LOOK.to_string()
}

fn default_tab_layout() -> String {
    "top".to_string()
}

fn default_startup_mode() -> String {
    "newtab".to_string()
}

fn default_zoom_percent() -> u16 {
    100
}

fn default_builtin_extensions() -> Vec<String> {
    vec!["cookie-blocker".to_string()]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub search_engine: SearchEngine,
    pub https_upgrade_enabled: bool,
    /// `off`, `standard` or `strict`, for sites without a level of their own.
    #[serde(alias = "shields_enabled_default", deserialize_with = "level_name")]
    pub shields_level: String,
    /// Hide the empty boxes that blocked ads leave behind.
    pub hide_ad_space: bool,
    /// Filter lists beyond the usual ones: `cookies`, `social`.
    pub filter_lists: Vec<String>,
    /// Rules of the user's own, in the words of filter lists.
    pub own_filters: String,
    pub memory_saver_enabled: bool,
    /// Closing the last window leaves the browser waiting, to open at once next time.
    pub keep_ready: bool,
    /// Wait like that from the moment the user signs in to Windows.
    pub ready_at_login: bool,
    pub suspend_after_secs: u64,
    pub unload_after_secs: u64,
    #[serde(alias = "max_live_tabs")]
    pub max_loaded_tabs: usize,
    /// Unload tabs beyond this many MB of memory, 0 for no limit.
    pub memory_limit_mb: u32,
    /// Step aside by itself when a game fills the screen.
    pub gaming_auto: bool,
    /// How far to step aside, unless a game has a rule of its own.
    pub game_mode: String,
    /// The games that ran so far, and other programs the user has named.
    pub games: Vec<GameRule>,
    /// Work on slow, efficient cores while another program is in front.
    pub quiet_in_background: bool,
    /// Sites whose tabs never sleep.
    pub awake_sites: Vec<String>,
    #[serde(default = "default_wallpaper_preset")]
    pub wallpaper_preset: String,
    #[serde(default)]
    pub custom_wallpaper_file: Option<String>,
    #[serde(default = "default_wallpaper_dim")]
    pub wallpaper_dim: u8,
    /// `system`, `light` or `dark`.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// One of `look::THEMES`.
    pub look: String,
    /// `look` for the one of the theme, one of `look::ACCENTS`, or `own`.
    #[serde(default = "default_accent")]
    pub accent: String,
    /// `vertical` (tabs in a left sidebar) or `top`.
    #[serde(default = "default_tab_layout")]
    pub tab_layout: String,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    /// `newtab`, `restore` to reopen the previous session, or `pages`.
    #[serde(default = "default_startup_mode")]
    pub startup_mode: String,
    /// New windows fill the screen.
    pub start_maximized: bool,
    #[serde(default = "default_zoom_percent")]
    pub zoom_percent: u16,
    #[serde(default = "default_builtin_extensions")]
    pub enabled_builtin_extensions: Vec<String>,
    #[serde(default = "default_true")]
    pub offer_to_save_passwords: bool,
    #[serde(default = "default_true")]
    pub show_bookmarks_bar: bool,
    /// The user's own accent colour, as it is used in light and in dark windows.
    pub own_accent: Option<[String; 2]>,
    /// Give the window frame a little of the accent colour.
    pub tint: bool,
    /// `system`, `on` or `off`.
    pub motion: String,
    /// `sharp`, `soft` or `round`.
    pub corners: String,
    pub show_home: bool,
    /// Say so when the count of blocked ads and trackers reaches a round number.
    pub milestones: bool,
    /// Ask GitHub twice a day whether there is a new version.
    pub check_updates: bool,
    /// Put new versions in place without asking first.
    pub auto_update: bool,
    #[serde(flatten)]
    pub tabs: TabSettings,
    #[serde(flatten)]
    pub downloads: DownloadSettings,
    #[serde(flatten)]
    pub privacy: PrivacySettings,
    pub search_keywords: Vec<SearchKeyword>,
    /// Pages that open on launch when `startup_mode` is `pages`.
    pub startup_pages: Vec<String>,
    /// Shortcuts that differ from the defaults: action to keys, empty for none.
    pub shortcuts: BTreeMap<String, String>,
    /// Extensions shown in the toolbar.
    pub pinned_extensions: Vec<String>,
    pub ntp: NtpSettings,
    /// Which release's defaults these settings were last brought up to.
    #[serde(default)]
    pub defaults_version: u8,
}

const DEFAULTS_VERSION: u8 = 6;

/// Before 0.7 this was a switch.
fn level_name<'de, D: serde::Deserializer<'de>>(source: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Switch(bool),
        Name(String),
    }
    Ok(match Either::deserialize(source)? {
        Either::Switch(false) => "off".to_string(),
        Either::Switch(true) => "standard".to_string(),
        Either::Name(name) => name,
    })
}

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            search_engine: SearchEngine::Google,
            https_upgrade_enabled: true,
            shields_level: "standard".to_string(),
            hide_ad_space: true,
            filter_lists: Vec::new(),
            own_filters: String::new(),
            memory_saver_enabled: true,
            keep_ready: false,
            ready_at_login: false,
            suspend_after_secs: 300,
            unload_after_secs: 1800,
            max_loaded_tabs: 6,
            memory_limit_mb: 0,
            gaming_auto: true,
            game_mode: "usual".to_string(),
            games: Vec::new(),
            quiet_in_background: true,
            awake_sites: Vec::new(),
            wallpaper_preset: default_wallpaper_preset(),
            custom_wallpaper_file: None,
            wallpaper_dim: default_wallpaper_dim(),
            theme: default_theme(),
            look: look::THEMES[0].id.to_string(),
            accent: default_accent(),
            tab_layout: default_tab_layout(),
            sidebar_collapsed: false,
            startup_mode: default_startup_mode(),
            start_maximized: true,
            zoom_percent: default_zoom_percent(),
            enabled_builtin_extensions: default_builtin_extensions(),
            offer_to_save_passwords: true,
            show_bookmarks_bar: true,
            own_accent: None,
            tint: false,
            motion: "system".to_string(),
            corners: "soft".to_string(),
            show_home: false,
            milestones: true,
            check_updates: true,
            auto_update: false,
            tabs: TabSettings::default(),
            downloads: DownloadSettings::default(),
            privacy: PrivacySettings::default(),
            search_keywords: default_keywords(),
            startup_pages: Vec::new(),
            shortcuts: BTreeMap::new(),
            pinned_extensions: Vec::new(),
            ntp: NtpSettings::default(),
            defaults_version: DEFAULTS_VERSION,
        }
    }
}

fn hex(color: &str) -> Option<u32> {
    u32::from_str_radix(color.strip_prefix('#')?, 16).ok()
}

impl AppSettings {
    pub fn shields_level(&self) -> Level {
        Level::from_name(&self.shields_level).unwrap_or_default()
    }

    pub fn corner_radius(&self) -> f64 {
        match self.corners.as_str() {
            "sharp" => 2.0,
            "round" => 14.0,
            _ => 8.0,
        }
    }

    pub fn game_rule(&self, program: &str) -> Option<&GameRule> {
        self.games.iter().find(|g| g.program == program)
    }

    /// How far to step aside for `program`, or for no game in particular.
    pub fn step_aside(&self, program: Option<&str>) -> StepAside {
        let own = program.and_then(|p| self.game_rule(p)).map(|g| g.mode.as_str());
        StepAside::from_name(own.filter(|m| !m.is_empty()).unwrap_or(&self.game_mode))
    }

    /// KB per second for all downloads while `program` is played, 0 for no limit.
    pub fn game_limit(&self, program: Option<&str>) -> u32 {
        let own = program.and_then(|p| self.game_rule(p)?.limit_kb);
        own.unwrap_or(self.downloads.game_limit_kb)
    }

    /// `0xRRGGBB` of the accent colour in light or dark windows.
    pub fn accent_rgb(&self, dark: bool) -> u32 {
        let own = self.own_accent.as_ref().filter(|_| self.accent == "own");
        own.and_then(|pair| hex(&pair[usize::from(dark)]))
            .or_else(|| {
                let (_, on_light, on_dark) = look::ACCENTS.iter().find(|(id, ..)| *id == self.accent)?;
                Some(if dark { *on_dark } else { *on_light })
            })
            .unwrap_or_else(|| look::of(&self.look, dark).accent)
    }

    /// The built-in picture the new tab page shows on `day` (counted from any fixed day)
    /// at `hour`. `renderWallpaper` in `newtab.js` chooses the same one.
    pub fn scene(&self, day: u64, hour: u32) -> Option<&'static str> {
        let chosen = SCENES.iter().find(|s| **s == self.wallpaper_preset)?;
        Some(if self.ntp.match_time {
            match hour {
                5..=8 => "ridge",
                9..=16 => "fold",
                17..=20 => "dune",
                _ => "nebula",
            }
        } else if self.ntp.rotate {
            SCENES[(day % SCENES.len() as u64) as usize]
        } else {
            chosen
        })
    }

    /// Clamp numeric/enum fields into valid safe ranges.
    pub fn sanitize(&mut self) {
        self.wallpaper_dim = self.wallpaper_dim.min(80);
        if Level::from_name(&self.shields_level).is_none() {
            self.shields_level = Self::default().shields_level;
        }
        self.filter_lists.retain(|l| MORE_LISTS.iter().any(|(name, _)| name == l));
        self.filter_lists.sort();
        cut(&mut self.own_filters, MAX_OWN_FILTERS);
        self.filter_lists.dedup();
        self.zoom_percent = self.zoom_percent.clamp(50, 200);
        self.max_loaded_tabs = self.max_loaded_tabs.clamp(1, 50);
        if self.defaults_version == 5 {
            // 0.10 has themes, each with an accent colour of its own, and a homepage that
            // starts out with little on it. What the user added there stays.
            let new = Self::default();
            if self.accent == "iris" {
                self.accent = new.accent;
            }
            self.ntp.greeting = new.ntp.greeting;
            self.ntp.show_date = new.ntp.show_date;
            for section in self.ntp.sections.iter_mut().filter(|s| s.kind == "frequent") {
                section.visible = false;
            }
            self.defaults_version = DEFAULTS_VERSION;
        }
        if self.defaults_version == 4 {
            // 0.5.2 keeps history, scroll position and typed text of sleeping tabs, so
            // they may sleep earlier. What the user chose stays.
            let new = Self::default();
            if (self.unload_after_secs, self.max_loaded_tabs) == (3600, 12) {
                self.unload_after_secs = new.unload_after_secs;
                self.max_loaded_tabs = new.max_loaded_tabs;
            }
            self.defaults_version = DEFAULTS_VERSION;
        }
        if self.defaults_version < DEFAULTS_VERSION {
            // 0.4 has a new look and keeps tabs loaded for longer, so that going
            // back to one does not load it again.
            let new = Self::default();
            self.tab_layout = new.tab_layout;
            self.ntp = NtpSettings { links: self.ntp.links.take(), ..new.ntp };
            if matches!(self.accent.as_str(), "oxide" | "iris") {
                self.accent = new.accent;
            }
            self.suspend_after_secs = new.suspend_after_secs;
            self.unload_after_secs = new.unload_after_secs;
            self.max_loaded_tabs = new.max_loaded_tabs;
            if matches!(self.wallpaper_preset.as_str(), "none" | "aurora" | "minimal") {
                self.wallpaper_preset = new.wallpaper_preset;
            }
            self.defaults_version = DEFAULTS_VERSION;
        }
        if matches!(self.wallpaper_preset.as_str(), "aurora" | "minimal") {
            self.wallpaper_preset = "none".to_string();
        }
        if let Some((_, new)) = FORMER_SCENES.iter().find(|(old, _)| *old == self.wallpaper_preset) {
            self.wallpaper_preset = new.to_string();
        }
        let preset = self.wallpaper_preset.as_str();
        if !matches!(preset, "none" | "color" | "custom") && !SCENES.contains(&preset) {
            self.wallpaper_preset = default_wallpaper_preset();
        }
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            self.theme = default_theme();
        }
        self.own_accent = self.own_accent.take().filter(|pair| pair.iter().all(|c| is_hex_color(c)));
        let is_known = match self.accent.as_str() {
            "own" => self.own_accent.is_some(),
            OWN_ACCENT_OF_LOOK => true,
            id => look::ACCENTS.iter().any(|(name, ..)| *name == id),
        };
        if !is_known {
            self.accent = default_accent();
        }
        if !look::THEMES.iter().any(|t| t.id == self.look) {
            self.look = look::THEMES[0].id.to_string();
        }
        // Off for all games is the switch above it.
        one_of(&mut self.game_mode, &GAME_MODES[..3]);
        for game in &mut self.games {
            cut(&mut game.program, 120);
            cut(&mut game.name, 60);
            if !game.mode.is_empty() {
                one_of(&mut game.mode, &GAME_MODES);
            }
        }
        let mut seen = HashSet::new();
        self.games.retain(|g| !g.program.is_empty() && seen.insert(g.program.clone()));
        // The ones played last come first.
        self.games.truncate(MAX_GAMES);
        one_of(&mut self.corners, &["soft", "sharp", "round"]);
        one_of(&mut self.motion, &["system", "on", "off"]);
        if !matches!(self.tab_layout.as_str(), "vertical" | "top") {
            self.tab_layout = default_tab_layout();
        }
        if !matches!(self.startup_mode.as_str(), "newtab" | "restore" | "pages") {
            self.startup_mode = default_startup_mode();
        }
        self.suspend_after_secs = self.suspend_after_secs.clamp(30, 86_400);
        self.unload_after_secs = self
            .unload_after_secs
            .clamp(self.suspend_after_secs, 7 * 86_400);
        self.awake_sites.retain(|s| !s.is_empty() && s.len() <= 253 && !s.contains(['/', ' ']));
        self.awake_sites.truncate(MAX_AWAKE_SITES);
        self.startup_pages.retain(|u| is_web(u));
        self.startup_pages.truncate(MAX_STARTUP_PAGES);
        self.search_keywords.retain(SearchKeyword::is_usable);
        self.search_keywords.truncate(MAX_KEYWORDS);
        self.pinned_extensions.truncate(MAX_PINNED_EXTENSIONS);
        self.downloads.sanitize();
        self.privacy.sanitize();
        self.ntp.sanitize();
    }

    pub fn uses_vertical_tabs(&self) -> bool {
        self.tab_layout == "vertical"
    }

    /// Overlay a partial JSON object on these settings. Unknown keys are ignored;
    /// a patch with a wrongly typed value is rejected as a whole.
    pub fn merged_with(&self, patch: &serde_json::Value) -> Option<Self> {
        let mut base = serde_json::to_value(self).ok()?;
        let target = base.as_object_mut()?;
        for (key, value) in patch.as_object()? {
            target.insert(key.clone(), value.clone());
        }
        let mut merged: Self = serde_json::from_value(base).ok()?;
        merged.sanitize();
        Some(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_patch_changes_only_named_keys_and_sanitizes() {
        let base = AppSettings::default();
        let patch =
            serde_json::json!({"theme": "dark", "accent": "neon", "look": "bogus", "sidebar_collapsed": true});
        let merged = base.merged_with(&patch).unwrap();
        assert_eq!(merged.theme, "dark");
        assert_eq!((merged.look.as_str(), merged.accent.as_str()), ("rust", "look"), "unknown ones fall back");
        assert!(merged.sidebar_collapsed);
        assert_eq!(merged.max_loaded_tabs, base.max_loaded_tabs);

        assert!(base
            .merged_with(&serde_json::json!({"zoom_percent": "big"}))
            .is_none());
        assert!(base.merged_with(&serde_json::json!([1])).is_none());
    }

    #[test]
    fn the_scene_follows_the_day_or_the_hour() {
        let mut s = AppSettings::default();
        s.ntp.rotate = false;
        assert_eq!(s.scene(3, 12), Some(SCENES[0]));
        s.ntp.rotate = true;
        assert_eq!(s.scene(SCENES.len() as u64 + 1, 12), Some(SCENES[1]));
        s.ntp.match_time = true;
        assert_eq!([6, 12, 19, 23, 2].map(|h| s.scene(9, h).unwrap()), ["ridge", "fold", "dune", "nebula", "nebula"]);
        s.wallpaper_preset = "none".to_string();
        assert_eq!(s.scene(9, 12), None);
    }

    #[test]
    fn a_broken_own_accent_is_not_used() {
        let patch = serde_json::json!({"accent": "own", "own_accent": ["#112233", "#aabbcc"]});
        let good = AppSettings::default().merged_with(&patch).unwrap();
        assert_eq!((good.accent_rgb(false), good.accent_rgb(true)), (0x112233, 0xaabbcc));
        for pair in [["red", "#aabbcc"], ["#11223", "#aabbcc"], ["#1;}<b>", "#aabbcc"]] {
            let patch = serde_json::json!({"accent": "own", "own_accent": pair});
            let bad = AppSettings::default().merged_with(&patch).unwrap();
            assert_eq!((bad.accent.as_str(), bad.own_accent), ("look", None), "{pair:?}");
        }
    }

    #[test]
    fn renamed_wallpapers_map_to_new_presets() {
        for (old, new) in [
            ("aurora", "none"),
            ("minimal", "none"),
            ("sunset", "dune"),
            ("tide", "horizon"),
            ("moss", "contour"),
            ("polar", "nebula"),
            ("custom", "custom"),
            ("bogus", SCENES[0]),
        ] {
            let mut s = AppSettings {
                wallpaper_preset: old.to_string(),
                ..AppSettings::default()
            };
            s.sanitize();
            assert_eq!(s.wallpaper_preset, new, "{old}");
        }
    }

    #[test]
    fn an_update_tidies_the_homepage_once() {
        let mut old = AppSettings { defaults_version: 5, accent: "iris".to_string(), ..AppSettings::default() };
        old.ntp.greeting = true;
        old.ntp.sections[4].visible = true;
        old.ntp.sections.push(NtpSection { id: "n1".to_string(), data: "milk".to_string(), ..NtpSection::builtin("note", true) });
        old.ntp.links = Some(vec![SiteLink { name: "A".to_string(), url: "https://a.example/".to_string() }]);
        old.sanitize();
        assert_eq!((old.accent.as_str(), old.ntp.greeting, old.ntp.sections[4].visible), ("look", false, false));
        assert_eq!((old.ntp.sections[6].data.as_str(), old.ntp.links.as_ref().unwrap().len()), ("milk", 1));
        // Whoever turns it on again keeps it.
        old.ntp.greeting = true;
        old.sanitize();
        assert!(old.ntp.greeting);
    }

    #[test]
    fn stored_settings_from_before_groups_still_load() {
        let old = r#"{"theme":"dark","fingerprint_protection":false,"max_loaded_tabs":7}"#;
        let s: AppSettings = serde_json::from_str(old).unwrap();
        assert!(!s.privacy.fingerprint_protection);
        assert_eq!((s.theme.as_str(), s.max_loaded_tabs), ("dark", 7));
        assert_eq!(s.downloads, DownloadSettings::default());
        assert_eq!(s.ntp, NtpSettings::default());
    }

    #[test]
    fn every_group_can_be_patched_by_its_flat_name() {
        let base = AppSettings::default();
        let patch = serde_json::json!({
            "https_only": true, "max_parallel_downloads": 99, "tab_previews": false,
            "dns_provider": "bogus", "blocked_permissions": ["camera", "x"],
            "startup_pages": ["https://a.example/", "javascript:1"],
            "search_keywords": [
                {"keyword": "a b", "name": "", "url": "https://x/{query}"},
                {"keyword": "x", "name": "X", "url": "https://x/{query}"},
            ],
        });
        let s = base.merged_with(&patch).unwrap();
        assert!(s.privacy.https_only && !s.tabs.tab_previews);
        assert_eq!(s.downloads.max_parallel_downloads, 10);
        assert_eq!(s.privacy.dns_provider, "system");
        assert_eq!(s.privacy.blocked_permissions, ["camera"]);
        assert_eq!(s.startup_pages, ["https://a.example/"]);
        assert_eq!(s.search_keywords.len(), 1);
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<AppSettings>(&json).unwrap(), s);
    }

    #[test]
    fn new_tab_sections_stay_complete_and_unique() {
        let patch = serde_json::json!({"ntp": {"sections": [
            {"id": "n1", "kind": "note", "data": "milk"}, {"id": "n1", "kind": "todo"},
            {"id": "z", "kind": "search"}, {"id": "q", "kind": "malware"},
        ], "color": "red", "layout": "wide"}});
        let ntp = AppSettings::default().merged_with(&patch).unwrap().ntp;
        let kinds: Vec<_> = ntp.sections.iter().map(|s| s.kind.as_str()).collect();
        assert_eq!(
            kinds,
            ["note", "search", "shortcuts", "weather", "bookmarks", "frequent", "recent"]
        );
        assert_eq!((ntp.layout.as_str(), ntp.color.as_str()), ("wide", "#24304a"));
    }
}
