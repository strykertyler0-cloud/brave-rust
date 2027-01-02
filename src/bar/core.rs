//! The bar as it is at the moment: what it knows, what the pointer does to it, and when
//! which part has to be drawn.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetDC, GetMonitorInfoW, MonitorFromWindow, ReleaseDC, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::clock::{Clock, Pace};
use super::drag::{self, Goal};
use super::field::Field;
use super::float::Float;
use super::kit::{Kit, Loader, Look};
use super::layout::{self, Frame, Has, Spot};
use super::moves::Moves;
use super::state::{self, popup_of, Changed, Icon, State};
use super::view::{self, Entry, Floats, Loading, Scene, Touch, View, SHADOW};
use super::{Say, FLOAT_CLASS};
use crate::draw::access::{Node, Role};
use crate::draw::paint::{area, Area, Canvas, Painter};
use crate::types::{
    AppSettings, GroupId, IpcCommand, OverlayRect, SidePanelKind, TabGroup, TabId, TabSleepState, UiEvent, NEWTAB_URL, PAGE_INSET, SIDE_PANEL_WIDTH,
};
use crate::webview::Appearance;

/// Past this a press becomes a drag.
const DRAG_AFTER: f32 = 6.0;
const TIP_AFTER: u32 = 550;
const NEXT_TIP_AFTER: u32 = 80;
const PREVIEW_AFTER: u32 = 450;
const NEXT_PREVIEW_AFTER: u32 = 60;
const PREVIEW_STAYS: u32 = 80;
/// So long over a sleeping tab means that it will be opened.
const REACH_AFTER: u32 = 110;
const ICONS_AFTER: u32 = 900;
const CAPTURE_GAP: Duration = Duration::from_millis(2500);
const WARM_GAP: Duration = Duration::from_secs(10);
/// How long a page is taken to load at most, for the line below the address.
const LOADS_WITHIN: f32 = 14.0;
const NOTCH: f32 = 90.0;
/// So many places of a row are drawn on their own. More are drawn as one.
const MOST_PLACES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Timer {
    Tip = 1,
    Preview,
    PreviewOver,
    Reach,
    Icons,
}

impl Timer {
    pub const ALL: [Self; 5] = [Self::Tip, Self::Preview, Self::PreviewOver, Self::Reach, Self::Icons];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Keys {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// What has to wait until nothing of the bar is in use: Windows calls back at once.
#[derive(Debug, Clone, PartialEq)]
pub enum After {
    Say(Say),
    /// Give the address bar the keyboard, and choose all of it.
    Field { all: bool },
    /// Take the field away.
    NoField,
    /// The bar itself gets the keyboard, for going through its buttons.
    Bar,
    Capture(bool),
}

/// Something is held down with the mouse.
struct Press {
    spot: Option<Spot>,
    button: Button,
    at: (f32, f32),
    keys: Keys,
    drag: Option<Drag>,
}

enum Drag {
    /// A tab, or a group with its tabs, held at a distance from its corner.
    Strip { held: Vec<Spot>, grab: (f32, f32), order: Vec<Entry>, side: Option<Side>, before: Option<TabId> },
    Mark { id: i64, order: Vec<i64>, goal: Option<Goal> },
}

/// Where a tab goes that is dragged out of the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Window,
}

#[derive(Default)]
struct Progress {
    tab: Option<TabId>,
    since: Option<Instant>,
    /// It is done since then, and had come this far.
    over: Option<(Instant, f32)>,
}

impl Progress {
    fn share(since: Instant, now: Instant) -> f32 {
        let past = now.saturating_duration_since(since).as_secs_f32() / LOADS_WITHIN;
        0.94 * ease((0.03, 0.62), (0.12, 1.0), past.min(1.0))
    }

    fn now(&self, now: Instant) -> Loading {
        match (self.since, self.over) {
            (_, Some((at, from))) => {
                let past = now.saturating_duration_since(at).as_secs_f32();
                let share = from + (1.0 - from) * (past / 0.15).min(1.0);
                Loading { share, shade: 1.0 - ((past - 0.12) / 0.3).clamp(0.0, 1.0) }
            }
            (Some(since), None) => Loading { share: Self::share(since, now), shade: 1.0 },
            _ => Loading::default(),
        }
    }
}

/// The curve of a transition in a style sheet, from 0 to 1.
fn ease((x1, y1): (f32, f32), (x2, y2): (f32, f32), x: f32) -> f32 {
    let point = |a: f32, b: f32, t: f32| 3.0 * a * t * (1.0 - t).powi(2) + 3.0 * b * t * t * (1.0 - t) + t.powi(3);
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..20 {
        let middle = (low + high) / 2.0;
        if point(x1, x2, middle) < x { low = middle } else { high = middle }
    }
    point(y1, y2, low)
}

#[derive(Default)]
struct Shown {
    tip: Option<Float>,
    list: Option<Float>,
    preview: Option<Float>,
    note: Option<Float>,
    /// What the preview is of.
    preview_of: Option<TabId>,
    /// Whether the last tip was there just now, so that the next one comes sooner.
    tip_left: Option<Instant>,
}

/// What a tab or the label of a group looked like, without what the pointer does to it.
#[derive(PartialEq)]
struct Face {
    spot: Spot,
    place: Option<(Area, f32)>,
    icon: Option<Icon>,
    title: String,
    /// It is the one in use, or beside it in a split view.
    is_shown: (bool, bool),
    signs: [bool; 6],
}

/// What the whole strip or the whole row of bookmarks depends on.
#[derive(PartialEq)]
struct Ground {
    frame: Frame,
    scroll: f32,
    strip: (Area, f32, Option<(Area, f32)>),
    groups: Vec<TabGroup>,
    members: Vec<Option<GroupId>>,
    held: Vec<Spot>,
    panel: SidePanelKind,
    is_maximized: bool,
}

#[derive(Default)]
struct Seen {
    ground: Option<Ground>,
    faces: Vec<Face>,
    pill: Option<Area>,
    marks: Option<(Frame, Area, Option<i64>, Vec<MarkFace>)>,
}

/// A bookmark: where it is, its name and its picture.
type MarkFace = (i64, Option<(Area, f32)>, String, Icon);

#[derive(Default)]
struct Going {
    tabs: bool,
    marks: bool,
    fades: Vec<Spot>,
}

pub struct Core {
    pub windows: [HWND; 2],
    root: HWND,
    /// For windows that float.
    data: *const std::ffi::c_void,
    pub kit: Kit,
    clear: Option<Kit>,
    load: Loader,
    appearance: Appearance,
    pub look: Look,
    pub state: State,
    pub scene: Scene,
    pub moves: Moves,
    mark_moves: Moves,
    pub touch: Touch,
    canvases: [Option<Canvas>; 2],
    /// What has to be drawn of the strip, the toolbar and the bookmarks.
    /// The places that have to be drawn again, for each row of the bar.
    dirty: [Vec<Area>; 3],
    seen: Seen,
    /// The tab that was chosen here, until the browser hears of it.
    chosen: Option<TabId>,
    pub size: (f32, f32),
    pub is_hidden: bool,
    pointer: Option<(f32, f32)>,
    press: Option<Press>,
    /// The tab that was in use when the mouse was pressed.
    before_press: Option<TabId>,
    pub field: Field,
    shown: Shown,
    progress: Progress,
    scroll_goal: f32,
    drawn: Instant,
    /// What the last picture showed on its way. It still needs one where it has arrived.
    going: Going,
    pub clock: Clock,
    pub after: Vec<After>,
    captured: Option<Instant>,
    warmed: Option<Instant>,
    asked_icons: HashSet<String>,
    /// A new tab page that had the keyboard given to the address bar.
    fresh_tab: Option<TabId>,
    /// The menu of search engines borrows the keyboard, and the typing goes on afterwards.
    pub is_choosing: bool,
    told_layout: Option<UiEvent>,
    ids: HashMap<Spot, i32>,
    overlays: Vec<OverlayRect>,
}

impl Core {
    pub fn new(
        root: HWND,
        windows: [HWND; 2],
        edit: HWND,
        data: *const std::ffi::c_void,
        (appearance, settings, is_private): (Appearance, AppSettings, bool),
        (painter, load): (Painter, Loader),
    ) -> Self {
        let look = Look::new(appearance, &settings);
        let frame = Frame { w: 0.0, h: 0.0, is_side: false, is_folded: false, has_marks: false };
        let now = Instant::now();
        let mut core = Self {
            windows,
            root,
            data,
            kit: Kit::new(painter, load.clone()),
            clear: None,
            load,
            appearance,
            look,
            state: State::new(is_private, settings),
            scene: Scene {
                frame,
                entries: Vec::new(),
                strip: Default::default(),
                tools: Default::default(),
                marks: Vec::new(),
                all_marks: area(0.0, 0.0, 0.0, 0.0),
                scroll: 0.0,
            },
            moves: Moves::default(),
            mark_moves: Moves::default(),
            touch: Touch::default(),
            canvases: [None, None],
            dirty: Default::default(),
            seen: Seen::default(),
            chosen: None,
            size: (0.0, 0.0),
            is_hidden: false,
            pointer: None,
            press: None,
            before_press: None,
            field: Field::new(edit),
            shown: Shown::default(),
            progress: Progress::default(),
            scroll_goal: 0.0,
            drawn: now,
            going: Going::default(),
            clock: Clock::new(windows[0], super::WM_PICTURE),
            after: Vec::new(),
            captured: None,
            warmed: None,
            asked_icons: HashSet::new(),
            fresh_tab: None,
            is_choosing: false,
            told_layout: None,
            ids: HashMap::new(),
            overlays: Vec::new(),
        };
        core.know_motion();
        core
    }

    fn know_motion(&mut self) {
        let is_calm = match self.state.settings.motion.as_str() {
            "on" => false,
            "off" => true,
            _ => !crate::draw::is_animated(),
        };
        self.moves.is_calm = is_calm;
        self.mark_moves.is_calm = is_calm;
    }

    pub fn say(&mut self, say: Say) {
        self.after.push(After::Say(say));
    }

    pub fn tell(&mut self, command: IpcCommand) {
        self.say(Say::Do(command));
    }

    fn ui(&mut self, event: UiEvent, takes_keyboard: bool) {
        self.say(Say::Ui(event, takes_keyboard));
    }

    // ------------------------------------------------------------------ what happened

