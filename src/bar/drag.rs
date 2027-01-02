//! Where something lands that is dragged along the strip: a tab, a whole group, a link.

use super::layout::{Frame, Item, Spot, Strip};
use super::state::State;
use super::view::Entry;
use crate::draw::paint::{area, Area};
use crate::types::{GroupId, IpcCommand, TabId};

/// All tabs and the labels of their groups, in order.
pub fn entries(state: &State) -> Vec<Entry> {
    let mut all = Vec::with_capacity(state.tabs.len() + state.groups.len());
    let mut last = None;
    for tab in &state.tabs {
        let group = tab.group.filter(|g| !tab.is_pinned && state.group(*g).is_some());
        if let Some(id) = group.filter(|_| group != last) {
            all.push(Entry { spot: Spot::Group(id), is_pinned: false, is_hidden: false, group });
        }
        last = group;
        all.push(Entry { spot: Spot::Tab(tab.id), is_pinned: tab.is_pinned, is_hidden: state.is_folded(tab), group });
    }
    all
}

/// Those that take room, as the layout wants them.
pub fn items(entries: &[Entry], state: &State, width: impl Fn(GroupId) -> f32) -> Vec<Item> {
    let one = |e: &Entry| {
        let tab = match e.spot {
            Spot::Tab(id) => state.tab(id),
            _ => None,
        };
        Item {
            spot: e.spot,
            is_pinned: e.is_pinned,
            is_chosen: tab.is_some_and(|t| Some(t.id) == state.active),
            has_sound: tab.is_some_and(|t| t.is_audible || t.is_muted),
            is_grouped: e.group.is_some(),
            width: if let Spot::Group(id) = e.spot { width(id) } else { 0.0 },
        }
    };
    entries.iter().filter(|e| !e.is_hidden).map(one).collect()
}

/// The order with `held` where they are closest to `at`, the upper left corner of the first
/// of them. `place` tells where the first one would be in an order.
pub fn order_at(entries: &[Entry], held: &[Spot], at: (f32, f32), place: impl Fn(&[Entry]) -> Option<Area>) -> Vec<Entry> {
    let (moved, rest): (Vec<Entry>, Vec<Entry>) = entries.iter().partition(|e| held.contains(&e.spot));
    let Some(first) = moved.first().copied() else {
        return rest;
    };
    let is_group = matches!(first.spot, Spot::Group(_));
    let pinned = rest.iter().take_while(|e| e.is_pinned).count();
    let range = if first.is_pinned { 0..=pinned } else { pinned..=rest.len() };
    let mut best: Option<(f32, Vec<Entry>)> = None;
    for index in range {
        let next = rest.get(index);
        // What is folded away stays with its label, and groups move around each other.
        if next.is_some_and(|n| n.is_hidden || (is_group && n.group.is_some() && !matches!(n.spot, Spot::Group(_)))) {
            continue;
        }
        let mut order = rest.clone();
        order.splice(index..index, moved.iter().copied());
        let Some(there) = place(&order) else {
            continue;
        };
        let far = (there.x - at.0).powi(2) + (there.y - at.1).powi(2);
        if best.as_ref().is_none_or(|(least, _)| far < *least) {
            best = Some((far, order));
        }
    }
    best.map_or_else(|| entries.to_vec(), |(_, order)| order)
}

/// What to tell the browser once a tab is let go in `order`. `is_past` is whether it was
/// pulled on beyond its place.
pub fn drop_tab(order: &[Entry], id: TabId, state: &State, is_past: bool) -> Option<IpcCommand> {
    let at = order.iter().position(|e| e.spot == Spot::Tab(id))?;
    let is_tab = |e: &&Entry| matches!(e.spot, Spot::Tab(_));
    let to_index = order[..at].iter().filter(is_tab).count();
    Some(IpcCommand::MoveTab { tab_id: id, to_index, group: group_at(order, at, state, is_past) })
}

/// Which group a dropped tab lands in, from its neighbours.
fn group_at(order: &[Entry], at: usize, state: &State, is_past: bool) -> Option<GroupId> {
    let own = match order[at].spot {
        Spot::Tab(id) if !order[at].is_pinned => state.tab(id)?.group,
        _ => return None,
    };
    let before = order.get(at.checked_sub(1)?)?;
    let is_open = |id: GroupId| state.group(id).is_some_and(|g| !g.collapsed);
    let left = before.group.filter(|id| !matches!(before.spot, Spot::Group(_)) || is_open(*id))?;
    let next = order.get(at + 1).filter(|e| matches!(e.spot, Spot::Tab(_))).and_then(|e| e.group);
    if matches!(before.spot, Spot::Group(_)) || next == Some(left) {
        return Some(left);
    }
    // At the end of a group: a tab of the group stays, unless it is pulled past it.
    (own == Some(left) && !is_past).then_some(left)
}

