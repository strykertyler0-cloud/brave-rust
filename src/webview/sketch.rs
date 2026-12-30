//! What a new window shows at once. The engine needs a third of a second before the UI
//! can draw itself; until then the window's own background has the shape of the browser.

use std::ffi::c_void;

use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateRoundRectRgn, DeleteDC,
    DeleteObject, GradientFill, RedrawWindow, SelectClipRgn, SelectObject, GRADIENT_FILL_RECT_V,
    GRADIENT_RECT, HDC, RDW_ERASE, RDW_ERASENOW, RDW_INVALIDATE, SRCCOPY, TRIVERTEX,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    InSendMessage, PostMessageW, SC_KEYMENU, WM_ERASEBKGND, WM_NCDESTROY, WM_SYSCOMMAND,
};

use super::{Appearance, TINT_BAR, TINT_FRAME, TINT_SURFACE};

/// `0xRRGGBB` colours from top to bottom, each with how far down it is reached.
type Paint = Vec<(f64, u32)>;

struct Shape {
    /// `[left, top, right, bottom]`
    area: [i32; 4],
    radius: i32,
    paint: Paint,
}

/// The background pictures of the new tab page in `chrome.css`: sky, then hills.
const SCENES: [(&str, [(f64, u32); 6]); 8] = [
    ("dusk", [(0.0, 0x1c1f46), (0.45, 0x6d3f78), (0.68, 0xf08a5d), (0.72, 0x5b3a6e), (0.85, 0x281d42), (1.0, 0x150f28)]),
    ("tide", [(0.0, 0x0b2239), (0.45, 0x1f5b7a), (0.68, 0x8fd0cf), (0.72, 0x2f6f86), (0.85, 0x12384a), (1.0, 0x08202c)]),
    ("moss", [(0.0, 0x17302b), (0.45, 0x4c7a56), (0.68, 0xd8d98a), (0.72, 0x527a55), (0.85, 0x1f4030), (1.0, 0x0f241c)]),
    ("clay", [(0.0, 0x3a1a2c), (0.45, 0xa5452f), (0.68, 0xffb866), (0.72, 0x8f3f35), (0.85, 0x431a22), (1.0, 0x240d14)]),
    ("polar", [(0.0, 0x060d1f), (0.45, 0x0c2a3c), (0.68, 0x1c6b5f), (0.72, 0x0f3a3c), (0.85, 0x092327), (1.0, 0x04100f)]),
    ("dunes", [(0.0, 0x2b2350), (0.45, 0x9a4b62), (0.64, 0xf2b27a), (0.68, 0xd98f62), (0.84, 0x8a4440), (1.0, 0x3a1a2a)]),
    ("harbor", [(0.0, 0x0a1030), (0.45, 0x243a78), (0.60, 0x5a57a0), (0.66, 0x2a3266), (0.80, 0x4a4a8c), (1.0, 0x090d22)]),
    ("mist", [(0.0, 0x2c3f5c), (0.45, 0x5f7d9c), (0.60, 0xa8bcc6), (0.70, 0x7f97ab), (0.85, 0x405569), (1.0, 0x1f2d3b)]),
];

/// `--bar`, `--frame` and `--surface` in `chrome.css`.
fn colors(look: Appearance) -> [Paint; 3] {
    let plain = match look {
        Appearance { is_private: true, .. } => [0x281c39, 0x1a1226, 0x1f1630],
        Appearance { dark: true, .. } => [0x20202b, 0x15151d, 0x1a1a23],
        Appearance { dark: false, .. } => [0xeceef5, 0xdcdee9, 0xf7f8fc],
    };
    let shares = [TINT_BAR, TINT_FRAME, TINT_SURFACE];
    std::array::from_fn(|i| vec![(0.0, look.tinted(plain[i], shares[i]))])
}

/// Give the window the frame, the tab strip, the address bar and the page area as its
/// background, until [`end`]. `scene` is the picture of the new tab page if that comes
/// first. Sizes are logical.
pub fn begin(
    window: &Window,
    look: Appearance,
    tabs_height: f64,
    (x, y, w, h): (f64, f64, f64, f64),
    scene: Option<&str>,
    corner: f64,
) {
    let scale = window.scale_factor();
    let size = window.inner_size();
    let [bar, strip, surface] = colors(look);
    let picture = SCENES.iter().find(|(name, _)| Some(*name) == scene);
    let shape = |[left, top, right, bottom]: [f64; 4], radius: f64, paint: Paint| Shape {
        area: [left, top, right, bottom].map(|v| (v * scale).round() as i32),
        radius: (radius * scale).round() as i32,
        paint,
    };
    let (width, height) = (f64::from(size.width) / scale, f64::from(size.height) / scale);
    let field = (width - 300.0).clamp(0.0, 780.0);
    let left = (width - field) / 2.0;
    let shapes = vec![
        shape([0.0, 0.0, width, height], 0.0, bar),
        shape([0.0, 0.0, width, tabs_height], 0.0, strip),
        shape([left, tabs_height + 5.0, left + field, tabs_height + 39.0], 10.0, surface.clone()),
        shape([x, y, x + w, y + h], corner, picture.map_or(surface, |(_, paint)| paint.to_vec())),
    ];
    attach(window, shapes);
}

