//! Which program is in front, whether it is a game, and how hard the browser's own
//! processes may work meanwhile. Other programs are only looked at from outside: none
//! of their processes is opened, so nothing here can upset a game's cheat protection.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, ProcessMemoryPriority, SetProcessInformation,
    MEMORY_PRIORITY, MEMORY_PRIORITY_INFORMATION, MEMORY_PRIORITY_LOW, MEMORY_PRIORITY_NORMAL,
    PROCESS_SET_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, EVENT_SYSTEM_FOREGROUND, GWL_STYLE,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_CAPTION,
};
use windows_core::{w, BOOL, PCWSTR, PWSTR};

/// Programs that fill the screen without being a game.
const NOT_GAMES: [&str; 57] = [
    // Browsers
    "chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "brave-rust", "arc", "zen",
    // Video, pictures and music
    "vlc", "mpv", "mpc-hc", "mpc-hc64", "mpc-be64", "potplayermini64", "wmplayer", "plex", "kodi",
    "stremio", "microsoft.media.player", "video.ui", "netflix", "spotify", "photos", "photosapp",
    // Meetings, presentations and other computers
    "teams", "ms-teams", "zoom", "discord", "slack", "powerpnt", "soffice", "acrobat", "acrord32",
    "mstsc", "vmconnect", "vmware", "virtualboxvm", "anydesk", "teamviewer",
    // Recording and capturing the screen, live wallpapers
    "obs64", "snippingtool", "screenclippinghost", "sharex", "greenshot", "lively", "wallpaper32",
    "wallpaper64",
    // Windows
    "explorer", "lockapp", "logonui", "searchhost", "startmenuexperiencehost",
    "shellexperiencehost", "textinputhost", "systemsettings", "applicationframehost",
];
/// Parts of Windows itself.
const SHELL_WINDOWS: [&str; 6] = [
    "Progman", "WorkerW", "Shell_TrayWnd", "XamlExplorerHostIslandWindow", "ForegroundStaging",
    "MultitaskingViewFrame",
];
/// Programs with a window that nobody means by a program.
const PART_OF_WINDOWS: [&str; 6] = [
    "explorer", "textinputhost", "shellexperiencehost", "startmenuexperiencehost", "searchhost", "applicationframehost",
];
/// Windows of programs that are made of web pages.
const WEB_WINDOWS: [&str; 2] = ["Chrome_WidgetWin_", "MozillaWindowClass"];
/// Holds the window of an app from the store.
const STORE_APP_FRAME: &str = "ApplicationFrameWindow";

/// Where Windows notes which programs it took for games.
const GAMES_KEY: PCWSTR = w!("System\\GameConfigStore\\Children");
const KNOWN_FOR: Duration = Duration::from_secs(10 * 60);
const MAX_KNOWN: u32 = 2000;

#[derive(Debug, Clone)]
pub struct Game {
    window: isize,
    pid: u32,
    /// Without `.exe`, in small letters.
    pub program: String,
    pub name: String,
}

impl Game {
    /// It may have opened another window, or be called differently, since.
    pub fn is_same(&self, other: &Self) -> bool {
        self.pid == other.pid && self.program == other.program
    }

    pub fn has_window(&self) -> bool {
        unsafe { IsWindow(Some(HWND(self.window as *mut c_void))) }.as_bool()
    }

    pub fn is_running(&self) -> bool {
        name_of(self.pid).is_some_and(|name| stem_of(&name) == self.program)
    }

    #[cfg(test)]
    pub fn made_up(pid: u32) -> Self {
        Self { window: 0, pid, program: format!("game{pid}"), name: format!("Game {pid}") }
    }
}

/// What can be seen of the window in front.
struct Front<'a> {
    class: &'a str,
    program: &'a str,
    /// It covers its whole screen, the place of the taskbar too.
    fills_screen: bool,
    /// A maximized window has a title bar. A game that fills the screen has none.
    has_title_bar: bool,
}

fn stem_of(program: &str) -> String {
    let name = program.to_lowercase();
    name.strip_suffix(".exe").map(String::from).unwrap_or(name)
}