pub fn drop_group(order: &[Entry], id: GroupId) -> Option<IpcCommand> {
    let at = order.iter().position(|e| e.spot == Spot::Group(id))?;
    let to_index = order[..at].iter().filter(|e| matches!(e.spot, Spot::Tab(_))).count();
    Some(IpcCommand::MoveGroup { group_id: id, to_index })
}

/// What a link would do if it were let go over the strip: open in a tab, or in a new one
/// that comes at an index, with a mark for where that is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Goal {
    Into(TabId),
    At(usize, Option<Area>),
}

pub fn goal_at(frame: &Frame, placed: &[(Entry, Area)], all: &[Entry], (x, y): (f32, f32)) -> Goal {
    let tabs: Vec<(TabId, Area, bool)> = placed
        .iter()
        .filter_map(|(e, place)| if let Spot::Tab(id) = e.spot { Some((id, *place, e.is_pinned)) } else { None })
        .collect();
    let index = |id: TabId| {
        let tabs = all.iter().filter(|e| matches!(e.spot, Spot::Tab(_)));
        tabs.into_iter().position(|e| e.spot == Spot::Tab(id)).unwrap_or(0)
    };
    let mark = |(_, r, is_pinned): &(TabId, Area, bool), after: bool| {
        // The pinned ones are beside each other, also at the side.
        if frame.is_side && !is_pinned {
            area(r.x + 6.0, if after { r.bottom() } else { r.y } - 1.0, r.w - 12.0, 3.0)
        } else {
            area(if after { r.right() } else { r.x } - 1.0, r.y + 4.0, 3.0, r.h - 8.0)
        }
    };
    let column = frame.is_side;
    if let Some(tab) = tabs.iter().find(|(_, r, _)| r.holds((x, y))) {
        let (id, r, is_pinned) = tab;
        let share = if column && !is_pinned { (y - r.y) / r.h } else { (x - r.x) / r.w };
        if share > 0.28 && share < 0.72 {
            return Goal::Into(*id);
        }
        let after = share > 0.5;
        return Goal::At(index(*id) + usize::from(after), Some(mark(tab, after)));
    }
    if let Some(next) = tabs.iter().find(|(_, r, _)| if column { r.y > y } else { r.x > x }) {
        return Goal::At(index(next.0), Some(mark(next, false)));
    }
    let count = all.iter().filter(|e| matches!(e.spot, Spot::Tab(_))).count();
    Goal::At(count, tabs.last().map(|last| mark(last, true)))
}

/// Where a bookmark goes that is dragged within the bar: the order of the others with it.
pub fn marks_at(marks: &[(i64, Area)], id: i64, x: f32) -> Vec<i64> {
    let mut order: Vec<i64> = marks.iter().map(|(id, _)| *id).filter(|other| *other != id).collect();
    let Some(own) = marks.iter().find(|(known, _)| *known == id).map(|(_, r)| r.w) else {
        return order;
    };
    let start = marks.first().map_or(0.0, |(_, r)| r.x);
    let (mut at, mut best) = (start, (f32::MAX, 0));
    for index in 0..=order.len() {
        let far = (at + own / 2.0 - x).abs();
        if far < best.0 {
            best = (far, index);
        }
        if let Some((_, r)) = order.get(index).and_then(|o| marks.iter().find(|(known, _)| known == o)) {
            at += r.w + 2.0;
        }
    }
    order.insert(best.1, id);
    order
}