/// The same for the installer: the brand beside a plain page, as in `setup.css`.
pub fn begin_setup(window: &Window, dark: bool, stage: f64) {
    let size = window.inner_size();
    let (width, height) = (size.width as i32, size.height as i32);
    let edge = (stage * window.scale_factor()).round() as i32;
    let paper = if dark { 0x17131f } else { 0xfbfaff };
    let brand = vec![(0.0, 0x2a0f3d), (0.55, 0x1a0a2a), (1.0, 0x12071f)];
    attach(window, vec![
        Shape { area: [0, 0, width, height], radius: 0, paint: vec![(0.0, paper)] },
        Shape { area: [0, 0, edge, height], radius: 0, paint: brand },
    ]);
}

fn attach(window: &Window, shapes: Vec<Shape>) {
    let hwnd = HWND(window.hwnd() as *mut c_void);
    unsafe {
        let shapes = Box::into_raw(Box::new(shapes));
        if !SetWindowSubclass(hwnd, Some(on_message), 1, shapes as usize).as_bool() {
            drop(Box::from_raw(shapes));
        }
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ERASENOW);
    }
}

/// The UI has drawn itself: back to a plain background.
pub fn end(window: &Window) {
    forget(HWND(window.hwnd() as *mut c_void));
}

fn forget(hwnd: HWND) {
    let mut shapes = 0;
    unsafe {
        if GetWindowSubclass(hwnd, Some(on_message), 1, Some(&mut shapes)).as_bool() {
            let _ = RemoveWindowSubclass(hwnd, Some(on_message), 1);
            drop(Box::from_raw(shapes as *mut Vec<Shape>));
        }
    }
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    shapes: usize,
) -> LRESULT {
    match message {
        WM_ERASEBKGND => {
            draw_at_once(HDC(wparam.0 as *mut c_void), &*(shapes as *const Vec<Shape>));
            return LRESULT(1);
        }
        WM_NCDESTROY => forget(hwnd),
        _ => {}
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

/// Two things about the window menu, which opens with Alt and the space bar.
///
/// Letting go of Alt would hand the keyboard to a menu bar, which this window does not have.
/// A field that a shortcut with Alt has just opened would lose it at once.
///
/// A page tells of the keys with a message it waits for. The menu must not open before that
/// is answered, or the engine and the menu wait for each other and the browser stands still.
pub fn tame_window_menu(window: &Window) {
    let hwnd = HWND(window.hwnd() as *mut c_void);
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(on_menu_key), 2, 0);
    }
}

unsafe extern "system" fn on_menu_key(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_SYSCOMMAND && (wparam.0 as u32 & 0xfff0) == SC_KEYMENU {
        // Alt alone comes without a letter.
        if lparam.0 == 0 {
            return LRESULT(0);
        }
        if InSendMessage().as_bool() {
            let _ = PostMessageW(Some(hwnd), message, wparam, lparam);
            return LRESULT(0);
        }
    }
    if message == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(on_menu_key), 2);
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

/// Draw aside first, so that the screen never shows half of it.
fn draw_at_once(dc: HDC, shapes: &[Shape]) {
    let Some([_, _, width, height]) = shapes.first().map(|s| s.area) else {
        return;
    };
    unsafe {
        let aside = CreateCompatibleDC(Some(dc));
        let picture = CreateCompatibleBitmap(dc, width, height);
        let before = SelectObject(aside, picture.into());
        draw(aside, shapes);
        let _ = BitBlt(dc, 0, 0, width, height, Some(aside), 0, 0, SRCCOPY);
        SelectObject(aside, before);
        let _ = DeleteObject(picture.into());
        let _ = DeleteDC(aside);
    }
}

fn draw(dc: HDC, shapes: &[Shape]) {
    for Shape { area: [left, top, right, bottom], radius, paint } in shapes {
        let vertex = |x: i32, at: f64, color: u32| TRIVERTEX {
            x,
            y: top + (f64::from(bottom - top) * at) as i32,
            Red: (color >> 8) as u16 & 0xff00,
            Green: color as u16 & 0xff00,
            Blue: (color << 8) as u16,
            Alpha: 0,
        };
        unsafe {
            let round = CreateRoundRectRgn(*left, *top, right + 1, bottom + 1, radius * 2, radius * 2);
            SelectClipRgn(dc, Some(round));
            for (i, (from, color)) in paint.iter().enumerate() {
                let (to, next) = paint.get(i + 1).copied().unwrap_or((1.0, *color));
                let corners = [vertex(*left, *from, *color), vertex(*right, to, next)];
                let mesh = GRADIENT_RECT { UpperLeft: 0, LowerRight: 1 };
                let mesh = (&mesh as *const GRADIENT_RECT).cast();
                let _ = GradientFill(dc, &corners, mesh, 1, GRADIENT_FILL_RECT_V);
            }
            SelectClipRgn(dc, None);
            let _ = DeleteObject(round.into());
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_scene_has_its_colors() {
        assert_eq!(super::SCENES.map(|(name, _)| name), crate::settings::SCENES);
    }
}
