//! Where an address is typed. It is a field of Windows itself, with all that brings along:
//! other scripts and emoji, taking back, the clipboard, what blind people use. Only how it
//! looks is ours: it never draws anything.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Input::Ime::{
    ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow, CFS_POINT, COMPOSITIONFORM,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::Shell::DefSubclassProc;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateCaret, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, HideCaret, SendMessageW, SetCaretPos, ShowCaret, GWL_STYLE, WM_SETREDRAW,
    WS_VISIBLE,
};
use windows_core::HSTRING;

use super::kit::{Kit, Look, PLAIN};
use super::state::Suggestion;
use crate::draw::paint::{area, Canvas};
use crate::types::AutocompleteSuggestion;

const EM_GETSEL: u32 = 0xb0;
const EM_SETSEL: u32 = 0xb1;
const EM_REPLACESEL: u32 = 0xc2;
const WM_SETTEXT: u32 = 0x0c;
const CARET: f32 = 18.0;
const CF_UNICODETEXT: u32 = 13;

pub struct Field {
    pub window: HWND,
    /// The address bar is being typed in, or about to be.
    pub is_open: bool,
    /// What was typed, without what was completed. `None` until something is.
    pub typed: Option<String>,
    pub is_deleting: bool,
    pub found: Vec<AutocompleteSuggestion>,
    pub list: Vec<Suggestion>,
    pub chosen: usize,
    pub hover: Option<usize>,
    /// What was in it when last looked at, and what was selected.
    text: String,
    selection: (u32, u32),
    /// The end of the selection that moves.
    is_end_active: bool,
    scroll: f32,
    canvas: Option<Canvas>,
    /// A press selects whole words from this one on.
    words: Option<(u32, u32)>,
    anchor: u32,
}

/// Have Windows work on the field without drawing it. Only for where messages to the field
/// are dealt with.
pub fn unseen(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        // Told to draw again, Windows would also show a field that is hidden.
        if GetWindowLongW(window, GWL_STYLE) as u32 & WS_VISIBLE.0 == 0 {
            return DefSubclassProc(window, message, wparam, lparam);
        }
        DefSubclassProc(window, WM_SETREDRAW, WPARAM(0), LPARAM(0));
        let result = DefSubclassProc(window, message, wparam, lparam);
        DefSubclassProc(window, WM_SETREDRAW, WPARAM(1), LPARAM(0));
        result
    }
}

impl Field {
    pub fn new(window: HWND) -> Self {
        Self {
            window,
            is_open: false,
            typed: None,
            is_deleting: false,
            found: Vec::new(),
            list: Vec::new(),
            chosen: 0,
            hover: None,
            text: String::new(),
            selection: (0, 0),
            is_end_active: true,
            scroll: 0.0,
            canvas: None,
            words: None,
            anchor: 0,
        }
    }

    /// Start anew with an address.
    pub fn begin(&mut self, text: &str) {
        self.scroll = 0.0;
        self.found.clear();
        self.set(text);
        self.select(0, text.encode_utf16().count() as u32);
    }

    pub fn text(&self) -> String {
        self.text.clone()
    }

    fn units(&self) -> u32 {
        self.text.encode_utf16().count() as u32
    }

    /// Put a text there, with the caret behind it.
    pub fn set(&mut self, text: &str) {
        if self.text != text {
            self.text = text.to_string();
            let words = HSTRING::from(text);
            self.change(WM_SETTEXT, 0, words.as_ptr() as isize);
        }
        let end = self.units();
        self.select(end, end);
    }

    pub fn complete(&mut self, typed: &str, rest: &str) {
        self.set(&format!("{typed}{rest}"));
        let (from, to) = (typed.encode_utf16().count() as u32, self.units());
        // The caret stays where the typing is.
        self.select(to, from);
    }

    pub fn has_keyboard(&self) -> bool {
        unsafe { GetFocus() == self.window }
    }

    pub fn is_at_end(&self) -> bool {
        self.selection.0 == self.units()
    }

    /// The bar is at work, so it does not take this for something that the user did.
    fn change(&self, message: u32, wparam: usize, lparam: isize) {
        unsafe { SendMessageW(self.window, message, Some(WPARAM(wparam)), Some(LPARAM(lparam))) };
    }

