//! The pages of the installer: what they say, where everything is, how it moves and what
//! the buttons do. The brand is on the left, one thing to do on the right.

use windows_core::Result;

use crate::draw::access::{Node, Role};
use crate::draw::paint::{area, solid, Area, Color, Painter, Shape, Style, Text};
use super::{Options, Step, VERSION};
use crate::ui;

pub const WIDTH: f32 = 860.0;
pub const HEIGHT: f32 = 540.0;
const STAGE: f32 = 320.0;
/// The page beside it, inside its margins.
const LEFT: f32 = STAGE + 40.0;
const TOP: f32 = 58.0;
const INNER: f32 = WIDTH - LEFT - 40.0;
const BOTTOM: f32 = HEIGHT - 28.0;
/// As high as the buttons of the window. The window can be moved by it.
const BAR: f32 = 40.0;

const BUTTON: f32 = 44.0;
const WHITE: Color = solid(0xffffff);
const LION: Color = solid(0x16161c);
const ALERT: Color = solid(0xc62f3b);

const fn text(size: f32, weight: i32, leading: f32) -> Style {
    Style { is_display: false, size, weight, leading, spacing: 0.0 }
}
const TITLE: Style = Style { is_display: true, size: 30.0, weight: 700, leading: 1.15, spacing: -0.025 };
const NAME: Style = Style { is_display: true, size: 24.0, weight: 600, leading: 1.2, spacing: -0.02 };
const COUNT: Style = Style { is_display: true, size: 68.0, weight: 700, leading: 1.0, spacing: -0.05 };
const COUNT_SIGN: Style = Style { is_display: true, size: 24.0, weight: 700, leading: 1.0, spacing: 0.0 };
const LEAD: Style = text(14.5, 400, 1.5);
const BODY: Style = text(14.0, 400, 1.4);
const STRONG: Style = text(14.0, 600, 1.4);
const SMALL: Style = text(13.0, 400, 1.4);
const FINE: Style = text(12.5, 400, 1.5);
const MAIN: Style = text(15.0, 600, 1.4);
const NOTE: Style = text(14.0, 400, 1.5);

/// What the window needs to know from the start.
#[derive(Debug, Clone, Default)]
pub struct Start {
    pub uninstall: bool,
    /// The version that is installed now.
    pub before: Option<String>,
    pub folder: String,
    pub size_kb: u64,
    /// There are settings from an earlier installation, which are kept.
    pub has_data: bool,
    pub notes: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Welcome,
    Update,
    Remove,
    Work,
    Failed,
    Done,
    /// It is installed, but Windows has no WebView2 to show websites with.
    Missing,
    /// The user went to get it.
    Fetching,
}

/// Everything that can be clicked. The numbers are what screen readers know them by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Act {
    Begin = 1,
    Leave,
    Desktop,
    Default,
    Data,
    Where,
    MakeDefault,
    Open,
    GetEngine,
    Minimize,
    Close,
}

impl Act {
    const ALL: [Self; 11] = [
        Self::Begin, Self::Leave, Self::Desktop, Self::Default, Self::Data, Self::Where, Self::MakeDefault,
        Self::Open, Self::GetEngine, Self::Minimize, Self::Close,
    ];

    pub fn known_as(id: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|act| *act as i32 == id)
    }
}

/// What the window has to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    Install(Options),
    Uninstall { with_data: bool },
    Open,
    MakeDefault,
    GetEngine,
    Minimize,
    Close,
}

#[derive(Debug, Clone)]
pub enum News {
    Step(Step),
    Installed { was_running: bool, has_engine: bool },
    Removed { with_data: bool },
    Failed(String),
}

pub struct Palette {
    paper: Color,
    text: Color,
    muted: Color,
    accent: Color,
    brand: Color,
    /// On the brand's colour.
    label: Color,
    /// Behind things, and the line around empty boxes.
    soft: Color,
    line: Color,
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        let pick = |light, night| solid(if dark { night } else { light });
        let (paper, text) = (pick(0xf7f3f0, 0x1a1715), pick(0x1f1915, 0xf5efeb));
        Self {
            paper,
            text,
            muted: pick(0x5f524a, 0xb5a89f),
            accent: pick(0xa53a13, 0xff9166),
            brand: solid(0xc2451a),
            label: WHITE,
            soft: pick(0x502d14, 0xffebdc).faded(0.07),
            line: paper.towards(text, 0.48),
        }
    }

    /// The colours that the user chose in Windows to tell things apart.
    pub fn of_contrast([paper, text, accent, brand, label]: [u32; 5]) -> Self {
        let [paper, text, accent, brand, label] = [paper, text, accent, brand, label].map(solid);
        Self { paper, text, muted: text, accent, brand, label, soft: text.faded(0.15), line: text }
    }
}

/// A number on its way to another one, fast at first.
#[derive(Debug, Clone, Copy)]
struct Glide {
    now: f32,
    to: f32,
    /// Seconds until about two thirds of the way are done.
    pace: f32,
}

impl Glide {
    const fn new(at: f32, pace: f32) -> Self {
        Self { now: at, to: at, pace }
    }

    fn step(&mut self, seconds: f32) {
        self.now += (self.to - self.now) * (1.0 - (-seconds / self.pace).exp());
        if (self.to - self.now).abs() < 0.002 {
            self.now = self.to;
        }
    }

    fn moves(&self) -> bool {
        self.now != self.to
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Main,
    /// Like the main one, for what cannot be taken back.
    Stop,
    Plain,
    Link,
    Check,
    Window,
}

struct Control {
    act: Act,
    kind: Kind,
    area: Area,
    label: String,
    text: Option<Text>,
    /// A second line below the label.
    small: Option<Text>,
    sign: Option<Sign>,
    block: usize,
    warmth: Glide,
    push: Glide,
    on: Glide,
}

/// An icon, filled or as a line of some width.
struct Sign {
    shape: Shape,
    line: Option<f32>,
}

#[derive(Debug, Clone, Copy)]
enum Ink {
    Text,
    Muted,
    Accent,
    Label,
}

enum What {
    Text(Text, String),
    Sign(Sign),
    /// Behind a text. `true` for the brand's colour.
    Pill(f32, f32, bool),
    Dot,
}

struct Piece {
    what: What,
    at: (f32, f32),
    ink: Ink,
    block: usize,
}

/// What is new, which can be longer than the page.
struct Notes {
    area: Area,
    height: f32,
    pieces: Vec<Piece>,
    text: String,
    at: Glide,
}

impl Notes {
    fn most(&self) -> f32 {
        (self.height - self.area.h).max(0.0)
    }

    fn go(&mut self, to: f32) {
        self.at.to = to.clamp(0.0, self.most());
    }

    /// The handle to move them by, if there is more than fits.
    fn handle(&self) -> Option<Area> {
        let high = (self.area.h * self.area.h / self.height).max(28.0);
        let way = self.area.h - high;
        (self.most() > 0.0).then(|| {
            area(self.area.right() - 8.0, self.area.y + way * self.at.now / self.most(), 4.0, high)
        })
    }
}

/// The parts that never change, made once.
struct Emblem {
    lion: Shape,
    face: Shape,
    waves: [Shape; 3],
    name: Text,
    version: Text,
}

pub struct Page {
    start: Start,
    view: View,
    palette: Palette,
    emblem: Emblem,
    pieces: Vec<Piece>,
    controls: Vec<Control>,
    notes: Option<Notes>,

    wants_link: bool,
    wants_default: bool,
    with_data: bool,
    shows_folder: bool,
    /// The settings of Windows are open for choosing the default browser.
    is_choosing: bool,
    message: String,
    was_running: bool,
    /// How many of the steps are done.
    steps: usize,

