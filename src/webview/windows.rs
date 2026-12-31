//! Window styling, page hooks, dialogs and process housekeeping through Win32 and COM.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc;

use serde_json::json;
use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2EnvironmentCompletedHandler,
    take_pwstr, AcceleratorKeyPressedEventHandler,
    AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CallDevToolsProtocolMethodCompletedHandler, ClearBrowsingDataCompletedHandler,
    ContainsFullScreenElementChangedEventHandler, 
    FaviconChangedEventHandler, GetFaviconCompletedHandler,
    FindActiveMatchIndexChangedEventHandler, FindMatchCountChangedEventHandler,
    FindStartCompletedHandler, FocusChangedEventHandler, HistoryChangedEventHandler,
    NewWindowRequestedEventHandler,
    IsDocumentPlayingAudioChangedEventHandler, SourceChangedEventHandler,
    TrySuspendCompletedHandler, WebResourceRequestedEventHandler,
    WindowCloseRequestedEventHandler, ZoomFactorChangedEventHandler,
};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DWMWCP_ROUND, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF,
};
use windows::Win32::Globalization::{
    GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, MAX_LOCALE_NAME,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{
    K32EmptyWorkingSet, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, ProcessPowerThrottling,
    SetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
    PROCESS_SET_QUOTA, PROCESS_VM_READ,
};
use windows::Win32::System::SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Time::SystemTimeToFileTime;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    SHCreateMemStream,
    FileOpenDialog, FileSaveDialog, IFileDialog, IShellItem, SHCreateItemFromParsingName,
    ShellExecuteW, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, IsIconic, LoadImageW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, GWL_STYLE, HWND_BOTTOM, HWND_TOP, ICON_BIG, ICON_SMALL, IMAGE_ICON,
    LR_DEFAULTCOLOR, LR_SHARED, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
    SWP_NOSIZE, SW_RESTORE, SW_SHOWNORMAL, WM_SETICON, WS_CLIPSIBLINGS,
};
use windows_core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR};
use wry::{MemoryUsageLevel, WebView, WebViewExtWindows};

use super::{is_internal_or_chrome_url, Appearance, EngineHistory, PageEvent, PopupEvent, ZOrder};
use crate::guard::Guard;
use crate::config::decode_base64_image;
use crate::icons::{icon_in, is_picture, is_sharp, MAX_BYTES};
use crate::shields::extract_host_slice;
use crate::shortcuts::{BrowserShortcut, Keymap};
use crate::types::OverlayRect;

const BYTES_PER_MIB: f32 = 1024.0 * 1024.0;

/// Give the frameless window a drop shadow, rounded corners and its icons.
pub fn apply_window_polish(window: &Window) {
    let hwnd = HWND(window.hwnd() as *mut c_void);
    unsafe {
        // A one-pixel frame is enough for DWM to draw the shadow.
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        apply_embedded_window_icons(hwnd);
    }

    update_window_corners(window, window.is_maximized());
}

/// Match the parts of the window that DWM draws to the current theme.
pub fn apply_window_appearance(window: &Window, appearance: Appearance) {
    let hwnd = HWND(window.hwnd() as *mut c_void);
    let dark = BOOL::from(appearance.dark || appearance.is_private);
    let (r, g, b) = appearance.border_rgb();
    let border = u32::from_le_bytes([r, g, b, 0]);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const BOOL).cast::<c_void>(),
            std::mem::size_of::<BOOL>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&border as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// No line around the window, for one whose own picture reaches the edge.
pub fn hide_window_outline(window: &Window) {
    let hwnd = HWND(window.hwnd() as *mut c_void);
    let none = DWMWA_COLOR_NONE;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const none).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// See [`crate::webview::ChildWebView::set_shape`].
pub fn set_shape(webview: &WebView, width: i32, height: i32, radius: i32, holes: &[OverlayRect]) {
    let hwnd = webview.hwnd();
    unsafe {
        if radius <= 0 && holes.is_empty() {
            let _ = SetWindowRgn(hwnd, None, true);
            return;
        }
        // GDI regions exclude their right and bottom edges, hence the +1.
        let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, radius * 2, radius * 2);
        for hole in holes {
            let cut = CreateRoundRectRgn(
                hole.x,
                hole.y,
                hole.x + hole.w + 1,
                hole.y + hole.h + 1,
                hole.r * 2,
                hole.r * 2,
            );
            let _ = CombineRgn(Some(region), Some(region), Some(cut), RGN_DIFF);
            let _ = DeleteObject(cut.into());
        }
        // The window owns the region once this succeeds.
        if SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
        }
    }
}

type FindResultCallback = Rc<dyn Fn(PageEvent)>;

struct ActiveFind {
    find: ICoreWebView2Find,
    term: String,
}

/// Find-in-page state for one tab, backed by WebView2's native `Find` API.
#[derive(Default)]
pub struct FindSession {
    active: RefCell<Option<ActiveFind>>,
    on_result: Option<FindResultCallback>,
}

impl FindSession {
    pub fn new(on_result: FindResultCallback) -> Self {
        Self {
            active: RefCell::new(None),
            on_result: Some(on_result),
        }
    }

    /// Returns `false` if this WebView2 runtime has no native find support.
    pub fn search(&self, webview: &WebView, term: &str, forward: bool) -> bool {
        if let Some(active) = self.active.borrow_mut().as_mut() {
            unsafe {
                if active.term == term {
                    let _ = if forward {
                        active.find.FindNext()
                    } else {
                        active.find.FindPrevious()
                    };
                } else {
                    active.term = term.to_string();
                    let _ = start_find(webview, &active.find, term, self.on_result.clone());
                }
            }
            return true;
        }

        let started = unsafe { self.attach(webview, term) };
        match started {
            Ok(find) => {
                *self.active.borrow_mut() = Some(ActiveFind {
                    find,
                    term: term.to_string(),
                });
                true
            }
            Err(_) => false,
        }
    }

    unsafe fn attach(
        &self,
        webview: &WebView,
        term: &str,
    ) -> windows_core::Result<ICoreWebView2Find> {
        let find = webview.webview().cast::<ICoreWebView2_28>()?.Find()?;
        if let Some(on_result) = &self.on_result {
            let mut token = 0i64;
            let report = Rc::clone(on_result);
            let count = FindMatchCountChangedEventHandler::create(Box::new(move |find, _| {
                report_find(find.as_ref(), &report);
                Ok(())
            }));
            find.add_MatchCountChanged(&count, &mut token)?;
            let report = Rc::clone(on_result);
            let index = FindActiveMatchIndexChangedEventHandler::create(Box::new(move |find, _| {
                report_find(find.as_ref(), &report);
                Ok(())
            }));
            find.add_ActiveMatchIndexChanged(&index, &mut token)?;
        }
        start_find(webview, &find, term, self.on_result.clone())?;
        Ok(find)
    }

