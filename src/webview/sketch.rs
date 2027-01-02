//! What a new window shows at once. The engine needs a third of a second before the page
//! can draw itself; until then the window's own background is the picture of the last
//! start or, without one, has its shape. Where the mouse is pressed meanwhile is kept.

use std::ffi::c_void;

use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateRoundRectRgn, DeleteDC,
    DeleteObject, GradientFill, RedrawWindow, SelectClipRgn, SelectObject, SetDIBitsToDevice,
    BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GRADIENT_FILL_RECT_V, GRADIENT_RECT, HDC,
    RDW_ERASE, RDW_ERASENOW, RDW_INVALIDATE, SRCCOPY, TRIVERTEX,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    InSendMessage, PostMessageW, SC_KEYMENU, WM_ERASEBKGND, WM_LBUTTONUP, WM_NCDESTROY, WM_SYSCOMMAND,
};

use super::Appearance;
use crate::png::Picture;

/// `0xRRGGBB` colours from top to bottom, each with how far down it is reached.
pub type Paint = Vec<(f64, u32)>;

struct Shape {
    /// `[left, top, right, bottom]`
    area: [i32; 4],
    radius: i32,
    paint: Paint,
}

struct Sketch {
    picture: Option<Picture>,
    shapes: Vec<Shape>,
    /// Where the mouse was pressed last, in pixels of the window.
    press: Option<(i32, i32)>,
}

fn flat(color: u32) -> Paint {
    vec![(0.0, color)]
}

/// Give the window the frame and the page area as its
/// background, until [`end`]. `scene` is the picture of the new tab page if that comes
/// first. Sizes are logical.
pub fn begin(
    window: &Window,
    look: Appearance,
    (x, y, w, h): (f64, f64, f64, f64),
    scene: Option<Paint>,
    corner: f64,
) {
    let scale = window.scale_factor();
    let size = window.inner_size();
    let shape = |[left, top, right, bottom]: [f64; 4], radius: f64, paint: Paint| Shape {
        area: [left, top, right, bottom].map(|v| (v * scale).round() as i32),
        radius: (radius * scale).round() as i32,
        paint,
    };
    let (width, height) = (f64::from(size.width) / scale, f64::from(size.height) / scale);
    let shapes = vec![
        shape([0.0, 0.0, width, height], 0.0, flat(look.shades.frame)),
        shape([x, y, x + w, y + h], corner, scene.unwrap_or_else(|| flat(look.shades.surface))),
    ];
    attach(window, Sketch { picture: None, shapes, press: None });
}

/// The same with the picture of the last start.
pub fn begin_picture(window: &Window, picture: Picture) {
    let [width, height] = [picture.width as i32, picture.height as i32];
    let whole = Shape { area: [0, 0, width, height], radius: 0, paint: Vec::new() };
    attach(window, Sketch { picture: Some(picture), shapes: vec![whole], press: None });
}

fn attach(window: &Window, sketch: Sketch) {
    let hwnd = HWND(window.hwnd() as *mut c_void);
    unsafe {
        let sketch = Box::into_raw(Box::new(sketch));
        if !SetWindowSubclass(hwnd, Some(on_message), 1, sketch as usize).as_bool() {
            drop(Box::from_raw(sketch));
        }
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ERASENOW);
    }
}

/// The sketch of a window, while it has one. Only the thread of the windows gets here.
unsafe fn sketch_of(hwnd: HWND) -> Option<*mut Sketch> {
    let mut sketch = 0;
    GetWindowSubclass(hwnd, Some(on_message), 1, Some(&mut sketch))
        .as_bool()
        .then_some(sketch as *mut Sketch)
}

/// Where the mouse was pressed so far, once.
pub fn take_press(window: &Window) -> Option<(i32, i32)> {
    let sketch = unsafe { sketch_of(HWND(window.hwnd() as *mut c_void)) }?;
    unsafe { (*sketch).press.take() }
}

/// The UI has drawn itself: back to a plain background.
pub fn end(window: &Window) {
    forget(HWND(window.hwnd() as *mut c_void));
}

fn forget(hwnd: HWND) {
    unsafe {
        if let Some(sketch) = sketch_of(hwnd) {
            let _ = RemoveWindowSubclass(hwnd, Some(on_message), 1);
            drop(Box::from_raw(sketch));
        }
    }
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    sketch: usize,
) -> LRESULT {
    let sketch = sketch as *mut Sketch;
    match message {
        WM_ERASEBKGND => {
            let dc = HDC(wparam.0 as *mut c_void);
            crate::bar::leave_out(hwnd, dc);
            draw_at_once(dc, &*sketch);
            return LRESULT(1);
        }
        WM_LBUTTONUP => {
            let place = lparam.0 as u32;
            (*sketch).press = Some((i32::from(place as i16), i32::from((place >> 16) as i16)));
        }
        WM_NCDESTROY => forget(hwnd),
        _ => {}
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

/// Three things that Windows or the window itself would do wrong.
///
/// Its background would be painted over the bar, which then flickers.
///
/// The window menu opens with Alt and the space bar. Letting go of Alt would hand the keyboard to a menu bar, which this window does not have.
/// A field that a shortcut with Alt has just opened would lose it at once.
///
/// A page tells of the keys with a message it waits for. The menu must not open before that
/// is answered, or the engine and the menu wait for each other and the browser stands still.
pub fn tame_window(window: &Window) {
    let hwnd = HWND(window.hwnd() as *mut c_void);
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(on_any_message), 2, 0);
    }
}

unsafe extern "system" fn on_any_message(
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
    if message == WM_ERASEBKGND {
        crate::bar::leave_out(hwnd, HDC(wparam.0 as *mut c_void));
    }
    if message == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(on_any_message), 2);
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

/// Draw aside first, so that the screen never shows half of it.
fn draw_at_once(dc: HDC, sketch: &Sketch) {
    let Some([_, _, width, height]) = sketch.shapes.first().map(|s| s.area) else {
        return;
    };
    unsafe {
        let aside = CreateCompatibleDC(Some(dc));
        let canvas = CreateCompatibleBitmap(dc, width, height);
        let before = SelectObject(aside, canvas.into());
        if let Some(picture) = &sketch.picture {
            draw_picture(aside, picture);
        }
        draw(aside, &sketch.shapes);
        let _ = BitBlt(dc, 0, 0, width, height, Some(aside), 0, 0, SRCCOPY);
        SelectObject(aside, before);
        let _ = DeleteObject(canvas.into());
        let _ = DeleteDC(aside);
    }
}

unsafe fn draw_picture(dc: HDC, picture: &Picture) {
    let (width, height) = (picture.width, picture.height);
    let kind = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            // Negative: the first line is the topmost.
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 24,
            ..Default::default()
        },
        ..Default::default()
    };
    let pixels = picture.pixels.as_ptr().cast();
    SetDIBitsToDevice(dc, 0, 0, width, height, 0, 0, 0, height, pixels, &kind, DIB_RGB_COLORS);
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