    focus: Option<Act>,
    /// The keyboard is in use, so the user has to see where it is.
    shows_focus: bool,
    pressed: Option<Act>,
    /// Where the handle of the notes is held.
    grip: Option<f32>,
    pointer: Option<(f32, f32)>,

    /// Does nothing move that does not have to?
    is_calm: bool,
    clock: f32,
    entered: f32,
    /// How much of the work is done, and how much of the lion is there.
    share: Glide,
    fill: Glide,
    ring: Glide,
    tick: Glide,
    lion: Glide,
}

const ENTER: f32 = 0.45;
const ENTER_DELAY: f32 = 0.05;

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(4)
}

/// There and back again in `length` seconds each, slow at both ends.
fn sway(clock: f32, length: f32) -> f32 {
    (1.0 - (clock / length * std::f32::consts::PI).cos()) / 2.0
}

fn sign(painter: &Painter, name: &str, size: f32, line: Option<f32>, at: (f32, f32)) -> Option<Sign> {
    let (path, own_line) = ui::icon(name)?;
    let scale = size / 20.0;
    let shape = painter.shape(path, (scale, scale), at).ok()?;
    // Icons that are lines say so by having a width.
    Some(Sign { shape, line: own_line.map(|own| line.unwrap_or(own) * scale) })
}