/// The place of `spot` in a strip that was worked out for `entries`.
pub fn place_in(entries: &[Entry], strip: &Strip, spot: Spot) -> Option<Area> {
    let seen = entries.iter().filter(|e| !e.is_hidden);
    seen.zip(&strip.places).find(|(e, _)| e.spot == spot).map(|(_, place)| *place)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bar::layout::strip;
    use crate::bar::state::tests::state;
    use crate::types::TabGroup;

    const FRAME: Frame = Frame { w: 1280.0, h: 800.0, is_side: false, is_folded: false, has_marks: false };

    fn window() -> State {
        let mut state = state(&["https://a.example/"; 6]);
        // 1, then the group with 2 and 3, then 4 to 6.
        state.groups = vec![TabGroup { id: GroupId(7), name: "Work".to_string(), color: "iris".to_string(), collapsed: false }];
        for tab in &mut state.tabs[1..3] {
            tab.group = Some(GroupId(7));
        }
        state
    }

    fn lay(order: &[Entry], state: &State) -> Strip {
        strip(&FRAME, &items(order, state, |_| 50.0))
    }

    fn drag(state: &State, held: &[Spot], x: f32) -> Vec<Entry> {
        order_at(&entries(state), held, (x, 5.0), |order| place_in(order, &lay(order, state), held[0]))
    }

    #[test]
    fn a_tab_goes_where_it_is_held() {
        let state = window();
        let spot = Spot::Tab(TabId(1));
        let start = place_in(&entries(&state), &lay(&entries(&state), &state), spot).unwrap().x;
        let tab = |x| drop_tab(&drag(&state, &[spot], x), TabId(1), &state, false).unwrap();
        let moved = |cmd| match cmd {
            IpcCommand::MoveTab { to_index, group, .. } => (to_index, group),
            _ => unreachable!(),
        };
        assert_eq!(moved(tab(start + 20.0)), (0, None));
        // Right after the label it joins, between the two as well, and behind them it does not.
        assert_eq!(moved(tab(start + 54.0)), (0, Some(GroupId(7))));
        assert_eq!(moved(tab(start + 250.0)), (1, Some(GroupId(7))));
        assert_eq!(moved(tab(start + 440.0)), (2, None));
        assert_eq!(moved(tab(5000.0)), (5, None));
        // It does not jump back and forth while it is held still.
        let once = drag(&state, &[spot], start + 200.0);
        let again = order_at(&once, &[spot], (start + 200.0, 5.0), |o| place_in(o, &lay(o, &state), spot));
        assert_eq!(once, again);
    }

    #[test]
    fn the_last_tab_of_a_group_leaves_it_when_pulled_on() {
        let state = window();
        let order = entries(&state);
        let group = |is_past| match drop_tab(&order, TabId(3), &state, is_past) {
            Some(IpcCommand::MoveTab { to_index, group, .. }) => (to_index, group),
            _ => unreachable!(),
        };
        assert_eq!((group(false), group(true)), ((2, Some(GroupId(7))), (2, None)));
    }

    #[test]
    fn a_group_moves_as_a_whole() {
        let mut state = window();
        state.groups.push(TabGroup { id: GroupId(8), name: String::new(), color: "iris".to_string(), collapsed: false });
        for tab in &mut state.tabs[3..5] {
            tab.group = Some(GroupId(8));
        }
        let held = [Spot::Group(GroupId(7)), Spot::Tab(TabId(2)), Spot::Tab(TabId(3))];
        let to = |x| match drop_group(&drag(&state, &held, x), GroupId(7)) {
            Some(IpcCommand::MoveGroup { to_index, .. }) => to_index,
            _ => unreachable!(),
        };
        assert_eq!((to(0.0), to(5000.0)), (0, 4));
        for x in (0..1200).step_by(20) {
            assert!([0, 1, 3, 4].contains(&to(x as f32)), "never into the other group");
        }
    }

    #[test]
    fn links_open_in_a_tab_or_between_two() {
        let state = window();
        let (all, strip) = (entries(&state), lay(&entries(&state), &state));
        let placed: Vec<_> = all.iter().copied().zip(strip.places.iter().copied()).collect();
        let first = strip.places[0];
        let goal = |x| goal_at(&FRAME, &placed, &all, (x, 20.0));
        assert_eq!(goal(first.middle().0), Goal::Into(TabId(1)));
        assert!(matches!(goal(first.x + 5.0), Goal::At(0, Some(mark)) if mark.x == first.x - 1.0));
        assert!(matches!(goal(first.right() - 5.0), Goal::At(1, _)));
        assert!(matches!(goal(5000.0), Goal::At(6, Some(_))));
    }

    #[test]
    fn bookmarks_change_places() {
        let marks: Vec<_> = [(1, 60.0), (2, 150.0), (3, 70.0)]
            .iter()
            .scan(8.0, |x, (id, w)| {
                let place = area(*x, 84.0, *w, 26.0);
                *x += w + 2.0;
                Some((*id, place))
            })
            .collect();
        assert_eq!(marks_at(&marks, 1, 38.0), [1, 2, 3]);
        assert_eq!(marks_at(&marks, 1, 180.0), [2, 1, 3]);
        assert_eq!(marks_at(&marks, 1, 900.0), [2, 3, 1]);
        assert_eq!(marks_at(&marks, 3, 0.0), [3, 1, 2]);
    }
}
