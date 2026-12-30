//! Downloads as WebView2 runs them. The engine transfers the bytes and scans the
//! result; which downloads run, where to and when is decided in `app::downloads`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BytesReceivedChangedEventHandler, DownloadStartingEventHandler, StateChangedEventHandler,
};
use windows_core::{Interface, BOOL, HSTRING};
use wry::{WebView, WebViewExtWindows};

use super::windows::read_text;
use super::PageEvent;

/// A page wants to start a download; it waits for [`begin`] or [`refuse`].
#[derive(Debug)]
pub struct DownloadOffer {
    pub id: u64,
    pub url: String,
    /// Where the engine would put it.
    pub path: String,
    pub total: u64,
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
    let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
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