    /// Clear the highlights. The next search starts afresh.
    pub fn stop(&self) {
        if let Some(active) = self.active.borrow_mut().as_mut() {
            active.term.clear();
            unsafe {
                let _ = active.find.Stop();
            }
        }
    }
}

unsafe fn start_find(
    webview: &WebView,
    find: &ICoreWebView2Find,
    term: &str,
    on_result: Option<FindResultCallback>,
) -> windows_core::Result<()> {
    let options = webview
        .environment()
        .cast::<ICoreWebView2Environment15>()?
        .CreateFindOptions()?;
    options.SetFindTerm(&HSTRING::from(term))?;
    options.SetShouldHighlightAllMatches(true)?;
    options.SetSuppressDefaultFindDialog(true)?;
    let started = find.clone();
    let handler = FindStartCompletedHandler::create(Box::new(move |_| {
        // A term with no matches raises no change events, so report once here.
        if let Some(report) = &on_result {
            report_find(Some(&started), report);
        }
        Ok(())
    }));
    find.Start(&options, &handler)
}

fn report_find(find: Option<&ICoreWebView2Find>, report: &FindResultCallback) {
    let Some(find) = find else {
        return;
    };
    let (mut total, mut active) = (0i32, 0i32);
    unsafe {
        let _ = find.MatchCount(&mut total);
        let _ = find.ActiveMatchIndex(&mut active);
    }
    report(PageEvent::Found {
        total: total.max(0) as u32,
        active: active.max(0) as u32,
    });
}

/// Mute or unmute everything the page plays.
pub fn set_muted(webview: &WebView, muted: bool) {
    if let Ok(wv8) = webview.webview().cast::<ICoreWebView2_8>() {
        unsafe {
            let _ = wv8.SetIsMuted(muted);
        }
    }
}

/// Ask for the addresses a view has been to. No answer counts as none.
pub fn history(webview: &WebView, done: impl FnOnce(EngineHistory) + 'static) {
    #[derive(serde::Deserialize)]
    struct Entry {
        url: String,
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        current_index: usize,
        entries: Vec<Entry>,
    }
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, json| {
        let answer = serde_json::from_str::<Answer>(&json).ok();
        done(answer.map_or_else(EngineHistory::default, |a| EngineHistory {
            urls: a.entries.into_iter().map(|e| e.url).collect(),
            current: a.current_index,
        }));
        Ok(())
    }));
    unsafe {
        let _ = webview.webview().CallDevToolsProtocolMethod(
            &HSTRING::from("Page.getNavigationHistory"),
            &HSTRING::from("{}"),
            &handler,
        );
    }
}

/// Run `script` and pass on its result as JSON. A page that hangs never answers.
///
/// `ExecuteScript` would be simpler, but the engine takes the page for clicked after it, and
/// then the page may open windows and play sound.
pub fn run_script(page: &ICoreWebView2, script: &str, done: impl FnOnce(String) + 'static) {
    let what = json!({ "expression": script, "userGesture": false, "silent": true, "returnByValue": true });
    devtools(page, "Runtime.evaluate", &what, move |found| done(found["result"]["value"].to_string()));
}

/// The number of days since a fixed one and the hour, on the clock of this computer.
pub fn local_day_and_hour() -> (u64, u32) {
    let now = unsafe { GetLocalTime() };
    let mut ticks = FILETIME::default();
    let _ = unsafe { SystemTimeToFileTime(&now, &mut ticks) };
    let ticks = u64::from(ticks.dwHighDateTime) << 32 | u64::from(ticks.dwLowDateTime);
    // From 1601, as Windows counts, to 1970, as JavaScript does.
    ((ticks / 864_000_000_000).saturating_sub(134_774), u32::from(now.wHour))
}

/// How much of the computer's memory is taken, by whatever program.
pub fn memory_in_use_percent() -> u32 {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    match unsafe { GlobalMemoryStatusEx(&mut status) } {
        Ok(()) => status.dwMemoryLoad,
        Err(_) => 0,
    }
}

/// Reload while bypassing the HTTP cache (Ctrl+Shift+R).
pub fn hard_reload(webview: &WebView) {
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
    unsafe {
        let _ = webview.webview().CallDevToolsProtocolMethod(
            &HSTRING::from("Page.reload"),
            &HSTRING::from(r#"{"ignoreCache":true}"#),
            &handler,
        );
    }
}

/// `true` while Ctrl (without Shift) is held, i.e. a click that should open its
/// link in the background.
pub fn ctrl_click_in_progress() -> bool {
    let down = |vk: i32| unsafe { GetAsyncKeyState(vk) as u16 & 0x8000 != 0 };
    down(VK_CONTROL.0 as i32) && !down(VK_SHIFT.0 as i32)
}

unsafe fn apply_embedded_window_icons(hwnd: HWND) {
    let Ok(hmodule) = GetModuleHandleW(None) else {
        return;
    };
    let hinst = Some(HINSTANCE(hmodule.0));
    // Win32 MAKEINTRESOURCEW(1) for the embedded EXE icon resource ID 1.
    let res_id = PCWSTR(std::ptr::without_provenance(1));

    if let Ok(hicon_sm) = LoadImageW(
        hinst,
        res_id,
        IMAGE_ICON,
        16,
        16,
        LR_DEFAULTCOLOR | LR_SHARED,
    ) {
        let _ = SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_SMALL as usize)),
            Some(LPARAM(hicon_sm.0 as isize)),
        );
    }

    if let Ok(hicon_lg) = LoadImageW(
        hinst,
        res_id,
        IMAGE_ICON,
        32,
        32,
        LR_DEFAULTCOLOR | LR_SHARED,
    ) {
        let _ = SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(LPARAM(hicon_lg.0 as isize)),
        );
    }
}

/// Toggle Windows 11 rounded corners (`DWMWCP_ROUND` when restored,
/// `DWMWCP_DONOTROUND` when maximized so maximized edges sit flush).
pub fn update_window_corners(window: &Window, is_maximized: bool) {
    let hwnd = HWND(window.hwnd() as *mut c_void);
    let pref = if is_maximized {
        DWMWCP_DONOTROUND
    } else {
        DWMWCP_ROUND
    };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&pref as *const DWM_WINDOW_CORNER_PREFERENCE).cast::<c_void>(),
            std::mem::size_of_val(&pref) as u32,
        );
    }
}

/// Restore (if minimized) and bring an existing browser window to the foreground.
pub fn bring_window_to_foreground(window: &Window) {
    let hwnd = HWND(window.hwnd() as *mut c_void);
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    window.set_focus();
}

