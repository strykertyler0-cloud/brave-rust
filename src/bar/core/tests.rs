//! The real bar in a window of its own, on a desktop that nobody sees.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;

use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::Graphics::Gdi::RectVisible;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, PeekMessageW, ShowWindow, TranslateMessage, MSG, PM_REMOVE, SW_SHOWNA,
    WINDOW_EX_STYLE, WS_CLIPCHILDREN, WS_POPUP,
};
use windows_core::{s, w, PCWSTR};

use super::*;
use crate::bar::state::tests::tab;
use crate::bar::{leave_out, Bar, Say};
use crate::types::{Bookmark, TabGroup, TabSleepState, TabSummary};
use crate::ui::look;

struct Test {
    bar: Bar,
    root: HWND,
    said: Rc<RefCell<Vec<Say>>>,
    tabs: Vec<TabSummary>,
    groups: Vec<TabGroup>,
    active: TabId,
    next: u64,
}

fn leave_the_desktop() {
    type Create = unsafe extern "system" fn(PCWSTR, PCWSTR, *const u8, u32, u32, *const u8) -> isize;
    type Use = unsafe extern "system" fn(isize) -> i32;
    let create: Create = crate::draw::system_call(w!("user32.dll"), s!("CreateDesktopW")).unwrap();
    let turn_to: Use = crate::draw::system_call(w!("user32.dll"), s!("SetThreadDesktop")).unwrap();
    static DESKTOP: OnceLock<isize> = OnceLock::new();
    let new = || unsafe { create(w!("BraveRustTests"), PCWSTR::null(), std::ptr::null(), 0, 0x1000_0000, std::ptr::null()) };
    assert_ne!(unsafe { turn_to(*DESKTOP.get_or_init(new)) }, 0, "the test would be seen: {}", windows_core::Error::from_thread());
}

const KEYS: Keys = Keys { ctrl: false, shift: false, alt: false };

