//! Something to do while this thread waits for the engine: waiting, it only reads messages.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;

use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP, WM_NCDESTROY};

const WM_MEANWHILE: u32 = WM_APP + 0x3a1;
const ID: usize = 3;

thread_local! {
    static WAITING: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

fn work() {
    let waiting = WAITING.take();
    if let Some(work) = waiting {
        work();
    }
}

pub struct Meanwhile<T> {
    window: HWND,
    result: Rc<Cell<Option<T>>>,
}

impl<T: 'static> Meanwhile<T> {
    pub fn new(window: &Window, make: impl FnOnce() -> T + 'static) -> Self {
        let result = Rc::new(Cell::new(None));
        let made = Rc::clone(&result);
        WAITING.set(Some(Box::new(move || made.set(Some(make())))));
        Self { window: HWND(window.hwnd() as *mut c_void), result }
    }

    /// Do it as soon as messages are read.
    pub fn start(&self) {
        unsafe {
            let _ = SetWindowSubclass(self.window, Some(on_message), ID, 0);
            let _ = PostMessageW(Some(self.window), WM_MEANWHILE, WPARAM(0), LPARAM(0));
        }
    }

    /// What came of it. Done now if there was no time until here.
    pub fn finish(self) -> T {
        work();
        unsafe {
            let _ = RemoveWindowSubclass(self.window, Some(on_message), ID);
        }
        self.result.take().expect("it was done")
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match message {
        WM_MEANWHILE => {
            work();
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(on_message), ID);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}