/// What the file dialog should ask for.
pub enum Pick<'a> {
    /// With this title.
    Folder(&'a str),
    /// With a title and `(description, pattern)` of the files to offer.
    File(&'a str, (&'a str, &'a str)),
    /// Where to save, starting from this path.
    Save(&'a Path),
}

/// Show a Windows file dialog. `None` when the user cancels.
pub fn pick(owner: &Window, what: Pick) -> Option<String> {
    let hwnd = HWND(owner.hwnd() as *mut c_void);
    unsafe {
        let dialog: IFileDialog = match what {
            Pick::Save(_) => CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER),
            _ => CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER),
        }
        .ok()?;
        let options = dialog.GetOptions().ok()? | FOS_FORCEFILESYSTEM;
        dialog.SetOptions(options).ok()?;
        match what {
            Pick::Folder(title) => {
                dialog.SetOptions(options | FOS_PICKFOLDERS).ok()?;
                let _ = dialog.SetTitle(&HSTRING::from(title));
            }
            Pick::File(title, (name, pattern)) => {
                let (name, pattern) = (HSTRING::from(name), HSTRING::from(pattern));
                let filter = COMDLG_FILTERSPEC {
                    pszName: PCWSTR(name.as_ptr()),
                    pszSpec: PCWSTR(pattern.as_ptr()),
                };
                dialog.SetFileTypes(&[filter]).ok()?;
                let _ = dialog.SetTitle(&HSTRING::from(title));
            }
            Pick::Save(path) => {
                if let Some(name) = path.file_name() {
                    let _ = dialog.SetFileName(&HSTRING::from(name));
                }
                if let Some(ext) = path.extension() {
                    let _ = dialog.SetDefaultExtension(&HSTRING::from(ext));
                }
                let folder = path.parent().and_then(|dir| {
                    SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir), None).ok()
                });
                if let Some(folder) = folder {
                    let _ = dialog.SetFolder(&folder);
                }
            }
        }
        dialog.Show(Some(hwnd)).ok()?;
        let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        Some(take_pwstr(name)).filter(|p| !p.trim().is_empty())
    }
}

/// Open a file with its usual program, as a double-click in Explorer would.
pub fn open_file(path: &Path) -> bool {
    let file = HSTRING::from(path);
    // Results above 32 mean success.
    unsafe {
        ShellExecuteW(None, windows_core::w!("open"), &file, None, None, SW_SHOWNORMAL).0 as isize
            > 32
    }
}

/// Put a file in the recycle bin.
pub fn recycle(path: &Path) -> bool {
    use windows::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE,
        SHFILEOPSTRUCTW,
    };
    // A list of names, so it ends with two zeros.
    let mut from: Vec<u16> = HSTRING::from(path).to_vec();
    from.extend([0, 0]);
    let mut job = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: windows_core::PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    unsafe { SHFileOperationW(&mut job) == 0 && !job.fAnyOperationsAborted.as_bool() }
}

/// Milliseconds since Windows made this process.
pub fn process_age_ms() -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let [mut made, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    let now = unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), &mut made, &mut end, &mut kernel, &mut user);
        GetSystemTimePreciseAsFileTime()
    };
    ticks(now).saturating_sub(ticks(made)) / 10_000
}

/// Version of the engine, for example `148.0.3967.54`.
pub fn engine_version() -> String {
    read_text(|p| unsafe { GetAvailableCoreWebView2BrowserVersionString(None, p) })
}

/// Ask for the environment every view lives in, which starts the engine's process. The
/// options must be the ones `wry` would use, or the engine refuses to share a folder.
pub fn start_engine(
    data_dir: &Path,
    args: &str,
) -> mpsc::Receiver<Option<ICoreWebView2Environment>> {
    let (tx, rx) = mpsc::channel();
    let options = CoreWebView2EnvironmentOptions::default();
    let done = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |_, env| {
        let _ = tx.send(env);
        Ok(())
    }));
    unsafe {
        // The thread may be set up already; both answers are fine.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        options.set_additional_browser_arguments(args.to_string());
        options.set_are_browser_extensions_enabled(true);
        options.set_language(ui_language());
        // When this fails, `done` goes away and the receiver finds out.
        let _ = CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(data_dir),
            &ICoreWebView2EnvironmentOptions::from(options),
            &done,
        );
    }
    rx
}

fn ui_language() -> String {
    let mut name = [0u16; MAX_LOCALE_NAME as usize];
    let len = unsafe {
        let id = u32::from(GetUserDefaultUILanguage());
        LCIDToLocaleName(id, Some(&mut name), LOCALE_ALLOW_NEUTRAL_NAMES)
    };
    String::from_utf16_lossy(&name[..usize::try_from(len - 1).unwrap_or(0)])
}

/// Give a previous run of the browser time to finish.
pub fn wait_for_exit(pid: u32) {
    use windows::Win32::System::Threading::{WaitForSingleObject, PROCESS_SYNCHRONIZE};
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(process, 10_000);
            let _ = CloseHandle(process);
        }
    }
}

pub fn show_taskbar_progress(window: &Window, percent: Option<u64>) {
    use tao::window::{ProgressBarState, ProgressState};
    window.set_progress_bar(ProgressBarState {
        state: Some(percent.map_or(ProgressState::None, |_| ProgressState::Normal)),
        progress: percent,
        desktop_filename: None,
    });
}

/// Show a Windows notification. Windows only accepts them from installed programs, so
/// a portable copy stays silent.
pub fn notify(title: &str, body: &str) -> bool {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    let is_installed = unsafe {
        let key = windows_core::w!("Software\\Classes\\AppUserModelId\\BraveRust");
        let mut handle = HKEY::default();
        let found = RegOpenKeyExW(HKEY_CURRENT_USER, key, None, KEY_READ, &mut handle).is_ok();
        let _ = RegCloseKey(handle);
        found
    };
    let show = || -> windows_core::Result<()> {
        let xml = XmlDocument::new()?;
        xml.LoadXml(&HSTRING::from(
            "<toast><visual><binding template=\"ToastGeneric\"><text/><text/></binding></visual></toast>",
        ))?;
        let lines = xml.GetElementsByTagName(&HSTRING::from("text"))?;
        for (i, text) in [title, body].into_iter().enumerate() {
            let node = xml.CreateTextNode(&HSTRING::from(text))?;
            lines.Item(i as u32)?.AppendChild(&node)?;
        }
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("BraveRust"))?.Show(&toast)
    };
    is_installed && show().is_ok()
}

/// Read a string property that is returned through a pointer.
pub fn read_text(get: impl FnOnce(*mut PWSTR) -> windows_core::Result<()>) -> String {
    let mut text = PWSTR::null();
    match get(&mut text) {
        Ok(()) => take_pwstr(text),
        Err(_) => String::new(),
    }
}

