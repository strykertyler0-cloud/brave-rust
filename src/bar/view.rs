//! Draws the bar: the tabs, the toolbar and the bookmarks.

use std::time::Instant;

use super::kit::{Kit, Look, BOLD, LABEL, PLAIN, SMALL};
use super::layout::{self, Frame, Spot, Strip, Tools};
use super::moves::Moves;
use super::state::{self, title_of, Icon, State};
use crate::draw::glyph;
use crate::draw::paint::{area, solid, Area, Color, Part};
use crate::types::{GroupId, TabId, TabSleepState, TabSummary};

/// One thing in the strip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entry {
    pub spot: Spot,
    pub is_pinned: bool,
    /// Folded away with its group.
    pub is_hidden: bool,
    pub group: Option<GroupId>,
}

/// Where everything is now.
pub struct Scene {
    pub frame: Frame,
    /// All tabs and the labels of their groups, in order.
    pub entries: Vec<Entry>,
    /// The places of those that are not hidden.
    pub strip: Strip,
    pub tools: Tools,
    pub marks: Vec<(i64, Area)>,
    pub all_marks: Area,
    pub scroll: f32,
}

/// What the pointer and the keyboard do.
#[derive(Default, Clone)]
pub struct Touch {
    pub hover: Option<Spot>,
    pub pressed: Option<Spot>,
    /// The keyboard is here.
    pub focus: Option<Spot>,
    /// What is being moved.
    pub held: Vec<Spot>,
    /// A link would open in this tab, or at this mark between two.
    pub landing: Option<TabId>,
    pub mark: Option<Area>,
    pub carried: Option<i64>,
    pub is_typing: bool,
}

pub struct View<'a> {
    pub kit: &'a Kit,
    pub look: &'a Look,
    pub state: &'a State,
    pub scene: &'a Scene,
    pub moves: &'a Moves,
    pub touch: &'a Touch,
    /// The pages loading since, for the line below the address.
    pub marks: &'a Moves,
    /// What is being typed.
    pub typed: Option<&'a str>,
    pub loading: Loading,
    pub now: Instant,
    /// Nothing outside of it has to be drawn.
    pub dirty: Area,
}

/// The line below the address: how far it is and how well it can be seen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Loading {
    pub share: f32,
    pub shade: f32,
}

pub fn meets(a: Area, b: Area) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

impl Scene {
    /// Everything in the strip that can be seen, and where it will come to rest.
    pub fn placed(&self) -> impl Iterator<Item = (&Entry, Area)> {
        let is_side = self.frame.is_side;
        let seen = self.entries.iter().filter(|e| !e.is_hidden).zip(&self.strip.places);
        seen.map(move |(entry, place)| {
            let by = if entry.is_pinned { 0.0 } else { self.scroll };
            (entry, if is_side { area(place.x, place.y - by, place.w, place.h) } else { area(place.x - by, place.y, place.w, place.h) })
        })
    }

    pub fn place_of(&self, spot: Spot) -> Option<Area> {
        let frame = &self.frame;
        Some(match spot {
            Spot::Tab(_) | Spot::Group(_) => self.placed().find(|(e, _)| e.spot == spot)?.1,
            Spot::CloseTab(id) => close_of(self.place_of(Spot::Tab(id))?),
            Spot::Sound(id) => sound_of(self.place_of(Spot::Tab(id))?, self.is_pinned(id), frame),
            Spot::NewTab => self.strip.new_tab,
            Spot::TabSearch if !frame.is_side => layout::tab_search(),
            Spot::TabSearch => return None,
            Spot::Foot(at) if frame.is_side => layout::foot(frame, at),
            Spot::Foot(_) => return None,
            Spot::Address => self.tools.address,
            Spot::Minimize => frame.window_button(0),
            Spot::Maximize => frame.window_button(1),
            Spot::Close => frame.window_button(2),
            Spot::AllBookmarks if frame.has_marks => self.all_marks,
            Spot::AllBookmarks => return None,
            Spot::Bookmark(id) => self.marks.iter().find(|(mark, _)| *mark == id)?.1,
            _ => self.tools.places.iter().find(|(s, _)| *s == spot)?.1,
        })
    }

    pub fn is_pinned(&self, id: TabId) -> bool {
        self.entries.iter().any(|e| e.spot == Spot::Tab(id) && e.is_pinned)
    }

    /// Where the pinned ones end and the rest may scroll.
    pub fn scrolls(&self, entry: &Entry) -> bool {
        !entry.is_pinned && self.strip.reach > 0.0
    }
}

pub fn close_of(tab: Area) -> Area {
    area(tab.right() - 27.0, tab.y + 5.0, 22.0, 22.0)
}