    /// From an end that stays to one that moves.
    fn select(&mut self, from: u32, to: u32) {
        self.change(EM_SETSEL, from as usize, to as isize);
        self.selection = (from.min(to), from.max(to));
        self.is_end_active = to >= from;
    }

    pub fn select_all(&mut self) {
        let end = self.units();
        self.select(0, end);
    }

    /// Look what Windows has made of it. The text, if it is another one.
    pub fn look(&mut self) -> Option<String> {
        let (mut from, mut to) = (0u32, 0u32);
        unsafe {
            DefSubclassProc(self.window, EM_GETSEL, WPARAM(&raw mut from as usize), LPARAM(&raw mut to as isize));
        }
        if (from, to) != self.selection {
            self.is_end_active = from == self.selection.0 || to != self.selection.1;
            self.selection = (from, to);
        }
        let length = unsafe { GetWindowTextLengthW(self.window) };
        let mut units = vec![0u16; length.max(0) as usize + 1];
        let length = unsafe { GetWindowTextW(self.window, &mut units) };
        let text = String::from_utf16_lossy(&units[..length.max(0) as usize]);
        if text == self.text {
            return None;
        }
        self.text.clone_from(&text);
        Some(text)
    }

    /// Put in what was copied, all of it on one line.
    pub fn paste(&self) {
        let Some(text) = copied(self.window) else {
            return;
        };
        let line: String = text.trim_matches(['\r', '\n']).chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
        let words = HSTRING::from(line);
        unseen(self.window, EM_REPLACESEL, WPARAM(1), LPARAM(words.as_ptr() as isize));
    }

    /// Take away the word before the caret.
    pub fn delete_word(&mut self) {
        if self.selection.0 == self.selection.1 {
            let units: Vec<u16> = self.text.encode_utf16().collect();
            let end = self.selection.0 as usize;
            let is_gap = |u: u16| !char::from_u32(u32::from(u)).is_some_and(char::is_alphanumeric);
            let mut at = end.min(units.len());
            while at > 0 && is_gap(units[at - 1]) {
                at -= 1;
            }
            while at > 0 && !is_gap(units[at - 1]) {
                at -= 1;
            }
            self.select(end as u32, at as u32);
        }
        let nothing = HSTRING::new();
        unseen(self.window, EM_REPLACESEL, WPARAM(1), LPARAM(nothing.as_ptr() as isize));
    }

    // ------------------------------------------------------------------ the mouse

    fn unit_at(&self, kit: &Kit, x: f32) -> u32 {
        let text = kit.painter.set_text(&self.text, PLAIN, 1e6).ok();
        text.map_or(0, |t| t.unit_at(x - PAD + self.scroll)).min(self.units())
    }

    fn word_at(&self, unit: u32) -> (u32, u32) {
        let units: Vec<u16> = self.text.encode_utf16().collect();
        let kind = |u: u16| char::from_u32(u32::from(u)).map_or(true, char::is_alphanumeric);
        let at = (unit as usize).min(units.len().saturating_sub(1));
        let Some(own) = units.get(at).map(|u| kind(*u)) else {
            return (0, 0);
        };
        let from = units[..at].iter().rposition(|u| kind(*u) != own).map_or(0, |i| i + 1);
        let to = units[at..].iter().position(|u| kind(*u) != own).map_or(units.len(), |i| at + i);
        (from as u32, to as u32)
    }

    pub fn mouse_down(&mut self, kit: &Kit, x: f32, clicks: u32, is_on: bool) {
        let unit = self.unit_at(kit, x);
        self.words = None;
        match clicks {
            1 if is_on => {
                self.anchor = if self.is_end_active { self.selection.0 } else { self.selection.1 };
                self.select(self.anchor, unit);
            }
            1 => {
                self.anchor = unit;
                self.select(unit, unit);
            }
            2 => {
                let word = self.word_at(unit);
                self.words = Some(word);
                self.select(word.0, word.1);
            }
            _ => self.select_all(),
        }
    }

