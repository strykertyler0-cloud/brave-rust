//! The icons of the interface, which are written down once as SVG in `chrome.html`. Only the
//! few things that are used there are understood.

use windows_core::Result;

use super::paint::{solid, svg_path, Area, Color, Painter, Part, Shape};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ink {
    /// The colour of the text around it.
    Same,
    Own(u32),
}

#[derive(Debug, Clone, PartialEq)]
struct Piece {
    parts: Vec<Part>,
    fill: Option<Ink>,
    /// `None` for the width when the icon does not say.
    line: Option<(Ink, Option<f32>)>,
}

pub struct Glyph {
    size: f32,
    pieces: Vec<(Shape, Option<Ink>, Option<(Ink, Option<f32>)>)>,
}

/// How an icon is drawn.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub color: Color,
    /// How wide the lines are of which the icon does not say so.
    pub line: f32,
    /// Fill what is only an outline.
    pub is_full: bool,
}

pub const fn look(color: Color) -> Look {
    Look { color, line: 1.7, is_full: false }
}

impl Glyph {
    /// `symbol` is the whole `<symbol …>…</symbol>`.
    pub fn new(painter: &Painter, symbol: &str) -> Result<Self> {
        let (size, pieces) = read(symbol);
        let shapes = pieces.into_iter().map(|p| Ok((painter.shape_of(&p.parts, (1.0, 1.0), (0.0, 0.0))?, p.fill, p.line)));
        Ok(Self { size, pieces: shapes.collect::<Result<_>>()? })
    }

    /// Draw it as large as `area`. `tone` changes the colours it has of its own.
    pub fn draw(&self, painter: &Painter, area: Area, look: Look, tone: impl Fn(Color) -> Color) {
        let scale = area.w / self.size;
        // In the corner of `area`, and from there larger or smaller.
        painter.within((area.x, area.y), scale, (0.0, 0.0), 1.0, || {
            let color = |ink: Ink| match ink {
                Ink::Same => look.color,
                Ink::Own(rgb) => tone(solid(rgb)),
            };
            for (shape, fill, line) in &self.pieces {
                match fill {
                    Some(ink) => painter.fill_shape(shape, color(*ink)),
                    None if look.is_full => painter.fill_shape(shape, look.color),
                    None => {}
                }
                if let Some((ink, width)) = line {
                    painter.stroke_shape(shape, width.unwrap_or(look.line), color(*ink));
                }
            }
        });
    }
}

fn value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = tag.split_once(&format!(" {name}=\""))?;
    Some(rest.split_once('"')?.0)
}

fn number(tag: &str, name: &str) -> Option<f32> {
    value(tag, name)?.parse().ok()
}

fn ink(name: &str) -> Option<Ink> {
    let hex = match name {
        "none" => return None,
        "currentColor" => return Some(Ink::Same),
        "black" => return Some(Ink::Own(0)),
        _ => name.strip_prefix('#')?,
    };
    let rgb = u32::from_str_radix(hex, 16).ok()?;
    Some(Ink::Own(match hex.len() {
        // `#f03` is short for `#ff0033`.
        3 => [(rgb >> 8) & 15, (rgb >> 4) & 15, rgb & 15].iter().fold(0, |sum, part| (sum << 8) | (part * 17)),
        _ => rgb,
    }))
}