pub fn sound_of(tab: Area, is_pinned: bool, frame: &Frame) -> Area {
    match (is_pinned, frame.is_side) {
        (false, _) => area(tab.right() - 49.0, tab.y + 5.0, 22.0, 22.0),
        (true, false) => area(tab.right() - 31.0, tab.y + 5.0, 22.0, 22.0),
        (true, true) => area(tab.right() - 13.0, tab.y - 3.0, 16.0, 16.0),
    }
}

impl View<'_> {
    fn warmth(&self, spot: Spot) -> f32 {
        self.moves.warmth(spot, self.now)
    }

    fn ring(&self, spot: Spot, place: Area, radius: f32) {
        if self.touch.focus == Some(spot) {
            let inner = place.wider(-1.0);
            self.kit.painter.outline(inner, (radius - 1.0).max(0.0), 2.0, self.look.accent);
        }
    }

    // ------------------------------------------------------------------ the strip

    pub fn strip(&self) {
        let (kit, look, frame) = (self.kit, self.look, &self.scene.frame);
        let paint = &kit.painter;
        paint.fill(self.dirty, 0.0, look.frame);
        let held = |spot: Spot| self.touch.held.contains(&spot);
        let window = self.scene.strip.window;
        let is_cut = self.scene.strip.reach > 0.0;
        let rest = || {
            if let Some(place) = self.moves.pill(self.now).filter(|_| !self.touch.held.iter().any(|s| self.is_chosen(*s))) {
                self.pill(place);
            }
            for ghost in self.moves.ghosts.iter().filter(|g| !g.tab.is_pinned) {
                let (place, shade) = ghost.at(self.now);
                self.tab(&ghost.tab, place, shade, false);
            }
            let mut before = None;
            for entry in self.scene.entries.iter().filter(|e| !e.is_hidden && !e.is_pinned) {
                self.line_before(entry.spot, before);
                if !held(entry.spot) {
                    self.entry(entry);
                }
                before = Some(entry.spot);
            }
        };
        let pinned = || {
            if let Some(place) = self.moves.pill(self.now).filter(|_| self.state.current().is_some_and(|t| t.is_pinned)) {
                self.pill(place);
            }
            for ghost in self.moves.ghosts.iter().filter(|g| g.tab.is_pinned) {
                let (place, shade) = ghost.at(self.now);
                self.tab(&ghost.tab, place, shade, false);
            }
            for entry in self.scene.entries.iter().filter(|e| e.is_pinned && !held(e.spot)) {
                self.entry(entry);
            }
        };
        if is_cut {
            paint.clipped(kit.snapped(window), rest);
        } else {
            rest();
        }
        pinned();
        for entry in self.scene.entries.iter().filter(|e| !e.is_hidden && held(e.spot)) {
            self.entry(entry);
        }
        if let Some(mark) = self.touch.mark {
            paint.fill(mark, 1.5, look.accent);
        }
        self.new_tab();
        if frame.is_side {
            let feet = ["i-tabs-side", "i-bookmarks", "i-history", "i-download", "i-settings"];
            for (at, name) in (0..layout::FEET).zip(feet) {
                self.tool(Spot::Foot(at), layout::foot(frame, at), name, 18.0);
            }
        } else {
            self.tool(Spot::TabSearch, layout::tab_search(), "i-tabs-side", 18.0);
            self.window_buttons();
        }
    }

    fn is_chosen(&self, spot: Spot) -> bool {
        matches!(spot, Spot::Tab(id) if self.state.active == Some(id))
    }

    fn entry(&self, entry: &Entry) {
        let Some((place, shade)) = self.moves.place(entry.spot, self.now) else {
            return;
        };
        let place = if entry.is_pinned || self.touch.held.contains(&entry.spot) {
            place
        } else if self.scene.frame.is_side {
            area(place.x, place.y - self.scene.scroll, place.w, place.h)
        } else {
            area(place.x - self.scene.scroll, place.y, place.w, place.h)
        };
        if !meets(place.wider(9.0), self.dirty) {
            return;
        }
        match entry.spot {
            Spot::Tab(id) => {
                if let Some(tab) = self.state.tab(id) {
                    self.tab(tab, place, shade, true);
                }
            }
            Spot::Group(id) => self.group(id, place, shade),
            _ => {}
        }
    }

    /// A thin line between two tabs of which neither stands out.
    fn line_before(&self, spot: Spot, before: Option<Spot>) {
        let quiet = |spot: Spot| !self.is_chosen(spot) && !self.touch.held.contains(&spot);
        let (Spot::Tab(id), Some(before), false) = (spot, before, self.scene.frame.is_side) else {
            return;
        };
        if quiet(spot) && quiet(before) {
            let at = self.moves.place(spot, self.now);
            if let Some((place, shade)) = at.filter(|(p, _)| meets(area(p.x - self.scene.scroll, p.y, p.w, p.h).wider(9.0), self.dirty)) {
                let alpha = shade * (1.0 - self.tab_warmth(id));
                let x = self.kit.snap(place.x - self.scene.scroll - 2.0);
                let one = (1.0 * self.kit.scale.get()).floor().max(1.0) / self.kit.scale.get();
                self.kit.painter.fill(area(x, place.y + 9.0, one, place.h - 18.0), 0.0, self.look.line.faded(alpha));
            }
        }
    }

    /// What lies below the chosen tab. At the top it stands on the toolbar, with a round
    /// foot on each side.
    fn pill(&self, place: Area) {
        let (kit, look) = (self.kit, self.look);
        let by = if self.state.current().is_some_and(|t| t.is_pinned) { 0.0 } else { self.scene.scroll };
        let group = self.state.current().and_then(|t| self.state.group(t.group?)).map(|g| look.group(&g.color).0);
        if self.scene.frame.is_side {
            let place = kit.snapped(area(place.x, place.y - by, place.w, place.h));
            let shadow = solid(0).faded(if look.dark { 0.35 } else { 0.12 });
            for spread in [0.0, 0.5, 1.0] {
                let low = area(place.x, place.y + 1.0, place.w, place.h).wider(spread - 0.5);
                kit.painter.fill(low, look.radius + spread - 0.5, shadow.faded(0.33));
            }
            if let Some(color) = group {
                kit.painter.fill(place.wider(1.0), look.radius + 1.0, color);
            }
            kit.painter.fill(place, look.radius, look.raised);
            return;
        }
        let (x, y) = (kit.snap(place.x - by), place.y - 1.0);
        let (right, bottom) = (kit.snap(place.right() - by), y + 36.0);
        let (r, foot) = (look.radius.min((right - x) / 2.0), look.radius.min(9.0));
        let turn = |r: f32, is_clockwise, to| Part::Arc { radius: (r, r), is_large: false, is_clockwise, to };
        let outline = [
            Part::Move((x - foot, bottom)),
            turn(foot, false, (x, bottom - foot)),
            Part::Line((x, y + r)),
            turn(r, true, (x + r, y)),
            Part::Line((right - r, y)),
            turn(r, true, (right, y + r)),
            Part::Line((right, bottom - foot)),
            turn(foot, false, (right + foot, bottom)),
            Part::Close,
        ];
        if let Ok(shape) = kit.painter.shape_of(&outline, (1.0, 1.0), (0.0, 0.0)) {
            kit.painter.fill_shape(&shape, look.surface);
            if let Some(color) = group {
                kit.painter.clipped(area(x, y, right - x, 2.0), || kit.painter.fill_shape(&shape, color));
            }
        }
    }

    fn tab_warmth(&self, id: TabId) -> f32 {
        let parts = [Spot::Tab(id), Spot::CloseTab(id), Spot::Sound(id)];
        parts.iter().map(|s| self.warmth(*s)).fold(0.0, |sum, w| sum + w).min(1.0)
    }

    fn tab(&self, tab: &TabSummary, place: Area, shade: f32, is_there: bool) {
        let (kit, look, frame) = (self.kit, self.look, &self.scene.frame);
        let paint = &kit.painter;
        let spot = Spot::Tab(tab.id);
        let is_chosen = self.is_chosen(spot) && is_there;
        let is_held = self.touch.held.contains(&spot);
        let warm = if !is_there { 0.0 } else if is_held { 1.0 } else { self.tab_warmth(tab.id) };
        let place = kit.snapped(place);
        let color = tab.group.and_then(|g| self.state.group(g)).map(|g| look.group(&g.color).0);
        let is_beside = !is_chosen && is_there && self.state.split().is_some() && self.state.shown().contains(&tab.id);
        let only_icon = tab.is_pinned || frame.is_folded;

        if frame.is_side && !tab.is_pinned {
            if let Some(color) = color {
                let x = place.x - if frame.is_folded { 5.0 } else { 7.0 };
                paint.fill(area(x, place.y, 2.0, place.h + 2.0), 0.0, color.faded(shade));
            }
        }
        if is_held {
            paint.fill(place, look.radius, look.raised);
            paint.outline(place.wider(-0.75), look.radius - 0.75, 1.5, look.accent);
        } else if !is_chosen {
            let plain = if frame.is_side && tab.is_pinned { 1.0 } else { 0.0 };
            let (back, strength) = match color {
                Some(color) if !is_beside => (color, 0.11 + 0.07 * warm),
                _ => (look.text, 0.07 * if is_beside { 1.0 } else { warm.max(plain) }),
            };
            paint.fill(place, look.radius, back.faded(strength * shade));
            if is_beside {
                paint.outline(place.wider(-0.5), look.radius - 0.5, 1.0, look.line.faded(shade));
            }
        }
        if self.touch.landing == Some(tab.id) {
            paint.outline(place.wider(-1.0), look.radius - 1.0, 2.0, look.accent);
        }
        if place.w < 12.0 || place.h < 8.0 {
            return;
        }

        let ink = if is_chosen || is_beside { look.text } else { look.muted.towards(look.text, warm) };
        let is_asleep = tab.sleep_state != TabSleepState::Active;
        let has_sound = tab.is_audible || tab.is_muted;
        let icon_x = match (only_icon, frame.is_side) {
            (false, _) => place.x + 10.0,
            (true, false) => place.x + 9.0,
            (true, true) => place.x + (place.w - 16.0) / 2.0,
        };
        // While it opens or closes, everything on it stays level with its middle.
        let middle = place.y + place.h / 2.0;
        let icon = area(icon_x, middle - 8.0, 16.0, 16.0);
        let content = || {
            if tab.is_loading {
                self.spinner(icon);
            } else {
                let alpha = if is_asleep { 0.72 } else { 1.0 };
                paint.within((0.0, 0.0), 1.0, (0.0, 0.0), alpha, || {
                    kit.icon(&self.state.tab_icon(tab), icon, look, ink, is_asleep);
                });
            }
            if !only_icon {
                let sound = if has_sound { 52.0 } else { 0.0 };
                let covers = is_chosen || tab.is_locked || self.touch.focus == Some(Spot::CloseTab(tab.id));
                let covered = if has_sound { 0.0 } else { 23.0 * if covers { 1.0 } else { warm } };
                let end = place.right() - 5.0 - sound;
                if let (Some(title), true) = (kit.line(&title_of(tab), PLAIN, f32::MAX), end > place.x + 36.0) {
                    let at = (place.x + 34.0, kit.snap(middle - title.h / 2.0));
                    let ink = if is_asleep { ink.faded(0.8) } else { ink };
                    let room = area(at.0, place.y, end - at.0, place.h);
                    paint.clipped(room, || {
                        if at.0 + title.w <= end - covered - 16.0 {
                            paint.write(&title, at, ink);
                        } else {
                            paint.write_fading(&title, at, ink, (end - covered - 16.0, end - covered));
                        }
                    });
                }
            }
            if has_sound && !(frame.is_folded && !tab.is_pinned) {
                let (x, size) = (sound_of(place, tab.is_pinned, frame), if tab.is_pinned && frame.is_side { 11.0 } else { 14.0 });
                if tab.is_pinned && frame.is_side {
                    paint.fill(x, 8.0, look.raised);
                }
                let warm = self.warmth(Spot::Sound(tab.id));
                paint.fill(x, if size < 14.0 { 8.0 } else { look.radius_small }, look.press().faded(warm));
                let name = if tab.is_muted { "i-muted" } else { "i-sound" };
                kit.glyph_in(name, x, size, look.muted.towards(look.text, warm));
            }
            if !only_icon {
                self.close_button(tab, place, ink, if is_chosen { 1.0 } else { warm });
            }
            if only_icon && tab.is_pinned && tab.is_locked {
                paint.fill(area(place.right() - 8.0, place.bottom() - 8.0, 5.0, 5.0), 2.5, look.muted);
            }
        };
        let whole = if tab.is_pinned { place.wider(4.0) } else { place };
        paint.within((0.0, 0.0), 1.0, (0.0, 0.0), shade, || paint.clipped(whole, content));
        if is_there {
            self.ring(spot, place, look.radius);
        }
    }

    fn close_button(&self, tab: &TabSummary, tab_place: Area, ink: Color, seen: f32) {
        let (kit, look) = (self.kit, self.look);
        let spot = Spot::CloseTab(tab.id);
        let (place, warm) = (close_of(tab_place), self.warmth(spot));
        let (name, color) = if tab.is_locked {
            ("i-lock", ink.faded(0.7).towards(look.text, warm))
        } else {
            let seen = if self.touch.focus == Some(spot) { 1.0 } else { seen };
            ("i-close", look.muted.towards(look.text, warm).faded(seen))
        };
        kit.painter.fill(place, look.radius_small, look.press().faded(warm));
        kit.glyph(name, area(place.x + 4.0, place.y + 4.0, 14.0, 14.0), glyph::look(color));
        self.ring(spot, place, look.radius_small);
    }

    fn spinner(&self, place: Area) {
        let (x, y) = place.middle();
        let paint = &self.kit.painter;
        paint.outline(place.wider(-1.0), 7.0, 2.0, self.look.press());
        paint.arc((x, y), 7.0, turn_of(self.now) - 0.125, 0.25, 2.0, self.look.accent);
    }

    fn group(&self, id: GroupId, place: Area, shade: f32) {
        let (kit, look, frame) = (self.kit, self.look, &self.scene.frame);
        let Some(group) = self.state.group(id) else {
            return;
        };
        let (color, ink) = look.group(&group.color);
        let color = color.towards(solid(0xffffff), 0.08 * self.warmth(Spot::Group(id))).faded(shade);
        let ink = ink.faded(shade);
        let place = kit.snapped(place);
        let paint = &kit.painter;
        paint.fill(place, if frame.is_folded { 5.0 } else { look.radius_small }, color);
        if !frame.is_folded {
            let count = if group.collapsed { self.state.members(id).count().to_string() } else { String::new() };
            let wide = if count.is_empty() { 0.0 } else { kit.width(&count, LABEL) + 6.0 };
            let inner = area(place.x + 9.0, place.y, (place.w - 18.0).max(0.0), place.h);
            paint.clipped(place, || {
                if group.name.is_empty() {
                    paint.fill(area(inner.x, inner.y + inner.h / 2.0 - 3.0, 6.0, 6.0), 3.0, ink);
                } else {
                    kit.write(&group.name, LABEL, area(inner.x, inner.y, inner.w - wide + 0.5, inner.h), ink);
                }
                if wide > 0.0 {
                    kit.write(&count, LABEL, area(inner.right() - wide + 6.0, inner.y, wide, inner.h), ink);
                }
            });
        }
        if self.touch.held.contains(&Spot::Group(id)) {
            paint.outline(place.wider(-0.75), look.radius_small - 0.75, 1.5, look.accent);
        }
        self.ring(Spot::Group(id), place, look.radius_small);
    }

    fn new_tab(&self) {
        let (kit, look, place) = (self.kit, self.look, self.scene.strip.new_tab);
        let place = self.moves.place(Spot::NewTab, self.now).map_or(place, |(at, _)| at);
        let warm = self.warmth(Spot::NewTab);
        let ink = look.muted.towards(look.text, warm);
        kit.painter.fill(kit.snapped(place), look.radius, look.hover().faded(warm));
        let is_wide = place.w > 60.0;
        let x = if is_wide { place.x + 9.0 } else { place.x + (place.w - 16.0) / 2.0 };
        let icon = area(kit.snap(x), place.y + 8.0, 16.0, 16.0);
        kit.painter.within((0.0, 0.0), self.moves.push_of(Spot::NewTab, self.now), icon.middle(), 1.0, || {
            kit.glyph("i-plus", icon, glyph::look(ink));
        });
        if is_wide {
            kit.write("New tab", PLAIN, area(x + 24.0, place.y, place.w - 40.0, place.h), ink);
        }
        self.ring(Spot::NewTab, place, look.radius);
    }

    // ------------------------------------------------------------------ the toolbar

    /// A button with an icon, as most of them are.
    fn tool(&self, spot: Spot, place: Area, name: &'static str, size: f32) {
        if !meets(place.wider(2.0), self.dirty) {
            return;
        }
        let (kit, look) = (self.kit, self.look);
        let (is_off, is_on) = (self.state.is_off(spot), self.state.is_on(spot));
        let is_star = spot == Spot::Star;
        let warm = if is_off { 0.0 } else { self.warmth(spot) };
        let is_pressed = self.touch.pressed == Some(spot) && !is_off;
        let back = if is_pressed || (is_on && !is_star) { look.press() } else { look.hover().faded(warm) };
        kit.painter.fill(place, look.radius, back);
        let ink = match is_on {
            true if is_star => look.accent,
            true => look.text,
            false => look.muted.towards(look.text, warm),
        };
        let ink = if is_off { ink.faded(0.32) } else { ink };
        let (x, y) = place.middle();
        let icon = area(x - size / 2.0, y - size / 2.0, size, size);
        kit.painter.within((0.0, 0.0), self.moves.push_of(spot, self.now), (x, y), 1.0, || {
            kit.glyph(name, icon, glyph::Look { is_full: is_star && is_on, ..glyph::look(ink) });
        });
        self.ring(spot, place, look.radius);
    }

    pub fn tools(&self) {
        let (kit, look) = (self.kit, self.look);
        let paint = &kit.painter;
        paint.fill(self.dirty, 0.0, if self.scene.frame.is_side { look.frame } else { look.surface });
        let (field, text) = (self.scene.tools.address, self.scene.tools.text);
        let warm = self.warmth(Spot::Address);
        let is_typing = self.touch.is_typing;
        let back = if is_typing { look.raised } else { look.field.towards(look.raised, 0.5 * warm) };
        paint.fill(field, look.radius_field, back);
        if is_typing || self.touch.focus == Some(Spot::Address) {
            paint.outline(field.wider(-1.0), look.radius_field - 1.0, 2.0, look.accent);
        } else if meets(text, self.dirty) {
            let place = area(text.x + 6.0, text.y, (text.w - 12.0).max(0.0), text.h);
            let (host, tail) = self.state.address();
            if self.state.full_address().is_empty() {
                kit.write(&self.state.hint(), PLAIN, place, look.muted);
            } else {
                let w = kit.write(&host, PLAIN, place, look.text);
                if place.w - w > 12.0 {
                    kit.write(&tail, PLAIN, area(place.x + w, place.y, place.w - w, place.h), look.muted);
                }
            }
        }
        let Loading { share, shade } = self.loading;
        if shade > 0.0 {
            let line = area(field.x + 16.0, field.bottom() - 2.0, (field.w - 32.0) * share, 2.0);
            paint.fill(line, 1.0, look.accent.faded(shade));
        }
        for (spot, place) in &self.scene.tools.places {
            if meets(*place, self.dirty) {
                self.tool_at(*spot, *place);
            }
        }
        if self.scene.frame.is_side {
            self.window_buttons();
        }
    }

    fn tool_at(&self, spot: Spot, place: Area) {
        let (kit, look) = (self.kit, self.look);
        let paint = &kit.painter;
        let warm = self.warmth(spot);
        match spot {
            Spot::Engine => {
                let (name, warns, opens) = self.state.address_icon(self.typed);
                if opens {
                    paint.fill(place, 12.0, if self.state.is_on(spot) { look.press() } else { look.hover().faded(warm) });
                }
                kit.glyph_in(name, place, 15.0, if warns { look.danger } else { look.muted });
                self.ring(spot, place, 12.0);
            }
            Spot::AddThis => {
                let (_, label, is_ready) = self.state.add_this().unwrap_or_default();
                let back = look.accent.faded(if is_ready { 1.0 } else { 0.45 });
                let ink = if look.dark { solid(0x14141c) } else { solid(0xffffff) };
                paint.fill(place, look.radius_small, back.towards(look.text, 0.12 * warm));
                kit.write_centred(label, LABEL, place, ink);
                self.ring(spot, place, look.radius_small);
            }
            Spot::Zoom => {
                let label = self.state.zoom_label().unwrap_or_default();
                let back = if self.state.is_on(spot) { look.press() } else { look.text.faded(0.07 + 0.06 * warm) };
                paint.fill(place, look.radius_small, back);
                kit.write_centred(&label, SMALL, place, look.muted.towards(look.text, warm));
                self.ring(spot, place, look.radius_small);
            }
            Spot::Shields => {
                let (is_up, count) = self.state.shields().unwrap_or_default();
                let is_pressed = self.touch.pressed == Some(spot);
                let back = if is_pressed || self.state.is_on(spot) { look.press() } else { look.hover().faded(warm) };
                paint.fill(place, 13.0, back);
                let ink = if is_up { look.shields } else { look.muted.faded(0.7) };
                kit.glyph("i-shield", kit.snapped(area(place.x + 7.0, place.y + 5.0, 16.0, 16.0)), glyph::look(ink));
                if !count.is_empty() {
                    kit.write(&count, LABEL, area(place.x + 26.0, place.y, place.w - 30.0, place.h), ink);
                }
                self.ring(spot, place, 13.0);
            }
            Spot::Extension(at) => {
                let back = if self.touch.pressed == Some(spot) { look.press() } else { look.hover().faded(warm) };
                paint.fill(place, look.radius, back);
                if let Some(x) = self.state.pinned_extensions().get(usize::from(at)) {
                    let (x0, y0) = place.middle();
                    kit.icon(&self.state.extension_icon(x), area(x0 - 9.0, y0 - 9.0, 18.0, 18.0), look, look.text, false);
                }
                self.ring(spot, place, look.radius);
            }
            _ => {
                let is_loading = self.state.current().is_some_and(|t| t.is_loading);
                let name = match spot {
                    Spot::Sidebar => "i-sidebar",
                    Spot::Back => "i-back",
                    Spot::Forward => "i-forward",
                    Spot::Home => "i-home",
                    Spot::Reload if is_loading => "i-close",
                    Spot::Reload => "i-reload",
                    Spot::Star => "i-star",
                    Spot::Split => "i-split",
                    Spot::Logins => "i-key",
                    Spot::Downloads => "i-download",
                    Spot::Extensions => "i-puzzle",
                    Spot::Gaming => "i-game",
                    _ => "i-menu",
                };
                self.tool(spot, place, name, 18.0);
                if let (Spot::Downloads, Some(share)) = (spot, self.state.loaded) {
                    paint.fill(area(place.x + 6.0, place.bottom() - 5.0, 20.0 * share, 2.0), 1.0, look.accent);
                }
                if spot == Spot::Menu && self.state.has_news() {
                    let dot = area(place.right() - 13.0, place.y + 5.0, 8.0, 8.0);
                    paint.fill(dot.wider(2.0), 6.0, if self.scene.frame.is_side { look.frame } else { look.surface });
                    paint.fill(dot, 4.0, look.accent);
                }
            }
        }
    }

    fn window_buttons(&self) {
        let (kit, look) = (self.kit, self.look);
        let size = if self.state.is_maximized { "i-restore" } else { "i-maximize" };
        for (at, (spot, name)) in [(Spot::Minimize, "i-minimize"), (Spot::Maximize, size), (Spot::Close, "i-close")].into_iter().enumerate() {
            let (place, warm) = (self.scene.frame.window_button(at as u8), self.warmth(spot));
            if !meets(place.wider(2.0), self.dirty) {
                continue;
            }
            let (back, over) = match spot {
                Spot::Close => (solid(0xc42b1c), solid(0xffffff)),
                _ => (look.hover(), look.text),
            };
            kit.painter.fill(kit.snapped(place), 0.0, back.faded(warm));
            let (x, y) = place.middle();
            let icon = area(kit.snap(x - 8.0), kit.snap(y - 8.0), 16.0, 16.0);
            kit.glyph(name, icon, glyph::Look { line: 1.2, ..glyph::look(look.muted.towards(over, warm)) });
            self.ring(spot, place, 0.0);
        }
    }

    // ------------------------------------------------------------------ the bookmarks

    pub fn marks(&self) {
        let (kit, look) = (self.kit, self.look);
        let paint = &kit.painter;
        paint.fill(self.dirty, 0.0, if self.scene.frame.is_side { look.frame } else { look.surface });
        let round = if look.radius < 4.0 { look.radius } else { 13.0 };
        let y = self.scene.all_marks.y;
        if self.state.marks.is_empty() {
            let place = area(18.0, y, (self.scene.all_marks.x - 26.0).max(0.0), 26.0);
            kit.write("Press the star to keep a page here.", PLAIN, place, look.muted);
        }
        for (id, rest) in &self.scene.marks {
            let spot = Spot::Bookmark(*id);
            let (place, shade) = self.marks.place(spot, self.now).unwrap_or((*rest, 1.0));
            let Some(mark) = self.state.marks.iter().find(|b| b.id == *id).filter(|_| meets(place, self.dirty)) else {
                continue;
            };
            let back = if self.touch.pressed == Some(spot) { look.press() } else { look.hover().faded(self.warmth(spot)) };
            let shade = if self.touch.carried == Some(*id) { 0.35 } else { shade };
            paint.within((0.0, 0.0), 1.0, (0.0, 0.0), shade, || {
                paint.fill(place, round, back);
                paint.clipped(place, || {
                    let icon = area(place.x + 9.0, place.y + 5.0, 16.0, 16.0);
                    kit.icon(&self.state.site_icon(&mark.url, None), icon, look, look.text, false);
                    kit.write(&mark.title, PLAIN, area(place.x + 32.0, place.y, rest.w - 41.0 + 0.5, place.h), look.text);
                });
            });
            self.ring(spot, place, round);
        }
        let (spot, place) = (Spot::AllBookmarks, self.scene.all_marks);
        let back = if self.touch.pressed == Some(spot) { look.press() } else { look.hover().faded(self.warmth(spot)) };
        paint.fill(place, round, back);
        kit.glyph_in("i-bookmarks", place, 16.0, look.muted);
        self.ring(spot, place, round);
    }
}

