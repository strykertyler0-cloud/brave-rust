//! The bar of the browser: the tabs, the toolbar with the address, and the bookmarks. The
//! program draws it itself and it does not need the engine, so it is there with the window.
//!
//! It is told the same events as the page that draws menus and settings, and it sends the
//! same commands. [`core`] holds what is going on; this file is its windows.

mod clock;
mod core;
mod drag;
mod field;
mod float;
mod kit;
mod layout;
mod moves;
mod state;
mod view;

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::Once;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, EndPaint, ExcludeClipRect, InvalidateRect, ScreenToClient, SetWindowRgn,
    HDC, PAINTSTRUCT, RGN_DIFF,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_CONTROL,
    VK_DOWN, VK_ESCAPE, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, GetClientRect, GetParent, GetWindowLongPtrW, GetWindowRect, IsWindow, IsWindowVisible, LoadCursorW,
    PostMessageW, RegisterClassExW, SendMessageW, SetCursor, SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_DBLCLKS, 
    ES_AUTOHSCROLL, GWLP_USERDATA, HTCLIENT, HWND_TOP, IDC_ARROW, IDC_IBEAM, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE,
    MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOREDRAW, SWP_NOZORDER, SW_HIDE, SW_SHOWNA, WHEEL_DELTA, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_CAPTURECHANGED, WM_CHAR, WM_CUT, WM_ERASEBKGND, WM_GETOBJECT, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
    WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WM_PASTE, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SETFOCUS, WM_SYSKEYDOWN, WM_TIMER, WM_UNDO, WM_CLEAR, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
};
use windows_core::{w, Result, PCWSTR};

use crate::draw::access::{self, Access, Wish};
use crate::draw::paint::Painter;
use crate::shortcuts::BrowserShortcut;
use crate::types::{AppSettings, IpcCommand, OverlayRect, TabId, UiEvent};
use crate::webview::{self, Appearance};

use self::core::{After, Button, Core, Keys, Timer};

pub use self::kit::Loader;

const CLASS: PCWSTR = w!("BraveRustBar");
const FLOAT_CLASS: PCWSTR = w!("BraveRustFloat");
/// The next picture of something that moves is due.
const WM_PICTURE: u32 = WM_APP + 1;
/// A helper wants something, with the number of it.
const WM_PRESS: u32 = WM_APP + 2;
const WM_REACH: u32 = WM_APP + 3;
const WM_WRITE: u32 = WM_APP + 4;
const EM_SETLIMITTEXT: u32 = 0xc5;

/// What the browser has to do for the bar.
#[derive(Debug, Clone, PartialEq)]
pub enum Say {
    Do(IpcCommand),
    /// Tell the page that draws the menus, and give it the keyboard if that is `true`.
    Ui(UiEvent, bool),
    Shortcut(BrowserShortcut),
}

/// The bar of one window.
pub struct Bar(Rc<Inner>);

struct Inner {
    core: RefCell<Core>,
    root: HWND,
    windows: [HWND; 2],
    edit: HWND,
    access: [Access; 2],
    say: Box<dyn Fn(Say)>,
    /// What the places of the windows were made for.
    placed: Cell<Option<Placing>>,
    is_cut: Cell<[bool; 2]>,
    /// Where the field for typing was put, in pixels.
    field_at: Cell<(i32, i32, i32, i32)>,
    /// Windows will tell when the pointer leaves.
    is_watched: Cell<bool>,
    /// The third press on the same spot selects everything.
    presses: Cell<(u32, i32, std::time::Instant)>,
}

/// The size, the scale, and whether it is out of sight.
type Placing = (layout::Frame, f32, bool);

fn module() -> Option<HINSTANCE> {
    unsafe { GetModuleHandleW(None) }.ok().map(Into::into)
}

fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        for (name, proc) in [(CLASS, on_message as _), (FLOAT_CLASS, on_float_message as _)] {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(proc),
                hInstance: module().unwrap_or_default(),
                lpszClassName: name,
                ..Default::default()
            };
            unsafe { RegisterClassExW(&class) };
        }
    });
}