impl Test {
    fn new(count: u64, change: impl FnOnce(&mut AppSettings)) -> Self {
        leave_the_desktop();
        let style = WS_POPUP | WS_CLIPCHILDREN;
        let root = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), style, 60, 60, 1000, 600, None, None, None::<HINSTANCE>, None) }.unwrap();
        let _ = unsafe { ShowWindow(root, SW_SHOWNA) };
        let mut settings = AppSettings { motion: "on".to_string(), tab_layout: "top".to_string(), show_bookmarks_bar: true, ..Default::default() };
        change(&mut settings);
        let appearance = Appearance { dark: true, is_private: false, shades: look::of(&settings.look, true) };
        let said = Rc::new(RefCell::new(Vec::new()));
        let say = said.clone();
        let bar = Bar::new(root, appearance, &settings, false, Rc::new(|_: &str| None), move |s| say.borrow_mut().push(s)).unwrap();
        let tabs = (1..=count).map(|id| tab(id, &format!("https://page{id}.example/"))).collect();
        let mut test = Self { bar, root, said, tabs, groups: Vec::new(), active: TabId(1), next: count + 1 };
        let marks = (1..=3).map(|id| Bookmark {
            id,
            title: format!("Mark {id}"),
            url: format!("https://mark{id}.example/"),
            folder: String::new(),
            created_at: 0,
        });
        test.bar.take(&UiEvent::BookmarksList { bookmarks: marks.collect(), is_current_bookmarked: false });
        test.send();
        test.bar.place((1000, 600), 1.0, false, false);
        test.rest();
        test.heard();
        test
    }

    /// Tell the bar what the tabs are now.
    fn send(&mut self) {
        self.bar.take(&UiEvent::TabsUpdated {
            tabs: self.tabs.clone(),
            groups: self.groups.clone(),
            splits: Vec::new(),
            active_tab_id: Some(self.active),
            is_current_bookmarked: false,
        });
    }

    /// Have Windows deliver what there is, for a while.
    fn wait(&self, ms: u64, mut each: impl FnMut(&Self)) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            let mut message = MSG::default();
            if unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            each(self);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn until(&self, what: &str, ms: u64, is_so: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_millis(ms);
        while !is_so(self) {
            assert!(Instant::now() < end, "{what}");
            self.wait(4, |_| {});
        }
    }

    /// Wait until nothing moves any more.
    fn rest(&self) {
        self.until("the bar never comes to rest", 5000, |t| t.look(|c| c.pace() == Pace::Still));
    }

    fn look<T>(&self, at: impl FnOnce(&Core) -> T) -> T {
        at(&self.bar.0.core.borrow())
    }

    fn act(&self, act: impl FnOnce(&mut Core)) {
        self.bar.0.act(act).unwrap();
    }

    fn heard(&self) -> Vec<IpcCommand> {
        let all = std::mem::take(&mut *self.said.borrow_mut());
        all.into_iter().filter_map(|s| if let Say::Do(command) = s { Some(command) } else { None }).collect()
    }

    fn place(&self, spot: Spot) -> Area {
        self.look(|c| c.scene.place_of(spot)).unwrap_or_else(|| panic!("{spot:?} is not there"))
    }

    fn middle(&self, spot: Spot) -> (f32, f32) {
        self.place(spot).middle()
    }

    fn move_to(&self, at: (f32, f32)) {
        self.act(|c| c.pointer_moved(at));
    }

    fn press(&self, button: Button, at: (f32, f32)) {
        self.act(|c| c.pressed(button, at, false, KEYS));
    }

    fn release(&self, button: Button, at: (f32, f32)) {
        self.act(|c| c.released(button, at));
    }

    fn click(&self, button: Button, at: (f32, f32)) {
        self.move_to(at);
        self.press(button, at);
        self.release(button, at);
    }

    fn has_tip(&self) -> bool {
        self.look(|c| c.shown.tip.as_ref().is_some_and(Float::is_shown))
    }

    fn preview(&self) -> Option<TabId> {
        self.look(|c| c.shown.preview_of.filter(|_| c.shown.preview.as_ref().is_some_and(Float::is_shown)))
    }

    fn has_note(&self) -> bool {
        self.look(|c| c.shown.note.as_ref().is_some_and(Float::is_shown))
    }

    /// Do what the browser would do. Returns whether the tabs are others now.
    fn obey(&mut self) -> bool {
        let all = self.heard();
        let has_news = !all.is_empty();
        for command in all {
            match command {
                IpcCommand::SelectTab { tab_id } => self.active = tab_id,
                IpcCommand::CloseTab { tab_id } if self.tabs.len() > 1 => {
                    let at = self.tabs.iter().position(|t| t.id == tab_id).unwrap();
                    self.tabs.remove(at);
                    if self.active == tab_id {
                        self.active = self.tabs[at.min(self.tabs.len() - 1)].id;
                    }
                }
                IpcCommand::NewTab { url, background, index } => {
                    let made = tab(self.next, url.as_deref().unwrap_or(NEWTAB_URL));
                    self.next += 1;
                    if !background {
                        self.active = made.id;
                    }
                    self.tabs.insert(index.unwrap_or(self.tabs.len()).min(self.tabs.len()), made);
                }
                IpcCommand::MoveTab { tab_id, to_index, group } => {
                    let at = self.tabs.iter().position(|t| t.id == tab_id).unwrap();
                    let mut tab = self.tabs.remove(at);
                    tab.group = group;
                    self.tabs.insert(to_index.min(self.tabs.len()), tab);
                }
                IpcCommand::MoveGroup { group_id, to_index } => {
                    let (moved, mut rest): (Vec<_>, Vec<_>) = self.tabs.drain(..).partition(|t| t.group == Some(group_id));
                    let at = to_index.min(rest.len());
                    rest.splice(at..at, moved);
                    self.tabs = rest;
                }
                IpcCommand::UpdateGroup { group } => self.groups.iter_mut().filter(|g| g.id == group.id).for_each(|g| *g = group.clone()),
                _ => {}
            }
        }
        has_news
    }

    /// Nothing in the strip may lie on anything else, whatever is moving.
    fn check_strip(&self, when: &str) {
        self.look(|c| {
            let now = Instant::now();
            let along = |p: Area| if c.scene.frame.is_side { (p.y, p.bottom()) } else { (p.x, p.right()) };
            let pinned = |e: &Entry| matches!(e.spot, Spot::Tab(id) if c.scene.is_pinned(id));
            let mut all: Vec<(Spot, (f32, f32))> = c
                .scene
                .entries
                .iter()
                .filter(|e| !e.is_hidden && !pinned(e) && !c.touch.held.contains(&e.spot))
                .filter_map(|e| Some((e.spot, along(c.moves.place(e.spot, now)?.0))))
                .collect();
            all.sort_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
            for pair in all.windows(2) {
                let over = pair[0].1 .1 - pair[1].1 .0;
                assert!(c.is_dragging() || over < 1.0, "{when}: {:?} lies {over} on {:?}", pair[0].0, pair[1].0);
            }
        });
    }

    /// What was drawn bit by bit has to look as if all of it was drawn at once.
    fn check_picture(&self, when: &str) {
        self.act(|_| {});
        self.rest();
        let shot = |t: &Self| t.look(|c| c.canvases.iter().map(|c| c.as_ref().map(|c| (c.size(), c.data().to_vec()))).collect::<Vec<_>>());
        let before = shot(self);
        self.act(Core::touch_all);
        for (before, after) in before.into_iter().zip(shot(self)) {
            let (Some((size, before)), Some((_, after))) = (before, after) else {
                continue;
            };
            let wrong: Vec<(i32, i32)> = before
                .chunks(4)
                .zip(after.chunks(4))
                .enumerate()
                .filter(|(_, (a, b))| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 2))
                .map(|(at, _)| (at as i32 % size.0, at as i32 / size.0))
                .collect();
            assert!(wrong.is_empty(), "{when}: {} points were left behind, from {:?} to {:?}", wrong.len(), wrong[0], wrong[wrong.len() - 1]);
        }
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.root) };
    }
}

