//! Scripts that Shields run on single sites. They have to come before the page's own, so
//! each is handed to the engine when a page or a frame of that site is asked for, which is
//! before it begins. The engine takes a moment to have it, though. A page from the web takes
//! longer; one from the cache may not, so what the browser itself loads waits for the engine.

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
/// What happens once the script for a host is in place. Only the last wish counts.
type Waiting = Rc<RefCell<Option<(String, Box<dyn FnOnce(&ICoreWebView2)>)>>>;

#[derive(Clone)]
pub struct SiteScripts {
    core: ICoreWebView2,
    guard: Guard,
    running: Running,
    waiting: Waiting,
}

impl SiteScripts {
    /// Do `go`, which loads `url`, as soon as the engine has what is to run there. For most
    /// pages that is at once.
    pub fn when_ready(&self, url: &str, go: impl FnOnce(&ICoreWebView2) + 'static) {
        self.waiting.take();
        self.prepare(url, false);
        let host = extract_domain(url).unwrap_or_default();
        let is_ready = self.running.borrow().get(&host).is_none_or(|script| script.id.is_some());
        if is_ready {
            go(&self.core);
        } else {
            self.waiting.replace(Some((host, Box::new(go))));
        }
    }

    /// The same for the page that is shown.
    pub fn when_ready_again(&self, go: impl FnOnce(&ICoreWebView2) + 'static) {
        let url = read_text(|p| unsafe { self.core.Source(p) });
        self.when_ready(&url, go);
    }
}

pub fn attach(webview: &WebView, guard: Guard) -> SiteScripts {
    let core = webview.webview();
    let scripts = SiteScripts { core: core.clone(), guard, running: Running::default(), waiting: Waiting::default() };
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
        let Self { core, guard, running, waiting } = self;
        let host = extract_domain(url).unwrap_or_default();
        let script = guard.shields().site_script(url);
        let mut now = running.borrow_mut();
        // A new page: what the last one needed is over.
        let mut outdated = Vec::new();
        // An empty page comes first in a new tab, and must not take away what is waited for.
        let awaited = waiting.borrow().as_ref().map(|(of, _)| of.clone());
        now.retain(|of, known| {
            let stays = if *of == host { script.as_ref() == Some(&known.text) } else { !is_page || awaited.as_ref() == Some(of) };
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
        let awaited_host = host.clone();
        now.insert(host.clone(), Script { text: script.clone(), id: None });
        drop(now);

        let (running, waiting, owner) = (Rc::clone(running), Rc::clone(waiting), core.clone());
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |result, id: String| {
            let id = HSTRING::from(id);
            // Whether it is still wanted, and whether another one is on its way instead.
            let (is_wanted, is_replaced) = match running.borrow_mut().get_mut(&host) {
                Some(known) if known.text == script && known.id.is_none() => {
                    known.id = Some(id.clone());
                    (true, false)
                }
                known => (false, known.is_some_and(|k| k.id.is_none())),
            };
            if !is_wanted && result.is_ok() {
                let _ = unsafe { owner.RemoveScriptToExecuteOnDocumentCreated(&id) };
            }
            let go = waiting.borrow_mut().take_if(|(of, _)| !is_replaced && *of == host);
            if let Some((_, go)) = go {
                go(&owner);
            }
            result
        }));
        if unsafe { core.AddScriptToExecuteOnDocumentCreated(&text, &handler) }.is_err() {
            // No answer will come, so nothing waits for one.
            self.running.borrow_mut().remove(&awaited_host);
        }
    }
}
