//! The window of the installer. Everything in it is drawn by the program itself, so it is
//! complete the moment it appears, also where the engine for websites is missing.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::rc::Rc;
use std::time::{Duration, Instant};

use tao::dpi::{PhysicalPosition, PhysicalSize};
use tao::event::{ElementState, Event, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::keyboard::Key;
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Theme, Window, WindowBuilder};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    GetDC, GetSysColor, ReleaseDC, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, HDC,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, WM_ERASEBKGND, WM_GETOBJECT,
    WM_NCDESTROY,
};
use windows_core::BOOL;

use super::access::{Access, Wish};
use super::page::{News, Order, Page, Palette, Start, HEIGHT, WIDTH};
use super::paint::{self, Painter};
use super::{Installed, Mode, Step, VERSION};
use crate::ui::look;
use crate::webview::{self, Appearance};
use crate::notes;

/// How long one step takes when nothing is really done.
const REHEARSED_STEP: Duration = Duration::from_millis(120);
/// Each step stays long enough to be read, however fast it was.
const STEP: Duration = Duration::from_millis(430);
/// Between two pictures while only the lights and waves move, which they do slowly.
const CALM_FRAME: Duration = Duration::from_millis(33);
/// The shortest time between two pictures, on the fastest displays.
const FRAME: Duration = Duration::from_millis(6);
/// One notch of the mouse wheel.
const NOTCH: f32 = 64.0;

enum Wake {
    Wish(Wish),
    News(News),
}

/// What Windows asks for directly: the picture and what it shows.
struct Shown {
    painter: RefCell<Painter>,
    access: Access,
}

struct Setup {
    window: Window,
    shown: Rc<Shown>,
    page: Page,
    proxy: EventLoopProxy<Wake>,
    rehearse: bool,
    news: VecDeque<News>,
    /// The next of the news waits until then.
    hold: Instant,
    drawn: Instant,
    /// When the next picture is due, if there is one to come.
    next: Option<Instant>,
    has_focus: bool,
    is_busy: bool,
    is_done: bool,
    exit_code: i32,
}

/// Show the window until it is closed and return the exit code.
pub fn run(mode: &Mode) -> windows_core::Result<i32> {
    paint::warm_up();
    let mut event_loop = EventLoopBuilder::<Wake>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(if mode.uninstall { "Remove Brave Rust" } else { "Brave Rust Setup" })
        .with_decorations(false)
        .with_resizable(false)
        // Room for a resize border, which Windows paints white where nothing can be resized.
        .with_undecorated_shadow(false)
        .with_visible(false)
        .build(&event_loop)
        .map_err(|_| windows_core::Error::from_thread())?;
    place(&window);
    let dark = window.theme() == Theme::Dark;
    webview::apply_window_polish(&window, Appearance { dark, is_private: false, shades: look::of("", dark) });
    webview::hide_window_outline(&window);
    let mut painter = Painter::new()?;

    let page = Page::new(&painter, start_state(mode), palette(dark), !is_animated())?;
    draw(&mut painter, &window, &page)?;
    let proxy = event_loop.create_proxy();
    let wishes = event_loop.create_proxy();
    let hwnd = HWND(window.hwnd() as *mut c_void);
    let access = Access::new(hwnd, move |wish| {
        let _ = wishes.send_event(Wake::Wish(wish));
    });
    access.show(page.nodes(), scale_of(&window));
    let shown = Rc::new(Shown { painter: RefCell::new(painter), access });
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(on_message), 1, Rc::into_raw(shown.clone()) as usize);
    }
    window.set_visible(true);

    let now = Instant::now();
    let mut setup = Setup {
        window,
        shown,
        page,
        proxy,
        rehearse: mode.rehearse.is_some(),
        news: VecDeque::new(),
        hold: now,
        drawn: now,
        next: Some(now),
        has_focus: true,
        is_busy: false,
        is_done: false,
        // Closing the window early means that nothing was installed.
        exit_code: 2,
    };
    let mut has_shift = false;
    event_loop.run_return(|event, _, control_flow| {
        match event {
            Event::UserEvent(Wake::News(news)) => setup.news.push_back(news),
            Event::UserEvent(Wake::Wish(wish)) => setup.change(|page, painter| match wish {
                Wish::Press(act) => page.press(painter, act),
                Wish::Focus(act) => {
                    page.set_focus(act);
                    None
                }
            }),
            Event::WindowEvent { event: WindowEvent::ModifiersChanged(keys), .. } => has_shift = keys.shift_key(),
            Event::WindowEvent { event, .. } => setup.on_window_event(&event, has_shift),
            Event::MainEventsCleared => setup.go_on(),
            _ => {}
        }
        let waits = (!setup.news.is_empty()).then_some(setup.hold);
        *control_flow = match (setup.next, waits) {
            _ if setup.is_done => ControlFlow::Exit,
            (Some(a), Some(b)) => ControlFlow::WaitUntil(a.min(b)),
            (Some(at), None) | (None, Some(at)) => ControlFlow::WaitUntil(at),
            (None, None) => ControlFlow::Wait,
        };
    });
    setup.window.set_visible(false);
    Ok(setup.exit_code)
}