fn group(id: u64, name: &str) -> TabGroup {
    TabGroup { id: GroupId(id), name: name.to_string(), color: "tide".to_string(), collapsed: false }
}

#[test]
fn names_of_buttons_come_and_go() {
    let t = Test::new(2, |_| {});
    t.move_to(t.middle(Spot::Menu));
    t.wait(300, |_| {});
    assert!(!t.has_tip(), "not at once");
    t.until("a name after a moment", 1500, Test::has_tip);
    let start = Instant::now();
    t.move_to(t.middle(Spot::Extensions));
    assert!(!t.has_tip());
    t.until("the next one sooner", 1500, Test::has_tip);
    assert!(start.elapsed() < Duration::from_millis(400), "{:?}", start.elapsed());
    t.press(Button::Left, t.middle(Spot::Extensions));
    assert!(!t.has_tip(), "gone with a press");
    t.release(Button::Left, t.middle(Spot::Extensions));
    t.act(Core::pointer_left);
    t.wait(700, |t| assert!(!t.has_tip()));
}

#[test]
fn pages_are_shown_for_tabs() {
    let mut t = Test::new(3, |_| {});
    t.tabs[2].sleep_state = TabSleepState::Unloaded;
    t.send();
    let reached = |t: &Test| t.heard().iter().any(|c| matches!(c, IpcCommand::ReachFor { tab_id: TabId(3) }));
    // Passing by wakes nothing.
    t.move_to(t.middle(Spot::Tab(TabId(3))));
    t.move_to(t.middle(Spot::Tab(TabId(2))));
    let asked = t.heard();
    assert!(asked.contains(&IpcCommand::CaptureTab { tab_id: TabId(1) }), "{asked:?}");
    t.until("a view after a moment", 1500, |t| t.preview() == Some(TabId(2)));
    assert!(!reached(&t));
    // On its close button it stays, and beside it the next comes at once.
    let close = t.look(|c| view::close_of(c.scene.place_of(Spot::Tab(TabId(2))).unwrap())).middle();
    t.move_to(close);
    t.wait(150, |t| assert_eq!(t.preview(), Some(TabId(2))));
    let start = Instant::now();
    t.move_to(t.middle(Spot::Tab(TabId(3))));
    t.until("the next one", 1000, |t| t.preview() == Some(TabId(3)));
    assert!(start.elapsed() < Duration::from_millis(350), "{:?}", start.elapsed());
    t.until("resting on a sleeping tab reaches for it", 1000, reached);
    t.act(Core::pointer_left);
    t.until("gone without the pointer", 1000, |t| t.preview().is_none());
    // And never while a menu is open.
    t.bar.set_open(&["menu".to_string()]);
    t.move_to(t.middle(Spot::Tab(TabId(2))));
    t.wait(650, |t| assert_eq!(t.preview(), None));
}

