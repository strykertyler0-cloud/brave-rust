//! Where everything in the bar is, in pixels of a display at 100 %. `chrome.css` and
//! `types.rs` know the same sizes: the pages begin where the bar ends.

use crate::draw::paint::{area, Area};
use crate::types::{
    GroupId, TabId, BOOKMARKS_BAR_HEIGHT, SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, TOOLBAR_HEIGHT, TOP_TABS_HEIGHT,
};

/// Everything that can be pointed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spot {
    Tab(TabId),
    CloseTab(TabId),
    Sound(TabId),
    Group(GroupId),
    NewTab,
    TabSearch,
    Foot(u8),
    Sidebar,
    Back,
    Forward,
    Home,
    Reload,
    Star,
    Address,
    Engine,
    AddThis,
    Zoom,
    Shields,
    Split,
    Logins,
    Downloads,
    Extension(u8),
    Extensions,
    Gaming,
    Menu,
    Minimize,
    Maximize,
    Close,
    Bookmark(i64),
    AllBookmarks,
}

pub const TOOL: f32 = 32.0;
const STEP: f32 = 34.0;
const WINDOW_BUTTON: f32 = 46.0;
pub const TAB: f32 = 32.0;
const TAB_WIDTH: f32 = 216.0;
const TAB_GAP: f32 = 3.0;
/// From one tab to the next when they are below each other.
const ROW: f32 = 34.0;
const ADDRESS_WIDTH: f32 = 860.0;
/// Under this width there is no button for going forward.
const NARROW: f32 = 760.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub w: f32,
    pub h: f32,
    /// The tabs are at the side, and there maybe only their icons.
    pub is_side: bool,
    pub is_folded: bool,
    pub has_marks: bool,
}

impl Frame {
    /// Above the toolbar.
    pub fn tools_top(&self) -> f32 {
        if self.is_side { 0.0 } else { TOP_TABS_HEIGHT as f32 }
    }

    pub fn marks_top(&self) -> f32 {
        self.tools_top() + TOOLBAR_HEIGHT as f32
    }

    /// Where the page begins, or the tabs at the side.
    pub fn head(&self) -> f32 {
        self.marks_top() + if self.has_marks { BOOKMARKS_BAR_HEIGHT as f32 } else { 0.0 }
    }

    pub fn side(&self) -> f32 {
        match (self.is_side, self.is_folded) {
            (false, _) => 0.0,
            (true, true) => SIDEBAR_COLLAPSED_WIDTH as f32,
            (true, false) => SIDEBAR_WIDTH as f32,
        }
    }

    /// All of the strip with the tabs.
    pub fn strip(&self) -> Area {
        if self.is_side {
            area(0.0, self.head(), self.side(), (self.h - self.head()).max(0.0))
        } else {
            area(0.0, 0.0, (self.w - WINDOW_BUTTON * 3.0).max(0.0), TOP_TABS_HEIGHT as f32)
        }
    }

    pub fn window_button(&self, at: u8) -> Area {
        let height = if self.is_side { TOOLBAR_HEIGHT } else { TOP_TABS_HEIGHT };
        area(self.w - WINDOW_BUTTON * f32::from(3 - at), 0.0, WINDOW_BUTTON, height as f32)
    }
}

/// One thing in the strip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Item {
    pub spot: Spot,
    pub is_pinned: bool,
    pub is_chosen: bool,
    pub has_sound: bool,
    pub is_grouped: bool,
    /// How wide the label of a group wants to be.
    pub width: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Strip {
    /// In the order of the items, as if nothing was scrolled.
    pub places: Vec<Area>,
    /// What scrolls is cut off here.
    pub window: Area,
    /// How far it can be scrolled.
    pub reach: f32,
    pub new_tab: Area,
}

pub fn strip(frame: &Frame, items: &[Item]) -> Strip {
    if frame.is_side { side_strip(frame, items) } else { top_strip(frame, items) }
}