thread_local! {
    static SHORTCUTS: RefCell<Keymap> = RefCell::default();
}

/// Use another set of keyboard shortcuts from now on.
pub fn set_shortcuts(keymap: Keymap) {
    SHORTCUTS.set(keymap);
}

pub fn match_shortcut(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<BrowserShortcut> {
    SHORTCUTS.with_borrow(|keys| keys.find(vk, ctrl, shift, alt))
}

#[derive(Default)]
pub struct StartScriptState {
    /// Counts replacements, so that a slow registration can tell it is outdated.
    version: u32,
    id: Option<HSTRING>,
}

pub type StartScript = Rc<RefCell<StartScriptState>>;

/// Swap the script WebView2 runs at the start of every document.
pub fn set_start_script(webview: &WebView, state: &StartScript, script: &str) {
    let core = webview.webview();
    let version = {
        let mut s = state.borrow_mut();
        s.version += 1;
        if let Some(id) = s.id.take() {
            let _ = unsafe { core.RemoveScriptToExecuteOnDocumentCreated(&id) };
        }
        s.version
    };
    if script.is_empty() {
        return;
    }
    let state = Rc::clone(state);
    let owner = core.clone();
    let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
        move |result, id: String| {
            result?;
            let id = HSTRING::from(id);
            let mut s = state.borrow_mut();
            if s.version == version {
                s.id = Some(id);
            } else {
                let _ = unsafe { owner.RemoveScriptToExecuteOnDocumentCreated(&id) };
            }
            Ok(())
        },
    ));
    let _ = unsafe { core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &handler) };
}

/// Ask Windows to confirm who is at the PC (Hello, PIN). `on_done` runs on another
/// thread. PCs without Windows Hello have nothing to ask with, which counts as yes.
pub fn verify_user(owner: &Window, message: &str, on_done: impl FnOnce(bool) + Send + 'static) {
    use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;

    let hwnd = HWND(owner.hwnd() as *mut c_void);
    let request: windows_core::Result<
        windows_future::IAsyncOperation<UserConsentVerificationResult>,
    > = windows_core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()
        .and_then(|f| unsafe { f.RequestVerificationForWindowAsync(hwnd, &HSTRING::from(message)) });
    std::thread::spawn(move || {
        let result = request.and_then(|r| r.join());
        on_done(matches!(
            result,
            Ok(UserConsentVerificationResult::Verified
                | UserConsentVerificationResult::DeviceNotPresent
                | UserConsentVerificationResult::NotConfiguredForUser
                | UserConsentVerificationResult::DisabledByPolicy)
        ));
    });
}

/// Copy a password, asking Windows to keep it out of clipboard history and sync.
pub fn copy_secret(owner: &Window, text: &str) -> Option<u32> {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;

    unsafe fn put(format: u32, data: &[u16]) -> bool {
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2) else {
            return false;
        };
        let to = GlobalLock(mem).cast::<u16>();
        if to.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
        let _ = GlobalUnlock(mem);
        SetClipboardData(format, Some(windows::Win32::Foundation::HANDLE(mem.0))).is_ok()
    }

    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        OpenClipboard(Some(HWND(owner.hwnd() as *mut c_void))).ok()?;
        let _ = EmptyClipboard();
        let private = RegisterClipboardFormatW(windows_core::w!(
            "ExcludeClipboardContentFromMonitorProcessing"
        ));
        put(private, &[0, 0]);
        // These two are what the clipboard history and other PCs of the account go by.
        for name in [windows_core::w!("CanIncludeInClipboardHistory"), windows_core::w!("CanUploadToCloudClipboard")] {
            put(RegisterClipboardFormatW(name), &[0, 0]);
        }
        let ok = put(CF_UNICODETEXT, &wide);
        let _ = CloseClipboard();
        ok.then(|| GetClipboardSequenceNumber())
    }
}

pub fn forget_copied(owner: &Window, copy: u32) {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard};
    unsafe {
        if GetClipboardSequenceNumber() == copy && OpenClipboard(Some(HWND(owner.hwnd() as *mut c_void))).is_ok() {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }
    }
}

/// Reveal a downloaded file in Windows Explorer (`/select,<path>`), validating
/// that the path exists on the local filesystem first.
pub fn open_download_folder(path_str: &str) {
    let trimmed = path_str.trim();
    if trimmed.is_empty() {
        return;
    }
    let path = Path::new(trimmed);
    if path.is_file() {
        use std::os::windows::process::CommandExt;
        // Explorer wants the quotes around the path alone, not around the argument.
        let _ = std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    } else if path.is_dir() {
        let _ = std::process::Command::new("explorer.exe")
            .arg(path)
            .spawn();
    } else if let Some(parent) = path.parent() {
        if parent.is_dir() {
            let _ = std::process::Command::new("explorer.exe")
                .arg(parent)
                .spawn();
        }
    }
}

/// Toggle WebView2 `ICoreWebView2_19::SetMemoryUsageTargetLevel` (`Low` / `Normal`).
pub fn set_memory_usage_low(webview: &WebView, low: bool) {
    let level = if low {
        MemoryUsageLevel::Low
    } else {
        MemoryUsageLevel::Normal
    };
    let _ = webview.set_memory_usage_level(level);
}

/// Strip unnecessary browser chrome features from the Chrome UI WebView
/// (context menus, status bar, zoom control, built-in error pages, autofill,
/// browser accelerators, pinch zoom, swipe navigation, and release-mode DevTools).
pub fn configure_chrome_settings(webview: &WebView) {
    let core = webview.webview();
    unsafe {
        if let Ok(settings) = core.Settings() {
            let _ = settings.SetAreDefaultContextMenusEnabled(false);
            let _ = settings.SetIsStatusBarEnabled(false);
            let _ = settings.SetIsZoomControlEnabled(false);
            let _ = settings.SetIsBuiltInErrorPageEnabled(false);
            let _ = settings.SetAreDevToolsEnabled(cfg!(debug_assertions));

            if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
                let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
            }
            if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
                let _ = s4.SetIsGeneralAutofillEnabled(false);
                let _ = s4.SetIsPasswordAutosaveEnabled(false);
            }
            if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
                let _ = s5.SetIsPinchZoomEnabled(false);
            }
            if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
                let _ = s6.SetIsSwipeNavigationEnabled(false);
            }
        }
    }
}

