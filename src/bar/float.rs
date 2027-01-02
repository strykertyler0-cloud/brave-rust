//! Small windows above everything: names of buttons, views of tabs, what to open for what is
//! typed, and what a dragged thing would do. None of them ever takes the keyboard.

use std::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SetWindowLongPtrW, ShowWindow, UpdateLayeredWindow, GWLP_USERDATA, SW_HIDE,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows_core::{Result, PCWSTR};

use super::kit::Kit;
use crate::draw::paint::Canvas;

pub struct Float {
    window: HWND,
    canvas: Option<Canvas>,
    is_shown: bool,
}

impl Float {
    /// Above `owner`. One that `is_passed` lets the mouse through to what is below it.
    pub fn new(class: PCWSTR, owner: HWND, is_passed: bool, data: *const c_void) -> Result<Self> {
        let through = if is_passed { WS_EX_TRANSPARENT } else { Default::default() };
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | through,
                class, PCWSTR::null(), WS_POPUP, 0, 0, 0, 0, Some(owner), None, None, None,
            )?
        };
        unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, data as isize) };
        Ok(Self { window, canvas: None, is_shown: false })
    }

    pub fn is_shown(&self) -> bool {
        self.is_shown
    }

    /// Show what `draw` draws, with its upper left corner at a place of the screen.
    pub fn show(&mut self, kit: &Kit, (x, y): (i32, i32), (w, h): (f32, f32), draw: impl FnOnce()) -> Result<()> {
        let scale = kit.scale.get();
        let size = ((w * scale).ceil().max(1.0) as i32, (h * scale).ceil().max(1.0) as i32);
        if self.canvas.as_ref().is_none_or(|c| c.size() != size) {
            self.canvas = Some(Canvas::new(size)?);
        }
        let Some(canvas) = &self.canvas else {
            return Ok(());
        };
        kit.painter.draw_on(canvas, scale, |p| {
            p.clear();
            draw();
        })?;
        let (place, size, start) = (POINT { x, y }, SIZE { cx: size.0, cy: size.1 }, POINT::default());
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        unsafe {
            UpdateLayeredWindow(
                self.window, None, Some(&place), Some(&size), Some(canvas.dc()), Some(&start), COLORREF(0), Some(&blend), ULW_ALPHA,
            )?;
            if !std::mem::replace(&mut self.is_shown, true) {
                let _ = ShowWindow(self.window, SW_SHOWNOACTIVATE);
            }
        }
        Ok(())
    }

    pub fn hide(&mut self) {
        if std::mem::take(&mut self.is_shown) {
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            // A large picture that may not be needed again for long.
            self.canvas = None;
        }
    }
}

impl Drop for Float {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.window) };
    }
}