/// `known` are the programs that Windows took for games, without `.exe`. `said` is what
/// the user said about this one.
fn is_game(front: &Front, known: &HashSet<String>, said: Option<bool>) -> bool {
    if let Some(said) = said {
        return said;
    }
    let stem = stem_of(front.program);
    if SHELL_WINDOWS.contains(&front.class) || NOT_GAMES.contains(&stem.as_str()) || stem.ends_with(".scr") {
        return false;
    }
    let is_web = WEB_WINDOWS.iter().any(|w| front.class.starts_with(w));
    known.contains(&stem) || (front.fills_screen && !front.has_title_bar && !is_web)
}

thread_local! {
    static KNOWN: RefCell<Option<(Instant, Rc<HashSet<String>>)>> = const { RefCell::new(None) };
}

fn known_games() -> Rc<HashSet<String>> {
    KNOWN.with_borrow_mut(|kept| match kept {
        Some((at, known)) if at.elapsed() < KNOWN_FOR => Rc::clone(known),
        _ => {
            let known = Rc::new(read_known_games());
            *kept = Some((Instant::now(), Rc::clone(&known)));
            known
        }
    })
}

fn read_known_games() -> HashSet<String> {
    let mut found = HashSet::new();
    let mut children = HKEY::default();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, GAMES_KEY, None, KEY_READ, &mut children).is_err() {
            return found;
        }
        for index in 0..MAX_KNOWN {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            let text = Some(PWSTR(name.as_mut_ptr()));
            if RegEnumKeyExW(children, index, text, &mut len, None, None, None, None).is_err() {
                break;
            }
            let mut path = [0u16; 1024];
            let mut size = std::mem::size_of_val(&path) as u32;
            let (child, value) = (PCWSTR(name.as_ptr()), Some(path.as_mut_ptr().cast()));
            let kind = RRF_RT_REG_SZ;
            let path_name = w!("MatchedExeFullPath");
            if RegGetValueW(children, child, path_name, kind, None, value, Some(&mut size)).is_ok() {
                let len = path.iter().position(|c| *c == 0).unwrap_or(0);
                let path = String::from_utf16_lossy(&path[..len]);
                found.insert(stem_of(path.rsplit('\\').next().unwrap_or_default()));
            }
        }
        let _ = RegCloseKey(children);
    }
    found.remove("");
    found
}

thread_local! {
    static ON_CHANGE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn changed(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    ON_CHANGE.with_borrow(|call| {
        if let Some(call) = call {
            call();
        }
    });
}

/// Call `on_change` whenever another program comes to the front. Windows tells, so
/// nothing has to be asked over and over. It holds for as long as the browser runs.
pub fn watch_foreground(on_change: impl Fn() + 'static) {
    ON_CHANGE.with_borrow_mut(|call| *call = Some(Box::new(on_change)));
    unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
    }
}