    pub fn take(&mut self, event: &UiEvent) {
        let old = self.state.tabs.clone();
        let Changed { anything, switched, look } = match (event, self.chosen) {
            // Sent before the browser knew of the choice made here.
            (UiEvent::TabsUpdated { tabs, active_tab_id, .. }, Some(id)) if *active_tab_id != Some(id) && tabs.iter().any(|t| t.id == id) => {
                let mut event = event.clone();
                if let UiEvent::TabsUpdated { active_tab_id, .. } = &mut event {
                    *active_tab_id = Some(id);
                }
                self.state.take(&event)
            }
            _ => self.state.take(event),
        };
        match event {
            UiEvent::AutocompleteResults { query, suggestions } => {
                if self.field.is_open && self.field.typed.as_deref() == Some(query) {
                    self.field.found.clone_from(suggestions);
                    self.complete(query);
                    self.show_list();
                }
            }
            UiEvent::PageFocused => {
                // This can come late, when somebody is typing here already.
                if self.state.is_on_page() && !self.field.has_keyboard() {
                    self.leave_address(false);
                }
            }
            UiEvent::TabCaptured { tab_id, .. } if self.shown.preview_of == Some(*tab_id) => self.show_preview(*tab_id),
            UiEvent::IconKept { .. } | UiEvent::SiteIcons { .. } => {
                let one = match event {
                    UiEvent::IconKept { icon, .. } => Some(icon.as_str()),
                    _ => None,
                };
                self.kit.forget_pictures(one);
                if let Some(clear) = &self.clear {
                    clear.forget_pictures(one);
                }
                self.touch_all();
            }
            _ => {}
        }
        if look {
            self.know_motion();
            self.set_look(self.appearance);
        }
        if !anything {
            return;
        }
        if switched {
            self.leave_address(true);
            self.hide_preview();
        }
        self.follow_loading();
        self.arrange(&old, true);
        if switched {
            self.keep_in_sight();
        }
        self.meet_new_tab();
        self.ask_for_icons();
    }

    pub fn set_look(&mut self, appearance: Appearance) {
        self.appearance = appearance;
        let look = Look::new(appearance, &self.state.settings);
        if look != self.look {
            self.look = look;
            self.touch_all();
        }
    }

    /// The window has this size now, in pixels of the display.
    pub fn resize(&mut self, (w, h): (f32, f32), scale: f32, is_maximized: bool, is_hidden: bool) {
        let size = (w / scale, h / scale);
        // Windows tells of some changes more than once.
        if (size, scale, is_hidden, is_maximized) == (self.size, self.kit.scale.get(), self.is_hidden, self.state.is_maximized) {
            return;
        }
        self.state.is_maximized = is_maximized;
        self.is_hidden = is_hidden;
        self.size = size;
        self.kit.scale.set(scale);
        if let Some(clear) = &self.clear {
            clear.scale.set(scale);
        }
        self.hide_floats();
        self.arrange(&[], false);
        self.keep_in_sight();
        self.touch_all();
    }

    pub fn frame(&self) -> Frame {
        let settings = &self.state.settings;
        let is_side = settings.uses_vertical_tabs();
        Frame {
            w: self.size.0,
            h: self.size.1,
            is_side,
            is_folded: is_side && settings.sidebar_collapsed,
            has_marks: settings.show_bookmarks_bar,
        }
    }

    /// Work out where everything goes. `old` are the tabs from before.
    fn arrange(&mut self, old: &[crate::types::TabSummary], glides: bool) {
        let now = Instant::now();
        let frame = self.frame();
        let is_same_kind = (frame.is_side, frame.is_folded) == (self.scene.frame.is_side, self.scene.frame.is_folded);
        self.scene.frame = frame;
        self.scene.entries = match &self.press {
            Some(Press { drag: Some(Drag::Strip { order, held, .. }), .. }) => keep_order(drag::entries(&self.state), order, held),
            _ => drag::entries(&self.state),
        };
        self.scene.strip = self.lay(&self.scene.entries);
        let reach = self.scene.strip.reach;
        self.scene.scroll = self.scene.scroll.clamp(0.0, reach);
        self.scroll_goal = self.scroll_goal.clamp(0.0, reach);

        let seen: Vec<(Spot, Area)> = self
            .scene
            .entries
            .iter()
            .filter(|e| !e.is_hidden)
            .zip(&self.scene.strip.places)
            .map(|(e, place)| (e.spot, *place))
            .chain([(Spot::NewTab, self.scene.strip.new_tab)])
            .collect();
        let chosen = self.state.active.map(Spot::Tab);
        let chosen = seen.iter().find(|(spot, _)| Some(*spot) == chosen).map(|(_, place)| *place);
        self.moves.settle(now, &seen, chosen, old, frame.is_side, glides && is_same_kind);

        let (has, settings) = (&self.state, &self.state.settings);
        let widths = |style, words: &str| self.kit.width(words, style);
        let things = Has {
            home: settings.show_home,
            star: has.is_on_page() && !has.is_private,
            split: has.split().is_some(),
            logins: has.has_logins,
            downloads: has.has_downloads,
            extensions: has.pinned_extensions().len() as u8,
            gaming: has.is_gaming,
            add_this: has.add_this().map(|(_, label, _)| widths(super::kit::LABEL, label) + 22.0),
            zoom: has.zoom_label().map(|label| widths(super::kit::SMALL, &label) + 16.0),
            shields: has.shields().map(|(_, count)| 30.0 + if count.is_empty() { 0.0 } else { 3.0 + widths(super::kit::LABEL, &count) }),
        };
        self.scene.tools = layout::tools(&frame, &things);

        let order: Vec<i64> = match &self.press {
            Some(Press { drag: Some(Drag::Mark { order, goal: None, .. }), .. }) => order.clone(),
            _ => self.state.marks.iter().map(|b| b.id).collect(),
        };
        let marks = if frame.has_marks { order } else { Vec::new() };
        let titles = marks.iter().filter_map(|id| self.state.marks.iter().find(|b| b.id == *id));
        let wide: Vec<(i64, f32)> = titles.map(|b| (b.id, view::mark_width(&self.kit, &b.title))).collect();
        let (places, all) = layout::marks(&frame, wide.iter().map(|(_, w)| *w));
        self.scene.marks = wide.iter().map(|(id, _)| *id).zip(places).collect();
        self.scene.all_marks = all;
        let seen: Vec<(Spot, Area)> = self.scene.marks.iter().map(|(id, place)| (Spot::Bookmark(*id), *place)).collect();
        self.mark_moves.settle(now, &seen, None, &[], false, glides);

        self.touch_changed(now);
        self.meet_pointer();
        self.tell_layout();
    }

    /// Of all that is there, have only that drawn again which looks different.
    fn touch_changed(&mut self, now: Instant) {
        self.touch_band(1);
        let (has, scene) = (&self.state, &self.scene);
        let ground = Ground {
            frame: scene.frame,
            scroll: scene.scroll,
            strip: (scene.strip.window, scene.strip.reach, self.moves.place(Spot::NewTab, now)),
            groups: has.groups.clone(),
            members: has.tabs.iter().map(|t| t.group).collect(),
            held: self.touch.held.clone(),
            panel: has.panel,
            is_maximized: has.is_maximized,
        };
        let shown = has.split().map(|_| has.shown()).unwrap_or_default();
        let face = |spot: Spot| {
            let tab = match spot {
                Spot::Tab(id) => has.tab(id),
                _ => None,
            };
            Face {
                spot,
                place: self.moves.place(spot, now),
                icon: tab.map(|t| has.tab_icon(t)),
                title: tab.map(state::title_of).unwrap_or_default(),
                is_shown: tab.map_or((false, false), |t| (has.active == Some(t.id), shown.contains(&t.id))),
                signs: tab.map_or([false; 6], |t| {
                    [t.is_loading, t.is_audible, t.is_muted, t.is_pinned, t.is_locked, t.sleep_state != TabSleepState::Active]
                }),
            }
        };
        let faces: Vec<Face> = scene.entries.iter().filter(|e| !e.is_hidden).map(|e| face(e.spot)).collect();
        let pill = self.moves.pill(now);
        let mark = |(id, _): &(i64, Area)| {
            let of = has.marks.iter().find(|b| b.id == *id);
            let icon = of.map_or(Icon::Glyph(""), |b| has.site_icon(&b.url, None));
            (*id, self.mark_moves.place(Spot::Bookmark(*id), now), of.map(|b| b.title.clone()).unwrap_or_default(), icon)
        };
        let marks = Some((scene.frame, scene.all_marks, self.touch.carried, scene.marks.iter().map(mark).collect()));
        let seen = Seen { ground: Some(ground), faces, pill, marks };
        let before = std::mem::replace(&mut self.seen, seen);

        if before.marks != self.seen.marks || self.mark_moves.is_gliding(now) {
            self.touch_band(2);
        }
        let is_same_row = before.ground == self.seen.ground
            && before.faces.len() == self.seen.faces.len()
            && before.faces.iter().zip(&self.seen.faces).all(|(a, b)| (a.spot, a.place) == (b.spot, b.place));
        if !is_same_row || self.moves.is_gliding(now) || !self.moves.ghosts.is_empty() {
            return self.touch_band(0);
        }
        let other: Vec<Spot> = before.faces.iter().zip(&self.seen.faces).filter(|(a, b)| a != b).map(|(_, b)| b.spot).collect();
        other.into_iter().for_each(|spot| self.touch_spot(spot));
        if before.pill != self.seen.pill {
            let (by, is_side) = (self.scene.scroll, self.scene.frame.is_side);
            for place in before.pill.into_iter().chain(self.seen.pill) {
                // A pinned one does not scroll.
                let moved = if is_side { area(place.x, place.y - by, place.w, place.h) } else { area(place.x - by, place.y, place.w, place.h) };
                self.touch_area(place.wider(12.0));
                self.touch_area(moved.wider(12.0));
            }
        }
    }

    fn lay(&self, entries: &[Entry]) -> layout::Strip {
        let width = |id| view::group_width(&self.kit, &self.state, id);
        layout::strip(&self.scene.frame, &drag::items(entries, &self.state, width))
    }