#[test]
fn closing_leaves_the_rest_side_by_side() {
    for layout in ["top", "vertical"] {
        let mut t = Test::new(6, |s| s.tab_layout = layout.to_string());
        let before = t.place(Spot::Tab(TabId(4)));
        t.move_to(t.middle(Spot::Tab(TabId(3))));
        t.click(Button::Middle, t.middle(Spot::Tab(TabId(3))));
        assert!(t.obey());
        t.send();
        assert_eq!(t.look(|c| c.moves.ghosts.len()), 1);
        let (mut last, mut steps) = (before, 0);
        t.wait(700, |t| {
            t.check_strip("closing");
            let (now, ..) = t.look(|c| c.moves.place(Spot::Tab(TabId(4)), Instant::now())).unwrap();
            steps += usize::from(now != last);
            last = now;
        });
        assert!(steps > 1, "{layout}: it glides, in {steps} steps");
        assert_eq!(last, t.place(Spot::Tab(TabId(4))));
        assert!(t.look(|c| c.moves.ghosts.is_empty()));
        // What lies below the pointer now is what it is on.
        assert!(matches!(t.look(|c| c.touch.hover), Some(Spot::Tab(TabId(4)))), "{layout}");
        t.check_picture(layout);
    }
}

#[test]
fn the_window_does_not_paint_over_it() {
    let t = Test::new(1, |_| {});
    unsafe {
        let canvas = Canvas::new((1000, 600)).unwrap();
        leave_out(t.root, canvas.dc());
        let sees = |top, bottom| RectVisible(canvas.dc(), &RECT { left: 10, top, right: 900, bottom }).as_bool();
        assert!(!sees(1, 100));
        assert!(sees(200, 500));
    }
}

#[test]
fn calm_bars_do_not_move() {
    let mut t = Test::new(4, |s| s.motion = "off".to_string());
    t.tabs.remove(1);
    t.send();
    assert!(t.look(|c| c.moves.ghosts.is_empty() && !c.moves.is_gliding(Instant::now())));
}

#[test]
fn presses_do_what_buttons_say() {
    let t = Test::new(3, |s| s.show_home = true);
    t.press(Button::Left, t.middle(Spot::Tab(TabId(2))));
    assert!(t.heard().contains(&IpcCommand::SelectTab { tab_id: TabId(2) }), "already when it is pressed");
    t.release(Button::Left, t.middle(Spot::Tab(TabId(2))));
    // Let go elsewhere, a button does nothing.
    t.press(Button::Left, t.middle(Spot::NewTab));
    t.move_to(t.middle(Spot::Home));
    assert_eq!(t.look(|c| c.touch.pressed), None);
    t.release(Button::Left, t.middle(Spot::Home));
    assert!(!t.heard().iter().any(|c| matches!(c, IpcCommand::NewTab { .. } | IpcCommand::Navigate { .. })));
    t.click(Button::Left, t.middle(Spot::NewTab));
    assert!(t.heard().iter().any(|c| matches!(c, IpcCommand::NewTab { background: false, .. })));
    // The empty part moves the window, twice makes it large, and its edge resizes it.
    let empty = (t.place(Spot::Minimize).x - 30.0, 20.0);
    t.press(Button::Left, empty);
    assert_eq!(t.heard(), [IpcCommand::StartWindowDrag]);
    t.act(|c| c.pressed(Button::Left, empty, true, KEYS));
    assert_eq!(t.heard(), [IpcCommand::ToggleMaximizeWindow]);
    t.press(Button::Left, (400.0, 1.0));
    assert_eq!(t.heard(), [IpcCommand::StartWindowResize { edge: "n".to_string() }]);
}

#[test]
fn the_topmost_pixel_belongs_to_the_tabs() {
    let t = Test::new(3, |_| {});
    t.bar.take(&UiEvent::WindowStateChanged { is_maximized: true });
    let at = |spot: Spot| t.look(|c| c.spot_at((c.scene.place_of(spot).unwrap().x + 20.0, 0.0)));
    for id in 1..=3 {
        assert_eq!(at(Spot::Tab(TabId(id))), Some(Spot::Tab(TabId(id))));
    }
    assert_eq!(at(Spot::Close), Some(Spot::Close));
    assert_eq!(at(Spot::NewTab), Some(Spot::NewTab));
    let close = t.look(|c| view::close_of(c.scene.place_of(Spot::Tab(TabId(1))).unwrap()));
    assert_eq!(t.look(|c| c.spot_at((close.middle().0, 0.0))), Some(Spot::CloseTab(TabId(1))));
}