/// How wide it is, and what it is made of.
fn read(symbol: &str) -> (f32, Vec<Piece>) {
    let size = value(symbol, "viewBox").and_then(|v| v.split(' ').nth(2)?.parse().ok()).unwrap_or(20.0);
    let mut groups: Vec<&str> = Vec::new();
    let mut pieces = Vec::new();
    for tag in symbol.split('<').skip(1).filter_map(|rest| rest.split_once('>').map(|(tag, _)| tag)) {
        let (kind, _) = tag.split_once([' ', '/']).unwrap_or((tag, ""));
        let parts = match kind {
            "g" => {
                groups.push(tag);
                continue;
            }
            "" => {
                if tag == "/g" {
                    groups.pop();
                }
                continue;
            }
            "path" => svg_path(value(tag, "d").unwrap_or_default()),
            "circle" => {
                let of = |name| number(tag, name).unwrap_or(0.0);
                let middle = (of("cx"), of("cy"));
                match value(tag, "stroke-dasharray").and_then(|d| d.split_once(' ')) {
                    Some((on, off)) => {
                        teeth(middle, of("r"), on.parse().unwrap_or(1.0), off.parse().unwrap_or(1.0))
                    }
                    None => circle(middle, of("r")),
                }
            }
            "rect" => {
                let of = |name| number(tag, name).unwrap_or(0.0);
                rounded((of("x"), of("y"), of("width"), of("height")), of("rx"))
            }
            _ => continue,
        };
        // What the tag does not say itself, the group around it may.
        let found = |name: &str| value(tag, name).or_else(|| groups.iter().rev().find_map(|g| value(g, name)));
        pieces.push(Piece {
            parts,
            fill: found("fill").and_then(ink),
            line: ink(found("stroke").unwrap_or("currentColor"))
                .map(|ink| (ink, found("stroke-width").and_then(|w| w.parse().ok()))),
        });
    }
    (size, pieces)
}

fn circle((x, y): (f32, f32), r: f32) -> Vec<Part> {
    let half = |to| Part::Arc { radius: (r, r), is_large: false, is_clockwise: true, to };
    vec![Part::Move((x - r, y)), half((x + r, y)), half((x - r, y)), Part::Close]
}

/// A circle of short lines.
fn teeth((x, y): (f32, f32), r: f32, on: f32, off: f32) -> Vec<Part> {
    let at = |along: f32| (x + r * (along / r).cos(), y + r * (along / r).sin());
    let count = (std::f32::consts::TAU * r / (on + off)).round() as usize;
    let starts = (0..count).map(|i| i as f32 * (on + off));
    starts
        .flat_map(|from| {
            let to = at(from + on);
            [Part::Move(at(from)), Part::Arc { radius: (r, r), is_large: false, is_clockwise: true, to }]
        })
        .collect()
}

pub fn rounded((x, y, w, h): (f32, f32, f32, f32), r: f32) -> Vec<Part> {
    let (right, bottom) = (x + w, y + h);
    let turn = |to| Part::Arc { radius: (r, r), is_large: false, is_clockwise: true, to };
    vec![
        Part::Move((x + r, y)),
        Part::Line((right - r, y)),
        turn((right, y + r)),
        Part::Line((right, bottom - r)),
        turn((right - r, bottom)),
        Part::Line((x + r, bottom)),
        turn((x, bottom - r)),
        Part::Line((x, y + r)),
        turn((x + r, y)),
        Part::Close,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_say_what_they_are_made_of() {
        let (size, pieces) = read(
            r##"<symbol id="x" viewBox="0 0 24 24"><g stroke="none"><circle cx="10" cy="10" r="8" fill="#f03"/></g><path stroke-width="1.8" d="M1 2h3"/><rect x="1" y="1" width="4" height="2" rx="1"/></symbol>"##,
        );
        assert_eq!((size, pieces.len()), (24.0, 3));
        assert_eq!((pieces[0].fill, pieces[0].line), (Some(Ink::Own(0xff0033)), None));
        assert_eq!((pieces[1].fill, pieces[1].line), (None, Some((Ink::Same, Some(1.8)))));
        assert_eq!(pieces[2].line, Some((Ink::Same, None)));
        assert_eq!(teeth((10.0, 10.0), 7.9, 1.35, 1.752).len(), 32, "the gear has 16 teeth");
    }

    #[test]
    fn every_icon_of_the_interface_can_be_drawn() {
        for (name, symbol) in crate::ui::symbols() {
            let (size, pieces) = read(symbol);
            assert!(size >= 20.0, "{name}");
            if name != "i-mark" {
                assert!(!pieces.is_empty() && pieces.iter().all(|p| p.parts.len() > 1), "{name}");
                assert!(pieces.iter().all(|p| p.fill.is_some() || p.line.is_some()), "{name}");
            }
        }
    }
}