    /// The page below places its menus beside the buttons they belong to.
    fn tell_layout(&mut self) {
        let of = |a: Area| [a.x, a.y, a.w, a.h];
        let spots = [Spot::Shields, Spot::Menu, Spot::Zoom, Spot::Logins, Spot::Extensions, Spot::Downloads, Spot::Gaming, Spot::Split, Spot::Engine];
        let menus = spots.iter().filter_map(|s| Some((popup_of(*s)?.to_string(), of(self.scene.place_of(*s)?))));
        let groups = self.scene.placed().filter_map(|(e, place)| match e.spot {
            Spot::Group(id) => Some((format!("group-{}", id.0), of(place))),
            _ => None,
        });
        let event = UiEvent::BarLayout {
            places: menus.chain(groups).collect(),
            address: of(self.scene.tools.address),
            head: self.scene.frame.head(),
            side: self.scene.frame.side(),
        };
        if self.told_layout.as_ref() != Some(&event) && self.size.0 > 0.0 {
            self.told_layout = Some(event.clone());
            self.ui(event, false);
        }
    }

    /// A page of this window that starts anew has to hear it again.
    pub fn layout_event(&self) -> Option<UiEvent> {
        self.told_layout.clone()
    }

    fn follow_loading(&mut self) {
        let now = Instant::now();
        let (tab, is_loading) = self.state.current().map_or((None, false), |t| (Some(t.id), t.is_loading));
        let progress = &mut self.progress;
        if progress.tab != tab {
            *progress = Progress { tab, since: is_loading.then_some(now), over: None };
        } else if is_loading && (progress.since.is_none() || progress.over.is_some()) {
            *progress = Progress { tab, since: Some(now), over: None };
        } else if let (false, Some(since), None) = (is_loading, progress.since, progress.over) {
            progress.over = Some((now, Progress::share(since, now)));
        }
    }

    /// The address bar is ready to type in as soon as a new tab is there.
    fn meet_new_tab(&mut self) {
        let current = self.state.current().filter(|t| t.url == NEWTAB_URL || t.url.is_empty()).map(|t| t.id);
        if current.is_some() && current != self.fresh_tab {
            self.open_address(false);
        } else if current.is_none() && self.fresh_tab.is_some() && self.field.typed.is_none() {
            self.leave_address(true);
        }
        self.fresh_tab = current;
    }

    fn ask_for_icons(&mut self) {
        if self.state.is_private || !self.state.settings.privacy.find_icons || !self.state.settings.show_bookmarks_bar {
            return;
        }
        let lacks = |url: &str| !self.asked_icons.contains(url) && self.state.lacks_icon(url);
        if self.state.marks.iter().any(|b| lacks(&b.url)) {
            self.start(Timer::Icons, ICONS_AFTER);
        }
    }

    // ------------------------------------------------------------------ timers

    fn start(&self, timer: Timer, after: u32) {
        unsafe { SetTimer(Some(self.windows[0]), timer as usize, after, None) };
    }

    fn stop(&self, timer: Timer) {
        let _ = unsafe { KillTimer(Some(self.windows[0]), timer as usize) };
    }