#[test]
fn a_held_tab_stays_below_the_pointer() {
    for layout in ["top", "vertical"] {
        let t = Test::new(5, |s| s.tab_layout = layout.to_string());
        let (from, to) = (t.middle(Spot::Tab(TabId(2))), t.middle(Spot::Tab(TabId(4))));
        t.press(Button::Left, from);
        t.move_to((from.0 + 3.0, from.1));
        assert!(!t.look(Core::is_dragging), "a small movement is none");
        for step in 1..=20 {
            let part = |a: f32, b: f32| a + (b - a) * step as f32 / 20.0;
            let at = (part(from.0, to.0), part(from.1, to.1));
            t.move_to(at);
            let (held, _) = t.look(|c| c.moves.place(Spot::Tab(TabId(2)), Instant::now())).unwrap();
            assert!(held.holds(at), "{layout}: {held:?} at {at:?}");
            t.wait(8, |_| {});
        }
        t.heard();
        t.release(Button::Left, to);
        assert!(matches!(t.heard()[..], [IpcCommand::MoveTab { tab_id: TabId(2), to_index: 3, group: None }]), "{layout}");
        t.check_picture(layout);
    }
}

#[test]
fn drags_say_what_they_would_do() {
    let t = Test::new(3, |_| {});
    let from = t.middle(Spot::Tab(TabId(2)));
    let drag = |to: (f32, f32)| {
        t.press(Button::Left, from);
        t.move_to((from.0 + 10.0, from.1));
        t.move_to(to);
    };
    drag((300.0, 400.0));
    assert!(t.has_note());
    t.heard();
    t.release(Button::Left, (300.0, 400.0));
    assert!(!t.has_note());
    let split = [IpcCommand::SelectTab { tab_id: TabId(1) }, IpcCommand::SplitWith { tab_id: Some(TabId(2)) }, IpcCommand::SwapSplit];
    assert_eq!(t.heard(), split);
    t.act(|c| c.state.active = Some(TabId(1)));
    drag((500.0, -60.0));
    assert!(t.has_note());
    t.heard();
    t.release(Button::Left, (500.0, -60.0));
    assert_eq!(t.heard(), [IpcCommand::MoveTabToNewWindow { tab_id: TabId(2) }]);
    // Taken away by Windows, all is as before.
    t.act(|c| c.state.active = Some(TabId(1)));
    drag((700.0, 20.0));
    t.heard();
    t.act(Core::lost_pointer);
    assert!(!t.has_note() && !t.look(Core::is_dragging));
    t.release(Button::Left, (700.0, 20.0));
    assert_eq!(t.heard(), []);
    t.check_picture("after drags");
}

#[test]
fn links_are_carried_into_the_bar() {
    let t = Test::new(3, |_| {});
    let carry = |at, phase| t.bar.carry("https://a.example/", "A", at, phase);
    carry(t.middle(Spot::Tab(TabId(2))), "over");
    assert!(t.has_note());
    assert_eq!(t.look(|c| c.touch.landing), Some(TabId(2)));
    carry(t.middle(Spot::Tab(TabId(2))), "drop");
    assert!(!t.has_note());
    assert_eq!(t.heard(), [IpcCommand::OpenInTab { tab_id: TabId(2), url: "https://a.example/".to_string() }]);
    carry(t.middle(Spot::Tab(TabId(2))), "over");
    carry((10.0, 10.0), "cancel");
    assert!(!t.has_note() && t.look(|c| c.touch.landing.is_none() && c.touch.mark.is_none()));
    assert_eq!(t.heard(), []);
}

