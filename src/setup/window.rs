//! The window of the installer. It is drawn by the engine with the browser's own styles,
//! so it looks and behaves like the browser it installs.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Theme, Window, WindowBuilder};

use super::{Installed, Look, Mode, Options, Step, VERSION};
use crate::types::TOOLBAR_HEIGHT;
use crate::webview::{self, Appearance, ChildWebView, WebViewProfilePool};
use crate::{notes, ui};

const WIDTH: f64 = 900.0;
const HEIGHT: f64 = 600.0;
/// `--sidebar-w` in `setup.css`.
const SIDEBAR: f64 = 200.0;
const INSET: f64 = 6.0;
const CORNER: f64 = 8.0;
/// How long one step takes when nothing is really done.
const REHEARSED_STEP: Duration = Duration::from_millis(350);

/// What the page asks for.
#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum Command {
    Ready,
    Drag,
    Minimize,
    Close,
    Install { options: Options, look: Option<Look> },
    Uninstall { with_data: bool },
    Open,
    MakeDefault,
    /// The page switched between light and dark.
    Theme { theme: String },
}

/// What the page is told.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum News {
    Step { step: Step },
    Installed { was_running: bool },
    Removed { with_data: bool },
    Failed { message: String },
}

/// What the page needs to know from the start.
#[derive(Serialize)]
struct Start<'a> {
    uninstall: bool,
    version: &'a str,
    /// The version that is installed now.
    before: Option<String>,
    folder: String,
    size_kb: u64,
    /// There are settings from an earlier installation, which are kept.
    has_data: bool,
    has_desktop_link: bool,
    notes: &'a str,
}

enum Wake {
    Command(Command),
    News(News),
}

struct Setup {
    window: Window,
    page: Option<ChildWebView>,
    proxy: EventLoopProxy<Wake>,
    rehearse: bool,
    is_busy: bool,
    is_done: bool,
    exit_code: i32,
}

/// Show the window until it is closed and return the exit code. `None` when the engine
/// cannot draw it.
pub fn run(mode: &Mode) -> Option<i32> {
    // The engine wants a folder to work in, which goes away with the window.
    let scratch = std::env::temp_dir().join(format!("brave-rust-setup-{}", std::process::id()));
    let pool = WebViewProfilePool::start(scratch.clone());
    let exit_code = show(mode, pool);
    // The engine lets go of its files a moment after the window is gone.
    for _ in 0..20 {
        if !scratch.exists() || std::fs::remove_dir_all(&scratch).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    exit_code
}

fn show(mode: &Mode, mut pool: WebViewProfilePool) -> Option<i32> {
    let mut event_loop = EventLoopBuilder::<Wake>::with_user_event().build();
    let size = LogicalSize::new(WIDTH, HEIGHT);
    let window = WindowBuilder::new()
        .with_title(if mode.uninstall { "Remove Brave Rust" } else { "Brave Rust Setup" })
        .with_decorations(false)
        .with_resizable(false)
        .with_inner_size(size)
        .with_visible(false)
        .build(&event_loop)
        .ok()?;
    if let Some(screen) = window.current_monitor() {
        let (all, scale) = (screen.size().to_logical::<f64>(screen.scale_factor()), screen.scale_factor());
        let at = screen.position().to_logical::<f64>(scale);
        window.set_outer_position(LogicalPosition::new(
            at.x + (all.width - WIDTH) / 2.0,
            at.y + ((all.height - HEIGHT) / 2.0 - 20.0).max(0.0),
        ));
    }
    let look = appearance(window.theme() == Theme::Dark);
    webview::apply_window_polish(&window, look);
    let top = f64::from(TOOLBAR_HEIGHT);
    let page = (SIDEBAR, top, WIDTH - SIDEBAR - INSET, HEIGHT - top - INSET);
    webview::sketch::begin_plain(&window, look, page, CORNER);
    window.set_visible(true);

    let proxy = event_loop.create_proxy();
    let html = ui::render_setup_page(&start_state(mode)).ok()?;
    let ipc = proxy.clone();
    let view = ChildWebView::create_chrome(
        &window,
        &mut pool,
        look,
        webview::make_logical_rect(0.0, 0.0, WIDTH, HEIGHT),
        move || html.clone(),
        std::sync::Arc::new(|| None),
        move |raw| {
            if let Ok(command) = serde_json::from_str(&raw) {
                let _ = ipc.send_event(Wake::Command(command));
            }
        },
        |_| {},
    )
    .ok()?;

    let mut setup = Setup {
        window,
        page: Some(view),
        proxy,
        rehearse: mode.rehearse.is_some(),
        is_busy: false,
        is_done: false,
        // Closing the window early means that nothing was installed.
        exit_code: 2,
    };
    event_loop.run_return(|event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(Wake::Command(command)) => setup.obey(command),
            Event::UserEvent(Wake::News(news)) => setup.tell(&news),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => setup.close(),
            Event::WindowEvent { event: WindowEvent::ScaleFactorChanged { .. }, .. } => {
                if let Some(page) = &setup.page {
                    let _ = page.set_bounds(webview::make_logical_rect(0.0, 0.0, WIDTH, HEIGHT));
                }
            }
            _ => {}
        }
        if setup.is_done {
            setup.window.set_visible(false);
            setup.page = None;
            *control_flow = ControlFlow::Exit;
        }
    });
    Some(setup.exit_code)
}