fn top_strip(frame: &Frame, items: &[Item]) -> Strip {
    let pinned = items.iter().take_while(|i| i.is_pinned).count();
    let (x, y) = (42.0, 5.0);
    let mut at = x;
    let mut places = Vec::with_capacity(items.len());
    for item in &items[..pinned] {
        let w = if item.has_sound { STEP + 30.0 } else { STEP };
        places.push(area(at, y, w, TAB));
        at += w + TAB_GAP;
    }
    let start = places.last().map_or(x, Area::right) + 5.0;
    let end = (frame.strip().right() - 85.0).max(start + 60.0);
    let rest = &items[pinned..];

    let mut wide: Vec<Option<f32>> = rest.iter().map(|i| matches!(i.spot, Spot::Group(_)).then_some(i.width)).collect();
    let least = |i: &Item| {
        if i.is_chosen {
            112.0
        } else if i.has_sound {
            98.0
        } else {
            76.0
        }
    };
    let room = end - start - TAB_GAP * rest.len().saturating_sub(1) as f32;
    let share = loop {
        let free = wide.iter().filter(|w| w.is_none()).count();
        let taken: f32 = wide.iter().flatten().sum();
        let share = ((room - taken) / free.max(1) as f32).min(TAB_WIDTH);
        let mut is_done = true;
        for (w, item) in wide.iter_mut().zip(rest) {
            if w.is_none() && least(item) > share {
                *w = Some(least(item));
                is_done = false;
            }
        }
        if is_done {
            break share;
        }
    };
    let mut at = start;
    for (w, item) in wide.iter().zip(rest) {
        let w = w.unwrap_or(share);
        let is_label = matches!(item.spot, Spot::Group(_));
        places.push(if is_label { area(at, 10.0, w, 22.0) } else { area(at, y, w, TAB) });
        at += w + TAB_GAP;
    }
    let last = if rest.is_empty() { start } else { at - TAB_GAP };
    Strip {
        places,
        window: area(start - 5.0, -10.0, end + 10.0 - start, 60.0),
        reach: (last - end).max(0.0),
        new_tab: area(last.min(end) + 5.0, y, TAB, TAB),
    }
}

fn side_strip(frame: &Frame, items: &[Item]) -> Strip {
    let all = frame.strip();
    let pinned = items.iter().take_while(|i| i.is_pinned).count();
    let (x, inner) = (8.0, all.w - 16.0);
    let mut at = all.y + 2.0;
    let mut places = Vec::with_capacity(items.len());
    if pinned > 0 {
        let gap = 4.0;
        let columns = if frame.is_folded { 1 } else { (((inner + gap) / (38.0 + gap)) as usize).max(1) };
        let w = (inner - gap * (columns - 1) as f32) / columns as f32;
        for i in 0..pinned {
            let (column, row) = ((i % columns) as f32, (i / columns) as f32);
            places.push(area(x + column * (w + gap), at + row * (TAB + gap), w, TAB));
        }
        at = places.last().map_or(at, Area::bottom) + 8.0;
    }
    let top = at;
    at += 1.0;
    for item in &items[pinned..] {
        if matches!(item.spot, Spot::Group(_)) {
            places.push(if frame.is_folded {
                area(x + 6.0, at + 6.0, inner - 12.0, 10.0)
            } else {
                area(x, at + 6.0, inner, 24.0)
            });
            at += if frame.is_folded { 20.0 } else { 32.0 };
        } else {
            let indent = if item.is_grouped && !frame.is_folded { 10.0 } else { 0.0 };
            places.push(area(x + indent, at, inner - indent, TAB));
            at += ROW;
        }
    }
    let feet = if frame.is_folded { FEET as f32 * STEP - 2.0 } else { TAB };
    let end = (frame.h - 6.0 - feet - 6.0 - 2.0 - TAB - 2.0).max(top + ROW);
    // Below the last one there is one pixel to the end of the list, and two to the button.
    let last = at - 1.0;
    Strip {
        places,
        window: area(0.0, top, all.w, end.min(last) - top),
        reach: (last - end).max(0.0),
        new_tab: area(x, last.min(end) + 2.0, inner, TAB),
    }
}

pub const FEET: u8 = 5;

/// The buttons at the lower end of the tabs at the side.
pub fn foot(frame: &Frame, at: u8) -> Area {
    let y = frame.h - 6.0 - TOOL;
    if frame.is_folded {
        return area(8.0, y - STEP * f32::from(FEET - 1 - at), TOOL, TOOL);
    }
    let step = (frame.side() - 16.0 - TOOL) / f32::from(FEET - 1);
    area(8.0 + step * f32::from(at), y, TOOL, TOOL)
}

pub fn tab_search() -> Area {
    area(8.0, 6.0, 30.0, 30.0)
}