#[test]
fn the_keyboard_reaches_everything() {
    let t = Test::new(2, |s| s.show_home = true);
    let mut seen = Vec::new();
    t.act(|c| c.focus_spot(Some(Spot::TabSearch)));
    for _ in 0..60 {
        t.act(|c| c.walk(true));
        match t.look(|c| c.touch.focus) {
            Some(spot) => seen.push(spot),
            None => break,
        }
    }
    for spot in [Spot::Tab(TabId(1)), Spot::CloseTab(TabId(2)), Spot::NewTab, Spot::Minimize, Spot::Close] {
        assert!(seen.contains(&spot), "{spot:?} in {seen:?}");
    }
    t.heard();
    t.act(|c| c.activate(Spot::CloseTab(TabId(2)), KEYS));
    assert_eq!(t.heard(), [IpcCommand::CloseTab { tab_id: TabId(2) }]);
}

#[test]
fn a_crowded_strip_scrolls() {
    let mut t = Test::new(40, |_| {});
    assert!(t.look(|c| c.scene.strip.reach) > 100.0);
    t.active = TabId(40);
    t.send();
    t.rest();
    let is_in_sight = |t: &Test, id| t.look(|c| {
        let (place, room) = (c.scene.place_of(Spot::Tab(TabId(id))).unwrap(), c.scene.strip.window);
        place.x >= room.x - 0.5 && place.right() <= room.right() + 0.5
    });
    assert!(is_in_sight(&t, 40));
    t.act(|c| c.wheel(50.0));
    t.rest();
    assert!(is_in_sight(&t, 1) && !is_in_sight(&t, 40));
    // Held at its end, the strip goes on by itself.
    let (from, room) = (t.middle(Spot::Tab(TabId(2))), t.look(|c| c.scene.strip.window));
    t.press(Button::Left, from);
    t.move_to((from.0 + 10.0, from.1));
    t.move_to((room.right() - 5.0, from.1));
    t.wait(300, |_| {});
    assert!(t.look(|c| c.scene.scroll) > 50.0);
    t.act(Core::lost_pointer);
    t.check_picture("scrolled");
}

/// Anything in any order.
fn try_everything(layout: &str, folded: bool, scale: f64) {
    let mut t = Test::new(4, |s| {
        s.tab_layout = layout.to_string();
        s.sidebar_collapsed = folded;
        s.show_home = true;
    });
    t.groups = vec![group(1, "Work"), group(2, "")];
    t.bar.place(((1000.0 * scale) as u32, (600.0 * scale) as u32), scale, false, false);
    let mut seed: u32 = std::env::var("BAR_SEED").map_or(7, |s| s.parse().unwrap());
    let mut random = move |below: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % below.max(1)
    };
    // Tabs that change places have to pass each other.
    let mut passed = Instant::now();
    let check = |t: &Test, passed: Instant, when: &str| {
        if passed.elapsed() > Duration::from_secs(1) {
            t.check_strip(when);
        }
    };
    for round in 0..90 {
        if passed.elapsed() < Duration::from_secs(1) && t.look(|c| c.moves.is_gliding(Instant::now())) {
            passed = Instant::now();
        }
        let when = format!("{layout} {folded} {scale} round {round}");
        let spots: Vec<Spot> = t.look(|c| c.stops());
        let spot = spots[random(spots.len())];
        let some = t.tabs[random(t.tabs.len())].id;
        match random(16) {
            0 | 1 => t.move_to(t.look(|c| c.scene.place_of(spot)).map_or((0.0, 300.0), |p| p.middle())),
            2 | 3 if !matches!(spot, Spot::Minimize | Spot::Maximize | Spot::Close) => {
                if let Some(place) = t.look(|c| c.scene.place_of(spot)) {
                    t.click(Button::Left, place.middle());
                }
            }
            4 => t.click(Button::Middle, t.look(|c| c.scene.place_of(Spot::Tab(some))).map_or((0.0, 300.0), |p| p.middle())),
            5 | 6 => {
                passed = Instant::now();
                if let Some(place) = t.look(|c| c.scene.place_of(Spot::Tab(some))) {
                    let (from, goal) = (place.middle(), (random(900) as f32, if layout == "top" { 20.0 } else { random(500) as f32 }));
                    t.press(Button::Left, from);
                    for step in 1..=6 {
                        let part = |a: f32, b: f32| a + (b - a) * step as f32 / 6.0;
                        t.move_to((part(from.0, goal.0), part(from.1, goal.1)));
                        t.wait(6, |_| {});
                    }
                    t.release(Button::Left, goal);
                }
            }
            7 | 8 => {
                let made = tab(t.next, "https://new.example/");
                t.next += 1;
                t.active = made.id;
                t.tabs.push(made);
                t.send();
            }
            9 => {
                passed = Instant::now();
                let first = t.tabs.iter().position(|t| t.group.is_none() && !t.is_pinned);
                if let Some(at) = first {
                    let mut taken = t.tabs.remove(at);
                    taken.group = Some(GroupId(1 + random(2) as u64));
                    let after = t.tabs.iter().rposition(|t| t.group == taken.group).map_or(t.tabs.len(), |at| at + 1);
                    t.tabs.insert(after, taken);
                    t.send();
                }
            }
            10 => {
                let (title, url) = (format!("Another title {round}"), format!("https://other{round}.example/"));
                let tab = t.tabs.iter_mut().find(|t| t.id == some).unwrap();
                (tab.title, tab.url, tab.is_audible) = (title, url, round % 3 == 0);
                let tab = tab.clone();
                t.bar.take(&UiEvent::TabUpdated { tab, is_current_bookmarked: None });
            }
            11 => t.act(|c| c.wheel(if round % 2 == 0 { -2.0 } else { 3.0 })),
            12 => t.act(|c| c.walk(round % 2 == 0)),
            13 => t.act(Core::pointer_left),
            14 => {
                passed = Instant::now();
                let at = t.tabs.iter().position(|t| t.id == some).unwrap();
                let mut tab = t.tabs.remove(at);
                tab.is_pinned = !tab.is_pinned;
                tab.group = None;
                let pinned = t.tabs.iter().filter(|t| t.is_pinned).count();
                t.tabs.insert(pinned, tab);
                t.send();
            }
            _ => t.act(|c| c.activate(Spot::Group(GroupId(1)), KEYS)),
        }
        if t.obey() {
            t.send();
        }
        t.wait(random(60) as u64, |t| check(t, passed, &when));
        if round % 6 == 5 {
            t.check_picture(&when);
        }
    }
}