/// What is painted on a window next does not touch its bar.
pub fn leave_out(root: HWND, dc: HDC) {
    let next = |after| unsafe { FindWindowExW(Some(root), after, CLASS, PCWSTR::null()) }.ok();
    for window in std::iter::successors(next(None), |w| next(Some(*w))) {
        let (mut place, mut corner) = (RECT::default(), POINT::default());
        unsafe {
            if IsWindowVisible(window).as_bool() && GetWindowRect(window, &mut place).is_ok() {
                let _ = ClientToScreen(root, &mut corner);
                let (x, y) = (corner.x, corner.y);
                ExcludeClipRect(dc, place.left - x, place.top - y, place.right - x, place.bottom - y);
            }
        }
    }
}

impl Bar {
    pub fn new(
        root: HWND,
        appearance: Appearance,
        settings: &AppSettings,
        is_private: bool,
        load: Loader,
        say: impl Fn(Say) + 'static,
    ) -> Result<Self> {
        register();
        let child = |class, style: WINDOW_STYLE, parent| unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0), class, PCWSTR::null(), WS_CHILD | WS_CLIPSIBLINGS | style, 0, 0, 0, 0, Some(parent), None, module(), None,
            )
        };
        let windows = [child(CLASS, WS_CLIPCHILDREN, root)?, child(CLASS, WS_CLIPCHILDREN, root)?];
        let edit = child(w!("EDIT"), WINDOW_STYLE(ES_AUTOHSCROLL as u32), windows[0])?;
        unsafe { SendMessageW(edit, EM_SETLIMITTEXT, Some(WPARAM(0)), None) };
        let access = windows.map(|window| {
            let to = window.0 as isize;
            Access::new(window, move |wish| {
                let to = Some(HWND(to as *mut c_void));
                let _ = match wish {
                    Wish::Press(id) => unsafe { PostMessageW(to, WM_PRESS, WPARAM(id as usize), LPARAM(0)) },
                    Wish::Focus(id) => unsafe { PostMessageW(to, WM_REACH, WPARAM(id as usize), LPARAM(0)) },
                    Wish::Write(id, text) => {
                        let text = Box::into_raw(Box::new(text));
                        let sent = unsafe { PostMessageW(to, WM_WRITE, WPARAM(id as usize), LPARAM(text as isize)) };
                        if sent.is_err() {
                            drop(unsafe { Box::from_raw(text) });
                        }
                        sent
                    }
                };
            })
        });
        let about = (appearance, settings.clone(), is_private);
        let painter = Painter::new()?;
        let inner = Rc::new_cyclic(|own: &std::rc::Weak<Inner>| {
            let core = Core::new(root, windows, edit, own.as_ptr().cast(), about, (painter, load));
            Inner {
                core: RefCell::new(core),
                root,
                windows,
                edit,
                access,
                say: Box::new(say),
                placed: Cell::default(),
                is_cut: Cell::default(),
                field_at: Cell::default(),
                is_watched: Cell::new(false),
                presses: Cell::new((0, 0, std::time::Instant::now())),
            }
        });
        let data = Rc::as_ptr(&inner);
        for window in windows {
            unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, data as isize) };
        }
        unsafe {
            let _ = SetWindowSubclass(edit, Some(on_edit_message), 1, data as usize);
        }
        Ok(Self(inner))
    }

    /// Something happened in the browser.
    pub fn take(&self, event: &UiEvent) {
        self.take_all(std::slice::from_ref(event));
    }

    /// The same for several things. While a page loads a lot happens at once, so it is drawn
    /// as soon as there is nothing else to do.
    pub fn take_all(&self, events: &[UiEvent]) {
        self.0.work(false, |core| events.iter().for_each(|event| core.take(event)));
    }

    pub fn set_look(&self, appearance: Appearance) {
        self.0.act(|core| core.set_look(appearance));
    }

    /// The window has another size or state. `is_hidden` is while a page fills the screen.
    pub fn place(&self, (w, h): (u32, u32), scale: f64, is_maximized: bool, is_hidden: bool) {
        let scale = scale as f32;
        self.0.act(|core| core.resize((w as f32, h as f32), scale, is_maximized, is_hidden));
    }

    /// The browser turns to the tab that was chosen here.
    pub fn choice_heard(&self, id: TabId) {
        self.0.act(|core| core.choice_heard(id));
    }

    /// The names of the menus and such that are open.
    pub fn set_open(&self, open: &[String]) {
        self.0.act(|core| core.set_open(open));
    }

    /// Boxes of the page below that have to show through.
    pub fn set_overlays(&self, rects: &[OverlayRect]) {
        if self.0.act(|core| core.set_overlays(rects)) == Some(true) {
            self.0.cut();
        }
    }

    pub fn focus_address(&self) {
        self.0.act(|core| core.open_address(true));
    }

    /// The window came to the front. `true` if the bar has the keyboard.
    pub fn came_to_front(&self) -> bool {
        let is_typing = self.0.is_typing();
        if is_typing {
            unsafe {
                let _ = SetFocus(Some(self.0.edit));
            }
        }
        is_typing
    }

    pub fn is_typing(&self) -> bool {
        self.0.is_typing()
    }

    /// For a page that starts anew: where things are.
    pub fn layout_event(&self) -> Option<UiEvent> {
        self.0.core.try_borrow().ok()?.layout_event()
    }

    pub fn carry(&self, url: &str, title: &str, at: (f32, f32), phase: &str) {
        self.0.act(|core| core.carry(url, title, at, phase));
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        for window in self.0.windows {
            unsafe {
                if IsWindow(Some(window)).as_bool() {
                    SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                    let _ = DestroyWindow(window);
                }
            }
        }
    }
}

