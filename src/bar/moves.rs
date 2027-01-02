//! How the parts of the bar get to new places. All tabs follow one spring, so their edges
//! stay side by side the whole way and none lies on another.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use super::layout::Spot;
use crate::draw::paint::{area, Area};
use crate::types::TabSummary;
use crate::ui::motion::{GLIDE, POP};

/// How long a colour takes to come under the pointer.
const QUICK: f32 = 0.1;
/// With more tabs than this, moving them costs more than it is worth.
pub const MOST_GLIDING: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Way {
    from: Area,
    to: Area,
    since: Instant,
    /// How much of it can be seen at the start and at the end.
    shade: (f32, f32),
}

/// How long a glide and a pop take. Finding it out takes long, and it is asked for every
/// tab in every picture.
static LENGTHS: LazyLock<[Duration; 2]> = LazyLock::new(|| [GLIDE, POP].map(|spring| Duration::from_millis(u64::from(spring.duration()))));

pub fn between(a: Area, b: Area, share: f32) -> Area {
    let mix = |a: f32, b: f32| a + (b - a) * share;
    area(mix(a.x, b.x), mix(a.y, b.y), mix(a.w, b.w).max(0.0), mix(a.h, b.h).max(0.0))
}

impl Way {
    fn share(&self, now: Instant) -> f32 {
        let past = now.saturating_duration_since(self.since).as_secs_f64();
        if self.is_over(now) { 1.0 } else { GLIDE.at(past) as f32 }
    }

    fn is_over(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) >= LENGTHS[0]
    }

    fn at(&self, now: Instant) -> Area {
        between(self.from, self.to, self.share(now))
    }

    fn shade_at(&self, now: Instant) -> f32 {
        let (from, to) = self.shade;
        // What goes is gone before its room is, and what comes waits until it has some.
        let share = self.share(now).clamp(0.0, 1.0);
        let share = if to < from { (share / 0.6).min(1.0) } else { share * share };
        from + (to - from) * share
    }
}

/// Something that goes from 0 to 1 and back.
#[derive(Debug, Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    since: Instant,
    is_springy: bool,
}

impl Fade {
    fn at(&self, now: Instant) -> f32 {
        let past = now.saturating_duration_since(self.since).as_secs_f32();
        let share = if self.is_over(now) {
            1.0
        } else if self.is_springy {
            POP.at(f64::from(past)) as f32
        } else {
            past / QUICK
        };
        self.from + (self.to - self.from) * share
    }

    fn is_over(&self, now: Instant) -> bool {
        let past = now.saturating_duration_since(self.since);
        past >= if self.is_springy { LENGTHS[1] } else { Duration::from_secs_f32(QUICK) }
    }
}

/// A tab that was closed and gives its room to the others.
pub struct Ghost {
    pub tab: TabSummary,
    way: Way,
}

#[derive(Default)]
pub struct Moves {
    pub is_calm: bool,
    places: HashMap<Spot, Way>,
    pub ghosts: Vec<Ghost>,
    pill: Option<Way>,
    warm: HashMap<Spot, Fade>,
    pushed: HashMap<Spot, Fade>,
}

/// In the strip: what it is and where it will be.
pub type Placed = (Spot, Area);

impl Moves {
    /// The strip looks like this from now on. `old` are the tabs that may be gone by now.
    pub fn settle(&mut self, now: Instant, all: &[Placed], chosen: Option<Area>, old: &[TabSummary], is_side: bool, glides: bool) {
        let glides = glides && !self.is_calm && all.len() <= MOST_GLIDING;
        let before: HashMap<Spot, Area> = self.places.iter().map(|(spot, way)| (*spot, way.at(now))).collect();
        let pill_was = self.pill.map(|way| way.at(now));
        if !glides || before.is_empty() {
            self.ghosts.clear();
            self.places = all.iter().map(|(spot, to)| (*spot, still(*to, now))).collect();
        } else {
            let mut ways = HashMap::with_capacity(all.len());
            let mut left: Option<Area> = None;
            // All set out together, or those that were on their way already could run into others.
            let is_same = all.len() == self.places.len() && all.iter().all(|(spot, to)| self.places.get(spot).is_some_and(|way| way.to == *to));
            for (spot, to) in all {
                let way = match (before.get(spot), self.places.get(spot)) {
                    (Some(_), Some(way)) if way.to == *to && (is_same || way.is_over(now)) => *way,
                    (Some(from), Some(way)) => Way { from: *from, to: *to, since: now, shade: (way.shade_at(now), 1.0) },
                    // A new one comes out between its neighbours.
                    _ => {
                        let from = left.filter(|l| (if is_side { l.x - to.x } else { l.y - to.y }).abs() < 40.0);
                        Way { from: edge_after(from, *to, is_side), to: *to, since: now, shade: (0.0, 1.0) }
                    }
                };
                // Several new ones all come out at the same place.
                if before.contains_key(spot) {
                    left = Some(way.at(now));
                }
                ways.insert(*spot, way);
            }
            self.leave(now, all, &before, old, is_side);
            self.places = ways;
        }
        self.pill = chosen.map(|to| match (self.pill, pill_was) {
            (Some(way), _) if way.to == to => way,
            (_, Some(from)) if glides => Way { from, to, since: now, shade: (1.0, 1.0) },
            _ => still(to, now),
        });
    }