fn process_of(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// Whether one of the browser's windows is the one in use.
pub fn is_in_front() -> bool {
    unsafe { process_of(GetForegroundWindow()) == GetCurrentProcessId() }
}

/// Go through the running programs until `look` has seen enough.
fn each_program(mut look: impl FnMut(u32, &dyn Fn() -> String) -> bool) {
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return;
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = || {
                let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                String::from_utf16_lossy(&entry.szExeFile[..len])
            };
            more = !look(entry.th32ProcessID, &name) && Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
}

fn name_of(pid: u32) -> Option<String> {
    let mut found = None;
    each_program(|id, name| {
        if id == pid {
            found = Some(name());
        }
        id == pid
    });
    found
}

fn program_names() -> HashMap<u32, String> {
    let mut found = HashMap::new();
    each_program(|id, name| {
        found.insert(id, name());
        false
    });
    found
}

fn covers(window: &RECT, screen: &RECT) -> bool {
    window.left <= screen.left
        && window.top <= screen.top
        && window.right >= screen.right
        && window.bottom >= screen.bottom
}

/// Apps from the store live in a frame of Windows. This is the window inside it.
fn inside_frame(window: HWND, class: &str) -> HWND {
    if class != STORE_APP_FRAME {
        return window;
    }
    let core = w!("Windows.UI.Core.CoreWindow");
    unsafe { FindWindowExW(Some(window), None, core, PCWSTR::null()) }.unwrap_or(window)
}

/// The program in front, if it is a game. `said` tells what the user thinks of a program.
pub fn game_in_front(said: impl Fn(&str) -> Option<bool>) -> Option<Game> {
    let window = unsafe { GetForegroundWindow() };
    if process_of(window) == std::process::id() {
        return None;
    }
    game_of(window, said)
}

fn text_of(window: HWND) -> String {
    let mut text = [0u16; 256];
    let len = unsafe { GetWindowTextW(window, &mut text) }.max(0) as usize;
    String::from_utf16_lossy(&text[..len]).trim().to_string()
}

fn class_of(window: HWND) -> String {
    let mut text = [0u16; 128];
    let len = unsafe { GetClassNameW(window, &mut text) }.max(0) as usize;
    String::from_utf16_lossy(&text[..len])
}

/// A program with a window that the user could call a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenProgram {
    pub program: String,
    pub name: String,
}

/// What runs with a window now, each program once.
pub fn open_programs() -> Vec<OpenProgram> {
    unsafe extern "system" fn collect(window: HWND, found: LPARAM) -> BOOL {
        let found = &mut *(found.0 as *mut Vec<HWND>);
        if IsWindowVisible(window).as_bool() {
            found.push(window);
        }
        true.into()
    }
    let mut windows: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) };
    let names = program_names();
    let mut found: Vec<OpenProgram> = Vec::new();
    for window in windows {
        let class = class_of(window);
        let pid = process_of(inside_frame(window, &class));
        let title = text_of(window);
        let Some(program) = names.get(&pid).map(|n| stem_of(n)) else {
            continue;
        };
        let is_other = pid != std::process::id() && !SHELL_WINDOWS.contains(&class.as_str());
        if is_other && !title.is_empty() && !is_hidden_app(window) && !PART_OF_WINDOWS.contains(&program.as_str())
            && !found.iter().any(|p| p.program == program)
        {
            found.push(OpenProgram { program, name: title.chars().take(60).collect() });
        }
    }
    found.sort_by_key(|p| p.name.to_lowercase());
    found
}

/// Windows keeps some apps from the store ready without showing them.
fn is_hidden_app(window: HWND) -> bool {
    let mut cloaked = 0u32;
    let size = std::mem::size_of_val(&cloaked) as u32;
    let asked = unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size) };
    asked.is_ok() && cloaked != 0
}

fn game_of(window: HWND, said: impl Fn(&str) -> Option<bool>) -> Option<Game> {
    unsafe {
        let class = class_of(window);
        let pid = process_of(inside_frame(window, &class));
        if pid == 0 || IsIconic(window).as_bool() {
            return None;
        }
        let mut area = RECT::default();
        GetWindowRect(window, &mut area).ok()?;
        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let screen = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let fills_screen =
            GetMonitorInfoW(screen, &mut monitor).as_bool() && covers(&area, &monitor.rcMonitor);
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let has_title_bar = style & WS_CAPTION.0 == WS_CAPTION.0;
        let program = name_of(pid)?;
        let front = Front { class: &class, program: &program, fills_screen, has_title_bar };
        let stem = stem_of(&program);
        if !is_game(&front, &known_games(), said(&stem)) {
            return None;
        }
        let title = text_of(window);
        let name = match title.is_empty() {
            true => program.trim_end_matches(".exe").to_string(),
            false => title.chars().take(60).collect(),
        };
        Some(Game { window: window.0 as isize, pid, program: stem, name })
    }
}

