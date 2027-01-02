//! Draws with what every Windows has: Direct2D for shapes and DirectWrite for text. The
//! picture is made in memory, so a window never shows half of it.
//!
//! Both libraries are looked up when they are needed, so that no start has to wait for them.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE, D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_FILL_MODE, D2D1_FILL_MODE_ALTERNATE,
    D2D1_FILL_MODE_WINDING, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Brush, ID2D1DCRenderTarget, ID2D1DeviceContext5, ID2D1Factory, ID2D1GeometrySink, ID2D1LinearGradientBrush,
    ID2D1PathGeometry, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT,
    D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_BITMAP_PROPERTIES, D2D1_BRUSH_PROPERTIES, D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE_ROUND,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_MITER, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SVG_ATTRIBUTE_STRING_TYPE_SVG, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteInlineObject, IDWriteTextLayout, IDWriteTextLayout1, DWRITE_FACTORY_TYPE,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_HIT_TEST_METRICS, DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, HDC, SRCCOPY,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows_core::{s, w, Interface, Result, BOOL, GUID, HRESULT, PCWSTR};
use windows_numerics::{Matrix3x2, Vector2};

use super::image::Pixels;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub rgb: u32,
    pub alpha: f32,
}

pub const fn solid(rgb: u32) -> Color {
    Color { rgb, alpha: 1.0 }
}

impl Color {
    pub fn faded(self, by: f32) -> Self {
        Self { alpha: self.alpha * by, ..self }
    }

    /// This one, with as much of `other` as `share` says.
    pub fn towards(self, other: Self, share: f32) -> Self {
        let mix = |shift: u32| {
            let part = |c: Self| ((c.rgb >> shift) & 0xff) as f32;
            ((part(self) + (part(other) - part(self)) * share).round() as u32) << shift
        };
        Self { rgb: mix(16) | mix(8) | mix(0), alpha: self.alpha + (other.alpha - self.alpha) * share }
    }
}

impl From<Color> for D2D1_COLOR_F {
    fn from(c: Color) -> Self {
        let part = |shift: u32| ((c.rgb >> shift) & 0xff) as f32 / 255.0;
        Self { r: part(16), g: part(8), b: part(0), a: c.alpha }
    }
}

/// A place in the window, in pixels of a display at 100 %.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn area(x: f32, y: f32, w: f32, h: f32) -> Area {
    Area { x, y, w, h }
}