    fn leave(&mut self, now: Instant, all: &[Placed], before: &HashMap<Spot, Area>, old: &[TabSummary], is_side: bool) {
        self.ghosts.retain(|g| !g.way.is_over(now));
        let mut order: Vec<(&Spot, &Area)> = before.iter().collect();
        order.sort_by(|(_, a), (_, b)| if is_side { a.y.total_cmp(&b.y) } else { a.x.total_cmp(&b.x) });
        for (spot, from) in before {
            let Spot::Tab(id) = spot else {
                continue;
            };
            let Some(tab) = old.iter().find(|t| t.id == *id && !all.iter().any(|(s, _)| s == spot)) else {
                continue;
            };
            // It shrinks to the end of what stays before it.
            let stays = order
                .iter()
                .take_while(|(s, _)| *s != spot)
                .filter_map(|(s, _)| all.iter().find(|(a, _)| a == *s))
                .last();
            let to = edge_after(stays.map(|(_, a)| *a), *from, is_side);
            self.ghosts.push(Ghost { tab: tab.clone(), way: Way { from: *from, to, since: now, shade: (1.0, 0.0) } });
        }
    }

    /// Put something where it is without a way to there, as the pointer holds it.
    pub fn hold(&mut self, spot: Spot, place: Area, now: Instant) {
        self.places.insert(spot, still(place, now));
    }

    pub fn hold_pill(&mut self, place: Area, now: Instant) {
        self.pill = Some(still(place, now));
    }

    pub fn place(&self, spot: Spot, now: Instant) -> Option<(Area, f32)> {
        let way = self.places.get(&spot)?;
        Some((way.at(now), way.shade_at(now)))
    }

    pub fn pill(&self, now: Instant) -> Option<Area> {
        self.pill.map(|way| way.at(now))
    }

    pub fn is_gliding(&self, now: Instant) -> bool {
        let ways = self.places.values().chain(self.ghosts.iter().map(|g| &g.way)).chain(&self.pill);
        ways.into_iter().any(|way| !way.is_over(now))
    }

    // --------------------------------------------------------------- under the pointer

    /// The pointer came to one thing and left all others.
    pub fn warm(&mut self, spot: Option<Spot>, now: Instant) {
        turn(&mut self.warm, spot, now, self.is_calm, false);
    }

    pub fn push(&mut self, spot: Option<Spot>, now: Instant) {
        turn(&mut self.pushed, spot, now, self.is_calm, true);
    }

    pub fn warmth(&self, spot: Spot, now: Instant) -> f32 {
        self.warm.get(&spot).map_or(0.0, |f| f.at(now).clamp(0.0, 1.0))
    }

    /// How large an icon is that gives way to a press.
    pub fn push_of(&self, spot: Spot, now: Instant) -> f32 {
        self.pushed.get(&spot).map_or(1.0, |f| 1.0 - 0.18 * f.at(now))
    }

    /// Those whose colours or sizes are changing.
    pub fn changing(&self, now: Instant) -> Vec<Spot> {
        let moving = |fades: &HashMap<Spot, Fade>| fades.iter().filter(|(_, f)| !f.is_over(now)).map(|(s, _)| *s).collect::<Vec<_>>();
        let mut all = moving(&self.warm);
        all.extend(moving(&self.pushed));
        all
    }

    /// Forget what has come to rest. Done after the last picture of it.
    pub fn tidy(&mut self, now: Instant) {
        self.ghosts.retain(|g| !g.way.is_over(now));
        for fades in [&mut self.warm, &mut self.pushed] {
            fades.retain(|_, f| f.to > 0.0 || !f.is_over(now));
        }
    }
}

impl Ghost {
    pub fn at(&self, now: Instant) -> (Area, f32) {
        (self.way.at(now), self.way.shade_at(now))
    }
}

fn still(place: Area, now: Instant) -> Way {
    let since = now.checked_sub(Duration::from_secs(5)).unwrap_or(now);
    Way { from: place, to: place, since, shade: (1.0, 1.0) }
}

/// A place without any width at the end of `left`, or where `own` begins.
fn edge_after(left: Option<Area>, own: Area, is_side: bool) -> Area {
    match (left, is_side) {
        (Some(left), false) => area(left.right() + 1.5, own.y, 0.0, own.h),
        (Some(left), true) => area(own.x, left.bottom() + 1.0, own.w, 0.0),
        (None, false) => area(own.x, own.y, 0.0, own.h),
        (None, true) => area(own.x, own.y, own.w, 0.0),
    }
}

