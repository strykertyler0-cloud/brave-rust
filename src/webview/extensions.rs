//! Extensions in the WebView2 profile, through `ICoreWebView2Profile7`.

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler,
    ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler,
};
use windows_core::{Interface, BOOL, HSTRING};

use super::windows::read_text;
use super::ChildWebView;

/// An extension as the engine reports it.
#[derive(Debug, Clone)]
pub struct EngineExtension {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

impl EngineExtension {
    unsafe fn read(ext: &ICoreWebView2BrowserExtension) -> Self {
        let mut enabled = BOOL::default();
        let _ = ext.IsEnabled(&mut enabled);
        Self {
            id: read_text(|p| ext.Id(p)),
            name: read_text(|p| ext.Name(p)),
            enabled: enabled.as_bool(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum ExtensionChange {
    Enable(bool),
    Remove,
}

type Found = Result<ICoreWebView2BrowserExtensionList, String>;

fn explain(context: &str, error: &windows_core::Error) -> String {
    crate::log_error!("{context}: {error}");
    format!("{context} ({})", error.message())
}

impl ChildWebView {
    fn extension_host(&self) -> Result<ICoreWebView2Profile7, String> {
        self.profile()
            .and_then(|p| p.cast())
            .map_err(|_| "The installed WebView2 runtime is too old for extensions".to_string())
    }

    pub fn supports_extensions(&self) -> bool {
        self.extension_host().is_ok()
    }

    /// Load the extension in `folder`, or reload it if it is there already.
    pub fn add_extension(
        &self,
        folder: &str,
        done: impl FnOnce(Result<EngineExtension, String>) + 'static,
    ) {
        let host = match self.extension_host() {
            Ok(host) => host,
            Err(message) => return done(Err(message)),
        };
        // Whichever of the two ways the answer comes takes `done`.
        let done = std::rc::Rc::new(std::cell::Cell::new(Some(done)));
        let answer = done.clone();
        let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |res, ext| {
            let result = match (res, ext) {
                (Ok(()), Some(ext)) => Ok(unsafe { EngineExtension::read(&ext) }),
                (Err(e), _) => Err(explain("The engine did not accept the extension", &e)),
                (Ok(()), None) => Err("The engine did not accept the extension".to_string()),
            };
            if let Some(done) = answer.take() {
                done(result);
            }
            Ok(())
        }));
        if let Err(e) = unsafe { host.AddBrowserExtension(&HSTRING::from(folder), &handler) } {
            if let Some(done) = done.take() {
                done(Err(explain("The extension could not be loaded", &e)));
            }
        }
    }

    fn find_extensions(&self, done: impl FnOnce(Found) + 'static) {
        let host = match self.extension_host() {
            Ok(host) => host,
            Err(message) => return done(Err(message)),
        };
        let done = std::rc::Rc::new(std::cell::Cell::new(Some(done)));
        let answer = done.clone();
        let handler =
            ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |res, list| {
                let result = match (res, list) {
                    (Ok(()), Some(list)) => Ok(list),
                    (Err(e), _) => Err(explain("The extensions could not be read", &e)),
                    (Ok(()), None) => Err("The extensions could not be read".to_string()),
                };
                if let Some(done) = answer.take() {
                    done(result);
                }
                Ok(())
            }));
        if let Err(e) = unsafe { host.GetBrowserExtensions(&handler) } {
            if let Some(done) = done.take() {
                done(Err(explain("The extensions could not be read", &e)));
            }
        }
    }

    pub fn list_extensions(
        &self,
        done: impl FnOnce(Result<Vec<EngineExtension>, String>) + 'static,
    ) {
        self.find_extensions(move |found| {
            let read = |ext: ICoreWebView2BrowserExtension| unsafe { EngineExtension::read(&ext) };
            done(found.map(|list| items(&list).map(read).collect()));
        });
    }

    pub fn change_extension(
        &self,
        id: &str,
        change: ExtensionChange,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        let id = id.to_string();
        self.find_extensions(move |found| {
            let list = match found {
                Ok(list) => list,
                Err(message) => return done(Err(message)),
            };
            let is_it = |e: &ICoreWebView2BrowserExtension| unsafe { read_text(|p| e.Id(p)) == id };
            let Some(ext) = items(&list).find(is_it) else {
                return done(match change {
                    ExtensionChange::Remove => Ok(()),
                    ExtensionChange::Enable(_) => Err("That extension is not loaded".to_string()),
                });
            };
            let done = std::rc::Rc::new(std::cell::Cell::new(Some(done)));
            let answer = done.clone();
            let finish = move |res: windows_core::Result<()>| {
                if let Some(done) = answer.take() {
                    done(res.map_err(|e| explain("The extension could not be changed", &e)));
                }
                Ok(())
            };
            let called = unsafe {
                match change {
                    ExtensionChange::Enable(on) => ext.Enable(
                        on,
                        &BrowserExtensionEnableCompletedHandler::create(Box::new(finish)),
                    ),
                    ExtensionChange::Remove => ext.Remove(
                        &BrowserExtensionRemoveCompletedHandler::create(Box::new(finish)),
                    ),
                }
            };
            // `done` may only be taken after a failed call; the engine needs it otherwise.
            if let Err(e) = called {
                if let Some(done) = done.take() {
                    done(Err(explain("The extension could not be changed", &e)));
                }
            }
        });
    }
}

fn items(
    list: &ICoreWebView2BrowserExtensionList,
) -> impl Iterator<Item = ICoreWebView2BrowserExtension> + '_ {
    let mut count = 0;
    let _ = unsafe { list.Count(&mut count) };
    (0..count).filter_map(|i| unsafe { list.GetValueAtIndex(i) }.ok())
}
