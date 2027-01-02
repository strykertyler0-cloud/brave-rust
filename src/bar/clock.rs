//! Tells a window when to draw the next picture of something that moves, in step with the
//! display. Nothing of it runs while everything stands still.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread::Thread;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Pace {
    Still,
    /// Small things that go round and round.
    Calm,
    Full,
    Over,
}

struct Shared {
    pace: AtomicU8,
    /// The last message was not read yet.
    is_pending: AtomicBool,
}

pub struct Clock {
    shared: Arc<Shared>,
    thread: Option<Thread>,
    window: isize,
    message: u32,
}

impl Clock {
    /// `window` gets `message` each time.
    pub fn new(window: HWND, message: u32) -> Self {
        let shared = Shared { pace: AtomicU8::new(Pace::Still as u8), is_pending: AtomicBool::new(false) };
        Self { shared: Arc::new(shared), thread: None, window: window.0 as isize, message }
    }

    pub fn set(&mut self, pace: Pace) {
        let before = self.shared.pace.swap(pace as u8, Ordering::AcqRel);
        if before == pace as u8 || before != Pace::Still as u8 {
            return;
        }
        match &self.thread {
            Some(thread) => thread.unpark(),
            None => {
                let (shared, window, message) = (self.shared.clone(), self.window, self.message);
                let started = std::thread::Builder::new().name("pictures".to_string()).spawn(move || run(&shared, window, message));
                self.thread = started.ok().map(|t| t.thread().clone());
            }
        }
    }

    /// The message was read.
    pub fn heard(&self) {
        self.shared.is_pending.store(false, Ordering::Release);
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        self.shared.pace.store(Pace::Over as u8, Ordering::Release);
        if let Some(thread) = &self.thread {
            thread.unpark();
        }
    }
}

fn run(shared: &Shared, window: isize, message: u32) {
    loop {
        let pace = shared.pace.load(Ordering::Acquire);
        if pace == Pace::Over as u8 {
            return;
        }
        if pace == Pace::Still as u8 {
            std::thread::park();
            continue;
        }
        if pace == Pace::Calm as u8 {
            std::thread::sleep(Duration::from_millis(24));
        }
        // Without a display there is nothing to be in step with.
        if unsafe { DwmFlush() }.is_err() {
            std::thread::sleep(Duration::from_millis(15));
        }
        if !shared.is_pending.swap(true, Ordering::AcqRel) {
            let window = HWND(window as *mut c_void);
            if unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) }.is_err() {
                shared.is_pending.store(false, Ordering::Release);
            }
        }
    }
}