impl Page {
    pub fn new(painter: &Painter, start: Start, palette: Palette, is_calm: bool) -> Result<Self> {
        let wave = |path| {
            let (sx, sy) = (STAGE * 2.0 / 680.0, 190.0 / 220.0);
            painter.shape(path, (sx, sy), (0.0, HEIGHT - 190.0))
        };
        let (lion, face) = ui::lion();
        // The picture is drawn a little smaller than its frame, see `brave-rust.svg`.
        let (size, at) = (1.4 * 0.95, (90.0 + 2.5 * 1.4, 122.0 + 2.525 * 1.4));
        let emblem = Emblem {
            // The face is a hole, so that nothing shines through where both are drawn.
            lion: painter.shape(&format!("{lion}{face}"), (size, size), at)?,
            face: painter.shape(face, (size, size), at)?,
            waves: [
                wave("M0 96C57 60 113 60 170 96S283 132 340 96 453 60 510 96 623 132 680 96V220H0Z")?,
                wave("M0 132C57 164 113 164 170 132S283 100 340 132 453 164 510 132 623 100 680 132V220H0Z")?,
                wave("M0 168C57 144 113 144 170 168S283 192 340 168 453 144 510 168 623 192 680 168V220H0Z")?,
            ],
            name: painter.set_text("Brave Rust", NAME, STAGE)?,
            version: painter.set_text(&format!("Version {VERSION}"), SMALL, STAGE)?,
        };
        let view = match &start {
            Start { uninstall: true, .. } => View::Remove,
            Start { before: Some(_), .. } => View::Update,
            _ => View::Welcome,
        };
        let mut page = Self {
            start,
            view,
            palette,
            emblem,
            pieces: Vec::new(),
            controls: Vec::new(),
            notes: None,
            wants_link: true,
            wants_default: false,
            with_data: false,
            shows_folder: false,
            is_choosing: false,
            message: String::new(),
            was_running: false,
            steps: 0,
            focus: None,
            shows_focus: false,
            pressed: None,
            grip: None,
            pointer: None,
            is_calm,
            clock: 0.0,
            // The first page is there at once, as a whole.
            entered: 9.0,
            share: Glide::new(0.0, 0.13),
            fill: Glide::new(1.0, 0.13),
            ring: Glide::new(0.0, 0.12),
            tick: Glide::new(0.0, 0.1),
            lion: Glide::new(if is_calm { 1.0 } else { 0.93 }, 0.16),
        };
        page.lion.to = 1.0;
        page.lay_out(painter)?;
        page.focus_main();
        Ok(page)
    }

    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
    }

    // ------------------------------------------------------------ what it says

    fn is_same_version(&self) -> bool {
        self.start.before.as_deref() == Some(VERSION)
    }

    fn is_older(&self) -> bool {
        self.start.before.as_deref().is_some_and(|before| crate::updates::is_newer(before, VERSION))
    }

    /// The headline and what is below it.
    pub fn words(&self) -> (String, String) {
        let is_update = self.start.before.is_some();
        let (title, text) = match self.view {
            View::Welcome if self.start.has_data => (
                "Welcome back",
                "Your bookmarks, history, passwords and settings are still here.",
            ),
            View::Welcome => {
                ("Install Brave Rust", "A private browser that stays out of the way of your games.")
            }
            View::Update => (
                match () {
                    () if self.is_same_version() => "Install it again?",
                    () if self.is_older() => "Go back to an older version?",
                    () => "A new version is here",
                },
                "Your bookmarks, history, passwords and settings stay as they are.",
            ),
            View::Remove => (
                "Remove Brave Rust?",
                "The program, its shortcuts and its place in the list of browsers are removed from \
                 your Windows account.",
            ),
            View::Work => {
                let now = self.work().get(self.steps).map(|(_, name)| format!("{name}…"));
                let title = match () {
                    () if self.start.uninstall => "Removing Brave Rust",
                    () if is_update => "Updating Brave Rust",
                    () => "Installing Brave Rust",
                };
                return (title.to_string(), now.unwrap_or_default());
            }
            View::Failed => ("That did not work", self.message.as_str()),
            View::Done if self.start.uninstall => (
                "Brave Rust is removed",
                if self.with_data {
                    "Your data was deleted as well."
                } else {
                    "Your bookmarks, passwords and settings are still on this PC."
                },
            ),
            View::Done => {
                let text = if self.was_running {
                    "A window of the version before is still open. Close it and open Brave Rust again to \
                     use the new one."
                } else if self.is_choosing {
                    "Windows opened its settings. Choose Brave Rust there, under Web browser."
                } else {
                    "Brave Rust is in the Start menu."
                };
                if is_update {
                    return (format!("You now have version {VERSION}"), text.to_string());
                }
                ("Ready when you are", text)
            }
            View::Missing => (
                "One part is missing",
                "Brave Rust is installed. It shows websites with Microsoft's WebView2 runtime, which is \
                 not on this PC. It is a free download from Microsoft.",
            ),
            View::Fetching => (
                "Almost there",
                "Install WebView2 from the page that just opened, then come back here.",
            ),
        };
        (title.to_string(), text.to_string())
    }

    /// The steps in the order they are done, with their names.
    fn work(&self) -> [(Step, &'static str); 4] {
        if self.start.uninstall {
            [
                (Step::Prepare, "Close what runs in the background"),
                (Step::Register, "Leave the list of browsers"),
                (Step::Program, "Delete the program"),
                (Step::Finish, "Clear up"),
            ]
        } else {
            [
                (Step::Prepare, "Get ready"),
                (Step::Program, "Copy the program"),
                (Step::Register, "Tell Windows about it"),
                (Step::Finish, "Add shortcuts"),
            ]
        }
    }

    /// The buttons at the bottom, from left to right.
    fn buttons(&self) -> Vec<(Act, Kind, &'static str)> {
        match self.view {
            View::Welcome => vec![(Act::Begin, Kind::Main, "Install")],
            View::Update => {
                let label = match () {
                    () if self.is_same_version() => "Install again",
                    () if self.is_older() => "Go back",
                    () => "Update",
                };
                vec![(Act::Leave, Kind::Plain, "Not now"), (Act::Begin, Kind::Main, label)]
            }
            View::Remove => vec![(Act::Leave, Kind::Plain, "Keep it"), (Act::Begin, Kind::Stop, "Remove")],
            View::Work => Vec::new(),
            View::Failed => vec![(Act::Leave, Kind::Plain, "Close"), (Act::Begin, Kind::Main, "Try again")],
            View::Done if self.start.uninstall || self.was_running => {
                vec![(Act::Leave, Kind::Main, "Close")]
            }
            View::Done => {
                let mut out = vec![(Act::Open, Kind::Main, "Open Brave Rust")];
                if self.start.before.is_none() && !self.is_choosing {
                    out.insert(0, (Act::MakeDefault, Kind::Plain, "Make it the default browser"));
                }
                out
            }
            View::Missing => {
                vec![(Act::Leave, Kind::Plain, "Close"), (Act::GetEngine, Kind::Main, "Get it from Microsoft")]
            }
            View::Fetching => {
                vec![(Act::Leave, Kind::Plain, "Close"), (Act::Open, Kind::Main, "Open Brave Rust")]
            }
        }
    }

    fn points(&self) -> &'static [[&'static str; 3]] {
        let is_fresh = !self.start.uninstall && self.start.before.is_none() && !self.start.has_data;
        match self.view {
            View::Welcome => &[
                ["shield", "Ads and trackers are blocked", "From the first page on, with nothing to set up"],
                ["game", "Steps aside while you play", "Gives processor time and memory to your game"],
                ["lock", "No account and no tracking", "Your data stays on this PC"],
            ],
            View::Done if is_fresh => &[
                ["brush", "Make it yours", "Pick colors and where the tabs go when it opens"],
                ["bookmarks", "Bring your bookmarks", "From Brave, Chrome, Edge and other browsers"],
            ],
            _ => &[],
        }
    }

    fn checks(&self) -> Vec<(Act, &'static str, &'static str)> {
        match self.view {
            View::Welcome => vec![
                (Act::Desktop, "Add a shortcut to the desktop", ""),
                (Act::Default, "Make it my default browser", ""),
            ],
            View::Remove => vec![(
                Act::Data,
                "Also delete my data",
                "Bookmarks, history, passwords, settings and extensions. This cannot be undone.",
            )],
            _ => Vec::new(),
        }
    }

    fn is_on(&self, act: Act) -> bool {
        match act {
            Act::Desktop => self.wants_link,
            Act::Default => self.wants_default,
            Act::Data => self.with_data,
            _ => false,
        }
    }

    // ------------------------------------------------------------ where it is

    /// Find a place for everything on the page.
    fn lay_out(&mut self, painter: &Painter) -> Result<()> {
        let before = std::mem::take(&mut self.controls);
        let mut pieces = Vec::new();
        let mut y = TOP;
        let mut write = |words: &str, style, width, at: (f32, f32), ink, block| -> Result<(f32, f32)> {
            let text = painter.set_text(words, style, width)?;
            let size = (text.w, text.h);
            pieces.push(Piece { what: What::Text(text, words.to_string()), at, ink, block });
            Ok(size)
        };

        let (title, lead) = self.words();
        y += write(&title, TITLE, INNER, (LEFT, y), Ink::Text, 0)?.1 + 8.0;
        y += write(&lead, LEAD, INNER, (LEFT, y), Ink::Muted, 0)?.1;

        let points = self.points();
        for (i, [_, title, small]) in points.iter().enumerate() {
            let at = y + 28.0 + i as f32 * 56.0;
            write(title, STRONG, INNER - 42.0, (LEFT + 42.0, at + 1.1), Ink::Text, 1)?;
            write(small, SMALL, INNER - 42.0, (LEFT + 42.0, at + 20.7), Ink::Muted, 1)?;
        }
        if self.view == View::Remove && !self.with_data {
            let text = "Your data stays on this PC, in case you install Brave Rust again.";
            write(text, FINE, INNER, (LEFT, y + 28.0 + 57.0 + 16.0), Ink::Muted, 2)?;
        }

        let mut controls = Vec::new();
        let mut add = |act: Act, kind, area, label: &str, text, small, sign, block| {
            let on = if self.is_on(act) { 1.0 } else { 0.0 };
            let old = before.iter().find(|c| c.act == act && c.label == label);
            controls.push(Control {
                act,
                kind,
                area,
                label: label.to_string(),
                text,
                small,
                sign,
                block,
                warmth: old.map_or(Glide::new(0.0, 0.05), |c| c.warmth),
                push: old.map_or(Glide::new(0.0, 0.04), |c| c.push),
                on: Glide { to: on, ..old.map_or(Glide::new(on, 0.06), |c| c.on) },
            });
        };

        // The boxes to tick
        let mut at = y + 28.0 + if points.is_empty() { 0.0 } else { points.len() as f32 * 56.0 + 12.0 };
        for (act, label, small) in self.checks() {
            let text = painter.set_text(label, BODY, INNER - 31.0)?;
            let small = if small.is_empty() { None } else { Some(painter.set_text(small, SMALL, 340.0)?) };
            let wide = small.as_ref().map_or(text.w, |s| s.w.max(text.w));
            let high = small.as_ref().map_or(20.0, |s| text.h + 3.0 + s.h);
            let sign = sign(painter, "check", 14.0, Some(2.4), (LEFT + 3.0, at + 3.0));
            add(act, Kind::Check, area(LEFT, at, 31.0 + wide, high), label, Some(text), small, sign, 2);
            at += high + 12.0;
        }

        // The buttons, and beside them where it goes
        let mut right = LEFT + INNER;
        let mut row = Vec::new();
        for (act, kind, label) in self.buttons().into_iter().rev() {
            let text = painter.set_text(label, if kind == Kind::Plain { STRONG } else { MAIN }, INNER)?;
            let wide = if kind == Kind::Plain { text.w + 40.0 } else { (text.w + 52.0).max(148.0) };
            row.push((act, kind, area(right - wide, BOTTOM - BUTTON, wide, BUTTON), label, text));
            right -= wide + 10.0;
        }
        if self.view == View::Welcome {
            let room = right - LEFT;
            let size = format!("{} MB, only for your Windows account.", (self.start.size_kb + 512) / 1024);
            let text = painter.set_text(&size, FINE, room)?;
            let folder =
                if self.shows_folder { Some(painter.set_text(&self.start.folder, FINE, room)?) } else { None };
            let (wide, line) = (text.w, text.h);
            let high = line + folder.as_ref().map_or(0.0, |f| f.h);
            // The buttons stay where they are when the folder needs more lines.
            let top = (BOTTOM - BUTTON / 2.0 - high / 2.0).min(BOTTOM - high);
            pieces.push(Piece { what: What::Text(text, size), at: (LEFT, top), ink: Ink::Muted, block: 3 });
            if let Some(folder) = folder {
                let what = What::Text(folder, self.start.folder.clone());
                pieces.push(Piece { what, at: (LEFT, top + line), ink: Ink::Muted, block: 3 });
            } else {
                let text = painter.set_text("Where?", FINE, room)?;
                let area = area(LEFT + wide + 6.0, top, text.w, text.h);
                add(Act::Where, Kind::Link, area, "Where?", Some(text), None, None, 3);
            }
        }
        for (act, kind, area, label, text) in row.into_iter().rev() {
            add(act, kind, area, label, Some(text), None, None, 3);
        }
        for (i, (act, label, icon)) in
            [(Act::Minimize, "Minimize", "minimize"), (Act::Close, "Close", "close")].into_iter().enumerate()
        {
            let area = area(WIDTH - 92.0 + i as f32 * 46.0, 0.0, 46.0, 34.0);
            let sign = sign(painter, icon, 16.0, Some(1.2), (area.x + 15.0, area.y + 9.0));
            add(act, Kind::Window, area, label, None, None, sign, 0);
        }

        for (i, [icon, ..]) in points.iter().enumerate() {
            let at = (LEFT + 1.0, y + 28.0 + i as f32 * 56.0 + 8.0);
            if let Some(sign) = sign(painter, icon, 24.0, None, at) {
                pieces.push(Piece { what: What::Sign(sign), at: (0.0, 0.0), ink: Ink::Accent, block: 1 });
            }
        }
        self.notes = None;
        if self.view == View::Update {
            y += 18.0;
            if !self.is_same_version() {
                y = self.lay_out_jump(painter, y, &mut pieces)?;
            }
            self.notes = Some(lay_out_notes(painter, self.start.notes, y)?);
        }
        (self.pieces, self.controls) = (pieces, controls);
        self.find_pointed();
        Ok(())
    }

    /// From the version before to this one.
    fn lay_out_jump(&self, painter: &Painter, y: f32, pieces: &mut Vec<Piece>) -> Result<f32> {
        let mut x = LEFT;
        for (i, version) in [self.start.before.as_deref().unwrap_or_default(), VERSION].into_iter().enumerate() {
            let text = painter.set_text(version, if i == 0 { BODY } else { STRONG }, INNER)?;
            let wide = text.w + 22.0;
            let mut add = |what, at, ink| pieces.push(Piece { what, at, ink, block: 1 });
            add(What::Pill(wide, 26.0, i == 1), (x, y), Ink::Text);
            add(What::Text(text, version.to_string()), (x + 11.0, y + 3.2), [Ink::Muted, Ink::Label][i]);
            x += wide + 10.0;
            if let (0, Some(sign)) = (i, sign(painter, "forward", 16.0, None, (x, y + 5.0))) {
                add(What::Sign(sign), (0.0, 0.0), Ink::Muted);
                x += 26.0;
            }
        }
        Ok(y + 26.0 + 18.0)
    }

    // ------------------------------------------------------------ what the user does

    fn control(&self, act: Act) -> Option<&Control> {
        self.controls.iter().find(|c| c.act == act)
    }

    fn focus_main(&mut self) {
        let main = |c: &&Control| matches!(c.kind, Kind::Main | Kind::Stop);
        self.focus = self.controls.iter().find(main).map(|c| c.act);
        self.shows_focus = false;
    }

    fn go(&mut self, painter: &Painter, view: View) {
        self.view = view;
        self.entered = if self.is_calm { 9.0 } else { 0.0 };
        self.pressed = None;
        self.grip = None;
        let _ = self.lay_out(painter);
        self.focus_main();
    }

    /// Do what a button is for.
    pub fn press(&mut self, painter: &Painter, act: Act) -> Option<Order> {
        // Screen readers may ask for one that has just gone.
        self.control(act)?;
        match act {
            Act::Begin => {
                (self.share, self.ring.to) = (Glide::new(0.0, self.share.pace), 1.0);
                self.tick = Glide::new(0.0, self.tick.pace);
                self.set_steps(0);
                self.go(painter, View::Work);
                return Some(if self.start.uninstall {
                    Order::Uninstall { with_data: self.with_data }
                } else {
                    let desktop_link = self.start.before.is_none() && self.wants_link;
                    Order::Install(Options { desktop_link })
                });
            }
            Act::Desktop => self.wants_link = !self.wants_link,
            Act::Default => self.wants_default = !self.wants_default,
            Act::Data => self.with_data = !self.with_data,
            Act::Where => {
                self.shows_folder = true;
                self.focus = Some(Act::Begin);
            }
            Act::MakeDefault => {
                self.is_choosing = true;
                self.focus = Some(Act::Open);
            }
            Act::GetEngine => self.go(painter, View::Fetching),
            Act::Open | Act::Leave | Act::Close | Act::Minimize => {}
        }
        let _ = self.lay_out(painter);
        Some(match act {
            Act::MakeDefault => Order::MakeDefault,
            Act::GetEngine => Order::GetEngine,
            Act::Open => Order::Open,
            Act::Leave | Act::Close => Order::Close,
            Act::Minimize => Order::Minimize,
            _ => return None,
        })
    }

    /// Windows still has no engine.
    pub fn engine_is_missing(&mut self, painter: &Painter) {
        self.go(painter, View::Missing);
    }

    /// The work went on. Returns what is left to do for the window.
    pub fn tell(&mut self, painter: &Painter, news: News) -> Option<Order> {
        match news {
            News::Step(step) => {
                self.set_steps(self.work().iter().position(|(s, _)| *s == step).unwrap_or(0));
                let _ = self.lay_out(painter);
            }
            News::Failed(message) => {
                self.message = message;
                (self.fill.to, self.ring.to) = (1.0, 0.0);
                self.go(painter, View::Failed);
            }
            News::Installed { was_running, has_engine } => {
                self.was_running = was_running;
                let can_open = !was_running;
                self.tick.to = if has_engine { 1.0 } else { 0.0 };
                let is_wanted = can_open && self.start.before.is_none() && self.wants_default;
                self.is_choosing = is_wanted;
                self.go(painter, if has_engine { View::Done } else { View::Missing });
                return is_wanted.then_some(Order::MakeDefault);
            }
            News::Removed { with_data } => {
                self.with_data = with_data;
                self.go(painter, View::Done);
            }
        }
        None
    }

    fn set_steps(&mut self, done: usize) {
        self.steps = done;
        self.share.to = done as f32 / 4.0;
        // Taking the browser away empties what installing fills.
        self.fill.to = if self.start.uninstall { 1.0 - self.share.to } else { self.share.to };
    }

    /// All steps are done, which is worth a moment.
    pub fn show_all_done(&mut self, painter: &Painter) {
        self.set_steps(4);
        let _ = self.lay_out(painter);
    }

    fn at(&self, point: (f32, f32)) -> Option<&Control> {
        self.controls.iter().find(|c| {
            let reach = if c.kind == Kind::Check { 5.0 } else { 0.0 };
            c.area.wider(reach).holds(point)
        })
    }

    fn find_pointed(&mut self) {
        let over = self.pointer.and_then(|p| self.at(p)).map(|c| c.act);
        for c in &mut self.controls {
            let is_over = over == Some(c.act);
            c.warmth.to = f32::from(is_over && self.pressed.is_none_or(|p| p == c.act));
            c.push.to = f32::from(is_over && self.pressed == Some(c.act));
        }
    }

    pub fn pointer_moved(&mut self, to: Option<(f32, f32)>) {
        self.pointer = to;
        if let (Some(grip), Some((_, y)), Some(notes)) = (self.grip, to, &mut self.notes) {
            let high = notes.handle().map_or(0.0, |h| h.h);
            let way = (notes.area.h - high).max(1.0);
            notes.go((y - grip - notes.area.y) / way * notes.most());
            notes.at.now = notes.at.to;
        }
        self.find_pointed();
    }

    /// `true` when the window is to follow the mouse.
    pub fn pointer_down(&mut self) -> bool {
        let Some(point) = self.pointer else {
            return false;
        };
        self.shows_focus = false;
        self.pressed = self.at(point).map(|c| c.act);
        self.find_pointed();
        if self.pressed.is_some() {
            return false;
        }
        if let Some(handle) = self.notes.as_ref().and_then(Notes::handle) {
            if handle.wider(6.0).holds(point) {
                self.grip = Some(point.1 - handle.y);
                return false;
            }
        }
        point.0 < STAGE || point.1 < BAR
    }

    pub fn pointer_up(&mut self, painter: &Painter) -> Option<Order> {
        self.grip = None;
        let pressed = self.pressed.take();
        let over = self.pointer.and_then(|p| self.at(p)).map(|c| c.act);
        self.find_pointed();
        let act = pressed.filter(|p| over == Some(*p))?;
        if !matches!(act, Act::Minimize | Act::Close) {
            self.focus = Some(act);
        }
        self.press(painter, act)
    }

    pub fn scroll(&mut self, by: f32) {
        if let Some(notes) = &mut self.notes {
            notes.go(notes.at.to + by);
        }
    }

    /// Most of what is seen at once.
    pub fn scroll_page(&mut self, pages: f32) {
        let high = self.notes.as_ref().map_or(0.0, |n| n.area.h - 40.0);
        self.scroll(high * pages);
    }

    pub fn focus_next(&mut self, back: bool) {
        let count = self.controls.len();
        let now = self.controls.iter().position(|c| Some(c.act) == self.focus);
        let next = match now {
            Some(i) if back => (i + count - 1) % count,
            Some(i) => (i + 1) % count,
            None if back => count - 1,
            None => 0,
        };
        self.focus = Some(self.controls[next].act);
        self.shows_focus = true;
    }

    pub fn set_focus(&mut self, act: Act) {
        if self.control(act).is_some() {
            (self.focus, self.shows_focus) = (Some(act), true);
        }
    }

    /// The return key and the space bar. Only the latter ticks a box.
    pub fn press_focused(&mut self, painter: &Painter, is_space: bool) -> Option<Order> {
        let act = self.focus?;
        if self.control(act)?.kind == Kind::Check && !is_space {
            return None;
        }
        self.press(painter, act)
    }

    /// What screen readers get to know.
    pub fn nodes(&self) -> Vec<Node> {
        let mut out = Vec::new();
        for piece in &self.pieces {
            if let What::Text(text, words) = &piece.what {
                let area = area(piece.at.0, piece.at.1, text.w, text.h);
                let role = if out.is_empty() { Role::Heading } else { Role::Text };
                out.push(Node { id: 100 + out.len() as i32, role, name: words.clone(), area, ..Node::default() });
            }
        }
        out.retain(|n| !n.name.is_empty());
        if let Some(Notes { area, text, .. }) = &self.notes {
            let name = text.clone();
            out.push(Node { id: 200, role: Role::Text, name, area: *area, ..Node::default() });
        }
        if self.view == View::Work {
            let role = Role::Progress(self.share.to * 100.0);
            let (name, area) = (self.words().0, self.track());
            out.push(Node { id: 201, role, name, area, ..Node::default() });
        }
        out.extend(self.controls.iter().map(|c| Node {
            id: c.act as i32,
            key: Some(format!("{:?}", c.act)),
            role: if c.kind == Kind::Check { Role::Check(self.is_on(c.act)) } else { Role::Button },
            name: c.label.clone(),
            area: c.area,
            has_focus: Some(c.act) == self.focus,
            ..Node::default()
        }));
        out
    }

    // ------------------------------------------------------------ how it moves

    pub fn step(&mut self, seconds: f32) {
        self.clock += seconds;
        self.entered += seconds;
        // Where nothing is to move, it is there at once.
        let seconds = if self.is_calm { 99.0 } else { seconds };
        for glide in [&mut self.share, &mut self.fill, &mut self.ring, &mut self.tick, &mut self.lion] {
            glide.step(seconds);
        }
        for c in &mut self.controls {
            for glide in [&mut c.warmth, &mut c.push, &mut c.on] {
                glide.step(seconds);
            }
        }
        if let Some(notes) = &mut self.notes {
            notes.at.step(seconds);
        }
    }

    /// Whether something is on its way, for which every picture counts.
    pub fn is_moving(&self) -> bool {
        let is_entering = self.entered < ENTER + 4.0 * ENTER_DELAY;
        let is_working = self.view == View::Work && !self.is_calm;
        is_entering
            || is_working
            || [self.share, self.fill, self.ring, self.tick, self.lion].iter().any(Glide::moves)
            || self.controls.iter().any(|c| c.warmth.moves() || c.push.moves() || c.on.moves())
            || self.notes.as_ref().is_some_and(|n| n.at.moves())
    }

    /// Whether the lights and waves beside the page move.
    pub fn is_alive(&self) -> bool {
        !self.is_calm
    }

    // ------------------------------------------------------------ how it looks

    fn ink(&self, ink: Ink) -> Color {
        match ink {
            Ink::Text => self.palette.text,
            Ink::Muted => self.palette.muted,
            Ink::Accent => self.palette.accent,
            Ink::Label => self.palette.label,
        }
    }

    pub fn draw(&self, p: &Painter) {
        p.fill(area(STAGE, 0.0, WIDTH - STAGE, HEIGHT), 0.0, self.palette.paper);
        let entering = |block: usize, draw: &dyn Fn()| {
            let t = ease_out((self.entered - block as f32 * ENTER_DELAY) / ENTER);
            p.within(((1.0 - t) * 18.0, 0.0), 1.0, (0.0, 0.0), t, draw);
        };
        for block in 0..4 {
            entering(block, &|| {
                self.pieces.iter().filter(|x| x.block == block).for_each(|x| self.draw_piece(p, x));
                let own = |c: &&Control| c.block == block && c.kind != Kind::Window;
                self.controls.iter().filter(own).for_each(|c| self.draw_control(p, c));
            });
        }
        if let Some(notes) = &self.notes {
            entering(2, &|| self.draw_notes(p, notes));
        }
        if self.view == View::Work {
            entering(1, &|| self.draw_work(p));
        }
        self.controls.iter().filter(|c| c.kind == Kind::Window).for_each(|c| self.draw_control(p, c));
        p.clipped(area(0.0, 0.0, STAGE, HEIGHT), || self.draw_stage(p));
    }

    fn draw_piece(&self, p: &Painter, piece: &Piece) {
        let (x, y) = piece.at;
        let ink = self.ink(piece.ink);
        match &piece.what {
            What::Text(text, _) => p.write(text, (x, y), ink),
            What::Sign(sign) => draw_sign(p, sign, ink),
            What::Pill(w, h, is_brand) => {
                let color = if *is_brand { self.palette.brand } else { self.palette.soft };
                p.fill(area(x, y, *w, *h), 12.0, color);
            }
            What::Dot => p.fill(area(x, y, 5.0, 5.0), 2.5, ink),
        }
    }

    fn draw_control(&self, p: &Painter, c: &Control) {
        let look = &self.palette;
        let (warm, a) = (c.warmth.now, c.area);
        let size = 1.0 - 0.03 * c.push.now;
        p.within((0.0, 0.0), if c.kind == Kind::Check { 1.0 } else { size }, a.middle(), 1.0, || {
            let write_label = |ink: Color| {
                if let Some(text) = &c.text {
                    p.write(text, (a.x + (a.w - text.w) / 2.0, a.y + (a.h - text.h) / 2.0), ink);
                }
            };
            match c.kind {
                Kind::Main | Kind::Stop => {
                    let color = if c.kind == Kind::Stop { ALERT } else { look.brand };
                    p.fill(a, 12.0, color.towards(solid(0), 0.12 * warm));
                    write_label(look.label);
                }
                Kind::Plain => {
                    p.fill(a, 12.0, look.soft.faded(warm));
                    write_label(look.text);
                }
                Kind::Link => {
                    let ink = look.muted.towards(look.text, warm);
                    write_label(ink);
                    p.fill(area(a.x, a.bottom() - 2.5, a.w, 1.0), 0.0, ink);
                }
                Kind::Window => {
                    let (behind, ink) = if c.act == Act::Close {
                        (solid(0xc42b1c), look.muted.towards(WHITE, warm))
                    } else {
                        (look.soft, look.muted.towards(look.text, warm))
                    };
                    p.fill(a, 0.0, behind.faded(warm));
                    c.sign.iter().for_each(|sign| draw_sign(p, sign, ink));
                }
                Kind::Check => self.draw_check(p, c),
            }
        });
        if self.shows_focus && self.focus == Some(c.act) {
            let (around, radius) = match c.kind {
                Kind::Main | Kind::Stop | Kind::Plain => (a.wider(4.0), 16.0),
                Kind::Check => (area(a.x, a.y, 20.0, 20.0).wider(4.0), 10.0),
                Kind::Link => (a.wider(3.0), 6.0),
                Kind::Window => (a.wider(-2.0), 4.0),
            };
            p.outline(around, radius, 2.0, look.accent);
        }
    }

    fn draw_check(&self, p: &Painter, c: &Control) {
        let look = &self.palette;
        let tick = area(c.area.x, c.area.y, 20.0, 20.0);
        p.outline(tick, 6.0, 1.5, look.line.towards(look.text, c.warmth.now).faded(1.0 - c.on.now));
        let color = if c.act == Act::Data { ALERT } else { look.brand };
        p.fill(tick, 6.0, color.faded(c.on.now));
        if let Some(sign) = &c.sign {
            p.within((0.0, 0.0), 0.3 + 0.7 * c.on.now, tick.middle(), c.on.now, || {
                draw_sign(p, sign, look.label);
            });
        }
        let x = c.area.x + 31.0;
        if let Some(text) = &c.text {
            p.write(text, (x, c.area.y + 0.2), look.text);
            if let Some(small) = &c.small {
                p.write(small, (x, c.area.y + text.h + 3.0), look.muted);
            }
        }
    }

    fn draw_notes(&self, p: &Painter, notes: &Notes) {
        p.clipped(notes.area, || {
            p.within((0.0, notes.area.y - notes.at.now), 1.0, (0.0, 0.0), 1.0, || {
                notes.pieces.iter().for_each(|piece| self.draw_piece(p, piece));
            });
        });
        // What goes on below fades out.
        let (a, paper) = (notes.area, self.palette.paper);
        let shade = ((notes.most() - notes.at.now) / 26.0).clamp(0.0, 1.0);
        let foot = area(a.x, a.bottom() - 26.0, a.w, 27.0);
        p.blend(foot, (0.0, foot.y), (0.0, a.bottom()), &[(0.0, paper.faded(0.0)), (1.0, paper.faded(shade))]);
        if let Some(handle) = notes.handle() {
            let is_near = self.grip.is_some() || self.pointer.is_some_and(|at| handle.wider(6.0).holds(at));
            p.fill(handle, 2.0, if is_near { self.palette.muted } else { self.palette.line.faded(0.5) });
        }
    }

    fn track(&self) -> Area {
        // Below the headline and one line of text, which this page always has.
        area(LEFT, TOP + 34.5 + 8.0 + 21.75 + 34.0 + 68.0 + 18.0, INNER, 6.0)
    }

    fn draw_work(&self, p: &Painter) {
        let look = &self.palette;
        let track = self.track();
        let count = format!("{}", (self.share.now * 100.0).round());
        if let (Ok(count), Ok(sign)) = (p.set_text(&count, COUNT, INNER), p.set_text("%", COUNT_SIGN, INNER)) {
            let y = track.y - 18.0 - 68.0;
            p.write(&count, (LEFT, y), look.text);
            p.write(&sign, (LEFT + count.w + 3.0, y + 40.0), look.muted);
        }
        p.fill(track, 3.0, look.soft);
        if self.share.now > 0.0 {
            p.fill(area(track.x, track.y, (track.w * self.share.now).max(6.0), track.h), 3.0, look.brand);
        }
        for (i, (_, name)) in self.work().iter().enumerate() {
            let y = track.bottom() + 30.0 + i as f32 * 33.0;
            let (dot, is_past) = (area(LEFT, y, 20.0, 20.0), i < self.steps);
            if is_past {
                p.fill(dot, 10.0, look.brand);
                if let Some(sign) = sign(p, "check", 13.0, Some(2.6), (LEFT + 3.5, y + 3.5)) {
                    draw_sign(p, &sign, look.label);
                }
            } else if i == self.steps {
                // A light that runs around. Its tail is made of arcs that all end at its head.
                let turn = self.clock / 0.8;
                for part in 0..16 {
                    let gone = part as f32 * 0.04;
                    p.arc(dot.middle(), 8.75, turn + gone, 0.66 - gone, 2.5, look.accent.faded(0.14));
                }
            } else {
                p.outline(dot, 10.0, 1.5, look.line);
            }
            if let Ok(text) = p.set_text(name, BODY, INNER - 32.0) {
                p.write(&text, (LEFT + 32.0, y + 0.2), if i <= self.steps { look.text } else { look.muted });
            }
        }
    }

    fn draw_stage(&self, p: &Painter) {
        // 165 degrees, as CSS counts them.
        let (dx, dy) = (0.2588 * 302.2, 0.9659 * 302.2);
        let (x, y) = (STAGE / 2.0, HEIGHT / 2.0);
        let night = [(0.0, solid(0x2b150c)), (0.55, solid(0x1a100b)), (1.0, solid(0x0f0a08))];
        p.blend(area(0.0, 0.0, STAGE, HEIGHT), (x - dx, y - dy), (x + dx, y + dy), &night);
        for (color, (x, y), length, ahead) in [
            (0xe0561f, (300.0, 80.0), 14.0, 0.0),
            (0x7a2c10, (-20.0, 300.0), 18.0, 6.0),
            (0xa53a13, (260.0, 490.0), 21.0, 11.0),
        ] {
            let way = sway(self.clock + ahead, length);
            p.glow((x + 34.0 * way, y + 26.0 * way), 170.0 * (1.0 + 0.12 * way), solid(color).faded(0.55));
        }
        let waves = [(0xff9166, 0.13, 16.0, false), (0xc94e1c, 0.22, 22.0, true), (0x6c260c, 0.55, 28.0, false)];
        for (shape, (color, alpha, length, is_back)) in self.emblem.waves.iter().zip(waves) {
            let way = (self.clock / length).fract();
            let x = -STAGE * if is_back { way } else { 1.0 - way };
            p.within((x, 0.0), 1.0, (0.0, 0.0), 1.0, || p.fill_shape(shape, solid(color).faded(alpha)));
        }
        self.draw_emblem(p);
        let (name, version) = (&self.emblem.name, &self.emblem.version);
        p.write(name, ((STAGE - name.w) / 2.0, 306.0), WHITE);
        p.write(version, ((STAGE - version.w) / 2.0, 338.8), WHITE.faded(0.72));
    }

    fn draw_emblem(&self, p: &Painter) {
        let center = (160.0, 192.0);
        let (share, full) = (self.share.now, self.fill.now);
        p.glow((center.0, center.1 + 14.0), 92.0, solid(0x140600).faded(0.6));

        let ring = self.ring.now;
        p.within((0.0, 0.0), 0.94 + 0.06 * ring, center, ring, || {
            p.arc(center, 97.0, 0.0, 1.0, 2.6, WHITE.faded(0.13));
            p.arc(center, 97.0, 0.0, share, 2.6, WHITE);
        });

        // A small nod when it is done.
        let nod = 1.0 + 0.2 * self.tick.now * (1.0 - self.tick.now);
        p.within((0.0, 0.0), self.lion.now * nod, center, 1.0, || {
            // From a little below the lion to a little above it.
            let (foot, high) = (262.0, 140.0);
            let line = -0.04 + full * 1.08;
            let ends = ((0.0, foot - (line - 0.04) * high), (0.0, foot - (line + 0.04) * high));
            for (shape, color) in [(&self.emblem.lion, WHITE), (&self.emblem.face, LION)] {
                if full >= 1.0 {
                    p.fill_shape(shape, color);
                } else {
                    p.blend_shape(shape, ends.0, ends.1, &[(0.0, color), (1.0, color.faded(0.22))]);
                }
            }
        });

        let tick = self.tick.now;
        if tick > 0.0 {
            let spot = area(206.0, 238.0, 46.0, 46.0);
            p.within((0.0, 0.0), tick, spot.middle(), 1.0, || {
                p.fill(spot, 23.0, WHITE);
                let at = |x: f32, y: f32| (spot.x + x * 46.0 / 48.0, spot.y + y * 46.0 / 48.0);
                let line = [at(15.0, 25.0), at(21.5, 31.5), at(33.5, 18.0)];
                p.trail(&line, (tick - 0.4) / 0.6, 4.0, solid(0x0b0b0d));
            });
        }
    }
}

