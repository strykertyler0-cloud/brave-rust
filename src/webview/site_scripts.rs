//! Scripts that Shields run on single sites. They have to come before the page's own, so
//! each is handed to the engine when a page or a frame of that site is asked for, which is
//! before it begins.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{take_pwstr, AddScriptToExecuteOnDocumentCreatedCompletedHandler, NavigationStartingEventHandler};
use windows_core::{HSTRING, PWSTR};
use wry::{WebView, WebViewExtWindows};

use super::windows::{read_text, set_scripts_allowed};
use crate::guard::Guard;
use crate::shields::extract_domain;

/// A page with more kinds of frames than this has other problems.
const MAX_SITES: usize = 24;

struct Script {
    text: String,
    /// `None` until the engine has answered.
    id: Option<HSTRING>,
}

/// What the engine runs now, by host.
type Running = Rc<RefCell<HashMap<String, Script>>>;

#[derive(Clone)]
pub struct SiteScripts {
    core: ICoreWebView2,
    guard: Guard,
    running: Running,
}

impl SiteScripts {
    /// The page is about to load again. The engine does that so quickly that a script which
    /// it hears of only then comes too late.
    pub fn before_reload(&self) {
        let url = read_text(|p| unsafe { self.core.Source(p) });
        self.prepare(&url, true);
    }
}

pub fn attach(webview: &WebView, guard: Guard) -> SiteScripts {
    let core = webview.webview();
    let scripts = SiteScripts { core: core.clone(), guard, running: Running::default() };
    let handler = |is_page: bool| {
        let scripts = scripts.clone();
        NavigationStartingEventHandler::create(Box::new(move |sender, args| {
            let (Some(core), Some(args)) = (sender, args) else {
                return Ok(());
            };
            let mut uri = PWSTR::null();
            unsafe { args.Uri(&mut uri)? };
            let url = take_pwstr(uri);
            if is_page {
                set_scripts_allowed(&core, scripts.guard.allows_scripts(&url));
            }
            scripts.prepare(&url, is_page);
            Ok(())
        }))
    };
    unsafe {
        let _ = core.add_NavigationStarting(&handler(true), &mut 0);
        let _ = core.add_FrameNavigationStarting(&handler(false), &mut 0);
    }
    scripts
}

impl SiteScripts {
    fn prepare(&self, url: &str, is_page: bool) {
        let Self { core, guard, running } = self;
        let host = extract_domain(url).unwrap_or_default();
        let script = guard.shields().site_script(url);
        let mut now = running.borrow_mut();
        // A new page: what the last one needed is over.
        let mut outdated = Vec::new();
        now.retain(|of, known| {
            let stays = if *of == host { script.as_ref() == Some(&known.text) } else { !is_page };
            if !stays {
                outdated.extend(known.id.take());
            }
            stays
        });
        for id in outdated {
            let _ = unsafe { core.RemoveScriptToExecuteOnDocumentCreated(&id) };
        }
        let Some(script) = script.filter(|_| now.len() < MAX_SITES && !now.contains_key(&host)) else {
            return;
        };
        let text = HSTRING::from(&script);
        now.insert(host.clone(), Script { text: script.clone(), id: None });
        drop(now);

        let (running, owner) = (Rc::clone(running), core.clone());
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |result, id: String| {
            result?;
            let id = HSTRING::from(id);
            match running.borrow_mut().get_mut(&host) {
                Some(known) if known.text == script && known.id.is_none() => known.id = Some(id),
                // Not wanted any more.
                _ => {
                    let _ = unsafe { owner.RemoveScriptToExecuteOnDocumentCreated(&id) };
                }
            }
            Ok(())
        }));
        let _ = unsafe { core.AddScriptToExecuteOnDocumentCreated(&text, &handler) };
    }
}
