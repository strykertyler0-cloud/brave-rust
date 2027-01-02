//! The themes. Their colours are written down once, here: the style sheet, the frame that
//! Windows draws and the first picture of a new window all take them from this list.

/// The colours of one theme in light or in dark windows, as `0xRRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shades {
    /// Behind the tabs, and around everything when they are at the side.
    pub frame: u32,
    /// The address bar.
    pub field: u32,
    /// The sheet: the tab in use, the toolbar below it and the browser's own pages.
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
pub const THEMES: [Theme; 13] = [
    theme("rust",
        [0xe3dad4, 0xffffff, 0xf7f3f0, 0xffffff, 0xddd2cb, 0x1f1915, 0x5f524a, 0xa53a13],
        [0x0f0d0c, 0x28231f, 0x1a1715, 0x2a2521, 0x3b342f, 0xf5efeb, 0xb5a89f, 0xff9166]),
    theme("graphite",
        [0xdcdee4, 0xffffff, 0xf4f5f8, 0xffffff, 0xd6d8e0, 0x17181b, 0x535660, 0x3454d1],
        [0x0d0e10, 0x24262a, 0x18191c, 0x27292e, 0x36383f, 0xeeeff2, 0xa8aab3, 0x9db2ff]),
    theme("carbon",
        [0xe2e2e2, 0xffffff, 0xf6f6f6, 0xffffff, 0xd9d9d9, 0x0f0f0f, 0x525252, 0x1f1f1f],
        [0x1c1c1c, 0x1a1a1a, 0x000000, 0x1a1a1a, 0x303030, 0xf6f6f6, 0xa6a6a6, 0xededed]),
    theme("midnight",
        [0xd0d9ee, 0xffffff, 0xf1f4fb, 0xffffff, 0xcdd6ea, 0x10172a, 0x475370, 0x2b51cd],
        [0x070b18, 0x1c2744, 0x10172c, 0x202b4a, 0x2f3c5f, 0xe8edfa, 0x9fabc9, 0x8fb0ff]),
    theme("fjord",
        [0xcbdde4, 0xffffff, 0xeff5f7, 0xffffff, 0xc8d9e0, 0x0f1d23, 0x405862, 0x0a5c73],
        [0x070f12, 0x1a2c34, 0x0f1c21, 0x1e323b, 0x2d4550, 0xe6f1f5, 0x9ab2bc, 0x5fcbe6]),
    theme("aurora",
        [0xcfe4df, 0xffffff, 0xeff7f5, 0xffffff, 0xc8dcd7, 0x0d1f1c, 0x415953, 0x086755],
        [0x060c10, 0x17262c, 0x0e181d, 0x1c2d34, 0x294048, 0xe4f3f1, 0x98b1b1, 0x58e0bd]),
    theme("pine",
        [0xcfdfcf, 0xffffff, 0xf0f6ef, 0xffffff, 0xcbd9ca, 0x131d15, 0x48594b, 0x266437],
        [0x080f0a, 0x1c2d22, 0x111d15, 0x213429, 0x30473a, 0xe8f2ea, 0x9fb5a5, 0x7fd196]),
    theme("citron",
        [0xe0e3c8, 0xffffff, 0xf6f7ec, 0xffffff, 0xd5d9bd, 0x1c1e10, 0x54593e, 0x576600],
        [0x0d0e08, 0x25281a, 0x181a11, 0x2b2e1f, 0x3d412c, 0xf1f3e2, 0xb0b497, 0xd0e35a]),
    theme("ember",
        [0xe6d5cb, 0xffffff, 0xf8f1ec, 0xffffff, 0xdccdc3, 0x231813, 0x604f45, 0x9f3813],
        [0x120c0a, 0x32231c, 0x211713, 0x382820, 0x4a372d, 0xf6ece6, 0xc0aa9e, 0xffb066]),
    theme("blush",
        [0xecd2d9, 0xffffff, 0xfbf1f4, 0xffffff, 0xe3ccd3, 0x25141a, 0x6a4d55, 0xa3224f],
        [0x120a0d, 0x302027, 0x20141a, 0x37242d, 0x4d333e, 0xf8eaef, 0xc6a8b2, 0xff92b4]),
    theme("dusk",
        [0xe0d3e6, 0xffffff, 0xf6f0f8, 0xffffff, 0xdaccdf, 0x21142a, 0x5d4a66, 0x932a77],
        [0x0f0814, 0x2a1c36, 0x1a1022, 0x31213f, 0x453058, 0xf4eaf8, 0xb9a5c3, 0xff8fd0]),
    theme("orchid",
        [0xdcd0ea, 0xffffff, 0xf5f0fa, 0xffffff, 0xd6cbe3, 0x1c1424, 0x594c6a, 0x6e33a3],
        [0x0d0913, 0x281f38, 0x1a1424, 0x2f2544, 0x42355c, 0xf1ebf8, 0xb3a5c6, 0xcfa4ff]),
    theme("paper",
        [0xdbd2bf, 0xfffdf7, 0xf5f0e4, 0xfffdf7, 0xd5cbb5, 0x28231a, 0x584f3e, 0x704809],
        [0x100e09, 0x2c281e, 0x1d1a13, 0x322e22, 0x474131, 0xf1ecdf, 0xbab09a, 0xe3b25e]),
];

/// Private windows look like none of them.
pub const PRIVATE: Shades =
    shades([0x120b1d, 0x2c2040, 0x1c132b, 0x34264a, 0x453560, 0xeeeef5, 0xb9aacc, 0xcfa4ff]);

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
pub fn on(color: u32) -> u32 {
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
