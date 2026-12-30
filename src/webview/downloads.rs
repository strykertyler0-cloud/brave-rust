//! Downloads as WebView2 runs them. The engine transfers the bytes and scans the
//! result; which downloads run, where to and when is decided in `app::downloads`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BytesReceivedChangedEventHandler, DownloadStartingEventHandler, GetCookiesCompletedHandler,
    StateChangedEventHandler,
};
use windows_core::{w, Interface, BOOL, HSTRING};
use wry::{WebView, WebViewExtWindows};

use super::windows::read_text;
use super::PageEvent;
use crate::types::{Cookie, CookieKey};

/// A page wants to start a download; it waits for [`begin`] or [`refuse`].
#[derive(Debug)]
pub struct DownloadOffer {
    pub id: u64,
    pub url: String,
    /// Where the engine would put it.
    pub path: String,
    pub total: u64,
    /// The page that wants it.
    pub page: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineState {
    Running,
    Paused,
    Completed,
    Cancelled,
    /// With the reason in plain words.
    Failed(&'static str),
}

#[derive(Debug)]
pub struct DownloadProgress {
    pub id: u64,
    pub received: u64,
    pub total: u64,
    pub state: EngineState,
}

type Report = Rc<dyn Fn(PageEvent)>;

type Waiting = (ICoreWebView2DownloadStartingEventArgs, ICoreWebView2Deferral);

struct Transfer {
    op: ICoreWebView2DownloadOperation,
    /// Its objects from before an interruption. Without them the engine reports
    /// nothing more about the download.
    _before: Vec<ICoreWebView2DownloadOperation>,
    waiting: Option<Waiting>,
    report: Report,
    url: String,
    /// Where it is being saved, once it has started.
    path: Option<PathBuf>,
}

#[derive(Default)]
struct Transfers {
    last_id: u64,
    list: HashMap<u64, Transfer>,
}

thread_local! {
    /// All downloads the engine still knows. WebView2 objects belong to the UI thread.
    static TRANSFERS: RefCell<Transfers> = RefCell::default();
}

/// Number new downloads after the ones already in the history.
pub fn set_last_download_id(id: u64) {
    TRANSFERS.with_borrow_mut(|t| t.last_id = t.last_id.max(id));
}

/// The engine carries on by itself after a lost connection, and announces that as if
/// it were another download.
unsafe fn was_interrupted(op: &ICoreWebView2DownloadOperation) -> bool {
    let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
    op.InterruptReason(&mut reason).is_ok() && reason != COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE
}

pub(super) fn attach(webview: &WebView, report: Report) {
    let handler = DownloadStartingEventHandler::create(Box::new(move |sender, args| {
        let Some(args) = args else {
            return Ok(());
        };
        unsafe {
            args.SetHandled(true)?;
            let op = args.DownloadOperation()?;
            let mut total = 0;
            let _ = op.TotalBytesToReceive(&mut total);
            let url = read_text(|p| op.Uri(p));
            let path = read_text(|p| args.ResultFilePath(p));
            let waiting = Some((args.clone(), args.GetDeferral()?));
            let continued = TRANSFERS.with_borrow_mut(|t| {
                let broken = |t: &Transfer| t.url == url && Rc::ptr_eq(&t.report, &report) && was_interrupted(&t.op);
                let (id, transfer) = t.list.iter_mut().find(|(_, t)| broken(t))?;
                let old = std::mem::replace(&mut transfer.op, op.clone());
                transfer._before.push(old);
                let before = std::mem::replace(&mut transfer.waiting, waiting.clone());
                Some((*id, before))
            });
            if let Some((id, before)) = continued {
                if let Some((_, deferral)) = before {
                    let _ = deferral.Complete();
                }
                report(PageEvent::DownloadContinues(id));
                return Ok(());
            }
            let id = TRANSFERS.with_borrow_mut(|t| {
                t.last_id += 1;
                let transfer = Transfer {
                    op,
                    _before: Vec::new(),
                    waiting,
                    report: Rc::clone(&report),
                    url: url.clone(),
                    path: None,
                };
                t.list.insert(t.last_id, transfer);
                t.last_id
            });
            report(PageEvent::DownloadOffered(DownloadOffer {
                id,
                url,
                path,
                total: total.max(0) as u64,
                page: sender.map(|s| read_text(|p| s.Source(p))).unwrap_or_default(),
            }));
        }
        Ok(())
    }));
    if let Ok(core) = webview.webview().cast::<ICoreWebView2_4>() {
        let mut token = 0;
        let _ = unsafe { core.add_DownloadStarting(&handler, &mut token) };
    }
}

/// Let an offered download start, saving to `path`.
pub fn begin_download(id: u64, path: &Path) -> bool {
    let taken = TRANSFERS.with_borrow_mut(|t| {
        let transfer = t.list.get_mut(&id)?;
        let (args, deferral) = transfer.waiting.take()?;
        transfer.path = Some(path.to_path_buf());
        Some((args, deferral, transfer.op.clone(), Rc::clone(&transfer.report)))
    });
    let Some((args, deferral, op, report)) = taken else {
        return false;
    };
    unsafe {
        let mut token = 0;
        let on_bytes = Rc::clone(&report);
        let bytes = BytesReceivedChangedEventHandler::create(Box::new(move |op, _| {
            if let Some(op) = op {
                on_bytes(PageEvent::DownloadProgress(snapshot(id, &op)));
            }
            Ok(())
        }));
        let _ = op.add_BytesReceivedChanged(&bytes, &mut token);
        let state = StateChangedEventHandler::create(Box::new(move |op, _| {
            if let Some(op) = op {
                report(PageEvent::DownloadProgress(snapshot(id, &op)));
            }
            Ok(())
        }));
        let _ = op.add_StateChanged(&state, &mut token);
        let named = args.SetResultFilePath(&HSTRING::from(path)).is_ok();
        if !named {
            let _ = args.SetCancel(true);
        }
        let _ = deferral.Complete();
        named
    }
}

/// The file the engine writes for a download that has started.
pub fn saved_at(id: u64) -> Option<PathBuf> {
    TRANSFERS.with_borrow(|t| t.list.get(&id)?.path.clone())
}

/// Turn an offered download away.
pub fn refuse_download(id: u64) {
    let transfer = TRANSFERS.with_borrow_mut(|t| t.list.remove(&id));
    if let Some((args, deferral)) = transfer.and_then(|t| t.waiting) {
        unsafe {
            let _ = args.SetCancel(true);
            let _ = deferral.Complete();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadControl {
    Pause,
    Resume,
    Cancel,
}

/// `false` when the engine no longer has the download or cannot do it.
pub fn control_download(id: u64, control: DownloadControl) -> bool {
    // The engine may report back at once, so nothing may be borrowed by then.
    let op = TRANSFERS.with_borrow(|t| t.list.get(&id).map(|t| t.op.clone()));
    let Some(op) = op else {
        return false;
    };
    unsafe {
        match control {
            DownloadControl::Pause => op.Pause().is_ok(),
            DownloadControl::Cancel => op.Cancel().is_ok(),
            DownloadControl::Resume => {
                let mut can = BOOL::default();
                op.CanResume(&mut can).is_ok() && can.as_bool() && op.Resume().is_ok()
            }
        }
    }
}

/// Drop the engine's side of a finished download.
pub fn release_download(id: u64) {
    TRANSFERS.with_borrow_mut(|t| t.list.remove(&id));
}

/// What the engine sends along when it asks for `url`: the cookies and its own name.
pub(super) fn identity(webview: &WebView, url: &str, done: impl FnOnce(String, String) + 'static) {
    let core = webview.webview();
    let agent = unsafe {
        core.Settings()
            .and_then(|s| s.cast::<ICoreWebView2Settings2>())
            .map(|s| read_text(|p| s.UserAgent(p)))
            .unwrap_or_default()
    };
    let manager = unsafe { core.cast::<ICoreWebView2_2>().and_then(|c| c.CookieManager()) };
    let done = Rc::new(RefCell::new(Some(done)));
    let answer = move |cookies: String, agent: String| {
        if let Some(done) = done.take() {
            done(cookies, agent);
        }
    };
    let (later, name) = (answer.clone(), agent.clone());
    let handler = GetCookiesCompletedHandler::create(Box::new(move |_, list| {
        later(list.map(|l| unsafe { cookie_header(&l) }).unwrap_or_default(), name);
        Ok(())
    }));
    let asked = manager.and_then(|m| unsafe { m.GetCookies(&HSTRING::from(url), &handler) });
    if asked.is_err() {
        answer(String::new(), agent);
    }
}

fn cookie_manager(webview: &WebView) -> Option<ICoreWebView2CookieManager> {
    unsafe { webview.webview().cast::<ICoreWebView2_2>().ok()?.CookieManager().ok() }
}

/// All cookies of the profile, without their values.
pub(super) fn cookies(webview: &WebView, done: impl FnOnce(Vec<Cookie>) + 'static) {
    let mut done = Some(done);
    let handler = GetCookiesCompletedHandler::create(Box::new(move |_, list| {
        if let Some(done) = done.take() {
            done(list.map(|l| unsafe { describe_cookies(&l) }).unwrap_or_default());
        }
        Ok(())
    }));
    if let Some(manager) = cookie_manager(webview) {
        let _ = unsafe { manager.GetCookies(&HSTRING::new(), &handler) };
    }
}

unsafe fn describe_cookies(list: &ICoreWebView2CookieList) -> Vec<Cookie> {
    let mut count = 0;
    let _ = list.Count(&mut count);
    let describe = |i| {
        let cookie = list.GetValueAtIndex(i).ok()?;
        let (mut expires, mut ends, mut secure, mut hidden) = (0.0, BOOL(0), BOOL(0), BOOL(0));
        let _ = cookie.Expires(&mut expires);
        let _ = cookie.IsSession(&mut ends);
        let _ = cookie.IsSecure(&mut secure);
        let _ = cookie.IsHttpOnly(&mut hidden);
        Some(Cookie {
            key: CookieKey {
                name: read_text(|p| cookie.Name(p)),
                domain: read_text(|p| cookie.Domain(p)),
                path: read_text(|p| cookie.Path(p)),
            },
            expires_at: (!ends.as_bool()).then_some(expires as i64),
            is_secure: secure.as_bool(),
            is_http_only: hidden.as_bool(),
        })
    };
    (0..count).filter_map(describe).collect()
}

pub(super) fn delete_cookie(webview: &WebView, key: &CookieKey) {
    if let Some(manager) = cookie_manager(webview) {
        let [name, domain, path] = [&key.name, &key.domain, &key.path].map(|text| HSTRING::from(text.as_str()));
        let _ = unsafe { manager.DeleteCookiesWithDomainAndPath(&name, &domain, &path) };
    }
}

unsafe fn cookie_header(list: &ICoreWebView2CookieList) -> String {
    let mut count = 0;
    let _ = list.Count(&mut count);
    let pair = |i| {
        let cookie = list.GetValueAtIndex(i).ok()?;
        Some(format!("{}={}", read_text(|p| cookie.Name(p)), read_text(|p| cookie.Value(p))))
    };
    (0..count).filter_map(pair).collect::<Vec<_>>().join("; ")
}

/// Whether Windows sends connections through another server, which only the engine
/// knows how to do.
pub fn uses_proxy() -> bool {
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
    let (mut on, mut size) = (0u32, 4u32);
    let script = unsafe {
        let value = Some((&raw mut on).cast());
        let _ = RegGetValueW(HKEY_CURRENT_USER, key, w!("ProxyEnable"), RRF_RT_REG_DWORD, None, value, Some(&mut size));
        RegGetValueW(HKEY_CURRENT_USER, key, w!("AutoConfigURL"), RRF_RT_REG_SZ, None, None, None)
    };
    on != 0 || script.is_ok()
}

/// Do for a file what the engine does for its own: note that it came from the internet
/// and have it checked. An error means that Windows did not accept it, and it is gone.
pub fn mark_as_downloaded(path: &Path, url: &str, referrer: &str) -> Result<(), String> {
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{AttachmentServices, IAttachmentExecute};
    const MAX_ADDRESS: usize = 2000;
    let url = if url.len() < MAX_ADDRESS { url } else { "about:internet" };
    let saved = unsafe {
        let is_ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let services: windows_core::Result<IAttachmentExecute> =
            CoCreateInstance(&AttachmentServices, None, CLSCTX_ALL);
        let saved = services.and_then(|services| {
            services.SetLocalPath(&HSTRING::from(path))?;
            services.SetSource(&HSTRING::from(url))?;
            if !referrer.is_empty() && referrer.len() < MAX_ADDRESS {
                let _ = services.SetReferrer(&HSTRING::from(referrer));
            }
            Ok(services.Save())
        });
        if is_ready {
            CoUninitialize();
        }
        saved
    };
    match saved {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => {
            crate::log_error!("Windows turned a downloaded file away: {e}");
            let _ = std::fs::remove_file(path);
            Err("Blocked: the security check did not pass".to_string())
        }
        // Without the service, at least leave the mark that Windows itself looks for.
        Err(_) => {
            let mut stream = path.as_os_str().to_os_string();
            stream.push(":Zone.Identifier");
            let _ = std::fs::write(stream, format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={url}\r\n"));
            Ok(())
        }
    }
}

unsafe fn snapshot(id: u64, op: &ICoreWebView2DownloadOperation) -> DownloadProgress {
    let (mut received, mut total) = (0, 0);
    let _ = op.BytesReceived(&mut received);
    let _ = op.TotalBytesToReceive(&mut total);
    let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
    let _ = op.State(&mut state);
    let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
    let _ = op.InterruptReason(&mut reason);
    DownloadProgress {
        id,
        received: received.max(0) as u64,
        total: total.max(0) as u64,
        state: match state {
            COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => EngineState::Completed,
            COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => interrupted(reason),
            _ => EngineState::Running,
        },
    }
}

fn interrupted(reason: COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> EngineState {
    EngineState::Failed(match reason {
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => return EngineState::Paused,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED => return EngineState::Cancelled,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE => "The disk is full",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED => {
            "Windows does not allow saving to that folder"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NAME_TOO_LONG => "The file name is too long",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE => "The file is too large",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS => "Blocked: the file is dangerous",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY => {
            "Blocked by a rule on this PC"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED => {
            "Blocked: the security check did not pass"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_SHORT
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_HASH_MISMATCH
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH => {
            "The file arrived incomplete"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_FAILED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TRANSIENT_ERROR => {
            "The file could not be saved"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT => "The connection timed out",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN => {
            "The website does not allow this download"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CERTIFICATE_PROBLEM => {
            "The website's certificate is not valid"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_BAD_CONTENT => {
            "The file is no longer on the website"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_INVALID_REQUEST => {
            "The connection was lost"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN
        | COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_DOWNLOAD_PROCESS_CRASHED => {
            "The browser stopped"
        }
        _ => "The website stopped the download",
    })
}