    pub fn mouse_dragged(&mut self, kit: &Kit, x: f32) {
        let unit = self.unit_at(kit, x);
        match self.words {
            Some((from, to)) => {
                let word = self.word_at(unit);
                if unit < from { self.select(to, word.0) } else { self.select(from, word.1.max(to)) }
            }
            None => self.select(self.anchor, unit),
        }
    }

    // ------------------------------------------------------------------ drawing

    /// Draw it and put the caret where it belongs.
    pub fn draw(&mut self, kit: &Kit, look: &Look, hint: &str, size: (i32, i32)) {
        if size.0 <= 0 || size.1 <= 0 {
            return;
        }
        if self.canvas.as_ref().is_none_or(|c| c.size() != size) {
            self.canvas = Canvas::new(size).ok();
        }
        let scale = kit.scale.get();
        let (w, h) = (size.0 as f32 / scale, size.1 as f32 / scale);
        let Ok(text) = kit.painter.set_text(&self.text, PLAIN, 1e6) else {
            return;
        };
        let (from, to) = self.selection;
        let caret = text.x_of(if self.is_end_active { to } else { from });
        let room = (w - PAD * 2.0).max(10.0);
        self.scroll = self.scroll.clamp((caret - room).max(0.0), caret.max(0.0)).min((text.w - room).max(0.0));
        let start = kit.snap(PAD - self.scroll);
        let Some(canvas) = &self.canvas else {
            return;
        };
        let drawn = kit.painter.draw_on(canvas, scale, |p| {
            p.fill(area(0.0, 0.0, w, h), 0.0, look.raised);
            p.clipped(area(PAD - 1.0, 0.0, room + 2.0, h), || {
                if to > from {
                    let (left, right) = (start + text.x_of(from), start + text.x_of(to));
                    p.fill(area(left, (h - 20.0) / 2.0, right - left, 20.0), 3.0, look.accent.faded(0.35));
                }
                if self.text.is_empty() {
                    kit.write(hint, PLAIN, area(PAD, 0.0, room, h), look.muted);
                } else {
                    p.write(&text, (start, kit.snap((h - text.h) / 2.0)), look.text);
                }
            });
        });
        if drawn.is_err() {
            return;
        }
        unsafe {
            let _ = HideCaret(Some(self.window));
            let dc = GetDC(Some(self.window));
            canvas.show(dc, RECT { left: 0, top: 0, right: size.0, bottom: size.1 });
            ReleaseDC(Some(self.window), dc);
            let _ = SetCaretPos(((start + caret) * scale).round() as i32, ((h - CARET) / 2.0 * scale).round() as i32);
            let _ = ShowCaret(Some(self.window));
        }
    }

    /// A caret of our size instead of the one that Windows has just made.
    pub fn make_caret(&self, scale: f32) {
        let _ = unsafe { CreateCaret(self.window, None, scale.round().max(1.0) as i32, (CARET * scale).round() as i32) };
        let _ = unsafe { ShowCaret(Some(self.window)) };
    }

    /// Where other scripts show what is being put together.
    pub fn place_composing(&self, kit: &Kit) {
        let Ok(text) = kit.painter.set_text(&self.text, PLAIN, 1e6) else {
            return;
        };
        let scale = kit.scale.get();
        let x = PAD - self.scroll + text.x_of(self.selection.0);
        let place = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT { x: (x * scale) as i32, y: (5.0 * scale) as i32 },
            ..Default::default()
        };
        unsafe {
            let context = ImmGetContext(self.window);
            let _ = ImmSetCompositionWindow(context, &place);
            let _ = ImmReleaseContext(self.window, context);
        }
    }
}

/// From the edge of the field to its text.
const PAD: f32 = 6.0;

fn copied(window: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(window)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|data| {
            let memory = windows::Win32::Foundation::HGLOBAL(data.0);
            let start = GlobalLock(memory).cast::<u16>();
            if start.is_null() {
                return None;
            }
            // Nobody copies longer addresses than this on purpose.
            let length = (0..65_536).take_while(|i| *start.add(*i) != 0).count();
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, length));
            let _ = GlobalUnlock(memory);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}