/// Enable native WebView2 zoom controls (`Ctrl + Mouse Wheel`, pinch zoom, and
/// `ICoreWebView2Controller::SetZoomFactor`) on **Content WebViews** only.
/// (`wry` defaults `zoom_hotkeys_enabled` to `false`, which disables zoom controls!)
pub fn configure_content_zoom_settings(webview: &WebView) {
    let core = webview.webview();
    unsafe {
        if let Ok(settings) = core.Settings() {
            let _ = settings.SetIsZoomControlEnabled(true);
            if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
                let _ = s5.SetIsPinchZoomEnabled(true);
            }
        }
    }
}

/// Set `ICoreWebView2Controller::SetZoomFactor` directly on a Content WebView.
pub fn set_zoom_factor(webview: &WebView, factor: f64) {
    let clamped = factor.clamp(0.5, 2.0);
    let controller = webview.controller();
    unsafe {
        let _ = controller.SetZoomFactor(clamped);
    }
}

/// Open WebView2's native browser print dialog (`ICoreWebView2_16::ShowPrintUI`),
/// falling back to `window.print()` on older WebView2 runtimes.
pub fn show_print_ui(webview: &WebView) {
    if let Ok(wv16) = webview.webview().cast::<ICoreWebView2_16>() {
        if unsafe { wv16.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER) }.is_ok() {
            return;
        }
    }
    let _ = webview.evaluate_script("window.print();");
}

/// Open Chromium DevTools for a Content WebView via `ICoreWebView2::OpenDevToolsWindow`.
pub fn open_devtools(webview: &WebView) {
    let core = webview.webview();
    unsafe {
        let _ = core.OpenDevToolsWindow();
    }
}

/// Clear selected WebView2 profile browsing data kinds (`ICoreWebView2Profile2::ClearBrowsingData`).
pub fn clear_browsing_data<F>(
    webview: &WebView,
    clear_history: bool,
    clear_cache: bool,
    clear_cookies: bool,
    since: Option<i64>,
    on_done: F,
) where
    F: FnOnce(Result<(), String>) + 'static,
{
    let mut kinds_bits: i32 = 0;
    if clear_history {
        kinds_bits |= COREWEBVIEW2_BROWSING_DATA_KINDS_BROWSING_HISTORY.0
            | COREWEBVIEW2_BROWSING_DATA_KINDS_DOWNLOAD_HISTORY.0;
    }
    if clear_cache {
        kinds_bits |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0
            | COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE.0;
    }
    if clear_cookies {
        kinds_bits |= COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES.0
            | COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE.0;
    }
    if kinds_bits == 0 {
        on_done(Ok(()));
        return;
    }

    let profile = match profile_of(webview).and_then(|p| p.cast::<ICoreWebView2Profile2>()) {
        Ok(profile) => profile,
        Err(e) => return on_done(Err(e.message())),
    };
    let done = Rc::new(std::cell::Cell::new(Some(on_done)));
    let answer = Rc::clone(&done);
    let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |res| {
        if let Some(done) = answer.take() {
            done(res.map_err(|e| e.message()));
        }
        Ok(())
    }));
    let kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(kinds_bits);
    // `done` may only be taken after a failed call; the engine needs it otherwise.
    let started = unsafe {
        match since {
            Some(since) => {
                profile.ClearBrowsingDataInTimeRange(kinds, since as f64, f64::MAX, &handler)
            }
            None => profile.ClearBrowsingData(kinds, &handler),
        }
    };
    if let Err(e) = started {
        if let Some(done) = done.take() {
            done(Err(e.message()));
        }
    }
}

/// The profile a view belongs to.
pub fn profile_of(webview: &WebView) -> windows_core::Result<ICoreWebView2Profile> {
    unsafe { webview.webview().cast::<ICoreWebView2_13>()?.Profile() }
}

/// Collect our host PID plus every descendant child PID (all spawned
/// `msedgewebview2.exe` browser/GPU/network/renderer processes) via a single
/// `CreateToolhelp32Snapshot` pass.
pub fn collect_process_tree_pids() -> Vec<u32> {
    let root_pid = unsafe { GetCurrentProcessId() };
    let mut tree = vec![root_pid];

    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return tree;
    };

    let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    unsafe {
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                children_map
                    .entry(entry.th32ParentProcessID)
                    .or_default()
                    .push(entry.th32ProcessID);
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }

    let mut queue = VecDeque::new();
    queue.push_back(root_pid);
    while let Some(pid) = queue.pop_front() {
        if let Some(kids) = children_map.get(&pid) {
            for &child in kids {
                if !tree.contains(&child) {
                    tree.push(child);
                    queue.push_back(child);
                }
            }
        }
    }

    tree
}

/// Measure `(process_count, total_working_set_mb, total_private_mb)` across
/// `brave-rust.exe` and all descendant WebView2 processes.
pub fn sample_process_tree_memory() -> (u32, f32, f32) {
    let pids = collect_process_tree_pids();
    let mut counted: u32 = 0;
    let mut total_ws: u64 = 0;
    let mut total_private: u64 = 0;

    for pid in pids {
        unsafe {
            let handle = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
                false,
                pid,
            )
            .or_else(|_| OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid));

            let Ok(handle) = handle else {
                continue;
            };

            let mut counters = PROCESS_MEMORY_COUNTERS_EX {
                cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                ..Default::default()
            };

            let ok = K32GetProcessMemoryInfo(
                handle,
                (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX)
                    .cast::<PROCESS_MEMORY_COUNTERS>(),
                counters.cb,
            );
            let _ = CloseHandle(handle);

            if ok.as_bool() {
                counted += 1;
                total_ws = total_ws.saturating_add(counters.WorkingSetSize as u64);
                total_private = total_private.saturating_add(counters.PrivateUsage as u64);
            }
        }
    }

    (
        counted.max(1),
        (total_ws as f32) / BYTES_PER_MIB,
        (total_private as f32) / BYTES_PER_MIB,
    )
}

/// Release unused working-set pages back to Windows across `brave-rust.exe`
/// and all descendant WebView2 processes via `K32EmptyWorkingSet`.
pub fn trim_process_tree_memory() {
    let pids = collect_process_tree_pids();
    let current_pid = unsafe { GetCurrentProcessId() };

    for pid in pids {
        unsafe {
            if pid == current_pid {
                let _ = K32EmptyWorkingSet(GetCurrentProcess());
                continue;
            }
            if let Ok(handle) = OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            ) {
                let _ = K32EmptyWorkingSet(handle);
                let _ = CloseHandle(handle);
            }
        }
    }
}