/// What there is in the toolbar, besides what always is.
#[derive(Debug, Clone, Default)]
pub struct Has {
    pub home: bool,
    pub star: bool,
    pub split: bool,
    pub logins: bool,
    pub downloads: bool,
    pub extensions: u8,
    pub gaming: bool,
    /// How wide they are, if they are there.
    pub add_this: Option<f32>,
    pub zoom: Option<f32>,
    pub shields: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tools {
    pub places: Vec<(Spot, Area)>,
    pub address: Area,
    /// Within it, where the address is written.
    pub text: Area,
}

pub fn tools(frame: &Frame, has: &Has) -> Tools {
    let y = frame.tools_top() + 6.0;
    let mut places = Vec::new();
    let mut x = 8.0;
    let left = [
        (Spot::Sidebar, frame.is_side),
        (Spot::Back, true),
        (Spot::Forward, frame.w >= NARROW),
        (Spot::Home, has.home),
        (Spot::Reload, true),
        (Spot::Star, has.star),
    ];
    for (spot, _) in left.into_iter().filter(|(_, is_there)| *is_there) {
        places.push((spot, area(x, y, TOOL, TOOL)));
        x += STEP;
    }
    let start = x - 2.0 + 8.0;
    let mut x = frame.w - if frame.is_side { 146.0 } else { 8.0 };
    let extensions = (0..has.extensions).rev().map(|i| (Spot::Extension(i), true));
    let right = [(Spot::Menu, true), (Spot::Gaming, has.gaming), (Spot::Extensions, true)]
        .into_iter()
        .chain(extensions)
        .chain([(Spot::Downloads, has.downloads), (Spot::Logins, has.logins), (Spot::Split, has.split)]);
    for (spot, _) in right.filter(|(_, is_there)| *is_there) {
        places.push((spot, area(x - TOOL, y, TOOL, TOOL)));
        x -= STEP;
    }
    let end = (x + 2.0 - 8.0).max(start + 80.0);
    let w = (end - start).min(ADDRESS_WIDTH);
    let address = area((start + (end - start - w) / 2.0).round(), y - 1.0, w, 34.0);
    places.push((Spot::Engine, area(address.x + 7.0, address.y + 5.0, 24.0, 24.0)));
    let mut x = address.right() - 5.0;
    for (spot, width, height) in
        [(Spot::Shields, has.shields, 26.0), (Spot::Zoom, has.zoom, 24.0), (Spot::AddThis, has.add_this, 24.0)]
    {
        if let Some(w) = width {
            places.push((spot, area(x - w, address.y + (34.0 - height) / 2.0, w, height)));
            x -= w + 2.0;
        }
    }
    let from = address.x + 33.0;
    Tools { places, address, text: area(from, address.y, (x - from).max(0.0), 34.0) }
}

/// The bookmarks that fit, by how wide they want to be, and the button for all of them.
pub fn marks(frame: &Frame, widths: impl Iterator<Item = f32>) -> (Vec<Area>, Area) {
    let y = frame.marks_top() + 1.0;
    let all = area(frame.w - 36.0, y, 28.0, 26.0);
    let mut x = 8.0;
    let mut places = Vec::new();
    for w in widths {
        if x + w > all.x - 4.0 {
            break;
        }
        places.push(area(x, y, w, 26.0));
        x += w + 2.0;
    }
    (places, all)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: Frame = Frame { w: 1920.0, h: 1040.0, is_side: false, is_folded: false, has_marks: true };

    fn tab(id: u64) -> Item {
        Item { spot: Spot::Tab(TabId(id)), is_pinned: false, is_chosen: false, has_sound: false, is_grouped: false, width: 0.0 }
    }

    fn group(width: f32) -> Item {
        Item { spot: Spot::Group(GroupId(1)), width, ..tab(0) }
    }

    fn close(a: Area, b: Area) -> bool {
        [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h].iter().all(|d| d.abs() < 0.01)
    }

    #[track_caller]
    fn at(a: Area, b: (f32, f32, f32, f32)) {
        assert!(close(a, area(b.0, b.1, b.2, b.3)), "{a:?} is not at {b:?}");
    }

    // All of these places were measured in version 1.0.1, which had them from its style sheet.
    #[test]
    fn tabs_at_the_top() {
        let all = strip(&WIDE, &[tab(1), tab(2), tab(3), tab(4)]);
        at(all.places[0], (47.0, 5.0, 216.0, 32.0));
        at(all.places[3], (704.0, 5.0, 216.0, 32.0));
        at(all.new_tab, (925.0, 5.0, 32.0, 32.0));
        assert_eq!(all.reach, 0.0);

        let pinned = Item { is_pinned: true, ..tab(9) };
        let all = strip(&WIDE, &[pinned, tab(1), group(47.03), tab(2), tab(3)]);
        at(all.places[0], (42.0, 5.0, 34.0, 32.0));
        at(all.places[1], (81.0, 5.0, 216.0, 32.0));
        at(all.places[2], (300.0, 10.0, 47.03, 22.0));
        at(all.places[4], (569.03, 5.0, 216.0, 32.0));
        at(all.new_tab, (790.03, 5.0, 32.0, 32.0));

        // Two of them more, and all get narrower.
        let many: Vec<Item> = std::iter::once(pinned).chain((0..12).map(tab)).collect();
        let all = strip(&WIDE, &many);
        at(all.new_tab, (1702.0, 5.0, 32.0, 32.0));
        assert!((all.places[12].right() - 1697.0).abs() < 0.01 && all.places[1].w < 216.0);

        // And many more: some are out of sight.
        let mut many: Vec<Item> = std::iter::once(pinned).chain((0..30).map(tab)).collect();
        many[3].is_chosen = true;
        let all = strip(&WIDE, &many);
        assert_eq!((all.places[2].w, all.places[3].w), (76.0, 112.0));
        assert!(all.reach > 700.0);
        at(all.new_tab, (1702.0, 5.0, 32.0, 32.0));
        assert_eq!((all.window.x, all.window.right()), (76.0, 1702.0));
    }

    #[test]
    fn tabs_at_the_side() {
        let side = Frame { is_side: true, ..WIDE };
        let pinned = Item { is_pinned: true, ..tab(9) };
        let items = [pinned, tab(1), group(47.0), Item { is_grouped: true, ..tab(2) }, tab(3)];
        let all = strip(&side, &items);
        at(all.places[0], (8.0, 78.0, 38.4, 32.0));
        at(all.places[1], (8.0, 119.0, 208.0, 32.0));
        at(all.places[2], (8.0, 159.0, 208.0, 24.0));
        at(all.places[3], (18.0, 185.0, 198.0, 32.0));
        at(all.places[4], (8.0, 219.0, 208.0, 32.0));
        at(all.new_tab, (8.0, 254.0, 208.0, 32.0));
        for (i, x) in [8.0, 52.0, 96.0, 140.0, 184.0].into_iter().enumerate() {
            at(foot(&side, i as u8), (x, 1002.0, 32.0, 32.0));
        }
        let folded = Frame { is_folded: true, ..side };
        at(foot(&folded, 0), (8.0, 866.0, 32.0, 32.0));
        let many: Vec<Item> = (0..40).map(tab).collect();
        let all = strip(&folded, &many);
        assert!(all.reach > 0.0);
        at(all.new_tab, (8.0, 826.0, 32.0, 32.0));
        assert!(all.window.bottom() <= all.new_tab.y);
    }

    #[test]
    fn the_toolbar() {
        let place = |tools: &Tools, spot| tools.places.iter().find(|(s, _)| *s == spot).map(|(_, a)| *a).unwrap();
        let has = Has { star: true, shields: Some(30.0), ..Has::default() };
        let top = tools(&WIDE, &has);
        for (spot, x) in [(Spot::Back, 8.0), (Spot::Forward, 42.0), (Spot::Reload, 76.0), (Spot::Star, 110.0)] {
            at(place(&top, spot), (x, 46.0, 32.0, 32.0));
        }
        at(top.address, (564.0, 45.0, 860.0, 34.0));
        at(place(&top, Spot::Engine), (571.0, 50.0, 24.0, 24.0));
        at(top.text, (597.0, 45.0, 790.0, 34.0));
        at(place(&top, Spot::Shields), (1389.0, 49.0, 30.0, 26.0));
        at(place(&top, Spot::Extensions), (1846.0, 46.0, 32.0, 32.0));
        at(place(&top, Spot::Menu), (1880.0, 46.0, 32.0, 32.0));

        let side = Frame { is_side: true, ..WIDE };
        let side = tools(&side, &Has { home: true, ..has });
        at(place(&side, Spot::Star), (178.0, 6.0, 32.0, 32.0));
        at(side.address, (529.0, 5.0, 860.0, 34.0));
        at(place(&side, Spot::Menu), (1742.0, 6.0, 32.0, 32.0));
        assert!(!tools(&Frame { w: 700.0, ..WIDE }, &Has::default()).places.iter().any(|(s, _)| *s == Spot::Forward));
    }

    #[test]
    fn the_bookmarks() {
        let (places, all) = marks(&WIDE, [79.48, 176.0].into_iter());
        at(places[0], (8.0, 85.0, 79.48, 26.0));
        at(places[1], (89.48, 85.0, 176.0, 26.0));
        at(all, (1884.0, 85.0, 28.0, 26.0));
        let (some, _) = marks(&WIDE, std::iter::repeat_n(176.0, 40));
        assert_eq!(some.len(), 10, "what does not fit is not there");
        at(WIDE.window_button(0), (1782.0, 0.0, 46.0, 40.0));
    }
}