impl Area {
    pub fn holds(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn middle(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn wider(&self, by: f32) -> Self {
        area(self.x - by, self.y - by, self.w + by * 2.0, self.h + by * 2.0)
    }
}

impl From<Area> for D2D_RECT_F {
    fn from(a: Area) -> Self {
        Self { left: a.x, top: a.y, right: a.right(), bottom: a.bottom() }
    }
}

/// How text is set. Sizes as in CSS: `leading` is the height of a line.
#[derive(Debug, Clone, Copy)]
pub struct Style {
    /// The cut for headings, where there is one.
    pub is_display: bool,
    pub size: f32,
    pub weight: i32,
    pub leading: f32,
    /// Between letters, as a share of the size.
    pub spacing: f32,
}

pub struct Text {
    layout: IDWriteTextLayout,
    pub w: f32,
    pub h: f32,
}

impl Text {
    /// Where a letter begins, counted in the units of UTF-16 as Windows does.
    pub fn x_of(&self, unit: u32) -> f32 {
        let (mut x, mut y, mut found) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        let _ = unsafe { self.layout.HitTestTextPosition(unit, false, &mut x, &mut y, &mut found) };
        x
    }

    /// The gap between two letters that is closest to `x`.
    pub fn unit_at(&self, x: f32) -> u32 {
        let (mut is_behind, mut is_inside) = (BOOL(0), BOOL(0));
        let mut found = DWRITE_HIT_TEST_METRICS::default();
        let _ = unsafe { self.layout.HitTestPoint(x, self.h / 2.0, &mut is_behind, &mut is_inside, &mut found) };
        found.textPosition + if is_behind.as_bool() { found.length } else { 0 }
    }
}

/// An outline made from the path of an SVG picture.
pub struct Shape(ID2D1PathGeometry);

type NewD2d = unsafe extern "system" fn(
    D2D1_FACTORY_TYPE,
    *const GUID,
    *const D2D1_FACTORY_OPTIONS,
    *mut *mut c_void,
) -> HRESULT;
type NewDWrite = unsafe extern "system" fn(DWRITE_FACTORY_TYPE, *const GUID, *mut *mut c_void) -> HRESULT;

pub struct Painter {
    shapes: ID2D1Factory,
    letters: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    round: ID2D1StrokeStyle,
    sharp: ID2D1StrokeStyle,
    /// The faces for headings and for the rest.
    faces: [PCWSTR; 2],
    canvas: Option<Canvas>,
    /// What ends a line that is too long.
    dots: RefCell<Vec<((u32, i32), IDWriteInlineObject)>>,
    alpha: Cell<f32>,
    place: Cell<Matrix3x2>,
}

/// The picture in memory.
pub struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    size: (i32, i32),
    pixels: *const u8,
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

impl Canvas {
    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    pub fn dc(&self) -> HDC {
        self.dc
    }

    /// Four bytes for each point, blue first. Nothing may draw on it meanwhile.
    pub fn data(&self) -> &[u8] {
        let _ = unsafe { GdiFlush() };
        // As large as it was made.
        unsafe { std::slice::from_raw_parts(self.pixels, (self.size.0 * self.size.1 * 4) as usize) }
    }

    /// Put the part of it in `area` on the screen.
    pub fn show(&self, on: HDC, area: RECT) {
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let _ = unsafe { BitBlt(on, area.left, area.top, w, h, Some(self.dc), area.left, area.top, SRCCOPY) };
    }

    pub fn new((width, height): (i32, i32)) -> Result<Self> {
        let kind = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: the first line is the topmost.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bitmap = CreateDIBSection(Some(dc), &kind, DIB_RGB_COLORS, &mut pixels, None, 0)
                .inspect_err(|_| {
                    let _ = DeleteDC(dc);
                })?;
            SelectObject(dc, bitmap.into());
            Ok(Self {
                dc,
                bitmap,
                size: (width, height),
                pixels: pixels.cast(),
            })
        }
    }
}

fn missing() -> windows_core::Error {
    windows::Win32::Foundation::E_NOTIMPL.into()
}

/// The part of Windows for text. There is one of it for the whole program.
fn letters() -> Result<IDWriteFactory> {
    let new: NewDWrite = super::system_call(w!("dwrite.dll"), s!("DWriteCreateFactory")).ok_or_else(missing)?;
    let mut made = std::ptr::null_mut();
    unsafe {
        new(DWRITE_FACTORY_TYPE_SHARED, &IDWriteFactory::IID, &mut made).ok()?;
        Ok(IDWriteFactory::from_raw(made))
    }
}

/// The faces for headings and for the rest. Windows 10 has the older one only.
fn faces(letters: &IDWriteFactory) -> Result<[PCWSTR; 2]> {
    let mut fonts = None;
    unsafe { letters.GetSystemFontCollection(&mut fonts, false)? };
    let has = |face: PCWSTR| {
        let (mut at, mut found) = (0, windows_core::BOOL(0));
        fonts.as_ref().is_some_and(|f| unsafe { f.FindFamilyName(face, &mut at, &mut found) }.is_ok() && found.as_bool())
    };
    let new = [w!("Segoe UI Variable Display"), w!("Segoe UI Variable Text")];
    Ok(if new.into_iter().all(has) { new } else { [w!("Segoe UI"); 2] })
}

fn shapes() -> Result<ID2D1Factory> {
    let new: NewD2d = super::system_call(w!("d2d1.dll"), s!("D2D1CreateFactory")).ok_or_else(missing)?;
    let mut made = std::ptr::null_mut();
    unsafe {
        new(D2D1_FACTORY_TYPE_SINGLE_THREADED, &ID2D1Factory::IID, std::ptr::null(), &mut made).ok()?;
        Ok(ID2D1Factory::from_raw(made))
    }
}

/// Have Windows go through its fonts and get ready to draw, which takes longer than all the
/// rest until the window is there. It does so once, so other threads can see to it meanwhile.
pub fn warm_up() {
    std::thread::spawn(|| letters().and_then(|letters| faces(&letters)).map(drop));
    std::thread::spawn(|| shapes().and_then(|shapes| target(&shapes, D2D1_ALPHA_MODE_IGNORE)).map(drop));
}

/// Nothing moved and nothing resized. `Matrix3x2` can say so itself, but it brings along
/// functions of Direct2D that the browser would then load at every start.
const PLAIN: Matrix3x2 = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };

