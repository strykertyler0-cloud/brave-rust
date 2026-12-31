//! Draws the installer's window with what every Windows has: Direct2D for shapes and
//! DirectWrite for text. The picture is made in memory, so the window never shows half of it.
//!
//! Both libraries are looked up when they are needed. The browser itself, which is the same
//! program, does not load them.

use std::cell::Cell;
use std::ffi::c_void;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_FILL_MODE, D2D1_FILL_MODE_ALTERNATE,
    D2D1_FILL_MODE_WINDING, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Brush, ID2D1DCRenderTarget, ID2D1Factory, ID2D1GeometrySink, ID2D1LinearGradientBrush,
    ID2D1PathGeometry, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT,
    D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE_ROUND,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_MITER, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextLayout, IDWriteTextLayout1, DWRITE_FACTORY_TYPE,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, HDC, SRCCOPY,
};
use windows_core::{s, w, Interface, Result, GUID, HRESULT, PCWSTR};
use windows_numerics::{Matrix3x2, Vector2};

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
    alpha: Cell<f32>,
    place: Cell<Matrix3x2>,
}

/// The picture in memory.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    size: (i32, i32),
    #[cfg(test)]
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
    fn new((width, height): (i32, i32)) -> Result<Self> {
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
                #[cfg(test)]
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

/// Have Windows go through its fonts, which takes longer than all the rest until the window
/// is there. It does so once, so another thread can see to it meanwhile.
pub fn warm_up() {
    std::thread::spawn(|| letters().and_then(|letters| faces(&letters)).map(drop));
}

/// Nothing moved and nothing resized. `Matrix3x2` can say so itself, but it brings along
/// functions of Direct2D that the browser would then load at every start.
const PLAIN: Matrix3x2 = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };

const fn vector(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

impl Painter {
    pub fn new() -> Result<Self> {
        let new_d2d: NewD2d = super::system_call(w!("d2d1.dll"), s!("D2D1CreateFactory")).ok_or_else(missing)?;
        unsafe {
            let mut made = std::ptr::null_mut();
            new_d2d(D2D1_FACTORY_TYPE_SINGLE_THREADED, &ID2D1Factory::IID, std::ptr::null(), &mut made).ok()?;
            let shapes = ID2D1Factory::from_raw(made);
            let letters = letters()?;

            // Without the graphics card: its driver takes longer to load than all of this
            // takes to draw, and it can be what is broken on a PC.
            let target = shapes.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                ..Default::default()
            })?;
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
                alpha: Cell::new(1.0),
                place: Cell::new(PLAIN),
            })
        }
    }

    /// Make a new picture of `size` pixels, where `scale` of them are one unit.
    pub fn picture(&mut self, size: (i32, i32), scale: f32, draw: impl FnOnce(&Self)) -> Result<()> {
        if self.canvas.as_ref().is_none_or(|c| c.size != size) {
            self.canvas = Some(Canvas::new(size)?);
        }
        let dc = self.canvas.as_ref().map(|c| c.dc).unwrap_or_default();
        unsafe {
            self.target.BindDC(dc, &RECT { left: 0, top: 0, right: size.0, bottom: size.1 })?;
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
        let (place, before) = (self.place.get(), self.alpha.get());
        let (x, y) = (center.0 * (1.0 - size) + dx, center.1 * (1.0 - size) + dy);
        // Nothing is ever turned, so two numbers of each are enough.
        let own = Matrix3x2 {
            M11: place.M11 * size,
            M22: place.M22 * size,
            M31: place.M31 + place.M11 * x,
            M32: place.M32 + place.M22 * y,
            ..PLAIN
        };
        self.set(own, before * alpha);
        draw();
        self.set(place, before);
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
    pub fn shape(&self, path: &str, (sx, sy): (f32, f32), (dx, dy): (f32, f32)) -> Result<Shape> {
        let at = |(x, y): (f32, f32)| vector(x * sx + dx, y * sy + dy);
        self.outline_of(D2D1_FILL_MODE_ALTERNATE, |sink| unsafe {
            let mut is_open = false;
            for part in svg_path(path) {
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

#[derive(Debug, PartialEq)]
enum Part {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
    Arc { radius: Point, is_large: bool, is_clockwise: bool, to: Point },
    Close,
}

/// The parts of an SVG path that the icons and the logo use, with absolute places.
/// Ends at the first thing it does not know.
fn svg_path(path: &str) -> Vec<Part> {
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