fn appearance(dark: bool) -> Appearance {
    Appearance { dark, is_private: false, tint: None }
}

fn start_state(mode: &Mode) -> Start<'static> {
    let places = super::Places::find().ok();
    let has_data = crate::config::AppConfig::with_portable(false).db_path().exists();
    let (before, has_data) = match mode.rehearse.clone() {
        Some(before) => (Some(before.clone()).filter(|v| !v.is_empty()), !before.is_empty()),
        None => (super::installed_version(), has_data),
    };
    let size = std::env::current_exe().and_then(std::fs::metadata).map_or(0, |m| m.len());
    Start {
        uninstall: mode.uninstall,
        version: VERSION,
        before,
        folder: places.as_ref().map(|p| p.folder.display().to_string()).unwrap_or_default(),
        size_kb: size / 1024,
        has_data,
        has_desktop_link: places.and_then(|p| p.desktop).is_some_and(|link| link.exists()),
        notes: notes::of(VERSION),
    }
}

impl Setup {
    fn tell(&mut self, news: &News) {
        match news {
            News::Step { .. } => {}
            News::Installed { .. } | News::Removed { .. } => {
                (self.is_busy, self.exit_code) = (false, 0);
            }
            News::Failed { message } => {
                crate::log_error!("setup: {message}");
                (self.is_busy, self.exit_code) = (false, 1);
            }
        }
        if let (Some(page), Ok(script)) = (&self.page, ui::setup_event_script(news)) {
            let _ = page.evaluate_script(&script);
        }
    }

    /// Half an installation is worse than none, so the window waits for its end.
    fn close(&mut self) {
        self.is_done |= !self.is_busy;
    }

    fn obey(&mut self, command: Command) {
        match command {
            Command::Ready => {
                webview::sketch::end(&self.window);
                if let Some(page) = &self.page {
                    let _ = page.focus();
                }
            }
            Command::Drag => {
                let _ = self.window.drag_window();
            }
            Command::Minimize => self.window.set_minimized(true),
            Command::Close => self.close(),
            Command::Theme { theme } => {
                let chosen = match theme.as_str() {
                    "light" => Some(Theme::Light),
                    "dark" => Some(Theme::Dark),
                    _ => None,
                };
                self.window.set_theme(chosen);
                let look = appearance(self.window.theme() == Theme::Dark);
                webview::apply_window_appearance(&self.window, look);
            }
            _ if self.is_busy => {}
            Command::Install { options, look } => {
                let done = |i: Installed| News::Installed { was_running: i.was_running };
                self.start(done, Installed { was_running: false }, move |on_step| {
                    super::install(options, look.as_ref(), on_step)
                });
            }
            Command::Uninstall { with_data } => {
                let done = move |()| News::Removed { with_data };
                self.start(done, (), move |on_step| super::uninstall(with_data, on_step));
            }
            Command::Open => {
                match self.rehearse {
                    true => self.is_done = true,
                    false => match super::open_browser() {
                        Ok(()) => self.is_done = true,
                        Err(message) => self.tell(&News::Failed { message }),
                    },
                }
            }
            Command::MakeDefault if self.rehearse => {}
            Command::MakeDefault => super::choose_default_browser(),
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
            let on_step = |step| tell(News::Step { step });
            let result = if rehearse {
                for step in Step::ALL {
                    on_step(step);
                    std::thread::sleep(REHEARSED_STEP);
                }
                Ok(rehearsed)
            } else {
                super::with_com(|| work(&on_step))
            };
            tell(result.map_or_else(|message| News::Failed { message }, done));
        });
    }
}