impl Inner {
    /// Do something with the bar and then all that came of it. Nothing happens if Windows
    /// calls while the bar is at work already, which it then knows itself.
    fn act<T>(&self, act: impl FnOnce(&mut Core) -> T) -> Option<T> {
        self.work(true, act)
    }

    fn work<T>(&self, draws_now: bool, act: impl FnOnce(&mut Core) -> T) -> Option<T> {
        let result = act(&mut *self.core.try_borrow_mut().ok()?);
        let placing = self.core.try_borrow().map(|core| (core.frame(), core.kit.scale.get(), core.is_hidden)).ok();
        if self.placed.replace(placing) != placing {
            self.place_windows();
            self.cut();
            if let Ok(mut core) = self.core.try_borrow_mut() {
                core.touch_all();
            }
        }
        let after = {
            let mut core = self.core.try_borrow_mut().ok()?;
            if draws_now {
                core.paint();
            } else if core.wants_paint() {
                let _ = unsafe { InvalidateRect(Some(self.windows[0]), None, false) };
            }
            if core.field.is_open {
                // Buttons beside it come and go.
                self.place_field(&core);
                self.draw_field(&mut core);
            }
            for (at, access) in self.access.iter().enumerate().filter(|(_, a)| a.is_asked()) {
                let scale = core.kit.scale.get();
                access.show(core.nodes(at == 1), scale);
            }
            std::mem::take(&mut core.after)
        };
        for step in after {
            self.follow(step);
        }
        Some(result)
    }

    fn follow(&self, step: After) {
        match step {
            After::Say(say) => (self.say)(say),
            After::Capture(true) => unsafe {
                SetCapture(self.windows[0]);
            },
            After::Capture(false) => {
                let _ = unsafe { ReleaseCapture() };
            }
            After::Bar => {
                if core::is_front(self.root) {
                    let _ = unsafe { SetFocus(Some(self.windows[0])) };
                }
            }
            // Windows may have called back since, so what counts is how it is now.
            After::Field { .. } if !self.is_typing() => self.hide_field(),
            After::Field { all } => {
                unsafe {
                    let _ = ShowWindow(self.edit, SW_SHOWNA);
                    if core::is_front(self.root) {
                        let _ = SetFocus(Some(self.edit));
                    }
                }
                self.act(|core| {
                    if all {
                        core.field.select_all();
                    }
                });
            }
            After::NoField if self.is_typing() => {}
            After::NoField => self.hide_field(),
        }
    }