#[test]
fn nothing_is_left_behind_with_tabs_above() {
    try_everything("top", false, 1.0);
}

#[test]
fn nothing_is_left_behind_with_large_tabs_above() {
    try_everything("top", false, 1.5);
}

#[test]
fn nothing_is_left_behind_with_tabs_beside() {
    try_everything("vertical", false, 1.25);
}

#[test]
fn nothing_is_left_behind_with_only_icons_beside() {
    try_everything("vertical", true, 1.0);
}

#[test]
fn a_button_is_dark_again_once_its_menu_is_closed() {
    for motion in ["on", "off"] {
        let t = Test::new(2, |s| s.motion = motion.to_string());
        let open = |names: &[&str]| t.bar.set_open(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        t.click(Button::Left, t.middle(Spot::Menu));
        t.act(Core::pointer_left);
        open(&["menu"]);
        t.wait(200, |_| {});
        t.click(Button::Left, t.middle(Spot::Menu));
        t.act(Core::pointer_left);
        open(&[]);
        t.wait(200, |_| {});
        t.click(Button::Left, t.middle(Spot::Shields));
        t.act(Core::pointer_left);
        open(&["shields"]);
        t.rest();
        let (warm, on) = t.look(|c| (c.moves.warmth(Spot::Menu, Instant::now()), c.state.is_on(Spot::Menu)));
        assert_eq!((warm, on, t.look(|c| c.touch.pressed)), (0.0, false, None), "motion {motion}");
        t.check_picture(motion);
    }
}

#[test]
fn old_news_do_not_undo_a_choice() {
    let mut t = Test::new(3, |_| {});
    t.click(Button::Left, t.middle(Spot::Tab(TabId(2))));
    t.act(|c| c.open_address(true));
    t.act(|c| c.typed("exa".to_string()));
    // The browser has not heard of it yet, and tells of something else.
    t.send();
    let now = |t: &Test| t.look(|c| (c.state.active, c.field.typed.clone()));
    assert_eq!(now(&t), (Some(TabId(2)), Some("exa".to_string())));
    t.bar.choice_heard(TabId(2));
    t.active = TabId(2);
    t.send();
    assert_eq!(now(&t), (Some(TabId(2)), Some("exa".to_string())));
    // From now on it is right again, whatever it says.
    t.active = TabId(3);
    t.send();
    assert_eq!(now(&t), (Some(TabId(3)), None));
}