fn turn(fades: &mut HashMap<Spot, Fade>, spot: Option<Spot>, now: Instant, is_calm: bool, is_springy: bool) {
    for (known, fade) in fades.iter_mut() {
        let goal = if Some(*known) == spot { 1.0 } else { 0.0 };
        if fade.to != goal {
            *fade = Fade { from: if is_calm { goal } else { fade.at(now) }, to: goal, since: now, is_springy };
        }
    }
    if let Some(spot) = spot {
        fades.entry(spot).or_insert(Fade { from: if is_calm { 1.0 } else { 0.0 }, to: 1.0, since: now, is_springy });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bar::state::tests::tab;
    use crate::types::TabId;

    fn row(ids: &[u64], w: f32) -> Vec<Placed> {
        ids.iter().enumerate().map(|(i, id)| (Spot::Tab(TabId(*id)), area(47.0 + i as f32 * (w + 3.0), 5.0, w, 32.0))).collect()
    }

    #[test]
    fn tabs_stay_side_by_side_on_their_way() {
        let (mut moves, start) = (Moves::default(), Instant::now());
        let tabs: Vec<_> = (1..=4).map(|id| tab(id, "https://a.example/")).collect();
        moves.settle(start, &row(&[1, 2, 3, 4], 216.0), None, &tabs, false, true);
        assert!(!moves.is_gliding(start), "the first ones are just there");

        // One goes, one comes, and all get narrower.
        moves.settle(start, &row(&[1, 3, 5, 4], 150.0), None, &tabs, false, true);
        assert_eq!(moves.ghosts.len(), 1);
        for ms in (0..400).step_by(10) {
            let now = start + Duration::from_millis(ms);
            let mut edges: Vec<Area> = [1, 3, 5, 4].iter().map(|id| moves.place(Spot::Tab(TabId(*id)), now).unwrap().0).collect();
            edges.push(moves.ghosts[0].at(now).0);
            edges.sort_by(|a, b| a.x.total_cmp(&b.x));
            for pair in edges.windows(2) {
                assert!(pair[0].right() <= pair[1].x + 0.6, "after {ms} ms: {:?} lies on {:?}", pair[0], pair[1]);
            }
        }
        let end = start + Duration::from_secs(1);
        assert!(!moves.is_gliding(end));
        assert_eq!(moves.place(Spot::Tab(TabId(5)), end).unwrap(), (row(&[1, 3, 5, 4], 150.0)[2].1, 1.0));
        moves.tidy(end);
        assert!(moves.ghosts.is_empty());
    }

    #[test]
    fn many_come_out_at_once_and_none_lies_on_the_next() {
        let (mut moves, start) = (Moves::default(), Instant::now());
        moves.settle(start, &row(&[1, 2], 150.0), None, &[], false, true);
        moves.settle(start, &row(&[1, 3, 4, 5, 6, 7, 2], 120.0), None, &[], false, true);
        for ms in (0..400).step_by(10) {
            let now = start + Duration::from_millis(ms);
            let all: Vec<Area> = [1, 3, 4, 5, 6, 7, 2].iter().map(|id| moves.place(Spot::Tab(TabId(*id)), now).unwrap().0).collect();
            for pair in all.windows(2) {
                assert!(pair[0].right() <= pair[1].x + 0.6, "after {ms} ms: {:?} lies on {:?}", pair[0], pair[1]);
            }
        }
    }

    #[test]
    fn another_change_on_the_way_makes_none_run_into_others() {
        let (mut moves, start) = (Moves::default(), Instant::now());
        moves.settle(start, &row(&[1, 2, 3, 4], 216.0), None, &[], false, true);
        moves.settle(start, &row(&[1, 2, 3, 4], 90.0), None, &[], false, true);
        let middle = start + Duration::from_millis(60);
        let mut next = row(&[1, 2, 3, 4], 90.0);
        next.iter_mut().skip(2).for_each(|(_, place)| *place = area(place.x - 20.0, 5.0, 90.0, 32.0));
        next[1].1.w = 70.0;
        moves.settle(middle, &next, None, &[], false, true);
        for ms in (0..500).step_by(5) {
            let now = middle + Duration::from_millis(ms);
            let places: Vec<Area> = next.iter().map(|(spot, _)| moves.place(*spot, now).unwrap().0).collect();
            for pair in places.windows(2) {
                assert!(pair[0].right() <= pair[1].x + 0.6, "after {ms} ms: {:?} lies on {:?}", pair[0], pair[1]);
            }
        }
    }

    #[test]
    fn colours_come_and_go() {
        let (mut moves, start) = (Moves::default(), Instant::now());
        moves.warm(Some(Spot::Back), start);
        assert_eq!(moves.warmth(Spot::Back, start), 0.0);
        let later = start + Duration::from_millis(200);
        assert_eq!(moves.warmth(Spot::Back, later), 1.0);
        moves.warm(Some(Spot::Menu), later);
        assert_eq!(moves.changing(later).len(), 2);
        moves.tidy(later + Duration::from_secs(1));
        assert_eq!(moves.warmth(Spot::Back, later + Duration::from_secs(1)), 0.0);
        moves.is_calm = true;
        moves.warm(None, later);
        assert_eq!(moves.warmth(Spot::Menu, later), 0.0);
    }
}