    fn is_typing(&self) -> bool {
        self.core.try_borrow().is_ok_and(|core| core.field.is_open)
    }

    fn hide_field(&self) {
        let _ = unsafe { ShowWindow(self.edit, SW_HIDE) };
    }

    fn place_field(&self, core: &Core) {
        let place = core.field_place();
        if self.field_at.replace(place) != place {
            let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOCOPYBITS | SWP_NOREDRAW;
            let _ = unsafe { SetWindowPos(self.edit, None, place.0, place.1, place.2, place.3, flags) };
        }
    }

    fn draw_field(&self, core: &mut Core) {
        let (.., w, h) = core.field_place();
        let hint = core.state.hint();
        let Core { field, kit, look, .. } = core;
        field.draw(kit, look, &hint, (w, h));
    }

    fn place_windows(&self) {
        let Ok(core) = self.core.try_borrow() else {
            return;
        };
        let (frame, scale) = (core.frame(), core.kit.scale.get());
        let px = |v: f32| (v * scale).round() as i32;
        let (w, h, head) = (px(frame.w), px(frame.h), px(frame.head()));
        let places = [(0, 0, w, head), (0, head, px(frame.side()), h - head)];
        let (is_hidden, is_side) = (core.is_hidden, frame.is_side);
        drop(core);
        for (at, ((x, y, w, h), window)) in places.into_iter().zip(self.windows).enumerate() {
            let is_there = !is_hidden && (at == 0 || is_side);
            unsafe {
                if is_there {
                    let flags = SWP_NOACTIVATE | SWP_NOCOPYBITS | SWP_NOREDRAW;
                    let _ = SetWindowPos(window, Some(HWND_TOP), x, y, w, h, flags);
                }
                if is_there != IsWindowVisible(window).as_bool() {
                    let _ = ShowWindow(window, if is_there { SW_SHOWNA } else { SW_HIDE });
                }
            }
        }
    }

    /// Leave out the menus of the page below.
    fn cut(&self) {
        let Ok((holes, top)) = self.core.try_borrow().map(|core| {
            let top = (core.frame().head() * core.kit.scale.get()).round() as i32;
            (core.overlays().to_vec(), top)
        }) else {
            return;
        };
        for (at, window) in self.windows.into_iter().enumerate() {
            unsafe {
                let mut size = RECT::default();
                let _ = GetClientRect(window, &mut size);
                let moved = if at == 1 { top } else { 0 };
                let meets = |r: &&OverlayRect| r.x < size.right && r.y - moved < size.bottom && r.y - moved + r.h > 0;
                let holes: Vec<&OverlayRect> = holes.iter().filter(meets).collect();
                let mut is_cut = self.is_cut.get();
                let was_cut = std::mem::replace(&mut is_cut[at], !holes.is_empty());
                self.is_cut.set(is_cut);
                if holes.is_empty() {
                    if was_cut {
                        SetWindowRgn(window, None, true);
                    }
                    continue;
                }
                let region = CreateRectRgn(0, 0, size.right, size.bottom);
                for r in holes {
                    let y = r.y - moved;
                    let cut = CreateRoundRectRgn(r.x, y, r.x + r.w + 1, y + r.h + 1, r.r * 2, r.r * 2);
                    CombineRgn(Some(region), Some(region), Some(cut), RGN_DIFF);
                    let _ = DeleteObject(cut.into());
                }
                // The window owns the region once this succeeds.
                if SetWindowRgn(window, Some(region), true) == 0 {
                    let _ = DeleteObject(region.into());
                }
            }
        }
    }

    /// Have Windows tell when the pointer leaves, once.
    fn watch(&self, window: HWND) {
        if !self.is_watched.replace(true) {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: window,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut track) };
        }
    }

    /// From pixels of one of the windows to the units of the bar.
    fn place_of(&self, window: HWND, lparam: LPARAM) -> (f32, f32) {
        let (x, y) = (i32::from(lparam.0 as i16), i32::from((lparam.0 >> 16) as i16));
        self.core.try_borrow().map_or((0.0, 0.0), |core| {
            let scale = core.kit.scale.get();
            let head = if window == self.windows[1] { (core.frame().head() * scale).round() as i32 } else { 0 };
            (x as f32 / scale, (y + head) as f32 / scale)
        })
    }
}