/// Enable or disable Windows EcoQoS (`ProcessPowerThrottling` execution speed
/// and timer resolution throttling) across the host process and descendant
/// WebView2 processes when unfocused/minimized. Safely ignored on older Windows
/// builds or protected child processes.
pub fn set_process_eco_qos(enabled: bool) {
    let mask =
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION;
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: mask,
        StateMask: if enabled { mask } else { 0 },
    };
    let state_ptr = (&state as *const PROCESS_POWER_THROTTLING_STATE).cast::<c_void>();
    let state_size = std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32;

    let current_pid = unsafe { GetCurrentProcessId() };
    let pids = collect_process_tree_pids();
    for pid in pids {
        unsafe {
            if pid == current_pid {
                let _ = SetProcessInformation(
                    GetCurrentProcess(),
                    ProcessPowerThrottling,
                    state_ptr,
                    state_size,
                );
                continue;
            }
            if let Ok(handle) = OpenProcess(PROCESS_SET_INFORMATION, false, pid) {
                let _ = SetProcessInformation(
                    handle,
                    ProcessPowerThrottling,
                    state_ptr,
                    state_size,
                );
                let _ = CloseHandle(handle);
            }
        }
    }
}

/// Enforce `WS_CLIPSIBLINGS` and deterministic sibling z-order (`HWND_BOTTOM` for
/// Chrome UI, `HWND_TOP` for the active Content WebView) so child HWNDs never
/// bleed or clip into each other.
pub fn configure_z_order(webview: &WebView, z: ZOrder) {
    let hwnd = webview.hwnd();
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let clip_flag = WS_CLIPSIBLINGS.0 as isize;
        if (style & clip_flag) == 0 {
            let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, style | clip_flag);
        }

        let insert_after = match z {
            ZOrder::Bottom => HWND_BOTTOM,
            ZOrder::Top => HWND_TOP,
        };
        let _ = SetWindowPos(
            hwnd,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOOWNERZORDER | SWP_NOSIZE,
        );
    }
}

/// Abort an in-flight navigation/load cleanly via `ICoreWebView2::Stop`.
pub fn stop_loading(webview: &WebView) {
    let core = webview.webview();
    unsafe {
        let _ = core.Stop();
    }
}

pub fn wake(webview: &WebView) {
    if let Ok(wv3) = webview.webview().cast::<ICoreWebView2_3>() {
        unsafe {
            let _ = wv3.Resume();
        }
    }
}

/// Soft-suspend a background tab using WebView2's `ICoreWebView2_3::TrySuspend`
/// + `MemoryUsageLevel::Low` after hiding the child HWND.
pub fn suspend(webview: &WebView) {
    let _ = webview.set_visible(false);
    set_memory_usage_low(webview, true);

    if let Ok(wv3) = webview.webview().cast::<ICoreWebView2_3>() {
        let handler = TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe {
            let _ = wv3.TrySuspend(&handler);
        }
    }
}

/// Resume a suspended WebView2 tab via `ICoreWebView2_3::Resume` and restore
/// normal memory usage + visibility.
pub fn resume(webview: &WebView) {
    wake(webview);
    set_memory_usage_low(webview, false);
    let _ = webview.set_visible(true);
}

/// Query `ICoreWebView2_8::IsDocumentPlayingAudio`, gracefully returning `false`
/// on older WebView2 runtimes or COM errors.
pub fn is_playing_audio(webview: &WebView) -> bool {
    let Ok(wv8) = webview.webview().cast::<ICoreWebView2_8>() else {
        return false;
    };
    let mut playing = BOOL::default();
    unsafe {
        if wv8.IsDocumentPlayingAudio(&mut playing).is_ok() {
            return playing.as_bool();
        }
    }
    false
}

/// Wire Brave Shields (`adblock-rust`) into WebView2's `WebResourceRequested`
/// pipeline so blocked ad/tracker requests receive an empty `204 No Content`
/// response and update UI counters in real time.
pub fn attach_shields_hook(webview: &WebView, guard: Guard, report: Rc<dyn Fn(PageEvent)>)
{
    let core = webview.webview();
    let env = webview.environment();

    unsafe {
        let star = HSTRING::from("*");
        let filter_ok = match core.cast::<ICoreWebView2_22>() {
            Ok(wv22) => wv22
                .AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &star,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )
                .is_ok(),
            Err(_) => false,
        };
        if !filter_ok {
            let _ = core.AddWebResourceRequestedFilter(
                &star,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            );
        }

        let mut token: i64 = 0;
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
            let Some(args) = args else {
                return Ok(());
            };

            let request = args.Request()?;
            let uri = {
                let mut pwstr = PWSTR::null();
                request.Uri(&mut pwstr)?;
                take_pwstr(pwstr)
            };

            if is_internal_or_chrome_url(&uri) {
                return Ok(());
            }

            let method = {
                let mut pwstr = PWSTR::null();
                if request.Method(&mut pwstr).is_ok() {
                    take_pwstr(pwstr).to_ascii_lowercase()
                } else {
                    "get".to_string()
                }
            };

            // Never intercept CORS preflight requests — returning a bare 204
            // without Access-Control-Allow-Origin breaks XHR/fetch & DRM license
            // flows (e.g. Spotify `spclient.wg.spotify.com` Widevine requests).
            if method == "options" {
                return Ok(());
            }

            let source_url = sender
                .as_ref()
                .and_then(|wv| read_source_url(wv))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| uri.clone());

            let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
            let _ = args.ResourceContext(&mut ctx);
            let request_type = map_resource_context(ctx);

            let blocked = guard.shields().look_at(&uri, &source_url, request_type, &method);
            if let Some(blocked) = blocked {
                let stand_in = blocked.stand_in.and_then(|file| stand_in_response(&env, &request, &file));
                let nothing = || {
                    let headers = windows_core::w!("Content-Type: text/plain\r\n");
                    env.CreateWebResourceResponse(None, 204, windows_core::w!("No Content"), headers).ok()
                };
                if let Some(response) = stand_in.or_else(nothing) {
                    let _ = args.SetResponse(&response);
                }
                let host = extract_host_slice(&uri).unwrap_or_default().to_string();
                report(PageEvent::Blocked(blocked.kind, host));
            } else if guard.sends_gpc() {
                if let Ok(headers) = request.Headers() {
                    let _ = headers.SetHeader(windows_core::w!("Sec-GPC"), windows_core::w!("1"));
                }
            }

            Ok(())
        }));

        let _ = core.add_WebResourceRequested(&handler, &mut token);
    }
}

/// Larger than any of them.
const MAX_STAND_IN: usize = 64 * 1024;