const fn vector(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn target(shapes: &ID2D1Factory, alpha: D2D1_ALPHA_MODE) -> Result<ID2D1DCRenderTarget> {
    // Without the graphics card: its driver takes longer to load than all of this takes to
    // draw, and it can be what is broken on a PC.
    let properties = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: alpha },
        ..Default::default()
    };
    unsafe { shapes.CreateDCRenderTarget(&properties) }
}

impl Painter {
    pub fn new() -> Result<Self> {
        Self::make(D2D1_ALPHA_MODE_IGNORE)
    }

    /// For windows that one can see through in places.
    pub fn for_clear() -> Result<Self> {
        Self::make(D2D1_ALPHA_MODE_PREMULTIPLIED)
    }

    fn make(alpha: D2D1_ALPHA_MODE) -> Result<Self> {
        let shapes = shapes()?;
        unsafe {
            let letters = letters()?;

            let target = target(&shapes, alpha)?;
            if alpha == D2D1_ALPHA_MODE_PREMULTIPLIED {
                target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            }
            let stroke = |cap| {
                let properties = D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: cap,
                    endCap: cap,
                    dashCap: cap,
                    lineJoin: D2D1_LINE_JOIN_MITER,
                    miterLimit: 8.0,
                    ..Default::default()
                };
                shapes.CreateStrokeStyle(&properties, None)
            };
            let (round, sharp) = (stroke(D2D1_CAP_STYLE_ROUND)?, stroke(D2D1_CAP_STYLE_FLAT)?);

            let faces = faces(&letters)?;
            Ok(Self {
                shapes,
                letters,
                target,
                round,
                sharp,
                faces,
                canvas: None,
                dots: RefCell::default(),
                alpha: Cell::new(1.0),
                place: Cell::new(PLAIN),
            })
        }
    }

    /// Make a new picture of `size` pixels, where `scale` of them are one unit.
    pub fn picture(&mut self, size: (i32, i32), scale: f32, draw: impl FnOnce(&Self)) -> Result<()> {
        let canvas = match self.canvas.take().filter(|c| c.size == size) {
            Some(canvas) => canvas,
            None => Canvas::new(size)?,
        };
        let drawn = self.draw_on(&canvas, scale, draw);
        self.canvas = Some(canvas);
        drawn
    }

    /// Draw on a picture that is kept elsewhere. What was there stays until it is drawn over.
    pub fn draw_on(&self, canvas: &Canvas, scale: f32, draw: impl FnOnce(&Self)) -> Result<()> {
        let (right, bottom) = canvas.size;
        unsafe {
            self.target.BindDC(canvas.dc, &RECT { left: 0, top: 0, right, bottom })?;
            self.target.SetDpi(96.0 * scale, 96.0 * scale);
            self.target.BeginDraw();
            self.target.SetTransform(&PLAIN);
            draw(self);
            self.target.EndDraw(None, None)
        }
    }

    /// Put the picture on the screen.
    pub fn show(&self, on: HDC) {
        if let Some(Canvas { dc, size: (w, h), .. }) = &self.canvas {
            let _ = unsafe { BitBlt(on, 0, 0, *w, *h, Some(*dc), 0, 0, SRCCOPY) };
        }
    }

    /// The picture, four bytes for each point: blue, green, red and one that means nothing.
    #[cfg(test)]
    pub fn pixels(&self) -> &[u8] {
        let canvas = self.canvas.as_ref().unwrap();
        unsafe { std::slice::from_raw_parts(canvas.pixels, (canvas.size.0 * canvas.size.1 * 4) as usize) }
    }

    /// Draw something moved, resized around `center`, and see-through.
    pub fn within(&self, (dx, dy): (f32, f32), size: f32, center: (f32, f32), alpha: f32, draw: impl FnOnce()) {
        self.turned(0.0, (dx, dy), size, center, alpha, draw);
    }

    /// The same, turned clockwise around `center`. `turn` is a part of a whole turn.
    pub fn turned(
        &self,
        turn: f32,
        (dx, dy): (f32, f32),
        size: f32,
        (cx, cy): (f32, f32),
        alpha: f32,
        draw: impl FnOnce(),
    ) {
        let (p, before) = (self.place.get(), self.alpha.get());
        let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
        let (a, b) = (cos * size, sin * size);
        let (x, y) = (cx - cx * a + cy * b + dx, cy - cx * b - cy * a + dy);
        let own = Matrix3x2 {
            M11: a * p.M11 + b * p.M21,
            M12: a * p.M12 + b * p.M22,
            M21: a * p.M21 - b * p.M11,
            M22: a * p.M22 - b * p.M12,
            M31: x * p.M11 + y * p.M21 + p.M31,
            M32: x * p.M12 + y * p.M22 + p.M32,
        };
        self.set(own, before * alpha);
        draw();
        self.set(p, before);
    }

    fn set(&self, place: Matrix3x2, alpha: f32) {
        self.place.set(place);
        self.alpha.set(alpha);
        unsafe { self.target.SetTransform(&place) };
    }

    /// Draw something of which only the part in `area` shows.
    pub fn clipped(&self, area: Area, draw: impl FnOnce()) {
        unsafe {
            self.target.PushAxisAlignedClip(&area.into(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            draw();
            self.target.PopAxisAlignedClip();
        }
    }

    /// Take away what was there.
    pub fn clear(&self) {
        unsafe { self.target.Clear(Some(&D2D1_COLOR_F::default())) };
    }

    /// A drawing in SVG as a picture. Windows understands the plain ones.
    pub fn svg_pixels(&self, file: &[u8], size: u32) -> Result<Pixels> {
        let text = std::str::from_utf8(file).map_err(|_| missing())?;
        let root = text.split_once("<svg").and_then(|(_, rest)| rest.split_once('>')).ok_or_else(missing)?.0;
        let wide = root.split_once(" width=\"").and_then(|(_, rest)| {
            let digits = rest.split_once('"')?.0.trim_end_matches("px");
            digits.parse::<f32>().ok().filter(|w| *w > 0.0)
        });
        let canvas = Canvas::new((size as i32, size as i32))?;
        unsafe {
            let target = target(&self.shapes, D2D1_ALPHA_MODE_PREMULTIPLIED)?;
            target.BindDC(canvas.dc, &RECT { left: 0, top: 0, right: size as i32, bottom: size as i32 })?;
            target.SetDpi(96.0, 96.0);
            let drawer: ID2D1DeviceContext5 = target.cast()?;
            let stream = SHCreateMemStream(Some(file)).ok_or_else(missing)?;
            let side = size as f32;
            let scale = if root.contains("viewBox") { 1.0 } else { side / wide.ok_or_else(missing)? };
            let room = D2D_SIZE_F { width: side / scale, height: side / scale };
            let drawing = drawer.CreateSvgDocument(&stream, room)?;
            if scale == 1.0 {
                let all = drawing.GetRoot()?;
                for name in [w!("width"), w!("height")] {
                    all.SetAttributeValue3(name, D2D1_SVG_ATTRIBUTE_STRING_TYPE_SVG, w!("100%"))?;
                }
            }
            target.BeginDraw();
            target.Clear(Some(&D2D1_COLOR_F::default()));
            target.SetTransform(&Matrix3x2 { M11: scale, M22: scale, ..PLAIN });
            drawer.DrawSvgDocument(&drawing);
            target.EndDraw(None, None)?;
        }
        let data = canvas.data().to_vec();
        // Something it does not understand would leave an empty place.
        if data.iter().all(|b| *b == 0) {
            return Err(missing());
        }
        Ok(Pixels { width: size, height: size, data })
    }

    fn with(&self, color: Color, draw: impl FnOnce(&ID2D1Brush)) {
        let color = color.faded(self.alpha.get());
        if color.alpha > 0.002 {
            if let Ok(brush) = unsafe { self.target.CreateSolidColorBrush(&color.into(), None) } {
                draw(&brush.into());
            }
        }
    }

    pub fn fill(&self, area: Area, radius: f32, color: Color) {
        let shape = D2D1_ROUNDED_RECT { rect: area.into(), radiusX: radius, radiusY: radius };
        self.with(color, |brush| unsafe {
            if radius > 0.0 {
                self.target.FillRoundedRectangle(&shape, brush);
            } else {
                self.target.FillRectangle(&shape.rect, brush);
            }
        });
    }

    /// A line of `width` just inside `area`.
    pub fn outline(&self, area: Area, radius: f32, width: f32, color: Color) {
        let radius = (radius - width / 2.0).max(0.0);
        let shape = D2D1_ROUNDED_RECT { rect: area.wider(-width / 2.0).into(), radiusX: radius, radiusY: radius };
        self.with(color, |brush| unsafe {
            self.target.DrawRoundedRectangle(&shape, brush, width, None);
        });
    }

    fn across(&self, from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) -> Result<ID2D1LinearGradientBrush> {
        let ends = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: vector(from.0, from.1),
            endPoint: vector(to.0, to.1),
        };
        unsafe {
            let stops = self.target.CreateGradientStopCollection(&self.stops(stops), D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            self.target.CreateLinearGradientBrush(&ends, None, &stops)
        }
    }

    fn stops(&self, stops: &[(f32, Color)]) -> Vec<D2D1_GRADIENT_STOP> {
        let alpha = self.alpha.get();
        stops.iter().map(|(at, c)| D2D1_GRADIENT_STOP { position: *at, color: c.faded(alpha).into() }).collect()
    }

    /// Fill `area` with colours that go from one point to another.
    pub fn blend(&self, area: Area, from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) {
        if let Ok(brush) = self.across(from, to, stops) {
            unsafe { self.target.FillRectangle(&area.into(), &brush) };
        }
    }

    /// The same for a shape.
    pub fn blend_shape(&self, shape: &Shape, from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) {
        if let Ok(brush) = self.across(from, to, stops) {
            unsafe { self.target.FillGeometry(&shape.0, &brush, None) };
        }
    }

    /// A round light that is brightest in its middle.
    pub fn glow(&self, (x, y): (f32, f32), radius: f32, color: Color) {
        let place = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center: vector(x, y),
            gradientOriginOffset: vector(0.0, 0.0),
            radiusX: radius,
            radiusY: radius,
        };
        let stops = self.stops(&[(0.0, color), (1.0, color.faded(0.0))]);
        let round = D2D1_ELLIPSE { point: vector(x, y), radiusX: radius, radiusY: radius };
        unsafe {
            let brush = self
                .target
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .and_then(|stops| self.target.CreateRadialGradientBrush(&place, None, &stops));
            if let Ok(brush) = brush {
                self.target.FillEllipse(&round, &brush);
            }
        }
    }

    pub fn fill_shape(&self, shape: &Shape, color: Color) {
        self.with(color, |brush| unsafe { self.target.FillGeometry(&shape.0, brush, None) });
    }

    pub fn stroke_shape(&self, shape: &Shape, width: f32, color: Color) {
        self.with(color, |brush| unsafe { self.target.DrawGeometry(&shape.0, brush, width, &self.sharp) });
    }

    /// Part of a circle, clockwise. `from` and `share` are parts of a whole turn, and it
    /// starts at the top.
    pub fn arc(&self, center: (f32, f32), radius: f32, from: f32, share: f32, width: f32, color: Color) {
        if share <= 0.0 {
            return;
        }
        let at = |turn: f32| {
            let angle = turn * std::f32::consts::TAU;
            (center.0 + radius * angle.sin(), center.1 - radius * angle.cos())
        };
        // One arc cannot go all the way round, so it is made of two.
        let half = share.min(1.0) / 2.0;
        let line = self.outline_of(D2D1_FILL_MODE_WINDING, |sink| unsafe {
            let start = at(from);
            sink.BeginFigure(vector(start.0, start.1), D2D1_FIGURE_BEGIN_FILLED);
            for end in [at(from + half), at(from + half * 2.0)] {
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: vector(end.0, end.1),
                    size: D2D_SIZE_F { width: radius, height: radius },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        });
        if let Ok(line) = line {
            self.with(color, |brush| unsafe { self.target.DrawGeometry(&line.0, brush, width, &self.round) });
        }
    }

    /// Straight lines from point to point, of which only the first `share` is drawn.
    pub fn trail(&self, points: &[(f32, f32)], share: f32, width: f32, color: Color) {
        let length = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0).hypot(b.1 - a.1);
        let all: f32 = points.windows(2).map(|p| length(p[0], p[1])).sum();
        let mut left = all * share.clamp(0.0, 1.0);
        if left <= 0.0 {
            return;
        }
        let line = self.outline_of(D2D1_FILL_MODE_WINDING, |sink| unsafe {
            sink.BeginFigure(vector(points[0].0, points[0].1), D2D1_FIGURE_BEGIN_FILLED);
            for p in points.windows(2) {
                let part = (left / length(p[0], p[1])).min(1.0);
                sink.AddLine(vector(p[0].0 + (p[1].0 - p[0].0) * part, p[0].1 + (p[1].1 - p[0].1) * part));
                left -= length(p[0], p[1]);
                if left <= 0.0 {
                    break;
                }
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        });
        if let Ok(line) = line {
            self.with(color, |brush| unsafe { self.target.DrawGeometry(&line.0, brush, width, &self.sharp) });
        }
    }

    /// Text that breaks into lines after `width`.
    pub fn set_text(&self, words: &str, style: Style, width: f32) -> Result<Text> {
        let wide: Vec<u16> = words.encode_utf16().collect();
        let whole = DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 };
        let face = self.faces[usize::from(!style.is_display)];
        unsafe {
            let format = self.letters.CreateTextFormat(
                face,
                None,
                DWRITE_FONT_WEIGHT(style.weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size,
                w!("en-us"),
            )?;
            // How far above and below its line the face reaches, as Segoe UI says itself.
            let (above, below) = (1.079, 0.251);
            let height = style.size * style.leading;
            let baseline = height / 2.0 + style.size * (above - below) / 2.0;
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, height, baseline)?;
            let layout = self.letters.CreateTextLayout(&wide, &format, width, 4000.0)?;
            if let (true, Ok(newer)) = (style.spacing != 0.0, layout.cast::<IDWriteTextLayout1>()) {
                newer.SetCharacterSpacing(0.0, style.spacing * style.size, 0.0, whole)?;
            }
            let mut found = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut found)?;
            Ok(Text { layout, w: found.widthIncludingTrailingWhitespace, h: found.height })
        }
    }

    pub fn write(&self, text: &Text, (x, y): (f32, f32), color: Color) {
        self.with(color, |brush| unsafe {
            self.target.DrawTextLayout(vector(x, y), &text.layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        });
    }

    /// Text on one line, with dots at its end if it is wider than `width`.
    pub fn set_line(&self, words: &str, style: Style, width: f32) -> Result<Text> {
        // Nobody sees more of it, and measuring all of it takes time.
        let words: String = words.chars().take(400).map(|c| if c.is_control() { ' ' } else { c }).collect();
        let mut text = self.set_text(&words, style, 1e6)?;
        let is_cut = text.w > width;
        unsafe {
            text.layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if is_cut {
                text.layout.SetMaxWidth(width.max(0.0))?;
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                text.layout.SetTrimming(&trimming, &self.dots_for(&text.layout, style)?)?;
            }
        }
        text.w = text.w.min(width.max(0.0));
        Ok(text)
    }

    fn dots_for(&self, layout: &IDWriteTextLayout, style: Style) -> Result<IDWriteInlineObject> {
        let key = (style.size.to_bits(), style.weight);
        if let Some((_, dots)) = self.dots.borrow().iter().find(|(k, _)| *k == key) {
            return Ok(dots.clone());
        }
        let dots = unsafe { self.letters.CreateEllipsisTrimmingSign(layout)? };
        self.dots.borrow_mut().push((key, dots.clone()));
        Ok(dots)
    }

    /// Text that fades out between two places, seen from the left.
    pub fn write_fading(&self, text: &Text, (x, y): (f32, f32), color: Color, (from, to): (f32, f32)) {
        let ends = [(0.0, color), (1.0, color.faded(0.0))];
        if let Ok(brush) = self.across((from, 0.0), (to, 0.0), &ends) {
            unsafe { self.target.DrawTextLayout(vector(x, y), &text.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP) };
        }
    }

    /// A picture for [`Self::show_bitmap`]: four bytes for each point, blue first, with the
    /// colours already multiplied with how much of the point is covered.
    pub fn bitmap(&self, pixels: &[u8], width: u32, height: u32) -> Result<ID2D1Bitmap> {
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        assert!(pixels.len() >= (width * height * 4) as usize);
        unsafe { self.target.CreateBitmap(D2D_SIZE_U { width, height }, Some(pixels.as_ptr().cast()), width * 4, &properties) }
    }

    pub fn show_bitmap(&self, bitmap: &ID2D1Bitmap, area: Area) {
        unsafe {
            self.target.DrawBitmap(
                bitmap,
                Some(&area.into()),
                self.alpha.get(),
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    /// The same with round corners. Where the picture ends before `area` does is `behind`.
    pub fn show_rounded(&self, bitmap: &ID2D1Bitmap, area: Area, radius: f32, behind: Color) {
        self.fill(area, radius, behind);
        let size = unsafe { bitmap.GetPixelSize() };
        let scale = area.w / size.width.max(1) as f32;
        let properties = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        };
        let moved = Matrix3x2 { M11: scale, M22: scale, M31: area.x, M32: area.y, ..PLAIN };
        let how = D2D1_BRUSH_PROPERTIES { opacity: self.alpha.get(), transform: moved };
        let h = (size.height as f32 * scale).min(area.h);
        let shape = D2D1_ROUNDED_RECT { rect: Area { h, ..area }.into(), radiusX: radius, radiusY: radius };
        unsafe {
            if let Ok(brush) = self.target.CreateBitmapBrush(bitmap, Some(&properties), Some(&how)) {
                self.target.FillRoundedRectangle(&shape, &brush);
            }
        }
    }

    fn outline_of(&self, mode: D2D1_FILL_MODE, draw: impl FnOnce(&ID2D1GeometrySink)) -> Result<Shape> {
        unsafe {
            let shape = self.shapes.CreatePathGeometry()?;
            let sink = shape.Open()?;
            sink.SetFillMode(mode);
            draw(&sink);
            sink.Close()?;
            Ok(Shape(shape))
        }
    }

    /// The outline that the `d` of an SVG path describes, `scale` times as large and then
    /// moved. Holes are where it overlaps itself.
    pub fn shape(&self, path: &str, scale: (f32, f32), moved: (f32, f32)) -> Result<Shape> {
        self.shape_of(&svg_path(path), scale, moved)
    }

    pub fn shape_of(&self, parts: &[Part], (sx, sy): (f32, f32), (dx, dy): (f32, f32)) -> Result<Shape> {
        let at = |(x, y): (f32, f32)| vector(x * sx + dx, y * sy + dy);
        self.outline_of(D2D1_FILL_MODE_ALTERNATE, |sink| unsafe {
            let mut is_open = false;
            for part in parts.iter().copied() {
                match part {
                    Part::Move(to) => {
                        if is_open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(at(to), D2D1_FIGURE_BEGIN_FILLED);
                        is_open = true;
                    }
                    _ if !is_open => {}
                    Part::Line(to) => sink.AddLine(at(to)),
                    Part::Curve(a, b, to) => {
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: at(a), point2: at(b), point3: at(to) });
                    }
                    Part::Arc { radius, is_large, is_clockwise, to } => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: at(to),
                        size: D2D_SIZE_F { width: radius.0 * sx, height: radius.1 * sy },
                        rotationAngle: 0.0,
                        sweepDirection: if is_clockwise {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if is_large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    }),
                    Part::Close => {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        is_open = false;
                    }
                }
            }
            if is_open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
        })
    }
}