/// In the middle of the screen, and smaller where it would not fit.
fn place(window: &Window) {
    let Some(screen) = window.current_monitor() else {
        return;
    };
    let (all, scale) = (screen.size(), screen.scale_factor());
    let fits = (f64::from(all.width) / f64::from(WIDTH)).min(f64::from(all.height) / f64::from(HEIGHT)) * 0.92;
    let scale = scale.min(fits);
    let size = PhysicalSize::new(f64::from(WIDTH) * scale, f64::from(HEIGHT) * scale).cast::<u32>();
    window.set_inner_size(size);
    window.set_outer_position(PhysicalPosition::new(
        screen.position().x + (all.width as i32 - size.width as i32) / 2,
        screen.position().y + ((all.height as i32 - size.height as i32) / 2 - (20.0 * scale) as i32).max(0),
    ));
}

fn scale_of(window: &Window) -> f32 {
    (window.inner_size().width as f32 / WIDTH).max(0.1)
}

fn draw(painter: &mut Painter, window: &Window, page: &Page) -> windows_core::Result<()> {
    let size = window.inner_size();
    painter.picture((size.width as i32, size.height as i32), scale_of(window), |p| page.draw(p))
}

fn palette(dark: bool) -> Palette {
    let mut contrast =
        HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    let asked = unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, contrast.cbSize, Some((&raw mut contrast).cast()), Default::default())
    };
    if asked.is_err() || !contrast.dwFlags.contains(HCF_HIGHCONTRASTON) {
        return Palette::new(dark);
    }
    let kinds = [COLOR_WINDOW, COLOR_WINDOWTEXT, COLOR_HOTLIGHT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT];
    // Windows puts blue first.
    Palette::of_contrast(kinds.map(|kind| unsafe { GetSysColor(kind) }.swap_bytes() >> 8))
}

/// Whether the user wants things to move.
fn is_animated() -> bool {
    let mut on = BOOL(1);
    let _ = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), Default::default())
    };
    on.as_bool()
}