    pub fn on_timer(&mut self, timer: Timer) {
        self.stop(timer);
        match (timer, self.touch.hover) {
            (Timer::Tip, Some(spot)) if self.press.is_none() => self.show_tip(spot),
            (Timer::Preview, Some(Spot::Tab(id) | Spot::CloseTab(id) | Spot::Sound(id))) if self.press.is_none() => self.show_preview(id),
            (Timer::PreviewOver, _) => self.hide_preview(),
            (Timer::Reach, Some(Spot::Tab(id))) => self.tell(IpcCommand::ReachFor { tab_id: id }),
            (Timer::Icons, _) => {
                let lacking = self.state.marks.iter().map(|b| b.url.clone());
                let urls: Vec<String> = lacking.filter(|url| !self.asked_icons.contains(url) && self.state.lacks_icon(url)).collect();
                self.asked_icons.extend(urls.iter().cloned());
                if !urls.is_empty() {
                    self.tell(IpcCommand::FindIcons { urls });
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ the pointer

    /// What lies at a place. In a window that fills the screen, its edge belongs to the
    /// tabs, so that nobody has to aim.
    pub fn spot_at(&self, (x, y): (f32, f32)) -> Option<Spot> {
        let frame = &self.scene.frame;
        let y = if self.state.is_maximized && !frame.is_side && y < 5.0 { 5.5 } else { y };
        let x = if self.state.is_maximized && !frame.is_side && y < frame.tools_top() && x < 8.0 { 8.5 } else { x };
        let at = (x, y);
        if (0..3).any(|i| frame.window_button(i).holds(at)) {
            let index = ((x - frame.window_button(0).x) / frame.window_button(0).w) as usize;
            return [Spot::Minimize, Spot::Maximize, Spot::Close].get(index.min(2)).copied();
        }
        if y < frame.head() && y >= frame.tools_top() {
            let is_in = |(_, place): &&(Spot, Area)| place.holds(at);
            if let Some((spot, _)) = self.scene.tools.places.iter().find(is_in) {
                // The icon in front of an address is nothing to press.
                let is_engine = *spot == Spot::Engine;
                return Some(if is_engine && !self.engine_opens() { Spot::Address } else { *spot });
            }
            if self.scene.tools.address.holds(at) {
                return Some(Spot::Address);
            }
            if frame.has_marks {
                if let Some((id, _)) = self.scene.marks.iter().find(|(_, place)| place.holds(at)) {
                    return Some(Spot::Bookmark(*id));
                }
                return Some(Spot::AllBookmarks).filter(|_| self.scene.all_marks.holds(at));
            }
            return None;
        }
        if !frame.strip().holds(at) {
            return None;
        }
        let window = self.scene.strip.window;
        for (entry, place) in self.scene.placed() {
            if self.scene.scrolls(entry) && !window.holds(at) {
                continue;
            }
            // Between two of them nothing is lost.
            let near = if frame.is_side { place } else { area(place.x - 1.5, place.y, place.w + 3.0, place.h) };
            let Spot::Tab(id) = entry.spot else {
                if near.holds(at) {
                    return Some(entry.spot);
                }
                continue;
            };
            let tab = self.state.tab(id)?;
            let only_icon = entry.is_pinned || frame.is_folded;
            let has_sound = (tab.is_audible || tab.is_muted) && (entry.is_pinned || !frame.is_folded);
            if has_sound && view::sound_of(place, entry.is_pinned, frame).holds(at) {
                return Some(Spot::Sound(id));
            }
            if near.holds(at) {
                // Its button too reaches up to the edge of the screen.
                let close = view::close_of(place);
                let up = if self.state.is_maximized && !frame.is_side { close.y } else { 0.0 };
                let can_close = !only_icon && area(close.x, close.y - up, close.w, close.h + up).holds(at);
                return Some(if can_close { Spot::CloseTab(id) } else { entry.spot });
            }
        }
        if self.scene.strip.new_tab.holds(at) {
            return Some(Spot::NewTab);
        }
        if frame.is_side {
            return (0..layout::FEET).map(Spot::Foot).find(|s| self.scene.place_of(*s).is_some_and(|p| p.holds(at)));
        }
        Some(Spot::TabSearch).filter(|_| layout::tab_search().holds(at))
    }

    fn engine_opens(&self) -> bool {
        self.state.address_icon(self.field.typed.as_deref()).2
    }

    /// The edge of the window that is so close that a press would resize it.
    pub fn edge_at(&self, (x, y): (f32, f32)) -> Option<&'static str> {
        if self.state.is_maximized || self.is_hidden {
            return None;
        }
        let (w, h) = self.size;
        let corner = if y < h / 2.0 { 8.0 } else { 10.0 };
        let (left, right) = (x < corner, x > w - corner);
        let (top, bottom) = (y < corner, y > h - corner);
        Some(match (top, bottom, left, right) {
            (true, _, true, _) => "nw",
            (true, _, _, true) => "ne",
            (_, true, true, _) => "sw",
            (_, true, _, true) => "se",
            _ if y < 4.0 => "n",
            _ if y > h - 5.0 => "s",
            _ if x < 5.0 => "w",
            _ if x > w - 5.0 => "e",
            _ => return None,
        })
    }

    pub fn is_over_text(&self, at: (f32, f32)) -> bool {
        self.press.is_none() && self.spot_at(at) == Some(Spot::Address)
    }

    pub fn is_dragging(&self) -> bool {
        self.press.as_ref().is_some_and(|p| p.drag.is_some())
    }

    /// Things may have come to lie elsewhere below a pointer that has not moved.
    fn meet_pointer(&mut self) {
        if let (Some(at), None) = (self.pointer, &self.press) {
            let spot = self.spot_at(at);
            if spot != self.touch.hover {
                self.hover(spot);
            }
        }
    }

    fn hover(&mut self, spot: Option<Spot>) {
        let now = Instant::now();
        let before = std::mem::replace(&mut self.touch.hover, spot);
        for spot in [before, spot].into_iter().flatten() {
            self.touch_spot(spot);
        }
        self.moves.warm(spot, now);
        let tab_of = |spot: Option<Spot>| match spot {
            Some(Spot::Tab(id) | Spot::CloseTab(id) | Spot::Sound(id)) => Some(id),
            _ => None,
        };
        // Names of buttons.
        self.hide_tip();
        let has_tip = spot.is_some_and(|s| self.state.tip(s).is_some());
        if has_tip {
            let was_there = self.shown.tip_left.is_some_and(|at| now - at < Duration::from_millis(400));
            self.start(Timer::Tip, if was_there { NEXT_TIP_AFTER } else { TIP_AFTER });
        } else {
            self.stop(Timer::Tip);
        }
        // Views of tabs.
        if tab_of(before) != tab_of(spot) {
            self.stop(Timer::Reach);
            self.stop(Timer::Preview);
            if tab_of(spot).is_some() && self.state.settings.tabs.tab_previews {
                self.stop(Timer::PreviewOver);
                let is_there = self.shown.preview_of.is_some();
                self.start(Timer::Preview, if is_there { NEXT_PREVIEW_AFTER } else { PREVIEW_AFTER });
                self.capture_shown(now);
            } else if self.shown.preview_of.is_some() {
                self.start(Timer::PreviewOver, PREVIEW_STAYS);
            }
            let sleeps = |id| self.state.tab(id).is_some_and(|t| t.sleep_state != crate::types::TabSleepState::Active);
            if tab_of(spot).is_some_and(sleeps) {
                self.start(Timer::Reach, REACH_AFTER);
            }
        }
        if let (Some(Spot::Bookmark(_)), true) = (spot, self.warmed.is_none_or(|at| now - at > WARM_GAP)) {
            self.warmed = Some(now);
            self.tell(IpcCommand::WarmUp { url: None });
        }
    }

    /// Only pages on screen can be captured, so that is done when the pointer comes near.
    fn capture_shown(&mut self, now: Instant) {
        if self.captured.is_some_and(|at| now - at < CAPTURE_GAP) {
            return;
        }
        self.captured = Some(now);
        for id in self.state.shown() {
            if self.state.tab(id).is_some_and(|t| !state::is_builtin(&t.url)) {
                self.tell(IpcCommand::CaptureTab { tab_id: id });
            }
        }
    }

    pub fn pointer_moved(&mut self, at: (f32, f32)) {
        self.pointer = Some(at);
        let Some(press) = &mut self.press else {
            let spot = self.edge_at(at).map_or_else(|| self.spot_at(at), |_| None);
            if spot != self.touch.hover {
                self.hover(spot);
            }
            return;
        };
        let (dx, dy) = (at.0 - press.at.0, at.1 - press.at.1);
        if press.drag.is_none() && press.button == Button::Left && dx.hypot(dy) >= DRAG_AFTER {
            self.begin_drag();
        }
        if self.is_dragging() {
            self.drag_to(at);
        } else if let Some(Press { spot, .. }) = &self.press {
            // Let go beside it, a button does nothing.
            let spot = spot.filter(|s| self.spot_at(at) == Some(*s));
            if self.touch.pressed != spot {
                self.show_pressed(spot);
            }
        }
    }

    pub fn pointer_left(&mut self) {
        if self.press.is_none() {
            self.pointer = None;
            self.hover(None);
        }
    }

    fn show_pressed(&mut self, spot: Option<Spot>) {
        for spot in [self.touch.pressed, spot].into_iter().flatten() {
            self.touch_spot(spot);
        }
        self.touch.pressed = spot;
        self.moves.push(spot, Instant::now());
    }

    pub fn pressed(&mut self, button: Button, at: (f32, f32), is_double: bool, keys: Keys) {
        self.pointer = Some(at);
        self.hide_floats_but_list();
        if let (Button::Left, Some(edge)) = (button, self.edge_at(at)) {
            return self.tell(IpcCommand::StartWindowResize { edge: edge.to_string() });
        }
        let spot = self.spot_at(at);
        if spot != self.touch.hover {
            self.hover(spot);
        }
        self.stop(Timer::Tip);
        self.stop(Timer::Preview);
        // Menus close, unless this is the button that closes them itself.
        let own = spot.and_then(popup_of);
        if !self.state.open.is_empty() && !own.is_some_and(|name| self.state.is_open(name)) {
            self.ui(UiEvent::BarTouched, false);
        }
        if !matches!(spot, Some(Spot::Address | Spot::Engine)) {
            self.leave_address(false);
        }
        let Some(spot) = spot else {
            if button == Button::Left {
                let drag = if is_double { IpcCommand::ToggleMaximizeWindow } else { IpcCommand::StartWindowDrag };
                self.tell(drag);
            }
            return;
        };
        if spot == Spot::Address {
            if button == Button::Left {
                self.open_address(true);
            }
            return;
        }
        let before = self.state.active;
        if let (Spot::Tab(id), Button::Left) = (spot, button) {
            if before != Some(id) {
                self.choose(id);
            }
        }
        if let (Spot::Bookmark(id), Button::Left, false) = (spot, button, keys.ctrl) {
            if let Some(url) = self.mark_url(id).filter(|url| state::is_web(url)) {
                self.tell(IpcCommand::WarmUp { url: Some(url) });
            }
        }
        if button == Button::Left {
            self.show_pressed(Some(spot));
        }
        self.press = Some(Press { spot: Some(spot), button, at, keys, drag: None });
        self.before_press = before;
        self.after.push(After::Capture(true));
    }

    /// The browser turns to this tab now. What it tells from here on is newer than that.
    pub fn choice_heard(&mut self, id: TabId) {
        self.chosen.take_if(|chosen| *chosen == id);
    }

    /// Turn to a tab. The browser follows, but nobody has to wait for it to see it.
    fn choose(&mut self, id: TabId) {
        let old = self.state.tabs.clone();
        self.tell(IpcCommand::SelectTab { tab_id: id });
        self.chosen = Some(id);
        self.state.active = Some(id);
        self.state.is_bookmarked = false;
        self.leave_address(true);
        self.follow_loading();
        self.arrange(&old, true);
    }

    pub fn released(&mut self, button: Button, at: (f32, f32)) {
        let Some(press) = self.press.take_if(|p| p.button == button) else {
            return;
        };
        self.after.push(After::Capture(false));
        self.show_pressed(None);
        if let Some(drag) = press.drag {
            self.drop(drag, at);
            return self.meet_pointer();
        }
        let Some(spot) = press.spot.filter(|s| self.spot_at(at) == Some(*s)) else {
            return self.meet_pointer();
        };
        match button {
            Button::Left => self.activate(spot, press.keys),
            Button::Middle => match spot {
                Spot::Tab(id) | Spot::CloseTab(id) | Spot::Sound(id) => self.tell(IpcCommand::CloseTab { tab_id: id }),
                Spot::Bookmark(_) | Spot::Home | Spot::NewTab => self.activate(spot, Keys { ctrl: true, ..Keys::default() }),
                _ => {}
            },
            Button::Right => self.menu_for(spot, at),
        }
        self.meet_pointer();
    }

    /// Windows took the mouse away, for example as another window came to the front.
    pub fn lost_pointer(&mut self) {
        if self.press.take().is_some() {
            self.show_pressed(None);
            self.end_drag();
        }
    }

    fn mark_url(&self, id: i64) -> Option<String> {
        self.state.marks.iter().find(|b| b.id == id).map(|b| b.url.clone())
    }

    /// Below `spot`, for a menu.
    fn press_event(&self, name: &str, at: (f32, f32)) -> UiEvent {
        UiEvent::BarPressed { name: name.to_string(), x: at.0, y: at.1, tab_id: None, group_id: None, id: None }
    }

    /// A button was pressed, by mouse, keyboard or a helper.
    pub fn activate(&mut self, spot: Spot, keys: Keys) {
        if self.state.is_off(spot) {
            return;
        }
        if let Some(command) = self.state.command(spot) {
            self.tell(command);
            return;
        }
        let place = self.scene.place_of(spot).unwrap_or(area(0.0, 0.0, 0.0, 0.0));
        match spot {
            Spot::Tab(id) => {
                if self.state.active != Some(id) {
                    self.choose(id);
                }
            }
            Spot::Group(id) => self.fold(id),
            Spot::Home => self.follow(NEWTAB_URL.to_string(), keys),
            Spot::Bookmark(id) => {
                if let Some(url) = self.mark_url(id) {
                    self.follow(url, keys);
                }
            }
            Spot::Address => self.open_address(true),
            Spot::AddThis => {
                if let Some((id, ..)) = self.state.add_this() {
                    self.state.start_adding(&id);
                    self.tell(IpcCommand::InstallExtension { source: id });
                    self.arrange(&[], false);
                }
            }
            Spot::Extension(at) => {
                let Some(x) = self.state.pinned_extensions().get(usize::from(at)).map(|x| (*x).clone()) else {
                    return;
                };
                if x.has_popup {
                    let (x0, y0) = (place.right().round(), (place.bottom() + 5.0).round());
                    self.tell(IpcCommand::OpenExtensionPopup { id: x.id, x: f64::from(x0), y: f64::from(y0) });
                } else if x.has_options {
                    self.tell(IpcCommand::OpenExtensionOptions { id: x.id });
                } else {
                    let message = format!("{} works on its own and has nothing to open", x.name);
                    self.ui(UiEvent::Toast { message }, false);
                }
            }
            _ => {
                if let Some(name) = popup_of(spot) {
                    self.is_choosing = spot == Spot::Engine && self.field.is_open;
                    // What it opens would lie below the suggestions.
                    self.hide_list();
                    self.ui(self.press_event(name, (place.x, place.bottom() + 4.0)), true);
                }
            }
        }
    }

    fn follow(&mut self, url: String, keys: Keys) {
        self.tell(if keys.ctrl {
            IpcCommand::NewTab { url: Some(url), background: true, index: None }
        } else {
            IpcCommand::Navigate { input: url }
        });
    }

    fn fold(&mut self, id: GroupId) {
        if let Some(group) = self.state.group(id) {
            let group = crate::types::TabGroup { collapsed: !group.collapsed, ..group.clone() };
            self.tell(IpcCommand::UpdateGroup { group });
        }
    }

    pub fn menu_for(&mut self, spot: Spot, at: (f32, f32)) {
        let (name, tab_id, group_id, id) = match spot {
            Spot::Tab(id) | Spot::CloseTab(id) | Spot::Sound(id) => ("tab", Some(id), None, None),
            Spot::Group(id) => ("group", None, Some(id), None),
            Spot::Extension(at) => {
                let Some(id) = self.state.pinned_extensions().get(usize::from(at)).map(|x| x.id.clone()) else {
                    return;
                };
                ("extension", None, None, Some(id))
            }
            _ => return,
        };
        self.ui(UiEvent::BarPressed { name: name.to_string(), x: at.0, y: at.1, tab_id, group_id, id }, true);
    }

    pub fn wheel(&mut self, notches: f32) {
        if self.scene.strip.reach > 0.0 {
            self.scroll_goal = (self.scroll_goal - notches * NOTCH).clamp(0.0, self.scene.strip.reach);
            self.hide_preview();
            self.touch_band(0);
        }
    }

    /// Scroll so that the chosen tab is there as a whole.
    fn keep_in_sight(&mut self) {
        let Some(id) = self.state.active else {
            return;
        };
        let (strip, is_side) = (&self.scene.strip, self.scene.frame.is_side);
        let Some(place) = drag::place_in(&self.scene.entries, strip, Spot::Tab(id)).filter(|_| strip.reach > 0.0 && !self.scene.is_pinned(id)) else {
            return;
        };
        let (from, to, start, end, edge) = if is_side {
            (place.y, place.bottom(), strip.window.y, strip.window.bottom(), 1.0)
        } else {
            (place.x, place.right(), strip.window.x, strip.window.right(), 9.0)
        };
        let goal = if from - self.scroll_goal < start + edge {
            from - start - edge
        } else if to - self.scroll_goal > end - edge {
            to - end + edge
        } else {
            return;
        };
        self.scroll_goal = goal.clamp(0.0, strip.reach);
        if self.drawn.elapsed() > Duration::from_secs(1) && self.scene.scroll == 0.0 || self.moves.is_calm {
            self.scene.scroll = self.scroll_goal;
        }
    }

    // ------------------------------------------------------------------ dragging

    fn begin_drag(&mut self) {
        let now = Instant::now();
        let Some(press) = &self.press else {
            return;
        };
        let before = self.before_press;
        let drag = match press.spot {
            Some(Spot::Bookmark(id)) if self.mark_url(id).is_some_and(|url| state::is_web(&url)) => {
                self.touch.carried = Some(id);
                Drag::Mark { id, order: self.state.marks.iter().map(|b| b.id).collect(), goal: None }
            }
            Some(spot @ (Spot::Tab(_) | Spot::Group(_))) => {
                let held: Vec<Spot> = match spot {
                    Spot::Group(id) => {
                        let members = self.state.members(id).map(|t| Spot::Tab(t.id));
                        std::iter::once(spot).chain(members).collect()
                    }
                    _ => vec![spot],
                };
                let Some(place) = self.scene.place_of(spot) else {
                    return;
                };
                let grab = (press.at.0 - place.x, press.at.1 - place.y);
                self.touch.held.clone_from(&held);
                Drag::Strip { held, grab, order: self.scene.entries.clone(), side: None, before: before.filter(|b| Spot::Tab(*b) != spot) }
            }
            _ => return,
        };
        self.show_pressed(None);
        self.moves.warm(None, now);
        if let Some(press) = &mut self.press {
            press.drag = Some(drag);
        }
        self.hide_floats();
    }

    /// The area of the pages, in the units of the bar.
    fn page_area(&self) -> Area {
        let inset = if self.state.is_maximized { 0.0 } else { PAGE_INSET as f32 };
        let frame = &self.scene.frame;
        let left = if frame.is_side { frame.side() } else { inset };
        let right = if self.state.panel == crate::types::SidePanelKind::None { inset } else { SIDE_PANEL_WIDTH as f32 };
        area(left, frame.head(), (frame.w - left - right).max(0.0), (frame.h - frame.head() - inset).max(0.0))
    }

    /// The tab whose page is at a place.
    fn page_at(&self, at: (f32, f32)) -> Option<TabId> {
        let all = self.page_area();
        if !all.holds(at) {
            return None;
        }
        match self.state.split() {
            Some(split) => {
                let gap = PAGE_INSET as f32;
                let left = ((all.w - gap).max(0.0) * f32::from(split.ratio) / 1000.0).round();
                if at.0 < all.x + left {
                    Some(split.left)
                } else {
                    (at.0 >= all.x + left + gap).then_some(split.right)
                }
            }
            None => self.state.active,
        }
    }

    fn side_at(&self, (x, y): (f32, f32), dragged: Spot, before: Option<TabId>) -> Option<Side> {
        let Spot::Tab(id) = dragged else {
            return None;
        };
        let (w, h) = self.size;
        if (x < -20.0 || y < -20.0 || x > w + 20.0 || y > h + 20.0) && self.state.tabs.len() > 1 {
            return Some(Side::Window);
        }
        let partner = self.state.tab(before?)?;
        let is_page = |tab: &crate::types::TabSummary| !state::is_builtin(&tab.url);
        let can_split = !self.state.is_split(id) && (is_page(partner) || self.state.tab(id).is_some_and(is_page));
        let page = self.page_area();
        let inner = area(page.x, page.y + 30.0, page.w, page.h - 30.0);
        (can_split && inner.holds((x, y))).then(|| if x < page.middle().0 { Side::Left } else { Side::Right })
    }

    fn drag_to(&mut self, at: (f32, f32)) {
        let moment = Instant::now();
        let Some(Press { drag: Some(drag), .. }) = &self.press else {
            return;
        };
        match drag {
            Drag::Strip { held, grab, before, .. } => {
                let (held, grab, before) = (held.clone(), *grab, *before);
                let side = self.side_at(at, held[0], before);
                let is_pinned = matches!(held[0], Spot::Tab(id) if self.scene.is_pinned(id));
                let by = if is_pinned { 0.0 } else { self.scene.scroll };
                let is_side = self.scene.frame.is_side;
                let corner = (at.0 - grab.0 + if is_side { 0.0 } else { by }, at.1 - grab.1 + if is_side { by } else { 0.0 });
                let order = drag::order_at(&self.scene.entries, &held, corner, |order| drag::place_in(order, &self.lay(order), held[0]));
                let has_new_order = order != self.scene.entries;
                if let Some(Press { drag: Some(Drag::Strip { order: now, side: shown, .. }), .. }) = &mut self.press {
                    *now = order;
                    *shown = side;
                }
                if has_new_order {
                    self.arrange(&[], true);
                }
                self.hold(&held, corner, moment);
                self.show_side(side);
                self.touch_band(0);
            }
            Drag::Mark { id, .. } => {
                let id = *id;
                let bar = area(0.0, self.scene.frame.marks_top(), self.scene.frame.w, self.scene.frame.head() - self.scene.frame.marks_top());
                let is_home = !self.state.is_private && self.scene.frame.has_marks && bar.holds(at);
                let goal = if is_home { None } else { self.goal_at(at) };
                let order = if is_home { drag::marks_at(&self.scene.marks, id, at.0) } else { self.state.marks.iter().map(|b| b.id).collect() };
                let now_first: Vec<i64> = self.scene.marks.iter().map(|(id, _)| *id).collect();
                if let Some(Press { drag: Some(Drag::Mark { order: now, goal: shown, .. }), .. }) = &mut self.press {
                    now.clone_from(&order);
                    *shown = goal;
                }
                if order != now_first {
                    self.arrange(&[], true);
                }
                self.show_goal(goal);
                if is_home {
                    self.hide_note();
                } else if let Some(mark) = self.state.marks.iter().find(|b| b.id == id).cloned() {
                    self.show_carried(&mark.title, &mark.url, at);
                }
            }
        }
    }

    /// What is dragged stays below the pointer, as far as the strip goes.
    fn hold(&mut self, held: &[Spot], (x, y): (f32, f32), now: Instant) {
        let is_side = self.scene.frame.is_side;
        let places: Vec<(Spot, Area)> = held.iter().filter_map(|s| Some((*s, drag::place_in(&self.scene.entries, &self.scene.strip, *s)?))).collect();
        let (Some((_, first)), Some((_, last))) = (places.first().copied(), places.last().copied()) else {
            return;
        };
        let is_pinned = matches!(held[0], Spot::Tab(id) if self.scene.is_pinned(id));
        let (by, all) = (self.scene.scroll, self.scene.frame.strip());
        let room = self.scene.strip.window;
        let (dx, dy) = if is_pinned {
            (x.clamp(all.x + 4.0, (all.right() - first.w).max(all.x + 4.0)) - first.x, if is_side { y.max(all.y) - first.y } else { 0.0 })
        } else if is_side {
            let low = (room.bottom() + by - (last.bottom() - first.y)).max(room.y + by);
            (0.0, y.clamp(room.y + by, low) - first.y)
        } else {
            let far = (room.right() + by - (last.right() - first.x)).max(room.x + by);
            (x.clamp(room.x + by, far) - first.x, 0.0)
        };
        for (spot, place) in places {
            self.moves.hold(spot, area(place.x + dx, place.y + dy, place.w, place.h), now);
            if self.state.active.map(Spot::Tab) == Some(spot) {
                self.moves.hold_pill(area(place.x + dx, place.y + dy, place.w, place.h), now);
            }
        }
    }

    fn drop(&mut self, drag: Drag, at: (f32, f32)) {
        self.end_drag();
        match drag {
            Drag::Strip { held, grab, order, side, before } => match (held[0], side) {
                (Spot::Tab(id), Some(Side::Window)) => self.tell(IpcCommand::MoveTabToNewWindow { tab_id: id }),
                (Spot::Tab(id), Some(side)) => {
                    if let Some(before) = before {
                        self.tell(IpcCommand::SelectTab { tab_id: before });
                        self.tell(IpcCommand::SplitWith { tab_id: Some(id) });
                        if side == Side::Left {
                            self.tell(IpcCommand::SwapSplit);
                        }
                    }
                }
                (Spot::Tab(id), None) => {
                    let place = drag::place_in(&order, &self.lay(&order), held[0]).unwrap_or(area(0.0, 0.0, 0.0, 0.0));
                    let by = self.scene.scroll;
                    let is_past = if self.scene.frame.is_side { at.1 - grab.1 + by - place.y > 8.0 } else { at.0 - grab.0 + by - place.x > 8.0 };
                    if let Some(command) = drag::drop_tab(&order, id, &self.state, is_past) {
                        self.adopt(&command);
                        self.tell(command);
                    }
                }
                (Spot::Group(id), _) => {
                    if let Some(command) = drag::drop_group(&order, id) {
                        self.adopt(&command);
                        self.tell(command);
                    }
                }
                _ => {}
            },
            Drag::Mark { id, order, goal } => {
                let url = self.mark_url(id).unwrap_or_default();
                if let Some(goal) = goal {
                    self.open_at(goal, url);
                } else if let Some(at) = order.iter().position(|o| *o == id) {
                    let old: Vec<i64> = self.state.marks.iter().map(|b| b.id).collect();
                    if old != order {
                        let after = at.checked_sub(1).map(|before| order[before]);
                        self.state.marks.sort_by_key(|b| order.iter().position(|o| *o == b.id));
                        self.tell(IpcCommand::MoveBookmark { id, after });
                    }
                }
            }
        }
        self.arrange(&[], true);
    }

    /// The browser will say the same in a moment. Until then nothing jumps back.
    fn adopt(&mut self, command: &IpcCommand) {
        match command {
            IpcCommand::MoveTab { tab_id, to_index, group } => {
                if let Some(at) = self.state.tabs.iter().position(|t| t.id == *tab_id) {
                    let mut tab = self.state.tabs.remove(at);
                    tab.group = *group;
                    let at = (*to_index).min(self.state.tabs.len());
                    self.state.tabs.insert(at, tab);
                }
            }
            IpcCommand::MoveGroup { group_id, to_index } => {
                let (moved, mut rest): (Vec<_>, Vec<_>) = self.state.tabs.drain(..).partition(|t| t.group == Some(*group_id));
                let at = (*to_index).min(rest.len());
                rest.splice(at..at, moved);
                self.state.tabs = rest;
            }
            _ => {}
        }
    }

    fn end_drag(&mut self) {
        self.touch.held.clear();
        self.touch.carried = None;
        self.show_goal(None);
        self.hide_note();
        self.touch_all();
    }

    fn goal_at(&self, at: (f32, f32)) -> Option<Goal> {
        let frame = &self.scene.frame;
        if frame.strip().holds(at) {
            let placed: Vec<(Entry, Area)> = self.scene.placed().map(|(e, place)| (*e, place)).collect();
            return Some(drag::goal_at(frame, &placed, &self.scene.entries, at));
        }
        // Right below the bar it is more likely still on its way.
        self.page_at((at.0, at.1 - 30.0)).filter(|_| self.page_area().holds(at)).map(Goal::Into)
    }

    fn show_goal(&mut self, goal: Option<Goal>) {
        let (landing, mark) = match goal {
            Some(Goal::Into(id)) => (Some(id), None),
            Some(Goal::At(_, mark)) => (None, mark),
            None => (None, None),
        };
        if (landing, mark) != (self.touch.landing, self.touch.mark) {
            self.touch.landing = landing;
            self.touch.mark = mark;
            self.touch_band(0);
        }
    }

    fn open_at(&mut self, goal: Goal, url: String) {
        self.tell(match goal {
            Goal::Into(tab_id) => IpcCommand::OpenInTab { tab_id, url },
            Goal::At(index, _) => IpcCommand::NewTab { url: Some(url), background: false, index: Some(index) },
        });
    }

    /// A link that is dragged on the page below the bar. `false` once it is let go there.
    pub fn carry(&mut self, url: &str, title: &str, at: (f32, f32), phase: &str) {
        let goal = self.goal_at(at);
        if phase == "over" {
            self.show_goal(goal);
            return self.show_carried(title, url, at);
        }
        self.show_goal(None);
        self.hide_note();
        if let (Some(goal), "drop") = (goal, phase) {
            self.open_at(goal, url.to_string());
        }
    }

    // ------------------------------------------------------------------ what floats

    /// Where a place of the bar is on the screen, in pixels.
    fn on_screen(&self, (x, y): (f32, f32)) -> (i32, i32) {
        let scale = self.kit.scale.get();
        let mut at = POINT { x: (x * scale).round() as i32, y: (y * scale).round() as i32 };
        let _ = unsafe { ClientToScreen(self.root, &mut at) };
        (at.x, at.y)
    }

    fn screen(&self) -> RECT {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = unsafe { GetMonitorInfoW(MonitorFromWindow(self.root, MONITOR_DEFAULTTONEAREST), &mut info) };
        info.rcWork
    }

    fn with_floats(&mut self, show: impl FnOnce(&Self, &Floats, &Kit) -> Option<(Kind, (i32, i32), (f32, f32), Box<dyn FnOnce(&Floats)>)>) {
        if self.clear.is_none() {
            let painter = match Painter::for_clear() {
                Ok(painter) => painter,
                Err(e) => return crate::log_error!("windows that float cannot be drawn: {e}"),
            };
            let kit = Kit::new(painter, self.load.clone());
            kit.scale.set(self.kit.scale.get());
            self.clear = Some(kit);
        }
        let Some(kit) = self.clear.take() else {
            return;
        };
        let look = self.look.clone();
        let floats = Floats { kit: &kit, look: &look };
        if let Some((kind, (x, y), (w, h), draw)) = show(self, &floats, &kit) {
            let scale = kit.scale.get();
            let (screen, edge) = (self.screen(), (SHADOW * scale) as i32);
            let (wide, high) = ((w * scale) as i32, (h * scale) as i32);
            let x = x.clamp(screen.left + 4, (screen.right - wide - 4).max(screen.left + 4));
            let y = y.clamp(screen.top + 4, (screen.bottom - high - 4).max(screen.top + 4));
            let (root, data) = (self.root, self.data);
            let slot = match kind {
                Kind::Tip => &mut self.shown.tip,
                Kind::List => &mut self.shown.list,
                Kind::Preview => &mut self.shown.preview,
                Kind::Note => &mut self.shown.note,
            };
            if slot.is_none() {
                *slot = Float::new(FLOAT_CLASS, root, kind != Kind::List, data).ok();
            }
            if let Some(float) = slot {
                let size = (w + SHADOW * 2.0, h + SHADOW * 2.0);
                if let Err(e) = float.show(&kit, (x - edge, y - edge), size, || draw(&floats)) {
                    crate::log_error!("a window that floats was not drawn: {e}");
                }
            }
        }
        self.clear = Some(kit);
    }

    fn show_tip(&mut self, spot: Spot) {
        let (Some(words), Some(place)) = (self.state.tip(spot), self.scene.place_of(spot)) else {
            return;
        };
        if popup_of(spot).is_some_and(|name| self.state.is_open(name)) {
            return;
        }
        let at = match (self.scene.frame.is_side && place.y > self.scene.frame.head(), self.pointer) {
            (true, _) => self.on_screen((place.right() + 6.0, place.y + 2.0)),
            (false, Some((x, _))) => self.on_screen((x - 8.0, place.bottom().max(0.0) + 7.0)),
            _ => self.on_screen((place.x, place.bottom() + 7.0)),
        };
        self.with_floats(|_, floats, _| {
            let size = floats.tip_size(&words);
            Some((Kind::Tip, at, size, Box::new(move |f: &Floats| f.tip(&words))))
        });
    }

    fn hide_tip(&mut self) {
        if let Some(tip) = self.shown.tip.as_mut().filter(|t| t.is_shown()) {
            tip.hide();
            self.shown.tip_left = Some(Instant::now());
        }
    }

    fn show_preview(&mut self, id: TabId) {
        let is_busy = ["tab", "group", "menu", "palette"].iter().any(|name| self.state.is_open(name));
        let (Some(words), Some(place), false) = (self.state.preview(id), self.scene.place_of(Spot::Tab(id)), is_busy || self.is_dragging()) else {
            return self.hide_preview();
        };
        self.shown.preview_of = Some(id);
        let frame = self.scene.frame;
        let at = if frame.is_side { (frame.side() + 4.0, place.y) } else { (place.x, place.bottom() + 6.0) };
        let at = self.on_screen(at);
        let shot = self.state.shots.get(&id).and_then(|image| crate::config::decode_base64_image(image, 16 << 20).ok());
        self.with_floats(|_, floats, kit| {
            let view = shot.and_then(|file| kit.view_of_page(&file, (266.0, 166.25)).ok());
            let size = floats.preview_size(&words, view.is_some());
            Some((Kind::Preview, at, size, Box::new(move |f: &Floats| f.preview(&words, view.as_ref()))))
        });
    }

    fn hide_preview(&mut self) {
        self.shown.preview_of = None;
        if let Some(float) = &mut self.shown.preview {
            float.hide();
        }
    }

    fn show_side(&mut self, side: Option<Side>) {
        let (words, glyph, share) = match side {
            Some(Side::Left) => ("Show on the left", "i-split", 0.25),
            Some(Side::Right) => ("Show on the right", "i-split", 0.75),
            Some(Side::Window) => ("Move to a new window", "i-window", 0.5),
            None => return self.hide_note(),
        };
        let page = self.page_area();
        let middle = (page.x + page.w * share, page.y + page.h * 0.4);
        self.with_floats(|core, floats, _| {
            let size = floats.note_size(words, false);
            let at = core.on_screen((middle.0 - size.0 / 2.0, middle.1));
            Some((Kind::Note, at, size, Box::new(move |f: &Floats| f.note(words, &Icon::Glyph(glyph), false))))
        });
    }

    fn show_carried(&mut self, title: &str, url: &str, (x, y): (f32, f32)) {
        let words = if title.is_empty() { state::short_url(url).to_string() } else { title.to_string() };
        let icon = self.state.site_icon(url, None);
        let at = self.on_screen((x + 12.0, y + 8.0));
        self.with_floats(|_, floats, _| {
            let size = floats.note_size(&words, true);
            Some((Kind::Note, at, size, Box::new(move |f: &Floats| f.note(&words, &icon, true))))
        });
    }

    fn hide_note(&mut self) {
        if let Some(float) = &mut self.shown.note {
            float.hide();
        }
    }

    fn hide_floats_but_list(&mut self) {
        self.hide_tip();
        self.hide_preview();
    }

    pub fn hide_floats(&mut self) {
        self.hide_floats_but_list();
        self.hide_list();
    }

    // ------------------------------------------------------------------ the address bar

    /// Give the address bar the keyboard.
    pub fn open_address(&mut self, all: bool) {
        if self.is_hidden {
            // In full screen it is out of sight. The palette takes addresses too.
            if self.state.is_on_page() {
                self.ui(UiEvent::OpenCommandPalette, true);
            }
            return;
        }
        self.touch.focus = None;
        // Back from a menu, the typing goes on where it was.
        let all = all && !(self.field.is_open && !self.field.has_keyboard());
        if !self.field.is_open {
            self.field.is_open = true;
            self.field.typed = None;
            let text = self.state.full_address();
            self.field.begin(&text);
        }
        self.touch.is_typing = true;
        self.touch_band(1);
        self.after.push(After::Field { all });
    }

    /// `is_dropped`: what was typed is gone, also if the keyboard was not here.
    pub fn leave_address(&mut self, is_dropped: bool) {
        if is_dropped {
            self.fresh_tab = None;
        }
        if !self.field.is_open {
            return;
        }
        self.field.is_open = false;
        self.field.typed = None;
        self.touch.is_typing = false;
        self.hide_list();
        self.touch_band(1);
        self.after.push(After::NoField);
    }

    /// The text in the field changed by typing, pasting or taking back.
    pub fn typed(&mut self, text: String) {
        let before = self.field.typed.replace(text.clone()).unwrap_or_default();
        self.field.is_deleting = text.len() < before.len() || before.starts_with(&text);
        self.touch_band(1);
        if text.trim().is_empty() {
            return self.hide_list();
        }
        let now = Instant::now();
        if !self.state.is_on_page() && self.warmed.is_none_or(|at| now - at > WARM_GAP) {
            self.warmed = Some(now);
            self.tell(IpcCommand::WarmUp { url: None });
        }
        self.tell(IpcCommand::AutocompleteQuery { query: text });
    }

    /// Complete the name of the site, selected so that typing on replaces it.
    fn complete(&mut self, query: &str) {
        if self.field.is_deleting || !self.field.is_at_end() {
            return;
        }
        if let Some(rest) = state::completion(query, &self.field.found) {
            self.field.complete(query, &rest);
        }
    }

    fn show_list(&mut self) {
        let text = self.field.text();
        self.field.list = self.state.suggest(&text, &self.field.found);
        self.field.chosen = 0;
        self.field.hover = None;
        self.draw_list();
    }

    fn draw_list(&mut self) {
        let address = self.scene.tools.address;
        let at = self.on_screen((address.x, address.bottom() + 3.0));
        let (all, chosen, hover) = (self.field.list.clone(), self.field.chosen, self.field.hover);
        self.with_floats(|_, _, _| {
            let size = (address.w, view::suggestions_height(all.len()));
            Some((Kind::List, at, size, Box::new(move |f: &Floats| f.suggestions(address.w, &all, chosen, hover))))
        });
    }

    pub fn has_list(&self) -> bool {
        self.shown.list.as_ref().is_some_and(Float::is_shown)
    }

    pub fn hide_list(&mut self) {
        if let Some(float) = &mut self.shown.list {
            float.hide();
        }
        self.field.list.clear();
    }

    fn row_at(&self, (x, y): (f32, f32)) -> Option<usize> {
        let sheet = area(SHADOW, SHADOW, self.scene.tools.address.w, view::suggestions_height(self.field.list.len()));
        (0..self.field.list.len()).find(|at| view::row_of(sheet, *at).holds((x, y)))
    }

    pub fn list_hovered(&mut self, at: Option<(f32, f32)>) {
        let row = at.and_then(|at| self.row_at(at));
        if row != self.field.hover && self.has_list() {
            self.field.hover = row;
            self.draw_list();
        }
    }

    pub fn list_pressed(&mut self, at: (f32, f32), keys: Keys, is_middle: bool) {
        if let Some(row) = self.row_at(at) {
            self.pick(row, Keys { ctrl: keys.ctrl || is_middle, ..keys });
        }
    }

    pub fn walk_list(&mut self, step: isize) {
        let count = self.field.list.len() as isize;
        if count == 0 {
            return;
        }
        self.field.chosen = (self.field.chosen as isize + step).rem_euclid(count) as usize;
        let text = self.field.list[self.field.chosen].fill.clone().or_else(|| self.field.typed.clone());
        self.field.set(&text.unwrap_or_default());
        self.draw_list();
    }

    fn pick(&mut self, row: usize, keys: Keys) {
        let Some(goal) = self.field.list.get(row).map(|s| s.goal.clone()) else {
            return;
        };
        match goal {
            state::Goal::Switch(tab_id) => self.tell(IpcCommand::SelectTab { tab_id }),
            state::Goal::Go(input) => self.go(input, keys),
        }
        self.leave_address(false);
    }

    fn go(&mut self, input: String, keys: Keys) {
        self.tell(if keys.alt || keys.ctrl {
            IpcCommand::NewTab { url: Some(input), background: !keys.alt, index: None }
        } else {
            IpcCommand::Navigate { input }
        });
    }

    pub fn enter(&mut self, keys: Keys) {
        if self.has_list() && self.field.chosen > 0 {
            return self.pick(self.field.chosen, keys);
        }
        let text = self.field.text().trim().to_string();
        if !text.is_empty() {
            self.go(text, Keys { ctrl: false, ..keys });
        }
        self.leave_address(false);
    }

    pub fn escape(&mut self) {
        if self.has_list() {
            self.hide_list();
            let typed = self.field.typed.clone().unwrap_or_default();
            self.field.set(&typed);
        } else {
            self.leave_address(false);
            self.tell(IpcCommand::FocusPage);
        }
    }

    /// Where the field for typing goes, in pixels.
    pub fn field_place(&self) -> (i32, i32, i32, i32) {
        let (text, address) = (self.scene.tools.text, self.scene.tools.address);
        let right = text.right().min(address.right() - 12.0);
        let scale = self.kit.scale.get();
        let px = |v: f32| (v * scale).round() as i32;
        let (x, y) = (px(text.x), px(address.y + 3.0));
        (x, y, px(right) - x, px(address.bottom() - 3.0) - y)
    }

    // ------------------------------------------------------------------ the keyboard

    /// Everything that can be reached with Tab, in order.
    fn stops(&self) -> Vec<Spot> {
        let mut all: Vec<Spot> = self.scene.tools.places.iter().map(|(s, _)| *s).collect();
        let is_there = |s: &Spot| *s != Spot::Engine || self.engine_opens();
        all.retain(is_there);
        all.push(Spot::Address);
        let place = |s: &Spot| self.scene.place_of(*s).map_or(0.0, |p| p.x);
        all.sort_by(|a, b| place(a).total_cmp(&place(b)));
        all.extend(self.scene.marks.iter().map(|(id, _)| Spot::Bookmark(*id)));
        if self.scene.frame.has_marks {
            all.push(Spot::AllBookmarks);
        }
        all.extend(self.scene.place_of(Spot::TabSearch).map(|_| Spot::TabSearch));
        for (entry, _) in self.scene.placed() {
            all.push(entry.spot);
            if let (Spot::Tab(id), false) = (entry.spot, entry.is_pinned || self.scene.frame.is_folded) {
                all.push(Spot::CloseTab(id));
            }
        }
        all.push(Spot::NewTab);
        all.extend((0..layout::FEET).map(Spot::Foot).filter(|s| self.scene.place_of(*s).is_some()));
        all.extend([Spot::Minimize, Spot::Maximize, Spot::Close]);
        all.retain(|s| !self.state.is_off(*s));
        all
    }

    pub fn walk(&mut self, forward: bool) {
        let stops = self.stops();
        let from = self.touch.focus.unwrap_or(Spot::Address);
        let at = stops.iter().position(|s| *s == from).map_or(0, |at| at as isize + if forward { 1 } else { -1 });
        self.leave_address(false);
        match usize::try_from(at).ok().and_then(|at| stops.get(at)) {
            Some(Spot::Address) => self.open_address(true),
            Some(spot) => {
                self.focus_spot(Some(*spot));
                self.after.push(After::Bar);
            }
            None => {
                self.focus_spot(None);
                self.tell(IpcCommand::FocusPage);
            }
        }
    }

    pub fn focus_spot(&mut self, spot: Option<Spot>) {
        if self.touch.focus != spot {
            self.touch.focus = spot;
            self.touch_all();
        }
    }

    // ------------------------------------------------------------------ drawing

    fn bands(&self) -> [Area; 3] {
        let f = &self.scene.frame;
        let strip = if f.is_side { f.strip() } else { area(0.0, 0.0, f.w, f.tools_top()) };
        [strip, area(0.0, f.tools_top(), f.w, f.marks_top() - f.tools_top()), area(0.0, f.marks_top(), f.w, f.head() - f.marks_top())]
    }

    pub fn touch_all(&mut self) {
        self.dirty = self.bands().map(|band| vec![band]);
    }

    fn touch_band(&mut self, at: usize) {
        self.dirty[at] = vec![self.bands()[at]];
    }

    fn touch_area(&mut self, place: Area) {
        for (band, dirty) in self.bands().into_iter().zip(&mut self.dirty) {
            if !view::meets(band, place) {
                continue;
            }
            // What overlaps is drawn together, and so is everything if it is many things.
            let mut all = overlap(place, band);
            while let Some(at) = dirty.iter().position(|old| dirty.len() >= MOST_PLACES || view::meets(old.wider(1.0), all)) {
                let old = dirty.swap_remove(at);
                let (x, y) = (old.x.min(all.x), old.y.min(all.y));
                all = area(x, y, old.right().max(all.right()) - x, old.bottom().max(all.bottom()) - y);
            }
            dirty.push(all);
        }
    }

    /// Something about it looks different.
    fn touch_spot(&mut self, spot: Spot) {
        let spot = match spot {
            Spot::CloseTab(id) | Spot::Sound(id) => Spot::Tab(id),
            spot => spot,
        };
        if let Some(place) = self.scene.place_of(spot) {
            self.touch_area(place.wider(4.0));
        }
    }

    /// The next picture is due.
    pub fn step(&mut self) {
        self.clock.heard();
        let now = Instant::now();
        let gap = (now - self.drawn).as_secs_f32().min(0.05);
        if let (Some(at), true) = (self.pointer, self.is_dragging()) {
            self.scroll_while_dragging(at, gap);
        }
        if (self.scene.scroll - self.scroll_goal).abs() > 0.1 {
            let share = 1.0 - (-18.0 * gap).exp();
            let next = self.scene.scroll + (self.scroll_goal - self.scene.scroll) * if self.moves.is_calm { 1.0 } else { share };
            self.scene.scroll = if (next - self.scroll_goal).abs() < 0.3 { self.scroll_goal } else { next };
            self.touch_band(0);
            self.meet_pointer();
        }
        let going = Going { tabs: self.moves.is_gliding(now), marks: self.mark_moves.is_gliding(now), fades: self.moves.changing(now) };
        let before = std::mem::replace(&mut self.going, going);
        if before.tabs || self.going.tabs || !self.moves.ghosts.is_empty() {
            self.touch_band(0);
        }
        if before.marks || self.going.marks {
            self.touch_band(2);
        }
        for spot in before.fades.into_iter().chain(self.going.fades.clone()) {
            self.touch_spot(spot);
        }
        let busy: Vec<Area> = self
            .scene
            .placed()
            .filter(|(e, _)| matches!(e.spot, Spot::Tab(id) if self.state.tab(id).is_some_and(|t| t.is_loading)))
            .map(|(_, place)| area(place.x, place.y, 44.0, place.h))
            .collect();
        busy.into_iter().for_each(|place| self.touch_area(place));
        if self.progress.since.is_some() {
            let address = self.scene.tools.address;
            self.touch_area(area(address.x, address.bottom() - 3.0, address.w, 4.0));
            if self.progress.over.is_some_and(|(at, _)| now - at > Duration::from_millis(450)) {
                self.progress = Progress { tab: self.progress.tab, ..Progress::default() };
            }
        }
        self.moves.tidy(now);
        self.mark_moves.tidy(now);
    }

    fn scroll_while_dragging(&mut self, (x, y): (f32, f32), gap: f32) {
        let (strip, is_side) = (&self.scene.strip, self.scene.frame.is_side);
        if strip.reach <= 0.0 || self.touch.held.is_empty() {
            return;
        }
        let (at, start, end) = if is_side { (y, strip.window.y, strip.window.bottom()) } else { (x, strip.window.x, strip.window.right()) };
        let pull = if at < start + 30.0 { -1.0 } else if at > end - 30.0 { 1.0 } else { return };
        let next = (self.scene.scroll + pull * 600.0 * gap).clamp(0.0, strip.reach);
        if next != self.scene.scroll {
            self.scene.scroll = next;
            self.scroll_goal = next;
            self.drag_to((x, y));
        }
    }

    fn pace(&self) -> Pace {
        let now = Instant::now();
        let is_moving = self.going.tabs
            || self.going.marks
            || !self.going.fades.is_empty()
            || self.moves.is_gliding(now)
            || self.mark_moves.is_gliding(now)
            || !self.moves.ghosts.is_empty()
            || !self.moves.changing(now).is_empty()
            || (self.scene.scroll - self.scroll_goal).abs() > 0.1
            || self.progress.over.is_some()
            || (self.is_dragging() && self.scene.strip.reach > 0.0);
        if self.is_hidden {
            Pace::Still
        } else if is_moving {
            Pace::Full
        } else if self.progress.since.is_some() || self.state.tabs.iter().any(|t| t.is_loading) {
            Pace::Calm
        } else {
            Pace::Still
        }
    }

    /// Something has to be drawn, now or with the next picture.
    pub fn wants_paint(&self) -> bool {
        self.dirty.iter().any(|d| !d.is_empty()) || self.pace() != Pace::Still
    }

    /// Draw what changed and put it on the screen.
    pub fn paint(&mut self) {
        self.clock.set(self.pace());
        if self.is_hidden || self.size.0 < 1.0 || self.size.1 < 1.0 || self.dirty.iter().all(Vec::is_empty) {
            return;
        }
        let now = Instant::now();
        self.drawn = now;
        let scale = self.kit.scale.get();
        let bands = self.bands();
        let dirty = std::mem::take(&mut self.dirty);
        let head = self.scene.frame.head();
        let px = |v: f32| (v * scale).round() as i32;
        let sizes = [(px(self.size.0), px(head)), (px(self.scene.frame.side()), px(self.size.1) - px(head))];
        for (at, size) in sizes.into_iter().enumerate() {
            if size.0 <= 0 || size.1 <= 0 {
                self.canvases[at] = None;
            } else if self.canvases[at].as_ref().is_none_or(|c| c.size() != size) {
                self.canvases[at] = Canvas::new(size).ok();
            }
        }
        for (band, place) in dirty.into_iter().enumerate().flat_map(|(band, all)| all.into_iter().map(move |place| (band, place))) {
            let place = overlap(place, bands[band]);
            if place.w <= 0.0 || place.h <= 0.0 {
                continue;
            }
            let is_beside = band == 0 && self.scene.frame.is_side;
            let Some(canvas) = &self.canvases[usize::from(is_beside)] else {
                continue;
            };
            let top = if is_beside { px(head) } else { 0 };
            // Whole pixels, so that nothing is left half drawn.
            let rect = RECT {
                left: (place.x * scale).floor() as i32,
                top: (place.y * scale).floor() as i32 - top,
                right: ((place.right() * scale).ceil() as i32).min(canvas.size().0),
                bottom: ((place.bottom() * scale).ceil() as i32 - top).min(canvas.size().1),
            };
            let on = |v: i32| v as f32 / scale;
            let place = area(on(rect.left), on(rect.top + top), on(rect.right - rect.left), on(rect.bottom - rect.top));
            let view = View {
                kit: &self.kit,
                look: &self.look,
                state: &self.state,
                scene: &self.scene,
                moves: &self.moves,
                marks: &self.mark_moves,
                touch: &self.touch,
                typed: self.field.typed.as_deref(),
                loading: self.progress.now(now),
                now,
                dirty: place,
            };
            let drawn = self.kit.painter.draw_on(canvas, scale, |p| {
                p.within((0.0, -on(top)), 1.0, (0.0, 0.0), 1.0, || {
                    p.clipped(place, || match band {
                        0 => view.strip(),
                        1 => view.tools(),
                        _ => view.marks(),
                    });
                });
            });
            if let Err(e) = drawn {
                crate::log_error!("the bar was not drawn: {e}");
            }
            let window = self.windows[usize::from(is_beside)];
            unsafe {
                let dc = GetDC(Some(window));
                canvas.show(dc, rect);
                ReleaseDC(Some(window), dc);
            }
        }
    }

    pub fn canvas(&self, at: usize) -> Option<&Canvas> {
        self.canvases[at].as_ref()
    }

    /// The names of what the page below has open.
    pub fn set_open(&mut self, open: &[String]) {
        if self.state.open == open {
            return;
        }
        let was_open = self.state.is_open("engine");
        self.state.open = open.to_vec();
        self.arrange(&[], false);
        // Another engine was chosen or not: then the typing goes on, or it is over.
        if was_open && !self.state.is_open("engine") && std::mem::take(&mut self.is_choosing) && !self.field.has_keyboard() {
            self.leave_address(false);
        }
    }

    /// Boxes of the page below that have to show through. `true` if they are new.
    pub fn set_overlays(&mut self, rects: &[OverlayRect]) -> bool {
        let is_new = self.overlays != rects;
        if is_new {
            self.overlays = rects.to_vec();
        }
        is_new
    }

    pub fn overlays(&self) -> &[OverlayRect] {
        &self.overlays
    }

    // ------------------------------------------------------------------ for helpers

    pub fn spot_of(&self, id: i32) -> Option<Spot> {
        self.ids.iter().find(|(_, known)| **known == id).map(|(spot, _)| *spot)
    }

    /// Everything there is, for the window of the bar or that of the tabs at the side.
    pub fn nodes(&mut self, is_beside: bool) -> Vec<Node> {
        let frame = self.scene.frame;
        let in_strip = |s: &Spot| matches!(s, Spot::Tab(_) | Spot::CloseTab(_) | Spot::Sound(_) | Spot::Group(_) | Spot::NewTab | Spot::Foot(_));
        let mut spots: Vec<Spot> = Vec::new();
        for (entry, _) in self.scene.placed() {
            spots.push(entry.spot);
            if let Spot::Tab(id) = entry.spot {
                if !entry.is_pinned && !frame.is_folded {
                    spots.push(Spot::CloseTab(id));
                }
                if self.state.tab(id).is_some_and(|t| t.is_audible || t.is_muted) {
                    spots.push(Spot::Sound(id));
                }
            }
        }
        spots.push(Spot::NewTab);
        spots.extend((0..layout::FEET).map(Spot::Foot));
        spots.extend([Spot::TabSearch, Spot::Minimize, Spot::Maximize, Spot::Close, Spot::Address]);
        spots.extend(self.scene.tools.places.iter().map(|(s, _)| *s));
        spots.extend(self.scene.marks.iter().map(|(id, _)| Spot::Bookmark(*id)));
        spots.push(Spot::AllBookmarks);
        spots.retain(|s| (frame.is_side && in_strip(s)) == is_beside);
        let mut nodes = Vec::with_capacity(spots.len());
        for spot in spots {
            let Some(place) = self.scene.place_of(spot) else {
                continue;
            };
            let count = self.ids.len() as i32;
            let id = *self.ids.entry(spot).or_insert(1000 + count);
            let (name, key) = self.state.label(spot);
            let top = if is_beside { frame.head() } else { 0.0 };
            // Of a tab that is scrolled away nobody can press more than what is left.
            let tab = match spot {
                Spot::CloseTab(id) | Spot::Sound(id) => Spot::Tab(id),
                _ => spot,
            };
            let scrolls = self.scene.entries.iter().any(|e| e.spot == tab && self.scene.scrolls(e));
            let place = if scrolls { overlap(place, self.scene.strip.window) } else { place };
            let group = match spot {
                Spot::Tab(id) => self.state.tab(id).and_then(|t| t.group).and_then(|id| self.state.group(id)),
                _ => None,
            };
            nodes.push(Node {
                id,
                key: Some(key_of(spot)),
                role: match spot {
                    Spot::Tab(id) => Role::Tab(self.state.active == Some(id)),
                    Spot::Address => Role::Field,
                    Spot::Star => Role::Check(self.state.is_bookmarked),
                    _ => Role::Button,
                },
                name,
                area: area(place.x, place.y - top, place.w, place.h),
                has_focus: self.touch.focus == Some(spot),
                is_off: self.state.is_off(spot),
                value: if spot == Spot::Address { self.address_now() } else { String::new() },
                status: self.status_of(spot),
                help: key.or(group.map(|g| format!("In the group {}", g.name))).unwrap_or_default(),
            });
        }
        nodes
    }

    fn address_now(&self) -> String {
        if self.field.is_open { self.field.text() } else { self.state.full_address() }
    }

    fn status_of(&self, spot: Spot) -> String {
        match spot {
            Spot::Tab(id) => self.state.preview(id).map(|[.., state]| state).unwrap_or_default(),
            Spot::Group(id) if self.state.group(id).is_some_and(|g| g.collapsed) => "Folded".to_string(),
            _ if self.state.is_on(spot) => "Open".to_string(),
            _ => String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Tip,
    List,
    Preview,
    Note,
}

fn overlap(a: Area, b: Area) -> Area {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    area(x, y, (a.right().min(b.right()) - x).max(0.0), (a.bottom().min(b.bottom()) - y).max(0.0))
}

/// The order that a drag has made, for the tabs there are now.
fn keep_order(now: Vec<Entry>, order: &[Entry], held: &[Spot]) -> Vec<Entry> {
    let is_same = now.len() == order.len() && order.iter().all(|e| now.iter().any(|n| n.spot == e.spot)) && !held.is_empty();
    if !is_same {
        return now;
    }
    order.iter().filter_map(|e| now.iter().find(|n| n.spot == e.spot).copied()).collect()
}

/// The name that programs, such as the tests, know it by.
fn key_of(spot: Spot) -> String {
    match spot {
        Spot::Tab(id) => format!("tab-{}", id.0),
        Spot::CloseTab(id) => format!("close-{}", id.0),
        Spot::Sound(id) => format!("sound-{}", id.0),
        Spot::Group(id) => format!("group-{}", id.0),
        Spot::Bookmark(id) => format!("bookmark-{id}"),
        Spot::Extension(at) => format!("extension-{at}"),
        Spot::Foot(at) => format!("foot-{at}"),
        other => format!("{other:?}").to_lowercase(),
    }
}

/// Taking the keyboard would not take it from another window.
pub fn is_front(root: HWND) -> bool {
    let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    front.is_invalid() || front == root
}

#[cfg(test)]
mod tests;