type Point = (f32, f32);

/// One step of an outline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
    Arc { radius: Point, is_large: bool, is_clockwise: bool, to: Point },
    Close,
}

/// The parts of an SVG path that the icons and the logo use, with absolute places.
/// Ends at the first thing it does not know.
pub fn svg_path(path: &str) -> Vec<Part> {
    let mut rest = Numbers(path);
    let mut out = Vec::new();
    let (mut now, mut start, mut turn): (Point, Point, Option<Point>) = ((0.0, 0.0), (0.0, 0.0), None);
    let mut kind = 'M';
    loop {
        if let Some(letter) = rest.letter() {
            kind = letter;
            if matches!(kind, 'Z' | 'z') {
                out.push(Part::Close);
                (now, turn) = (start, None);
                continue;
            }
        }
        let from = if kind.is_ascii_lowercase() { now } else { (0.0, 0.0) };
        let mut point = || Some((rest.number()? + from.0, rest.number()? + from.1));
        let mut handle = None;
        let part = match kind.to_ascii_uppercase() {
            'M' => point().map(|to| {
                (now, start) = (to, to);
                Part::Move(to)
            }),
            'L' => point().map(|to| {
                now = to;
                Part::Line(to)
            }),
            'H' => rest.number().map(|x| {
                now.0 = x + from.0;
                Part::Line(now)
            }),
            'V' => rest.number().map(|y| {
                now.1 = y + from.1;
                Part::Line(now)
            }),
            'C' => (|| Some((point()?, point()?, point()?)))().map(|(a, b, to)| {
                (now, handle) = (to, Some(b));
                Part::Curve(a, b, to)
            }),
            // Goes on where the curve before was heading.
            'S' => (|| Some((point()?, point()?)))().map(|(b, to)| {
                let a = turn.map_or(now, |t| (2.0 * now.0 - t.0, 2.0 * now.1 - t.1));
                (now, handle) = (to, Some(b));
                Part::Curve(a, b, to)
            }),
            'A' => (|| {
                let radius = (rest.number()?, rest.number()?);
                let _turned = rest.number()?;
                let (is_large, is_clockwise) = (rest.number()? != 0.0, rest.number()? != 0.0);
                now = (rest.number()? + from.0, rest.number()? + from.1);
                Some(Part::Arc { radius, is_large, is_clockwise, to: now })
            })(),
            _ => None,
        };
        let Some(part) = part else {
            return out;
        };
        out.push(part);
        turn = handle;
        // More points after a move are lines.
        kind = match kind {
            'M' => 'L',
            'm' => 'l',
            other => other,
        };
    }
}

