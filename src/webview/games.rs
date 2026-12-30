//! Which program is in front, whether it is a game, and how hard the browser's own
//! processes may work meanwhile. Other programs are only looked at from outside: none
//! of their processes is opened, so nothing here can upset a game's cheat protection.

use std::cell::RefCell;
use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, ProcessMemoryPriority, SetProcessInformation,
    MEMORY_PRIORITY, MEMORY_PRIORITY_INFORMATION, MEMORY_PRIORITY_LOW, MEMORY_PRIORITY_NORMAL,
    PROCESS_SET_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, EVENT_SYSTEM_FOREGROUND, GWL_STYLE,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_CAPTION,
};

/// Programs that fill the screen without being a game.
const NOT_GAMES: [&str; 22] = [
    "chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "brave-rust", "vlc", "mpv",
    "mpc-hc64", "wmplayer", "microsoft.media.player", "video.ui", "powerpnt", "mstsc", "explorer",
    "lockapp", "logonui", "searchhost", "startmenuexperiencehost", "shellexperiencehost", "obs64",
];
/// Parts of Windows itself.
const SHELL_WINDOWS: [&str; 6] = [
    "Progman", "WorkerW", "Shell_TrayWnd", "XamlExplorerHostIslandWindow", "ForegroundStaging",
    "MultitaskingViewFrame",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    window: isize,
    pub name: String,
}

impl Game {
    pub fn is_open(&self) -> bool {
        unsafe { IsWindow(Some(HWND(self.window as *mut c_void))) }.as_bool()
    }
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

fn name_of(pid: u32) -> Option<String> {
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut name = None;
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more && name.is_none() {
            if entry.th32ProcessID == pid {
                let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                name = Some(String::from_utf16_lossy(&entry.szExeFile[..len]));
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    name
}

fn covers(window: &RECT, screen: &RECT) -> bool {
    window.left <= screen.left
        && window.top <= screen.top
        && window.right >= screen.right
        && window.bottom >= screen.bottom
}

fn may_be_game(class: &str, program: &str) -> bool {
    let stem = program.to_ascii_lowercase();
    let stem = stem.strip_suffix(".exe").unwrap_or(&stem);
    !SHELL_WINDOWS.contains(&class) && !NOT_GAMES.contains(&stem)
}

/// The program in front, if it fills its screen the way games do.
pub fn game_in_front() -> Option<Game> {
    unsafe {
        let window = GetForegroundWindow();
        let pid = process_of(window);
        if pid == 0 || pid == GetCurrentProcessId() || IsIconic(window).as_bool() {
            return None;
        }
        // A maximized window has a title bar. A game that fills the screen has none.
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        if style & WS_CAPTION.0 == WS_CAPTION.0 {
            return None;
        }
        let mut area = RECT::default();
        GetWindowRect(window, &mut area).ok()?;
        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let screen = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(screen, &mut monitor).as_bool() || !covers(&area, &monitor.rcMonitor) {
            return None;
        }
        let mut text = [0u16; 128];
        let len = GetClassNameW(window, &mut text).max(0) as usize;
        let class = String::from_utf16_lossy(&text[..len]);
        let program = name_of(pid)?;
        if !may_be_game(&class, &program) {
            return None;
        }
        let len = GetWindowTextW(window, &mut text).max(0) as usize;
        let title = String::from_utf16_lossy(&text[..len]).trim().to_string();
        let name = match title.is_empty() {
            true => program.trim_end_matches(".exe").to_string(),
            false => title.chars().take(60).collect(),
        };
        Some(Game { window: window.0 as isize, name })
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
        assert!(may_be_game("UnityWndClass", "Game.exe"));
        assert!(!may_be_game("Chrome_WidgetWin_1", "Chrome.exe"));
        assert!(!may_be_game("WorkerW", "explorer.exe"));
    }
}
