//! Colours, sizes and what is kept so that nothing has to be made twice: icons, lines of
//! text and the pictures of websites.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows_core::Result;

use super::state::Icon;
use crate::draw::glyph::{look, Glyph, Look as Ink};
use crate::draw::image::{read, Fit, Pixels};
use crate::draw::paint::{area, solid, Area, Color, Painter, Style, Text};
use crate::types::AppSettings;
use crate::ui::look as theme;
use crate::webview::Appearance;

/// More lines and pictures than this are thrown away and made anew.
const MOST_LINES: usize = 500;
const MOST_PICTURES: usize = 300;

pub const fn letters(size: f32, weight: i32) -> Style {
    Style { is_display: false, size, weight, leading: 1.4, spacing: 0.0 }
}

pub const PLAIN: Style = letters(13.0, 400);
pub const BOLD: Style = letters(13.0, 600);
pub const SMALL: Style = letters(12.0, 400);
pub const LABEL: Style = letters(12.0, 600);

#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub dark: bool,
    pub frame: Color,
    pub field: Color,
    pub surface: Color,
    pub raised: Color,
    pub line: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub danger: Color,
    pub shields: Color,
    /// Those of groups and letters, and what can be read on them.
    pub colors: [(Color, Color); 8],
    pub radius: f32,
    pub radius_small: f32,
    pub radius_large: f32,
    pub radius_field: f32,
}

impl Look {
    pub fn new(appearance: Appearance, settings: &AppSettings) -> Self {
        let Appearance { dark, shades, .. } = appearance;
        let pick = |light: u32, black: u32| if dark { black } else { light };
        let (radius, radius_small, radius_large, radius_field) = match settings.corners.as_str() {
            "sharp" => (2.0, 2.0, 3.0, 3.0),
            "round" => (14.0, 11.0, 24.0, 17.0),
            _ => (10.0, 7.0, 18.0, 17.0),
        };
        let mut made = Self {
            dark,
            frame: solid(shades.frame),
            field: solid(shades.field),
            surface: solid(shades.surface),
            raised: solid(shades.raised),
            line: solid(shades.line),
            text: solid(shades.text),
            muted: solid(shades.muted),
            accent: solid(settings.accent_rgb(dark)),
            danger: solid(pick(0xb3261e, 0xff8f85)),
            shields: solid(pick(0xab2f0b, 0xff8f68)),
            colors: theme::ACCENTS.map(|(_, light, black)| {
                let color = pick(light, black);
                (solid(color), solid(theme::on(color)))
            }),
            radius,
            radius_small,
            radius_large,
            radius_field,
        };
        if let Some([back, text, link, ..]) = crate::draw::strong_contrast() {
            let (back, text, link) = (solid(back), solid(text), solid(link));
            for part in [&mut made.frame, &mut made.field, &mut made.surface, &mut made.raised] {
                *part = back;
            }
            for part in [&mut made.line, &mut made.text, &mut made.muted] {
                *part = text;
            }
            for part in [&mut made.accent, &mut made.shields, &mut made.danger] {
                *part = link;
            }
        }
        made
    }

    pub fn hover(&self) -> Color {
        self.text.faded(0.07)
    }

    pub fn press(&self) -> Color {
        self.text.faded(0.13)
    }

    /// By the name that groups know their colour by.
    pub fn group(&self, name: &str) -> (Color, Color) {
        let at = theme::ACCENTS.iter().position(|(id, ..)| *id == name).unwrap_or(0);
        self.colors[at]
    }
}

type Line = (String, u32, i32, u32);
/// The address of a picture, its size in pixels, on dark ground, and with less colour.
type PictureKey = (String, u32, bool, bool);
pub type Loader = Rc<dyn Fn(&str) -> Option<Arc<[u8]>>>;

pub struct Kit {
    pub painter: Painter,
    /// Pixels of the display for one unit.
    pub scale: Cell<f32>,
    glyphs: RefCell<HashMap<&'static str, Option<Rc<Glyph>>>>,
    lines: RefCell<HashMap<Line, Rc<Text>>>,
    pictures: RefCell<HashMap<PictureKey, Option<ID2D1Bitmap>>>,
    load: Loader,
}

impl Kit {
    pub fn new(painter: Painter, load: Loader) -> Self {
        Self {
            painter,
            scale: Cell::new(1.0),
            glyphs: RefCell::default(),
            lines: RefCell::default(),
            pictures: RefCell::default(),
            load,
        }
    }

    /// An icon may have changed behind its address.
    /// All, or those of one address, which has another one now.
    pub fn forget_pictures(&self, address: Option<&str>) {
        self.pictures.borrow_mut().retain(|(of, ..), _| address.is_some_and(|a| a != of));
    }

    /// To whole pixels, so that edges are sharp.
    pub fn snap(&self, v: f32) -> f32 {
        let scale = self.scale.get();
        (v * scale).round() / scale
    }

