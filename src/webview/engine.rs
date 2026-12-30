//! The engine itself: which build of it runs, and what happens when a part of it crashes.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::ProcessFailedEventHandler;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_core::{w, PWSTR};
use wry::{WebView, WebViewExtWindows};

use crate::types::EngineInfo;

/// A new version comes out every few weeks. One this old was forgotten.
const OLD_AFTER: Duration = Duration::from_secs(90 * 24 * 60 * 60);
const SERVICE_DISABLED: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crash {
    /// What draws the page. The engine starts another when it loads something.
    Page,
    /// All of it. No view works from here on.
    Engine,
}

pub fn on_crash(webview: &WebView, report: impl Fn(Crash) + 'static) {
    let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        if let Some(args) = args {
            unsafe { args.ProcessFailedKind(&mut kind)? };
        }
        match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => report(Crash::Engine),
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => report(Crash::Page),
            // The engine replaces the other parts without anybody noticing.
            _ => {}
        }
        Ok(())
    }));
    let _ = unsafe { webview.webview().add_ProcessFailed(&handler, &mut 0) };
}

/// About the engine that shows `webview`.
pub fn info(webview: &WebView) -> EngineInfo {
    let built = program_of(webview).and_then(|p| std::fs::metadata(p).ok()?.modified().ok());
    describe(super::windows::engine_version(), built, SystemTime::now(), are_updates_off())
}

fn describe(version: String, built: Option<SystemTime>, now: SystemTime, is_off: bool) -> EngineInfo {
    let is_old = built.and_then(|b| now.duration_since(b).ok()).is_some_and(|age| age > OLD_AFTER);
    let built_at = built.and_then(|b| b.duration_since(UNIX_EPOCH).ok());
    EngineInfo {
        version,
        built_at: built_at.map(|t| t.as_secs() as i64),
        is_old,
        updates_off: is_old && is_off,
    }
}

fn program_of(webview: &WebView) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    unsafe {
        let mut pid = 0;
        webview.webview().BrowserProcessId(&mut pid).ok()?;
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let text = PWSTR(path.as_mut_ptr());
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, text, &mut len);
        let _ = CloseHandle(process);
        read.ok()?;
    }
    Some(String::from_utf16_lossy(&path[..len as usize]))
}

/// Whether the service of Windows that keeps the engine current was turned off.
fn are_updates_off() -> bool {
    let key = w!("SYSTEM\\CurrentControlSet\\Services\\edgeupdate");
    let (mut start, mut size) = (0u32, 4u32);
    let value = Some((&raw mut start).cast());
    let found = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("Start"), RRF_RT_REG_DWORD, None, value, Some(&mut size))
    };
    found.is_ok() && start == SERVICE_DISABLED
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_a_forgotten_engine() {
        let day = Duration::from_secs(24 * 60 * 60);
        let now = UNIX_EPOCH + day * 1000;
        let of = |age: u32, is_off| describe("148.0".into(), Some(now - day * age), now, is_off);
        assert!(!of(30, true).is_old && !of(30, true).updates_off, "current, however it got here");
        assert!(of(200, false).is_old && !of(200, false).updates_off);
        assert!(of(200, true).updates_off);
        assert_eq!(of(200, true).built_at, Some(800 * 24 * 60 * 60));
        assert!(!describe(String::new(), None, now, true).is_old, "not known is not old");
        assert!(!describe(String::new(), Some(now + day), now, true).is_old, "a wrong clock");
    }
}
