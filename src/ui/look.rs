//! The themes. Their colours are written down once, here: the style sheet, the frame that
//! Windows draws and the first picture of a new window all take them from this list.

/// The colours of one theme in light or in dark windows, as `0xRRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shades {
    /// Around the page: tabs, toolbar, bookmarks.
    pub frame: u32,
    /// The address bar.
    pub field: u32,
    /// The browser's own pages.
    pub surface: u32,
    /// What lies on them: cards, menus, the chosen tab.
    pub raised: u32,
    pub line: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
}

pub struct Theme {
    pub id: &'static str,
    pub light: Shades,
    pub dark: Shades,
}

const fn shades(c: [u32; 8]) -> Shades {
    let [frame, field, surface, raised, line, text, muted, accent] = c;
    Shades { frame, field, surface, raised, line, text, muted, accent }
}

const fn theme(id: &'static str, light: [u32; 8], dark: [u32; 8]) -> Theme {
    Theme { id, light: shades(light), dark: shades(dark) }
}

/// The first one is what a new profile has.
#[rustfmt::skip]
pub const THEMES: [Theme; 9] = [
    theme("graphite",
        [0xe4e5e9, 0xf6f6f8, 0xfafafb, 0xffffff, 0xd3d4db, 0x17181b, 0x55575f, 0x3454d1],
        [0x141518, 0x1f2024, 0x191a1d, 0x2b2c32, 0x383a41, 0xeeeff2, 0xa8aab3, 0x9db2ff]),
    theme("carbon",
        [0xededed, 0xffffff, 0xffffff, 0xffffff, 0xd6d6d6, 0x0f0f0f, 0x525252, 0x1f1f1f],
        [0x000000, 0x121212, 0x000000, 0x1d1d1d, 0x303030, 0xf6f6f6, 0xa6a6a6, 0xededed]),
    theme("midnight",
        [0xdbe1f1, 0xf2f5fc, 0xf7f9fd, 0xffffff, 0xc6cfe5, 0x10172a, 0x4a5673, 0x2b51cd],
        [0x0b1020, 0x172039, 0x0f1628, 0x222d4c, 0x2f3c5f, 0xe8edfa, 0x9fabc9, 0x8fb0ff]),
    theme("fjord",
        [0xd8e5ea, 0xf0f6f8, 0xf6fafb, 0xffffff, 0xc2d4db, 0x0f1d23, 0x445c65, 0x0a637d],
        [0x0b161a, 0x15242b, 0x0f1c21, 0x213640, 0x2d4550, 0xe6f1f5, 0x9ab2bc, 0x5fcbe6]),
    theme("pine",
        [0xdce7dc, 0xf1f6f0, 0xf8fbf7, 0xffffff, 0xc7d5c6, 0x131d15, 0x4b5c4e, 0x286a3b],
        [0x0c1610, 0x16241b, 0x101c14, 0x23372a, 0x30473a, 0xe8f2ea, 0x9fb5a5, 0x7fd196]),
    theme("ember",
        [0xeadfd8, 0xf9f3ef, 0xfdf9f6, 0xffffff, 0xdacac0, 0x231813, 0x66544a, 0xa93c15],
        [0x18110e, 0x271c17, 0x1d1511, 0x362820, 0x47352c, 0xf6ece6, 0xc0aa9e, 0xff9466]),
    theme("blush",
        [0xf1dee3, 0xfcf3f5, 0xfef9fa, 0xffffff, 0xe1c9d0, 0x25141a, 0x6d5058, 0xab2656],
        [0x1a1014, 0x2a1a20, 0x1f1318, 0x3b2630, 0x4d333e, 0xf8eaef, 0xc6a8b2, 0xff92b4]),
    theme("orchid",
        [0xe6def0, 0xf6f2fb, 0xfbf9fd, 0xffffff, 0xd4c8e1, 0x1c1424, 0x5c4f6d, 0x7437aa],
        [0x140f1c, 0x221a2f, 0x191322, 0x33284a, 0x42355c, 0xf1ebf8, 0xb3a5c6, 0xcfa4ff]),
    theme("paper",
        [0xe6dfd0, 0xf7f3e9, 0xfaf7ef, 0xfffdf7, 0xd3c9b3, 0x28231a, 0x5f5644, 0x7c500e],
        [0x18160f, 0x26231a, 0x1c1a13, 0x353124, 0x474131, 0xf1ecdf, 0xbab09a, 0xe3b25e]),
];

/// Private windows look like none of them.
pub const PRIVATE: Shades =
    shades([0x1a1226, 0x2a1e3b, 0x1f1630, 0x38294e, 0x453560, 0xeeeef5, 0xb9aacc, 0xcfa4ff]);

/// The accent colours to choose instead of the theme's own, in light and in dark windows.
pub const ACCENTS: [(&str, u32, u32); 8] = [
    ("iris", 0x4550d6, 0xa3a8ff),
    ("oxide", 0xb0401a, 0xf0794c),
    ("amber", 0x8a5a00, 0xe8b04a),
    ("fern", 0x2f6b36, 0x7cc488),
    ("tide", 0x0b6478, 0x5cc0d6),
    ("plum", 0x7d3a86, 0xd695de),
    ("rose", 0xb02a55, 0xff8fb0),
    ("slate", 0x4f5a6b, 0xa9b4c6),
];

/// How much of the accent colour a tinted window has, in percent.
pub const TINT_FRAME: u32 = 16;
pub const TINT_SURFACE: u32 = 5;

pub fn of(id: &str, dark: bool) -> Shades {
    let theme = THEMES.iter().find(|t| t.id == id).unwrap_or(&THEMES[0]);
    if dark { theme.dark } else { theme.light }
}