/// Make the browser's processes the first that Windows takes memory from, or like any
/// others again.
pub fn set_memory_priority_low(low: bool) {
    let info = MEMORY_PRIORITY_INFORMATION {
        MemoryPriority: MEMORY_PRIORITY(if low { MEMORY_PRIORITY_LOW.0 } else { MEMORY_PRIORITY_NORMAL.0 }),
    };
    for pid in super::windows::collect_process_tree_pids() {
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_SET_INFORMATION, false, pid) {
                let _ = SetProcessInformation(
                    process,
                    ProcessMemoryPriority,
                    (&raw const info).cast::<c_void>(),
                    std::mem::size_of_val(&info) as u32,
                );
                let _ = CloseHandle(process);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_games_from_other_full_screens() {
        let screen = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert!(covers(&screen, &screen));
        assert!(covers(&RECT { left: -8, top: -8, right: 1928, bottom: 1088 }, &screen));
        assert!(!covers(&RECT { bottom: 1040, ..screen }, &screen), "the taskbar shows");
    }

    fn sees(class: &str, program: &str, fills_screen: bool, has_title_bar: bool) -> bool {
        let known = HashSet::from(["gta5".to_string(), "chrome".to_string()]);
        is_game(&Front { class, program, fills_screen, has_title_bar }, &known, None)
    }

    #[test]
    fn takes_only_games_for_games() {
        assert!(sees("UnityWndClass", "Game.exe", true, false));
        assert!(!sees("UnityWndClass", "Game.exe", true, true), "only maximized");
        assert!(!sees("UnityWndClass", "Game.exe", false, false), "in a window");
        assert!(sees("grcWindow", "GTA5.exe", false, true), "Windows knows it");
        assert!(!sees("Chrome_WidgetWin_1", "Chrome.exe", true, false), "whatever Windows thinks");
        assert!(!sees("Chrome_WidgetWin_1", "SomeChat.exe", true, false), "made of web pages");
        assert!(!sees("WorkerW", "explorer.exe", true, false));
        assert!(!sees("Shell", "Bubbles.scr", true, false), "a screen saver");
        assert!(!sees(STORE_APP_FRAME, "Video.UI.exe", true, false));
        assert!(sees(STORE_APP_FRAME, "Minecraft.Windows.exe", true, false));
    }

    #[test]
    fn the_user_knows_better() {
        let front = |program| Front { class: "Chrome_WidgetWin_1", program, fills_screen: false, has_title_bar: true };
        let known = HashSet::from(["gta5".to_string()]);
        assert!(is_game(&front("Chess.exe"), &known, Some(true)), "a game in a window, made of web pages");
        assert!(!is_game(&front("GTA5.exe"), &known, Some(false)));
    }

    #[test]
    fn lists_programs_once() {
        let found = open_programs();
        let names: HashSet<&str> = found.iter().map(|p| p.program.as_str()).collect();
        assert_eq!(names.len(), found.len());
        assert!(found.iter().all(|p| !p.program.ends_with(".exe") && !p.name.is_empty()));
    }

    /// With windows that are never shown.
    #[test]
    fn looks_at_real_windows() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN, WINDOW_STYLE, WS_POPUP,
        };
        let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let look = |style: WINDOW_STYLE, height: i32| unsafe {
            let (class, title) = (w!("Static"), w!("A game"));
            let window = CreateWindowExW(Default::default(), class, title, style, 0, 0, width, height, None, None, None, None);
            let window = window.unwrap();
            let game = game_of(window, |_| None);
            let had_window = game.as_ref().map(Game::has_window);
            DestroyWindow(window).unwrap();
            (game, had_window)
        };
        let (game, had_window) = look(WS_POPUP, height);
        let game = game.expect("it covers the screen");
        assert_eq!((game.name.as_str(), had_window), ("A game", Some(true)));
        assert!(game.is_running() && !game.has_window(), "only its window is gone");
        assert!(look(WS_POPUP, height - 60).0.is_none(), "the taskbar shows");
        assert!(look(WS_POPUP | WS_CAPTION, height).0.is_none(), "a title bar");
    }

    #[test]
    fn reads_what_windows_knows() {
        assert!(read_known_games().iter().all(|g| !g.is_empty() && !g.ends_with(".exe")));
    }
}