fn is_held(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

/// With the keys that the message itself tells of.
fn keys_of(wparam: WPARAM) -> Keys {
    Keys { ctrl: wparam.0 & 8 != 0 || is_held(VK_CONTROL), shift: wparam.0 & 4 != 0, alt: is_held(VK_MENU) }
}

unsafe fn inner_of(hwnd: HWND) -> Option<Rc<Inner>> {
    let inner = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Inner;
    if inner.is_null() {
        return None;
    }
    // It has to live on while this message is dealt with.
    Rc::increment_strong_count(inner);
    Some(Rc::from_raw(inner))
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(inner) = inner_of(hwnd) else {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    };
    let index = usize::from(hwnd == inner.windows[1]);
    let at = || inner.place_of(hwnd, lparam);
    let pressed = |button, is_double| {
        let (at, keys) = (at(), keys_of(wparam));
        inner.act(|core| core.pressed(button, at, is_double, keys));
    };
    match message {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            inner.act(|_| {});
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            if let Ok(core) = inner.core.try_borrow() {
                if let Some(canvas) = core.canvas(index) {
                    canvas.show(dc, paint.rcPaint);
                }
            }
            let _ = EndPaint(hwnd, &paint);
            return LRESULT(0);
        }
        WM_PICTURE => {
            inner.act(Core::step);
        }
        WM_TIMER => {
            if let Some(timer) = Timer::ALL.into_iter().find(|t| *t as usize == wparam.0) {
                inner.act(|core| core.on_timer(timer));
            }
        }
        WM_MOUSEMOVE => {
            inner.watch(hwnd);
            let at = at();
            inner.act(|core| core.pointer_moved(at));
        }
        WM_MOUSELEAVE => {
            inner.is_watched.set(false);
            inner.act(Core::pointer_left);
        }
        WM_LBUTTONDOWN => pressed(Button::Left, false),
        WM_LBUTTONDBLCLK => pressed(Button::Left, true),
        WM_MBUTTONDOWN => pressed(Button::Middle, false),
        WM_RBUTTONDOWN => pressed(Button::Right, false),
        WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
            let button = match message {
                WM_LBUTTONUP => Button::Left,
                WM_MBUTTONUP => Button::Middle,
                _ => Button::Right,
            };
            let at = at();
            inner.act(|core| core.released(button, at));
            // It may have left while the button was held, when that did not count.
            inner.watch(hwnd);
        }
        WM_CAPTURECHANGED => {
            inner.act(Core::lost_pointer);
        }
        WM_MOUSEWHEEL => {
            let notches = f32::from((wparam.0 >> 16) as i16) / WHEEL_DELTA as f32;
            let mut place = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
            let _ = ScreenToClient(hwnd, &mut place);
            inner.act(|core| core.wheel(notches));
        }
        WM_SETCURSOR if (lparam.0 & 0xffff) as u32 == HTCLIENT => {
            let mut place = POINT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut place);
            let _ = ScreenToClient(hwnd, &mut place);
            let at = inner.place_of(hwnd, LPARAM(((place.y as isize) << 16) | (place.x as isize & 0xffff)));
            let cursor = inner.core.try_borrow().map_or(IDC_ARROW, |core| match core.edge_at(at) {
                Some("n" | "s") => IDC_SIZENS,
                Some("w" | "e") => IDC_SIZEWE,
                Some("nw" | "se") => IDC_SIZENWSE,
                Some(_) => IDC_SIZENESW,
                None if core.is_over_text(at) => IDC_IBEAM,
                None => IDC_ARROW,
            });
            if let Ok(cursor) = LoadCursorW(None, cursor) {
                SetCursor(Some(cursor));
            }
            return LRESULT(1);
        }
        WM_GETOBJECT => {
            if let Ok(mut core) = inner.core.try_borrow_mut() {
                let scale = core.kit.scale.get();
                inner.access[index].show(core.nodes(index == 1), scale);
            }
            let is_first = !inner.access[index].is_asked();
            if let Some(answer) = inner.access[index].answer(wparam, lparam) {
                if is_first && index == 0 {
                    access::name_field(inner.edit, "Search or enter an address");
                }
                return answer;
            }
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        WM_PRESS => {
            inner.act(|core| {
                if let Some(spot) = core.spot_of(wparam.0 as i32) {
                    core.activate(spot, Keys::default());
                }
            });
        }
        WM_REACH => {
            inner.act(|core| match core.spot_of(wparam.0 as i32) {
                Some(layout::Spot::Address) => core.open_address(true),
                Some(spot) => {
                    core.focus_spot(Some(spot));
                    core.after.push(After::Bar);
                }
                None => {}
            });
        }
        WM_WRITE => {
            let text = *Box::from_raw(lparam.0 as *mut String);
            inner.act(|core| {
                if core.spot_of(wparam.0 as i32) == Some(layout::Spot::Address) {
                    core.open_address(true);
                    core.field.set(&text);
                    core.typed(text);
                }
            });
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let key = VIRTUAL_KEY(wparam.0 as u16);
            let keys = Keys { ctrl: is_held(VK_CONTROL), shift: is_held(VK_SHIFT), alt: is_held(VK_MENU) };
            if let Some(shortcut) = webview::match_shortcut(wparam.0 as u32, keys.ctrl, keys.shift, keys.alt) {
                (inner.say)(Say::Shortcut(shortcut));
                return LRESULT(0);
            }
            inner.act(|core| match key {
                VK_TAB => core.walk(!keys.shift),
                VK_RIGHT | VK_DOWN => core.walk(true),
                VK_LEFT | VK_UP => core.walk(false),
                VK_RETURN | VK_SPACE => {
                    if let Some(spot) = core.touch.focus {
                        core.activate(spot, keys);
                    }
                }
                VK_ESCAPE => {
                    core.focus_spot(None);
                    core.tell(IpcCommand::FocusPage);
                }
                _ => {}
            });
            if message == WM_SYSKEYDOWN {
                return DefWindowProcW(hwnd, message, wparam, lparam);
            }
        }
        WM_KILLFOCUS => {
            inner.act(|core| core.focus_spot(None));
        }
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }
    LRESULT(0)
}