/// How wide a bookmark wants to be.
pub fn mark_width(kit: &Kit, title: &str) -> f32 {
    (41.0 + kit.width(title, PLAIN)).min(176.0)
}

pub fn group_width(kit: &Kit, state: &State, id: GroupId) -> f32 {
    let Some(group) = state.group(id) else {
        return 24.0;
    };
    let name = if group.name.is_empty() { 6.0 } else { kit.width(&group.name, LABEL) };
    let count = if group.collapsed { 6.0 + kit.width(&state.members(id).count().to_string(), LABEL) } else { 0.0 };
    (18.0 + name + count).min(160.0)
}

/// Which way the ring of a loading tab points, as a part of a whole turn.
fn turn_of(now: Instant) -> f32 {
    thread_local! {
        static START: Instant = Instant::now();
    }
    let past = START.with(|start| now.saturating_duration_since(*start));
    (past.as_secs_f64() / 0.8).fract() as f32
}

// ---------------------------------------------------------------------- what floats above

/// A box that lies above the page. Around it is room for its shadow.
pub const SHADOW: f32 = 14.0;

pub struct Floats<'a> {
    pub kit: &'a Kit,
    pub look: &'a Look,
}

impl Floats<'_> {
    fn sheet(&self, (w, h): (f32, f32), radius: f32, line: Color) -> Area {
        let paint = &self.kit.painter;
        paint.clear();
        let place = area(SHADOW, SHADOW, w, h);
        let depth = if self.look.dark { 0.05 } else { 0.022 };
        for step in 0..8 {
            let wide = 10.0 - step as f32 * 1.3;
            let low = area(place.x, place.y + 3.0, w, h).wider(wide - 2.0);
            paint.fill(low, (radius + wide - 2.0).max(0.0), solid(0).faded(depth));
        }
        paint.fill(place, radius, line);
        paint.fill(place.wider(-1.0), radius - 1.0, self.look.raised);
        place
    }

    pub fn tip_size(&self, words: &str) -> (f32, f32) {
        let lines = self.kit.width(words, SMALL).min(420.0);
        (lines + 18.0, 27.0)
    }

    pub fn tip(&self, words: &str) {
        let (w, h) = self.tip_size(words);
        let place = self.sheet((w, h), self.look.radius_small, self.look.line);
        self.kit.write(words, SMALL, area(place.x + 9.0, place.y, w - 17.0, h), self.look.text);
    }

    pub fn note_size(&self, words: &str, is_link: bool) -> (f32, f32) {
        if is_link {
            (self.kit.width(words, BOLD).min(210.0) + 51.0, 36.0)
        } else {
            (self.kit.width(words, BOLD) + 64.0, 44.0)
        }
    }

    /// What a dragged tab or link would do, with an icon.
    pub fn note(&self, words: &str, icon: &Icon, is_link: bool) {
        let (kit, look) = (self.kit, self.look);
        let (w, h) = self.note_size(words, is_link);
        let place = self.sheet((w, h), look.radius_large.min(h / 2.0), look.accent);
        let (left, size) = if is_link { (12.0, 16.0) } else { (18.0, 18.0) };
        kit.icon(icon, area(place.x + left, place.y + (h - size) / 2.0, size, size), look, look.accent, false);
        let x = place.x + left + size + if is_link { 9.0 } else { 10.0 };
        kit.write(words, BOLD, area(x, place.y, place.right() - x - 8.0, h), look.text);
    }

    pub fn suggestions(&self, w: f32, all: &[state::Suggestion], chosen: usize, hover: Option<usize>) {
        let (kit, look) = (self.kit, self.look);
        let place = self.sheet((w, suggestions_height(all.len())), look.radius_large, look.line);
        for (at, item) in all.iter().enumerate() {
            let row = row_of(place, at);
            if at == chosen {
                kit.painter.fill(row, look.radius, look.press());
            } else if hover == Some(at) {
                kit.painter.fill(row, look.radius, look.hover());
            }
            kit.icon(&item.icon, area(row.x + 12.0, row.y + 11.0, 16.0, 16.0), look, look.muted, false);
            let x = row.x + 40.0;
            let room = row.right() - 12.0 - x;
            let main = kit.write(&item.main, PLAIN, area(x, row.y, room, row.h), look.text);
            let left = room - main - 12.0;
            if left > 24.0 {
                kit.write(&item.sub, SMALL, area(x + main + 12.0, row.y, left, row.h), look.muted);
            }
        }
    }

    pub fn preview_size(&self, [title, site, state]: &[String; 3], has_view: bool) -> (f32, f32) {
        let lines = self.title_lines(title).len() as f32 * 18.2;
        let small = [site, state].iter().filter(|t| !t.is_empty()).count() as f32 * 18.2;
        (288.0, 22.0 + lines + small + if has_view { 8.0 + 266.0 * 0.625 } else { 0.0 })
    }

    /// The title on two lines at most.
    fn title_lines(&self, title: &str) -> Vec<String> {
        let room = 266.0;
        if self.kit.width(title, BOLD) <= room {
            return vec![title.to_string()];
        }
        let mut end = 0;
        for (at, _) in title.char_indices().skip(1) {
            if self.kit.painter.set_line(&title[..at], BOLD, f32::MAX).map_or(0.0, |t| t.w) > room {
                break;
            }
            end = at;
        }
        let cut = title[..end].rfind(' ').filter(|at| *at > end / 3).unwrap_or(end);
        vec![title[..cut].to_string(), title[cut..].trim_start().to_string()]
    }

    pub fn preview(&self, words: &[String; 3], view: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>) {
        let (kit, look) = (self.kit, self.look);
        let place = self.sheet(self.preview_size(words, view.is_some()), look.radius_large, look.line);
        let (x, mut y, w) = (place.x + 11.0, place.y + 11.0, 266.0);
        for line in self.title_lines(&words[0]) {
            kit.write(&line, BOLD, area(x, y, w, 18.2), look.text);
            y += 18.2;
        }
        for line in words[1..].iter().filter(|t| !t.is_empty()) {
            kit.write(line, SMALL, area(x, y, w, 18.2), look.muted);
            y += 18.2;
        }
        if let Some(view) = view {
            kit.painter.show_rounded(view, area(x, y + 8.0, w, w * 0.625), look.radius_small, look.surface);
        }
    }
}

pub fn suggestions_height(count: usize) -> f32 {
    12.0 + 38.0 * count as f32
}

pub fn row_of(sheet: Area, at: usize) -> Area {
    area(sheet.x + 6.0, sheet.y + 6.0 + 38.0 * at as f32, sheet.w - 12.0, 38.0)
}