/// `color` with `percent` of `other` in it, like `color-mix(in srgb, …)` in CSS.
pub fn mixed(color: u32, other: u32, percent: u32) -> u32 {
    [16, 8, 0].iter().fold(0, |sum, shift| {
        let part = |c: u32| (c >> shift) & 0xff;
        let both = part(other) * percent + part(color) * (100 - percent);
        sum | (((both + 50) / 100) << shift)
    })
}

/// The colours of one window. `tint` is the accent to mix into the frame.
pub fn for_window(id: &str, dark: bool, is_private: bool, tint: Option<u32>) -> Shades {
    let plain = if is_private { PRIVATE } else { of(id, dark) };
    let Some(tint) = tint.filter(|_| !is_private) else {
        return plain;
    };
    Shades {
        frame: mixed(plain.frame, tint, TINT_FRAME),
        field: mixed(plain.field, tint, TINT_SURFACE),
        surface: mixed(plain.surface, tint, TINT_SURFACE),
        line: mixed(plain.line, tint, TINT_FRAME),
        ..plain
    }
}

/// Relative luminance, as WCAG defines it.
fn light(color: u32) -> f64 {
    let part = |shift: u32| {
        let v = f64::from((color >> shift) & 0xff) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}

pub fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// White or nearly black, whichever is easier to read on `color`.
fn on(color: u32) -> u32 {
    if contrast(color, 0xffffff) >= contrast(color, 0x14141c) { 0xffffff } else { 0x14141c }
}

/// The part of the style sheet that is made from the lists above.
pub fn css() -> String {
    let mut css = String::new();
    let pair = |light: u32, dark: u32| format!("light-dark(#{light:06x}, #{dark:06x})");
    for Theme { id, light, dark, .. } in &THEMES {
        let parts = [
            ("frame", light.frame, dark.frame),
            ("field", light.field, dark.field),
            ("surface", light.surface, dark.surface),
            ("raised", light.raised, dark.raised),
            ("line", light.line, dark.line),
            ("text", light.text, dark.text),
            ("muted", light.muted, dark.muted),
            ("accent", light.accent, dark.accent),
            ("on-accent", on(light.accent), on(dark.accent)),
        ];
        css += &format!("[data-look=\"{id}\"] {{");
        for (name, light, dark) in parts {
            css += &format!(" --{name}: {};", pair(light, dark));
        }
        css += " }\n";
    }
    for (id, light, dark) in ACCENTS {
        let (color, over) = (pair(light, dark), pair(on(light), on(dark)));
        css += &format!("[data-accent=\"{id}\"] {{ --accent: {color}; --on-accent: {over}; }}\n");
        css += &format!("[data-color=\"{id}\"] {{ --c: {color}; --on-c: {over}; }}\n");
    }
    let mixed = |name: &str, percent: u32| {
        let own: Vec<_> = THEMES
            .iter()
            .map(|t| {
                let of = |s: &Shades| match name {
                    "frame" => s.frame,
                    "field" => s.field,
                    "line" => s.line,
                    _ => s.surface,
                };
                format!(
                    "[data-tint=\"true\"][data-look=\"{}\"] {{ --{name}: color-mix(in srgb, var(--accent) {percent}%, {}); }}\n",
                    t.id, pair(of(&t.light), of(&t.dark)),
                )
            })
            .collect();
        own.concat()
    };
    css += &mixed("frame", TINT_FRAME);
    css += &mixed("field", TINT_SURFACE);
    css += &mixed("surface", TINT_SURFACE);
    css += &mixed("line", TINT_FRAME);
    let p = PRIVATE;
    css += &format!(
        "[data-private=\"true\"][data-look] {{ --frame: #{:06x}; --field: #{:06x}; --surface: #{:06x}; --raised: #{:06x}; --line: #{:06x}; --text: #{:06x}; --muted: #{:06x}; }}\n",
        p.frame, p.field, p.surface, p.raised, p.line, p.text, p.muted,
    );
    css
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_can_be_read_in_every_theme() {
        for theme in &THEMES {
            for (kind, s) in [("light", theme.light), ("dark", theme.dark)] {
                for (what, behind) in [("frame", s.frame), ("field", s.field), ("surface", s.surface), ("raised", s.raised)] {
                    let of = |color| contrast(color, behind);
                    assert!(of(s.text) >= 10.0, "{} {kind}: text on {what} {:.1}", theme.id, of(s.text));
                    assert!(of(s.muted) >= 4.5, "{} {kind}: muted on {what} {:.1}", theme.id, of(s.muted));
                    assert!(of(s.accent) >= 4.5, "{} {kind}: accent on {what} {:.1}", theme.id, of(s.accent));
                }
                assert!(contrast(s.accent, on(s.accent)) >= 4.5, "{} {kind}: on the accent", theme.id);
            }
        }
        for (id, light, dark) in ACCENTS {
            assert!(contrast(light, on(light)) >= 4.5 && contrast(dark, on(dark)) >= 4.5, "{id}");
        }
    }

    #[test]
    fn mixes_like_css() {
        assert_eq!(mixed(0x000000, 0xffffff, 50), 0x808080);
        assert_eq!(mixed(0x102030, 0xffffff, 0), 0x102030);
        assert_eq!(mixed(0x102030, 0xabcdef, 100), 0xabcdef);
    }

    #[test]
    fn the_style_sheet_has_every_theme_and_accent() {
        let css = css();
        for theme in &THEMES {
            assert!(css.contains(&format!("[data-look=\"{}\"] {{ --frame: light-dark(#{:06x}, ", theme.id, theme.light.frame)));
        }
        assert_eq!(css.matches('{').count(), css.matches('}').count());
        assert!(css.contains("[data-accent=\"rose\"] { --accent: light-dark(#b02a55, #ff8fb0);"));
    }
}