unsafe extern "system" fn on_float_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(inner) = inner_of(hwnd) else {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    };
    let scale = inner.core.try_borrow().map_or(1.0, |core| core.kit.scale.get());
    let at = (f32::from(lparam.0 as i16) / scale, f32::from((lparam.0 >> 16) as i16) / scale);
    match message {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            inner.act(|core| core.list_hovered(Some(at)));
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            inner.act(|core| core.list_pressed(at, keys_of(wparam), message == WM_MBUTTONUP));
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }
    LRESULT(0)
}

unsafe extern "system" fn on_edit_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, id: usize, data: usize) -> LRESULT {
    /// Keys that have done their work when the letter for them comes.
    const DONE: [usize; 7] = [0x01, 0x08 + 0x77, 0x09, 0x0a, 0x0d, 0x1b, 0x0b];
    if message == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(on_edit_message), id);
        return DefSubclassProc(hwnd, message, wparam, lparam);
    }
    // The window above it is gone first, and with it what both belong to.
    let Some(inner) = GetParent(hwnd).ok().and_then(|parent| inner_of(parent)).filter(|i| Rc::as_ptr(i) as usize == data) else {
        return DefSubclassProc(hwnd, message, wparam, lparam);
    };
    // What the user did, seen once Windows is through with it.
    let look = || {
        inner.act(|core| {
            if let Some(text) = core.field.look() {
                core.typed(text);
            }
        });
    };
    let x = || f32::from(lparam.0 as i16) / inner.core.try_borrow().map_or(1.0, |core| core.kit.scale.get());
    match message {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            BeginPaint(hwnd, &mut paint);
            let _ = EndPaint(hwnd, &paint);
            if let Ok(mut core) = inner.core.try_borrow_mut() {
                inner.draw_field(&mut core);
            }
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let key = VIRTUAL_KEY(wparam.0 as u16);
            let keys = Keys { ctrl: is_held(VK_CONTROL), shift: is_held(VK_SHIFT), alt: is_held(VK_MENU) };
            if let Some(shortcut) = webview::match_shortcut(wparam.0 as u32, keys.ctrl, keys.shift, keys.alt) {
                (inner.say)(Say::Shortcut(shortcut));
                return LRESULT(0);
            }
            const A: VIRTUAL_KEY = VIRTUAL_KEY(0x41);
            const BACK: VIRTUAL_KEY = VIRTUAL_KEY(0x08);
            match key {
                VK_RETURN => drop(inner.act(|core| core.enter(keys))),
                VK_ESCAPE => drop(inner.act(Core::escape)),
                VK_TAB => drop(inner.act(|core| core.walk(!keys.shift))),
                VK_UP | VK_DOWN => {
                    inner.act(|core| if core.has_list() { core.walk_list(if key == VK_DOWN { 1 } else { -1 }) });
                }
                A if keys.ctrl && !keys.alt => drop(inner.act(|core| core.field.select_all())),
                BACK if keys.ctrl => {
                    inner.act(|core| core.field.delete_word());
                    look();
                }
                _ => {
                    let result = field::unseen(hwnd, message, wparam, lparam);
                    look();
                    return result;
                }
            }
            LRESULT(0)
        }
        WM_CHAR if DONE.contains(&wparam.0) => LRESULT(0),
        WM_PASTE => {
            if let Ok(core) = inner.core.try_borrow() {
                core.field.paste();
            }
            look();
            LRESULT(0)
        }
        WM_CHAR if wparam.0 == 0x16 => {
            SendMessageW(hwnd, WM_PASTE, None, None);
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            if core::is_front(inner.root) {
                let _ = SetFocus(Some(hwnd));
            }
            let (count, before, since) = inner.presses.get();
            let here = i32::from(lparam.0 as i16);
            let is_next = since.elapsed().as_millis() < 500 && (here - before).abs() < 5;
            let count = if is_next { count % 3 + 1 } else { 1 };
            inner.presses.set((count, here, std::time::Instant::now()));
            let x = x();
            inner.act(|core| {
                core.hide_floats();
                let core = &mut *core;
                core.field.mouse_down(&core.kit, x, count, wparam.0 & 4 != 0);
            });
            SetCapture(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if wparam.0 & 1 != 0 {
                let x = x();
                inner.act(|core| {
                    let core = &mut *core;
                    core.field.mouse_dragged(&core.kit, x);
                });
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            LRESULT(0)
        }
        WM_SETFOCUS => {
            let result = field::unseen(hwnd, message, wparam, lparam);
            if let Ok(core) = inner.core.try_borrow() {
                core.field.make_caret(core.kit.scale.get());
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            result
        }
        WM_KILLFOCUS => {
            let result = field::unseen(hwnd, message, wparam, lparam);
            // Another window in front: what was typed is still there afterwards.
            if core::is_front(inner.root) {
                inner.act(|core| {
                    // A menu from here only borrows the keyboard.
                    if !core.is_choosing {
                        core.leave_address(false);
                    }
                });
            } else {
                inner.act(Core::hide_floats);
            }
            result
        }
        WM_IME_STARTCOMPOSITION => {
            if let Ok(core) = inner.core.try_borrow() {
                core.field.place_composing(&core.kit);
            }
            DefSubclassProc(hwnd, message, wparam, lparam)
        }
        WM_CHAR | WM_CUT | WM_CLEAR | WM_UNDO | WM_IME_COMPOSITION | WM_IME_ENDCOMPOSITION | EM_UNDO | EM_SETSEL | EM_REPLACESEL | WM_SETTEXT => {
            let result = field::unseen(hwnd, message, wparam, lparam);
            look();
            result
        }
        _ => DefSubclassProc(hwnd, message, wparam, lparam),
    }
}

const EM_SETSEL: u32 = 0xb1;
const EM_REPLACESEL: u32 = 0xc2;
const EM_UNDO: u32 = 0xc7;
const WM_SETTEXT: u32 = 0x0c;