/// An answer with a harmless file, given as a `data:` address.
unsafe fn stand_in_response(
    env: &ICoreWebView2Environment,
    request: &ICoreWebView2WebResourceRequest,
    file: &str,
) -> Option<ICoreWebView2WebResourceResponse> {
    let mime = file.strip_prefix("data:")?.split(';').next()?;
    let bytes = decode_base64_image(file, MAX_STAND_IN).ok()?;
    let stream = SHCreateMemStream(Some(&bytes));
    // Scripts and requests of the page may read it, as they could the real one.
    let origin = request.Headers().ok().map(|headers| {
        read_text(|p| headers.GetHeader(windows_core::w!("Origin"), p))
    });
    let origin = origin.filter(|o| !o.is_empty() && !o.contains(['\r', '\n']));
    let access = origin.map_or_else(String::new, |origin| {
        format!("Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Credentials: true\r\n")
    });
    let headers = HSTRING::from(format!(
        "Content-Type: {mime}\r\nCache-Control: no-store\r\nCross-Origin-Resource-Policy: cross-origin\r\n{access}"
    ));
    env.CreateWebResourceResponse(stream.as_ref(), 200, windows_core::w!("OK"), &headers).ok()
}

/// Whether pages may run scripts. The browser's own still do.
pub fn set_scripts_allowed(core: &ICoreWebView2, allowed: bool) {
    unsafe {
        let Ok(settings) = core.Settings() else {
            return;
        };
        let mut now = BOOL::default();
        if settings.IsScriptEnabled(&mut now).is_ok() && now.as_bool() != allowed {
            let _ = settings.SetIsScriptEnabled(allowed);
        }
    }
}

/// The address of the page's icon.
pub fn icon_address(page: &ICoreWebView2) -> Option<String> {
    let page = page.cast::<ICoreWebView2_15>().ok()?;
    let address = read_text(|p| unsafe { page.FaviconUri(p) });
    (!address.is_empty()).then_some(address)
}

/// Have the engine load the page's icon, mostly from what it has kept already.
pub fn fetch_icon(page: &ICoreWebView2, done: impl FnOnce(Vec<u8>) + 'static) {
    let Some(address) = icon_address(page).filter(|a| a.starts_with("http")) else {
        return small_icon(page, done);
    };
    let owner = page.clone();
    load_file(page, address, MAX_BYTES, move |found| match found.filter(|b| is_picture(b)) {
        Some(bytes) => done(bytes),
        None => small_icon(&owner, done),
    });
}

/// Look for the icon of a website that is not open: at the usual place first, then where
/// its front page says.
pub fn find_icon(
    page: &ICoreWebView2,
    origin: &str,
    max_page: usize,
    done: impl FnOnce(Option<Vec<u8>>) + 'static,
) {
    let front = format!("{origin}/");
    let owner = page.clone();
    load_file(page, format!("{front}favicon.ico"), MAX_BYTES, move |usual| {
        let usual = usual.filter(|b| is_picture(b));
        if usual.as_deref().is_some_and(is_sharp) {
            return done(usual);
        }
        let again = owner.clone();
        load_file(&owner, front.clone(), max_page, move |html| {
            let html = html.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            let Some(address) = icon_in(&html, &front) else {
                return done(usual);
            };
            load_file(&again, address, MAX_BYTES, move |named| {
                done(named.filter(|b| is_picture(b)).or(usual));
            });
        });
    });
}

/// Have the engine load a file for a page, without cookies. This way it takes the same route
/// as pages do, whatever proxy or DNS they use. Only the beginning of files over `max` bytes.
fn load_file(
    page: &ICoreWebView2,
    address: String,
    max: usize,
    done: impl FnOnce(Option<Vec<u8>>) + 'static,
) {
    let owner = page.clone();
    devtools(page, "Page.getFrameTree", &json!({}), move |tree| {
        let frame = &tree["frameTree"]["frame"]["id"];
        let options = json!({ "disableCache": false, "includeCredentials": false });
        let what = json!({ "frameId": frame, "url": address, "options": options });
        let page = owner.clone();
        devtools(&owner, "Network.loadNetworkResource", &what, move |found| {
            let found = &found["resource"];
            let stream = found["stream"].as_str().filter(|_| found["httpStatusCode"] == 200);
            let Some(stream) = stream.map(String::from) else {
                return done(None);
            };
            let part = json!({ "handle": stream, "size": max + 1 });
            let owner = page.clone();
            devtools(&page, "IO.read", &part, move |part| {
                devtools(&owner, "IO.close", &json!({ "handle": stream }), |_| {});
                let data = part["data"].as_str().unwrap_or_default();
                done(if part["base64Encoded"] == true {
                    decode_base64_image(data, max + 1).ok()
                } else {
                    Some(data.as_bytes().to_vec())
                });
            });
        });
    });
}

/// The icon as the engine draws it, which is small but always there.
fn small_icon(page: &ICoreWebView2, done: impl FnOnce(Vec<u8>) + 'static) {
    let Ok(page) = page.cast::<ICoreWebView2_15>() else {
        return;
    };
    let mut done = Some(done);
    let handler = GetFaviconCompletedHandler::create(Box::new(move |_, picture| {
        let (Some(picture), Some(done)) = (picture, done.take()) else {
            return Ok(());
        };
        let mut bytes = vec![0; MAX_BYTES + 1];
        let mut length = 0;
        while length < bytes.len() {
            let rest = &mut bytes[length..];
            let mut read = 0;
            let size = rest.len() as u32;
            let result = unsafe { picture.Read(rest.as_mut_ptr().cast(), size, Some(&mut read)) };
            if result.is_err() || read == 0 {
                break;
            }
            length += read as usize;
        }
        bytes.truncate(length);
        done(bytes);
        Ok(())
    }));
    let _ = unsafe { page.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &handler) };
}

/// Ask the engine through its tools for developers. The answer is null when it fails.
fn devtools(
    page: &ICoreWebView2,
    method: &str,
    params: &serde_json::Value,
    done: impl FnOnce(serde_json::Value) + 'static,
) {
    let mut done = Some(done);
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, answer| {
        if let Some(done) = done.take() {
            done(serde_json::from_str(&answer).unwrap_or_default());
        }
        Ok(())
    }));
    let params = HSTRING::from(params.to_string());
    let _ = unsafe { page.CallDevToolsProtocolMethod(&HSTRING::from(method), &params, &handler) };
}