fn start_state(mode: &Mode) -> Start {
    let places = super::Places::find().ok();
    let (before, has_data) = match mode.rehearse.clone() {
        Some(before) => (Some(before.clone()).filter(|v| !v.is_empty()), !before.is_empty()),
        None => (super::installed_version(), crate::config::AppConfig::with_portable(false).db_path().exists()),
    };
    let size = std::env::current_exe().and_then(std::fs::metadata).map_or(0, |m| m.len());
    Start {
        uninstall: mode.uninstall,
        before,
        folder: places.map(|p| p.folder.display().to_string()).unwrap_or_default(),
        size_kb: size / 1024,
        has_data,
        notes: notes::of(VERSION),
    }
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    shown: usize,
) -> LRESULT {
    let shown = shown as *const Shown;
    match message {
        WM_ERASEBKGND => {
            if let Ok(painter) = (*shown).painter.try_borrow() {
                painter.show(HDC(wparam.0 as *mut c_void));
            }
            return LRESULT(1);
        }
        WM_GETOBJECT => {
            if let Some(answer) = (*shown).access.answer(wparam, lparam) {
                return answer;
            }
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(on_message), 1);
            drop(Rc::from_raw(shown));
        }
        _ => {}
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

impl Setup {
    /// Something happened to the page, which is then drawn anew.
    fn change(&mut self, change: impl FnOnce(&mut Page, &Painter) -> Option<Order>) {
        let order = change(&mut self.page, &self.shown.painter.borrow());
        self.touch();
        if let Some(order) = order {
            self.obey(order);
        }
    }

    fn touch(&mut self) {
        self.next = Some(self.next.map_or(self.drawn + FRAME, |next| next.min(self.drawn + FRAME)));
        self.shown.access.show(self.page.nodes(), scale_of(&self.window));
    }

    fn on_window_event(&mut self, event: &WindowEvent, has_shift: bool) {
        match event {
            WindowEvent::CloseRequested => self.close(),
            WindowEvent::Resized(_) | WindowEvent::Moved(_) => self.touch(),
            WindowEvent::ThemeChanged(theme) => {
                self.page.set_palette(palette(*theme == Theme::Dark));
                self.touch();
            }
            WindowEvent::Focused(is_focused) => {
                self.has_focus = *is_focused;
                self.touch();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let scale = scale_of(&self.window);
                self.page.pointer_moved(Some((position.x as f32 / scale, position.y as f32 / scale)));
                self.redraw_if_moving();
            }
            WindowEvent::CursorLeft { .. } => {
                self.page.pointer_moved(None);
                self.redraw_if_moving();
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                if *state == ElementState::Released {
                    self.change(Page::pointer_up);
                } else if self.page.pointer_down() {
                    let _ = self.window.drag_window();
                } else {
                    self.touch();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let by = match delta {
                    MouseScrollDelta::LineDelta(_, lines) => lines * NOTCH,
                    MouseScrollDelta::PixelDelta(by) => by.y as f32 / scale_of(&self.window),
                    _ => 0.0,
                };
                self.page.scroll(-by);
                self.redraw_if_moving();
            }
            WindowEvent::KeyboardInput {
                event: KeyEvent { logical_key, state: ElementState::Pressed, repeat, .. }, ..
            } => self.on_key(logical_key, *repeat, has_shift),
            _ => {}
        }
    }

    fn on_key(&mut self, key: &Key, is_held: bool, has_shift: bool) {
        match key {
            Key::Escape => self.close(),
            Key::Tab => self.page.focus_next(has_shift),
            Key::ArrowDown => self.page.scroll(40.0),
            Key::ArrowUp => self.page.scroll(-40.0),
            Key::PageDown => self.page.scroll_page(1.0),
            Key::PageUp => self.page.scroll_page(-1.0),
            Key::Home => self.page.scroll(f32::MIN),
            Key::End => self.page.scroll(f32::MAX),
            // Held down, it would press the button of the next page as well.
            Key::Enter | Key::Space if !is_held => {
                let is_space = *key == Key::Space;
                return self.change(|page, painter| page.press_focused(painter, is_space));
            }
            _ => return,
        }
        self.touch();
    }

    fn redraw_if_moving(&mut self) {
        if self.page.is_moving() {
            self.next = Some(self.next.map_or(self.drawn + FRAME, |next| next.min(self.drawn + FRAME)));
        }
    }

    /// Everything that has its time: the news and the next picture.
    fn go_on(&mut self) {
        let now = Instant::now();
        if now >= self.hold {
            if let Some(news) = self.news.pop_front() {
                self.hold = now + STEP;
                self.read_news(news);
            }
        }
        if self.next.is_some_and(|next| now >= next) {
            self.draw(now);
        }
    }

    fn read_news(&mut self, news: News) {
        let is_end = matches!(news, News::Installed { .. } | News::Removed { .. });
        // Before it says so, the last step is ticked as well.
        if is_end && self.is_busy {
            self.is_busy = false;
            self.exit_code = 0;
            self.page.show_all_done(&self.shown.painter.borrow());
            self.news.push_front(news);
            return self.touch();
        }
        if let News::Failed(message) = &news {
            crate::log_error!("setup: {message}");
            (self.is_busy, self.exit_code) = (false, 1);
        }
        self.change(|page, painter| page.tell(painter, news));
    }

    fn draw(&mut self, now: Instant) {
        // After a pause, things go on from where they were.
        self.page.step((now - self.drawn).as_secs_f32().min(0.05));
        self.drawn = now;
        if self.window.is_minimized() {
            self.next = None;
            return;
        }
        let is_drawn = draw(&mut self.shown.painter.borrow_mut(), &self.window, &self.page);
        if let Err(e) = is_drawn {
            crate::log_error!("setup: not drawn: {e}");
        }
        let hwnd = HWND(self.window.hwnd() as *mut c_void);
        unsafe {
            let dc = GetDC(Some(hwnd));
            self.shown.painter.borrow().show(dc);
            ReleaseDC(Some(hwnd), dc);
        }
        self.next = if self.page.is_moving() {
            // In step with the display, if there is one.
            let in_step = unsafe { DwmFlush() }.is_ok();
            Some(now + if in_step { FRAME } else { CALM_FRAME / 2 })
        } else {
            // Nobody looks at the waves while another window is in use.
            (self.page.is_alive() && self.has_focus).then(|| now + CALM_FRAME)
        };
    }

    /// Half an installation is worse than none, so the window waits for its end.
    fn close(&mut self) {
        self.is_done |= !self.is_busy;
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Minimize => self.window.set_minimized(true),
            Order::Close => self.close(),
            Order::Install(options) => {
                let done = |i: Installed| News::Installed {
                    was_running: i.was_running,
                    has_engine: !webview::engine_version().is_empty(),
                };
                self.start(done, Installed { was_running: false }, move |on_step| {
                    super::install(options, on_step)
                });
            }
            Order::Uninstall { with_data } => {
                let done = move |()| News::Removed { with_data };
                self.start(done, (), move |on_step| super::uninstall(with_data, on_step));
            }
            Order::Open if self.rehearse => self.is_done = true,
            Order::Open if webview::engine_version().is_empty() => {
                self.change(|page, painter| {
                    page.engine_is_missing(painter);
                    None
                });
            }
            Order::Open => match super::open_browser() {
                Ok(()) => self.is_done = true,
                Err(message) => self.news.push_back(News::Failed(message)),
            },
            Order::MakeDefault | Order::GetEngine if self.rehearse => {}
            Order::MakeDefault => super::choose_default_browser(),
            Order::GetEngine => {
                webview::open_file(std::path::Path::new(super::RUNTIME_PAGE));
            }
        }
    }

    /// Do the work on a thread of its own, so that the window keeps moving.
    fn start<T: Send + 'static>(
        &mut self,
        done: impl FnOnce(T) -> News + Send + 'static,
        rehearsed: T,
        work: impl FnOnce(&dyn Fn(Step)) -> Result<T, String> + Send + 'static,
    ) {
        self.is_busy = true;
        let (proxy, rehearse) = (self.proxy.clone(), self.rehearse);
        std::thread::spawn(move || {
            let tell = |news| {
                let _ = proxy.send_event(Wake::News(news));
            };
            let on_step = |step| tell(News::Step(step));
            let result = if rehearse {
                for step in Step::ALL {
                    on_step(step);
                    std::thread::sleep(REHEARSED_STEP);
                }
                Ok(rehearsed)
            } else {
                super::with_com(|| work(&on_step))
            };
            tell(result.map_or_else(News::Failed, done));
        });
    }
}