fn draw_sign(p: &Painter, sign: &Sign, ink: Color) {
    match sign.line {
        Some(width) => p.stroke_shape(&sign.shape, width, ink),
        None => p.fill_shape(&sign.shape, ink),
    }
}

/// The part of Markdown that release notes use: headings, lists and plain lines.
fn lay_out_notes(painter: &Painter, notes: &str, top: f32) -> Result<Notes> {
    let room = area(STAGE, top, WIDTH - STAGE, BOTTOM - BUTTON - 18.0 - top);
    let (mut pieces, mut y, mut text) = (Vec::new(), 0.0, String::new());
    let mut was_item = false;
    for line in notes.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let heading = line.strip_prefix('#').map(|rest| rest.trim_start_matches('#').trim());
        let item = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
        let words = plain(heading.or(item).unwrap_or(line));
        let inset = if item.is_some() { 18.0 } else { 0.0 };
        y += match (heading, item) {
            _ if y == 0.0 => 0.0,
            (Some(_), _) => 18.0,
            (_, Some(_)) if was_item => 7.0,
            _ => 6.0,
        };
        let set = painter.set_text(&words, if heading.is_some() { STRONG } else { NOTE }, INNER - inset)?;
        if item.is_some() {
            pieces.push(Piece { what: What::Dot, at: (LEFT + 1.0, y + 8.5), ink: Ink::Accent, block: 0 });
        }
        let high = set.h;
        text += &format!("{words}\n");
        pieces.push(Piece { what: What::Text(set, words), at: (LEFT + inset, y), ink: Ink::Text, block: 0 });
        y += high;
        was_item = item.is_some();
    }
    Ok(Notes { area: room, height: y + 12.0, pieces, text, at: Glide::new(0.0, 0.07) })
}