/// Report what changes about a page: address, history, sound, icon, zoom, focus.
pub fn attach_state_hooks(webview: &WebView, report: &Rc<dyn Fn(PageEvent)>) {
    let core = webview.webview();
    let controller = webview.controller();
    let mut token = 0;
    let to = |report: &Rc<dyn Fn(PageEvent)>| Rc::clone(report);
    unsafe {
        let on = to(report);
        let source = SourceChangedEventHandler::create(Box::new(move |page, _| {
            if let Some(page) = page {
                on(PageEvent::Source(read_text(|p| page.Source(p))));
            }
            Ok(())
        }));
        let _ = core.add_SourceChanged(&source, &mut token);

        let on = to(report);
        let history = HistoryChangedEventHandler::create(Box::new(move |page, _| {
            if let Some(page) = page {
                let (mut back, mut forward) = (BOOL::default(), BOOL::default());
                let _ = page.CanGoBack(&mut back);
                let _ = page.CanGoForward(&mut forward);
                on(PageEvent::History {
                    back: back.as_bool(),
                    forward: forward.as_bool(),
                });
            }
            Ok(())
        }));
        let _ = core.add_HistoryChanged(&history, &mut token);

        let on = to(report);
        let sound = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |page, _| {
            if let Some(page) = page.and_then(|p| p.cast::<ICoreWebView2_8>().ok()) {
                let mut playing = BOOL::default();
                page.IsDocumentPlayingAudio(&mut playing)?;
                on(PageEvent::Audio(playing.as_bool()));
            }
            Ok(())
        }));
        if let Ok(core) = core.cast::<ICoreWebView2_8>() {
            let _ = core.add_IsDocumentPlayingAudioChanged(&sound, &mut token);
        }

        let on = to(report);
        let icon = FaviconChangedEventHandler::create(Box::new(move |page, _| {
            if let Some(address) = page.and_then(|p| icon_address(&p)) {
                on(PageEvent::IconAddress(address));
            }
            Ok(())
        }));
        if let Ok(core) = core.cast::<ICoreWebView2_15>() {
            let _ = core.add_FaviconChanged(&icon, &mut token);
        }

        let on = to(report);
        let fullscreen = ContainsFullScreenElementChangedEventHandler::create(Box::new(
            move |page, _| {
                if let Some(page) = page {
                    let mut full = BOOL::default();
                    page.ContainsFullScreenElement(&mut full)?;
                    on(PageEvent::Fullscreen(full.as_bool()));
                }
                Ok(())
            },
        ));
        let _ = core.add_ContainsFullScreenElementChanged(&fullscreen, &mut token);

        let on = to(report);
        let close = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            on(PageEvent::CloseRequested);
            Ok(())
        }));
        let _ = core.add_WindowCloseRequested(&close, &mut token);

        let on = to(report);
        let zoom = ZoomFactorChangedEventHandler::create(Box::new(move |view, _| {
            if let Some(view) = view {
                let mut factor = 1.0;
                view.ZoomFactor(&mut factor)?;
                on(PageEvent::Zoom((factor * 100.0).round().clamp(50.0, 200.0) as u16));
            }
            Ok(())
        }));
        let _ = controller.add_ZoomFactorChanged(&zoom, &mut token);

        let on = to(report);
        let focus = FocusChangedEventHandler::create(Box::new(move |_, _| {
            on(PageEvent::Focused);
            Ok(())
        }));
        let _ = controller.add_GotFocus(&focus, &mut token);
    }
}

type WaitingWindow = (ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Deferral);

thread_local! {
    /// Windows that pages asked for and that have no view yet, by number.
    static WAITING: RefCell<(u64, HashMap<u64, WaitingWindow>)> = RefCell::default();
}

/// Report the windows that a page opens. The page waits meanwhile, so the view can be
/// made only then and still have the page as its opener.
pub fn attach_new_windows(
    webview: &WebView,
    report: Rc<dyn Fn(PageEvent)>,
    goes_behind: impl Fn() -> bool + 'static,
) {
    let handler = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut is_wanted = BOOL::default();
        let (url, waiting) = unsafe {
            args.IsUserInitiated(&mut is_wanted)?;
            (read_text(|p| args.Uri(p)), (args.clone(), args.GetDeferral()?))
        };
        let id = WAITING.with_borrow_mut(|(last, list)| {
            *last += 1;
            list.insert(*last, waiting);
            *last
        });
        report(PageEvent::NewWindow {
            id,
            url,
            background: goes_behind(),
            is_wanted: is_wanted.as_bool(),
        });
        Ok(())
    }));
    let mut token = 0;
    let _ = unsafe { webview.webview().add_NewWindowRequested(&handler, &mut token) };
}

/// Give a window that a page asked for its view, or refuse it.
pub fn answer_new_window(id: u64, view: Option<&WebView>) -> bool {
    let Some((args, deferral)) = WAITING.with_borrow_mut(|(_, list)| list.remove(&id)) else {
        return false;
    };
    unsafe {
        let given = view.is_some_and(|v| args.SetNewWindow(&v.webview()).is_ok());
        let _ = args.SetHandled(true);
        let _ = deferral.Complete();
        given
    }
}

pub fn refuse_new_window(id: u64) {
    answer_new_window(id, None);
}

/// A popup goes away when it closes itself or the user turns to something else.
pub fn attach_close_hooks(webview: &WebView, on_event: Rc<dyn Fn(PopupEvent)>) {
    let mut token = 0;
    unsafe {
        let on = Rc::clone(&on_event);
        let close = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            on(PopupEvent::Close);
            Ok(())
        }));
        let _ = webview.webview().add_WindowCloseRequested(&close, &mut token);
        let blur = FocusChangedEventHandler::create(Box::new(move |_, _| {
            on_event(PopupEvent::Blurred);
            Ok(())
        }));
        let _ = webview.controller().add_LostFocus(&blur, &mut token);
    }
}

/// Intercept browser-level keyboard shortcuts directly from WebView2 controllers
/// so hotkeys work identically whether focus is inside Chrome UI or web content.
pub fn attach_accelerator_hook<F>(webview: &WebView, on_shortcut: F)
where
    F: Fn(BrowserShortcut) + 'static,
{
    let controller = webview.controller();
    unsafe {
        let mut token: i64 = 0;
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };

            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            args.KeyEventKind(&mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                return Ok(());
            }

            let mut vk: u32 = 0;
            args.VirtualKey(&mut vk)?;

            let ctrl = key_down(VK_CONTROL.0 as i32);
            let shift = key_down(VK_SHIFT.0 as i32);
            let alt = key_down(VK_MENU.0 as i32);

            if let Some(shortcut) = match_shortcut(vk, ctrl, shift, alt) {
                let _ = args.SetHandled(true);
                on_shortcut(shortcut);
            }

            Ok(())
        }));
        let _ = controller.add_AcceleratorKeyPressed(&handler, &mut token);
    }
}

#[inline]
unsafe fn key_down(vk: i32) -> bool {
    (GetKeyState(vk) as u16 & 0x8000) != 0
}

unsafe fn read_source_url(webview: &ICoreWebView2) -> Option<String> {
    let mut pwstr = PWSTR::null();
    webview.Source(&mut pwstr).ok()?;
    Some(take_pwstr(pwstr))
}

fn map_resource_context(ctx: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
    match ctx {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "document",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST => "xmlhttprequest",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "fetch",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_CSP_VIOLATION_REPORT => "csp",
        _ => "other",
    }
}