    pub fn snapped(&self, a: Area) -> Area {
        let (x, y) = (self.snap(a.x), self.snap(a.y));
        area(x, y, self.snap(a.right()) - x, self.snap(a.bottom()) - y)
    }

    pub fn glyph(&self, name: &'static str, place: Area, ink: Ink) {
        let mut glyphs = self.glyphs.borrow_mut();
        let found = glyphs.entry(name).or_insert_with(|| {
            let (_, symbol) = crate::ui::symbols().find(|(known, _)| *known == name)?;
            Glyph::new(&self.painter, symbol).ok().map(Rc::new)
        });
        if let Some(glyph) = found {
            glyph.draw(&self.painter, place, ink, |own| own);
        }
    }

    /// In the middle of `place`.
    pub fn glyph_in(&self, name: &'static str, place: Area, size: f32, color: Color) {
        let (x, y) = place.middle();
        self.glyph(name, area(self.snap(x - size / 2.0), self.snap(y - size / 2.0), size, size), look(color));
    }

    /// A line of text that is at most `width` wide.
    pub fn line(&self, words: &str, style: Style, width: f32) -> Option<Rc<Text>> {
        let key = (words.to_string(), style.size.to_bits(), style.weight, width.to_bits());
        if let Some(text) = self.lines.borrow().get(&key) {
            return Some(text.clone());
        }
        let text = Rc::new(self.painter.set_line(words, style, width).ok()?);
        let mut lines = self.lines.borrow_mut();
        if lines.len() > MOST_LINES {
            lines.clear();
        }
        lines.insert(key, text.clone());
        Some(text)
    }

    pub fn width(&self, words: &str, style: Style) -> f32 {
        self.line(words, style, f32::MAX).map_or(0.0, |t| t.w)
    }

    /// Text in the middle of the height of `place`, from its left side.
    pub fn write(&self, words: &str, style: Style, place: Area, color: Color) -> f32 {
        if words.is_empty() {
            return 0.0;
        }
        self.line(words, style, place.w).map_or(0.0, |text| {
            self.painter.write(&text, (self.snap(place.x), self.snap(place.y + (place.h - text.h) / 2.0)), color);
            text.w
        })
    }

    pub fn write_centred(&self, words: &str, style: Style, place: Area, color: Color) {
        let w = self.width(words, style).min(place.w);
        self.write(words, style, area(place.x + (place.w - w) / 2.0, place.y, w + 1.0, place.h), color);
    }

    fn picture(&self, key: PictureKey) -> Option<ID2D1Bitmap> {
        let mut pictures = self.pictures.borrow_mut();
        if pictures.len() > MOST_PICTURES {
            pictures.clear();
        }
        pictures
            .entry(key)
            .or_insert_with_key(|(address, size, dark, is_grey)| {
                let file = (self.load)(address)?;
                let pixels = self.icon_pixels(&file, *size)?;
                let scale = *size as f32 / 16.0;
                let boxed = pixels.in_box(*size, 4.0 * scale, if *dark { 0.7 } else { 0.0 }, 0.5 * scale);
                let boxed = if *is_grey { boxed.greyer(0.7) } else { boxed };
                self.painter.bitmap(&boxed.data, boxed.width, boxed.height).ok()
            })
            .clone()
    }

    fn icon_pixels(&self, file: &[u8], size: u32) -> Option<Pixels> {
        read(file, Fit::Within(size)).ok().or_else(|| self.painter.svg_pixels(file, size).ok())
    }

    fn pixels(&self, size: f32) -> u32 {
        (size * self.scale.get()).round().max(1.0) as u32
    }

    /// The icon of a tab, a bookmark or an extension.
    pub fn icon(&self, icon: &Icon, place: Area, look_: &Look, color: Color, is_asleep: bool) {
        let place = self.snapped(place);
        let (sign, hue) = match icon {
            Icon::Glyph(name) => return self.glyph(name, place, look(color)),
            Icon::Picture(address, sign, hue) => {
                let key = (address.clone(), self.pixels(place.w), look_.dark, is_asleep);
                if let Some(bitmap) = self.picture(key) {
                    return self.painter.show_bitmap(&bitmap, place);
                }
                (*sign, *hue)
            }
            Icon::Letter(sign, hue) => (*sign, *hue),
        };
        let (own, _) = look_.colors[hue % 8];
        let ink = if look_.dark { own.towards(solid(0xffffff), 0.16) } else { own.towards(solid(0), 0.28) };
        self.painter.fill(place, 4.0, look_.raised.towards(own, 0.17));
        self.write_centred(&sign.to_string(), letters(10.0 * place.w / 16.0, 600), place, ink);
    }

    /// The upper part of a picture of a page.
    pub fn view_of_page(&self, file: &[u8], (w, h): (f32, f32)) -> Result<ID2D1Bitmap> {
        let pixels = read(file, Fit::TopOf(self.pixels(w), self.pixels(h)))?;
        self.painter.bitmap(&pixels.data, pixels.width, pixels.height)
    }
}