/// Without the signs for links, bold text and code.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some((before, link)) = rest.split_once('[') {
        let Some((words, after)) = link.split_once("](").and_then(|(w, a)| Some((w, a.split_once(')')?.1))) else {
            break;
        };
        out = out + before + words;
        rest = after;
    }
    (out + rest).replace("**", "").replace('`', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: &str = r"C:\Users\Somebody with a rather long name\AppData\Local\BraveRust";

    struct Case {
        painter: Painter,
        page: Page,
    }

    impl Case {
        fn new(start: Start, dark: bool) -> Self {
            let painter = Painter::new().unwrap();
            let page = Page::new(&painter, start, Palette::new(dark), false).unwrap();
            Self { painter, page }
        }

        fn press(&mut self, act: Act) -> Option<Order> {
            self.page.press(&self.painter, act)
        }

        fn tell(&mut self, news: News) -> Option<Order> {
            if !matches!(news, News::Step(_) | News::Failed(_)) {
                self.page.show_all_done(&self.painter);
            }
            self.page.tell(&self.painter, news)
        }

        fn wait(&mut self, seconds: f32) {
            for _ in 0..(seconds / 0.02) as usize {
                self.page.step(0.02);
            }
        }

        /// The colour at a place, `0xRRGGBB`, in a picture at `scale`.
        fn picture(&mut self, scale: f32) -> impl Fn(f32, f32) -> u32 + '_ {
            let size = ((WIDTH * scale) as i32, (HEIGHT * scale) as i32);
            self.painter.picture(size, scale, |p| self.page.draw(p)).unwrap();
            let pixels = self.painter.pixels();
            move |x, y| {
                let at = ((y * scale) as usize * size.0 as usize + (x * scale) as usize) * 4;
                u32::from_be_bytes([0, pixels[at + 2], pixels[at + 1], pixels[at]])
            }
        }
    }

    fn fresh() -> Start {
        Start { folder: LONG.into(), size_kb: 8800, ..Default::default() }
    }

    fn update(before: &str) -> Start {
        Start { before: Some(before.into()), has_data: true, notes: crate::notes::of("1.0.0"), ..fresh() }
    }

    fn removal() -> Start {
        Start { uninstall: true, ..update("1.0.0") }
    }

    const INSTALLED: News = News::Installed { was_running: false, has_engine: true };

    /// Every page there is, each with a name.
    fn every_page(dark: bool) -> Vec<(&'static str, Case)> {
        let make = |start: Start, steps: &dyn Fn(&mut Case)| {
            let mut case = Case::new(start, dark);
            steps(&mut case);
            case.wait(1.5);
            case
        };
        let done = |start: Start, news: News| {
            make(start, &|c| {
                c.press(Act::Begin);
                c.tell(news.clone());
            })
        };
        vec![
            ("welcome", make(fresh(), &|_| {})),
            ("welcome-where", make(fresh(), &|c| { c.press(Act::Where); })),
            ("welcome-back", make(Start { has_data: true, ..fresh() }, &|c| c.page.focus_next(true))),
            ("update", make(update("0.10.1"), &|_| {})),
            ("update-end", make(update("0.10.1"), &|c| c.page.scroll(f32::MAX))),
            ("update-short", make(Start { notes: "### Fixed\n- One thing", ..update("0.9.0") }, &|_| {})),
            ("again", make(update(VERSION), &|_| {})),
            ("older", make(update("99.0.0"), &|c| c.page.focus_next(false))),
            ("remove", make(removal(), &|_| {})),
            ("remove-data", make(removal(), &|c| { c.press(Act::Data); })),
            (
                "work",
                make(fresh(), &|c| {
                    c.press(Act::Begin);
                    c.tell(News::Step(Step::Register));
                }),
            ),
            (
                "work-remove",
                make(removal(), &|c| {
                    c.press(Act::Begin);
                    c.tell(News::Step(Step::Program));
                }),
            ),
            ("done", done(fresh(), INSTALLED)),
            ("done-update", done(update("1.0.0"), INSTALLED)),
            ("done-running", done(update("1.0.0"), News::Installed { was_running: true, has_engine: true })),
            ("done-removed", done(removal(), News::Removed { with_data: false })),
            ("missing", done(fresh(), News::Installed { was_running: false, has_engine: false })),
            (
                "fetching",
                make(fresh(), &|c| {
                    c.press(Act::Begin);
                    c.tell(News::Installed { was_running: false, has_engine: false });
                    c.press(Act::GetEngine);
                }),
            ),
            (
                "failed",
                done(
                    fresh(),
                    News::Failed(
                        "Windows or a security program does not allow writing to the program's folder. ".repeat(3),
                    ),
                ),
            ),
        ]
    }

    #[test]
    fn nothing_overlaps_or_is_cut_off() {
        let page = area(LEFT - 6.0, TOP - 4.0, INNER + 12.0, BOTTOM - TOP + 8.0);
        for (name, case) in every_page(true) {
            let nodes: Vec<Node> = case.page.nodes();
            assert!(nodes.iter().filter(|n| n.role == Role::Heading).count() == 1, "{name}: no headline");
            for n in &nodes {
                let is_window_button = matches!(n.key.as_deref(), Some("Close" | "Minimize"));
                let room = if is_window_button || n.id == 200 { area(STAGE, 0.0, WIDTH - STAGE, HEIGHT) } else { page };
                let is_inside = n.area.x >= room.x
                    && n.area.y >= room.y
                    && n.area.right() <= room.right()
                    && n.area.bottom() <= room.bottom();
                assert!(is_inside, "{name}: {:?} leaves the page: {:?}", n.name, n.area);
                assert!(n.area.w > 0.0 && n.area.h > 0.0, "{name}: {:?} has no size", n.name);
            }
            for (i, a) in nodes.iter().enumerate() {
                for b in &nodes[i + 1..] {
                    let (a, b, names) = (a.area, b.area, (&a.name, &b.name));
                    let apart = a.right() <= b.x + 0.5
                        || b.right() <= a.x + 0.5
                        || a.bottom() <= b.y + 0.5
                        || b.bottom() <= a.y + 0.5;
                    assert!(apart, "{name}: {names:?} overlap: {a:?} {b:?}");
                }
            }
        }
    }

    /// The window once flashed in the colours of an older version.
    #[test]
    fn the_first_picture_is_the_whole_page() {
        for dark in [true, false] {
            let mut case = Case::new(fresh(), dark);
            let paper = Palette::new(dark).paper.rgb;
            {
                let at = case.picture(1.0);
                assert_eq!((at(330.0, 5.0), at(840.0, 530.0), at(600.0, 430.0)), (paper, paper, paper));
                assert_eq!(at(680.0, 480.0), 0xc2451a, "the button is there");
                let stage = at(4.0, 4.0).to_be_bytes();
                assert!(stage[1] > stage[2] && stage[2] > stage[3], "rust and not purple: {stage:?}");
            }
            let first = case.painter.pixels().to_vec();
            case.wait(1.0);
            let _ = case.picture(1.0);
            let page = |pixels: &[u8]| {
                pixels.chunks(WIDTH as usize * 4).flat_map(|line| line[STAGE as usize * 4..].to_vec()).collect::<Vec<_>>()
            };
            assert!(page(&first) == page(case.painter.pixels()), "a second later nothing has changed");
        }
    }

    #[test]
    fn installs_with_what_was_ticked() {
        let mut case = Case::new(fresh(), true);
        assert_eq!(case.press(Act::Default), None);
        assert_eq!(case.press(Act::Begin), Some(Order::Install(Options { desktop_link: true })));
        assert_eq!(case.press(Act::Begin), None, "the button is gone");
        assert_eq!(case.tell(INSTALLED), Some(Order::MakeDefault), "as the user wanted");
        assert_eq!(case.page.view, View::Done);
        assert!(case.page.words().1.contains("Windows opened its settings"));
        assert_eq!(case.press(Act::MakeDefault), None, "it is not offered twice");
        assert_eq!(case.press(Act::Open), Some(Order::Open));

        let mut case = Case::new(fresh(), true);
        case.press(Act::Desktop);
        assert_eq!(case.press(Act::Begin), Some(Order::Install(Options { desktop_link: false })));
        assert_eq!(case.tell(INSTALLED), None);

        let mut case = Case::new(update("0.9.0"), true);
        assert_eq!(case.press(Act::Begin), Some(Order::Install(Options { desktop_link: false })));
    }

    #[test]
    fn deletes_data_only_when_ticked() {
        let mut case = Case::new(removal(), true);
        assert_eq!(case.press(Act::Begin), Some(Order::Uninstall { with_data: false }));
        let mut case = Case::new(removal(), true);
        case.press(Act::Data);
        assert_eq!(case.press(Act::Begin), Some(Order::Uninstall { with_data: true }));
        case.tell(News::Removed { with_data: true });
        assert_eq!(case.page.words().1, "Your data was deleted as well.");
    }

    #[test]
    fn helps_where_the_engine_is_missing() {
        let mut case = Case::new(fresh(), true);
        case.press(Act::Begin);
        case.tell(News::Installed { was_running: false, has_engine: false });
        assert_eq!((case.page.view, case.press(Act::GetEngine)), (View::Missing, Some(Order::GetEngine)));
        assert_eq!((case.page.view, case.press(Act::Open)), (View::Fetching, Some(Order::Open)));
        case.page.engine_is_missing(&case.painter);
        assert_eq!(case.page.view, View::Missing);
    }

    #[test]
    fn a_failure_can_be_tried_again() {
        let mut case = Case::new(fresh(), true);
        case.press(Act::Begin);
        case.tell(News::Step(Step::Finish));
        case.tell(News::Failed("The disk is full.".into()));
        assert_eq!(case.page.words().1, "The disk is full.");
        case.wait(2.0);
        assert_eq!(case.page.fill.now, 1.0, "the lion is whole again");
        assert!(matches!(case.press(Act::Begin), Some(Order::Install(_))));
        case.wait(2.0);
        assert_eq!((case.page.share.now, case.page.fill.now), (0.0, 0.0));
    }

    #[test]
    fn answers_to_mouse_and_keyboard() {
        let mut case = Case::new(fresh(), true);
        let button = case.page.control(Act::Begin).unwrap().area.middle();
        // Let go somewhere else, nothing happens.
        case.page.pointer_moved(Some(button));
        assert!(!case.page.pointer_down());
        case.page.pointer_moved(Some((400.0, 440.0)));
        assert_eq!(case.page.pointer_up(&case.painter), None);
        // The brand and the top move the window, the rest does not.
        for (at, moves) in [((100.0, 300.0), true), ((500.0, 10.0), true), ((500.0, 440.0), false), ((840.0, 10.0), false)] {
            case.page.pointer_moved(Some(at));
            assert_eq!(case.page.pointer_down(), moves, "{at:?}");
            case.page.pointer_moved(None);
            case.page.pointer_up(&case.painter);
        }
        assert_eq!(case.page.focus, Some(Act::Begin));
        let all: Vec<Act> = (0..6).map(|_| { case.page.focus_next(false); case.page.focus.unwrap() }).collect();
        assert_eq!(all, [Act::Minimize, Act::Close, Act::Desktop, Act::Default, Act::Where, Act::Begin]);
        case.page.focus_next(true);
        case.page.focus_next(true);
        assert_eq!(case.page.press_focused(&case.painter, false), None);
        assert!(!case.page.wants_default, "the return key ticks nothing");
        case.page.press_focused(&case.painter, true);
        assert!(case.page.wants_default);
        case.page.pointer_moved(Some(button));
        case.page.pointer_down();
        assert!(matches!(case.page.pointer_up(&case.painter), Some(Order::Install(_))));
    }

    #[test]
    fn long_notes_can_be_scrolled() {
        let mut case = Case::new(update("0.10.1"), true);
        let notes = case.page.notes.as_ref().unwrap();
        assert!(notes.most() > 100.0, "1.0.0 changed a lot");
        let handle = notes.handle().unwrap();
        case.page.pointer_moved(Some(handle.middle()));
        assert!(!case.page.pointer_down());
        case.page.pointer_moved(Some((handle.x, 2000.0)));
        let notes = case.page.notes.as_ref().unwrap();
        assert_eq!(notes.at.now, notes.most());
        assert!(notes.handle().unwrap().bottom() <= notes.area.bottom() + 0.01);
        case.page.pointer_up(&case.painter);
        case.page.scroll(f32::MIN);
        case.wait(1.0);
        assert_eq!(case.page.notes.as_ref().unwrap().at.now, 0.0);
        assert_eq!(plain("- **Bold** and `code` in [a link](https://x.y/z)[1]"), "- Bold and code in a link[1]");
    }

    /// Writes a picture of every page to the folder in `BRAVE_RUST_PICTURES`.
    #[test]
    #[ignore = "for looking at the pages"]
    fn pictures() {
        let folder = std::path::PathBuf::from(std::env::var("BRAVE_RUST_PICTURES").unwrap());
        for (look, dark, scale) in [("dark", true, 1.0), ("light", false, 1.0), ("large", true, 1.75)] {
            for (name, mut case) in every_page(dark) {
                let _ = case.picture(scale);
                let (w, h) = ((WIDTH * scale) as u32, (HEIGHT * scale) as u32);
                let mut file = b"BM".to_vec();
                for number in [54 + w * h * 4, 0, 54, 40, w, h.wrapping_neg(), 1 | (32 << 16), 0, w * h * 4, 0, 0, 0, 0] {
                    file.extend(number.to_le_bytes());
                }
                file.extend(case.painter.pixels());
                std::fs::write(folder.join(format!("{look}-{name}.bmp")), file).unwrap();
            }
        }
    }
}