struct Numbers<'a>(&'a str);

impl Numbers<'_> {
    fn skip(&mut self) {
        self.0 = self.0.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    }

    fn letter(&mut self) -> Option<char> {
        self.skip();
        let letter = self.0.chars().next().filter(char::is_ascii_alphabetic)?;
        self.0 = &self.0[1..];
        Some(letter)
    }

    /// `1.5-2` are two numbers, and so are `1.5.5`.
    fn number(&mut self) -> Option<f32> {
        self.skip();
        let mut has_point = false;
        let end = self
            .0
            .char_indices()
            .find(|(i, c)| match c {
                '-' | '+' => *i > 0,
                '.' => std::mem::replace(&mut has_point, true),
                _ => !c.is_ascii_digit(),
            })
            .map_or(self.0.len(), |(i, _)| i);
        let (number, rest) = self.0.split_at(end);
        self.0 = rest;
        number.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_paths_of_icons() {
        assert_eq!(
            svg_path("M10 1.75 17-4.25v5.5z m1 1h2.5.5"),
            [
                Part::Move((10.0, 1.75)),
                Part::Line((17.0, -4.25)),
                Part::Line((17.0, 1.25)),
                Part::Close,
                Part::Move((11.0, 2.75)),
                Part::Line((13.5, 2.75)),
                Part::Line((14.0, 2.75)),
            ]
        );
        assert_eq!(
            svg_path("M0 0c1 2 3 4 5 6s7 8 9 10a2 3 0 0 1-1 1"),
            [
                Part::Move((0.0, 0.0)),
                Part::Curve((1.0, 2.0), (3.0, 4.0), (5.0, 6.0)),
                Part::Curve((7.0, 8.0), (12.0, 14.0), (14.0, 16.0)),
                Part::Arc { radius: (2.0, 3.0), is_large: false, is_clockwise: true, to: (13.0, 17.0) },
            ]
        );
        assert_eq!(svg_path("M1 1 L2").len(), 1, "half a point is none");
        assert!(svg_path("").is_empty());
    }

    #[test]
    fn mixes_colors() {
        let half = solid(0x000000).towards(solid(0xff8040), 0.5);
        assert_eq!((half.rgb, half.alpha), (0x804020, 1.0));
        assert_eq!(solid(1).faded(0.5).faded(0.5).alpha, 0.25);
    }
}
