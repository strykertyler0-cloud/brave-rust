//! Password manager: import, list, reveal, fill and offers to save.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::{AppEvent, BrowserApp};
use crate::passwords::{self, Fit};
use crate::types::{SaveAnswer, SavedLogin, TabId, UiEvent, WindowId};
use crate::webview::{self, LoginHint};

/// Asking Windows again for every password would make copying a few a chore.
const VERIFIED_FOR: Duration = Duration::from_secs(60);

/// What the user asked for before Windows confirmed who they are.
#[derive(Clone, Copy)]
pub enum SecretAction {
    Reveal(i64),
    Copy(i64),
}

pub struct LoginOffer {
    window_id: WindowId,
    origin: String,
    username: String,
    password: String,
}

#[derive(Default)]
pub struct LoginState {
    offer: Option<LoginOffer>,
    verified_at: Option<Instant>,
    import_file: Option<PathBuf>,
}

impl BrowserApp {
    fn emit_to(&self, window_id: WindowId, event: &UiEvent) {
        if let Some(win) = self.windows.get(&window_id) {
            win.emit_chrome(event);
        }
    }

    fn say(&self, window_id: WindowId, message: impl Into<String>) {
        let message = message.into();
        self.emit_to(window_id, &UiEvent::Toast { message });
    }

    pub(super) fn push_passwords(&self) {
        let event = UiEvent::PasswordsList {
            logins: self.storage.list_logins().unwrap_or_default(),
            never: self.storage.list_never_save().unwrap_or_default(),
        };
        for win in self.windows.values() {
            win.emit_chrome(&event);
        }
    }

    /// Origin of the page a tab shows, as WebView2 reports it.
    fn page_origin(&self, window_id: WindowId, tab_id: TabId) -> Option<String> {
        let win = self.windows.get(&window_id)?;
        let tab = win.tabs.iter().find(|t| t.id == tab_id)?;
        passwords::origin_of(&tab.url)
    }

    /// Logins for a page, best first: this very host, then the rest of the site.
    fn logins_for(&self, origin: &str) -> Vec<SavedLogin> {
        let mut found: Vec<(Fit, SavedLogin)> = self
            .storage
            .list_logins()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|l| Some((passwords::fit(&l.origin, origin)?, l)))
            .collect();
        found.sort_by_key(|(fit, _)| std::cmp::Reverse(*fit));
        found.into_iter().map(|(_, login)| login).collect()
    }

    /// Tell the toolbar which logins fit the page now shown.
    pub(super) fn push_page_logins(&self, window_id: WindowId) {
        let Some(tab_id) = self.windows.get(&window_id).and_then(|w| w.active_tab) else {
            return;
        };
        let logins = self
            .page_origin(window_id, tab_id)
            .map(|origin| self.logins_for(&origin))
            .unwrap_or_default();
        self.emit_to(window_id, &UiEvent::PageLogins { tab_id, logins });
    }

    pub(super) fn handle_login_hint(
        &mut self,
        window_id: WindowId,
        tab_id: TabId,
        page: &str,
        hint: LoginHint,
    ) {
        let Some(origin) = passwords::origin_of(page) else {
            return;
        };
        match hint {
            LoginHint::Field { field } => {
                let is_active = self
                    .windows
                    .get(&window_id)
                    .is_some_and(|w| w.active_tab == Some(tab_id));
                if !is_active {
                    return;
                }
                let logins = match field {
                    Some(_) => self.logins_for(&origin),
                    None => Vec::new(),
                };
                let event = UiEvent::LoginField {
                    tab_id,
                    field,
                    logins,
                };
                self.emit_to(window_id, &event);
            }
            LoginHint::Sent { username, password } => {
                self.offer_to_save(window_id, origin, username, password);
            }
        }
    }

    fn offer_to_save(
        &mut self,
        window_id: WindowId,
        origin: String,
        username: String,
        password: String,
    ) {
        if password.is_empty()
            || self.is_private(window_id)
            || !self.settings.offer_to_save_passwords
            || self
                .storage
                .list_never_save()
                .is_ok_and(|sites| sites.contains(&origin))
        {
            return;
        }
        // Already saved for this site, perhaps under another of its hosts.
        let known = self.logins_for(&origin).iter().any(|login| {
            (username.is_empty() || login.username == username)
                && self.secret(login.id).is_some_and(|(_, p)| p == password)
        });
        if known {
            return;
        }
        let update = matches!(self.storage.find_login(&origin, &username), Ok(Some(_)));
        let event = UiEvent::AskSavePassword {
            origin: origin.clone(),
            username: username.clone(),
            update,
        };
        self.logins.offer = Some(LoginOffer {
            window_id,
            origin,
            username,
            password,
        });
        self.emit_to(window_id, &event);
    }

    pub(super) fn answer_save_offer(&mut self, window_id: WindowId, answer: SaveAnswer) {
        let Some(offer) = self.logins.offer.take() else {
            return;
        };
        if offer.window_id != window_id {
            self.logins.offer = Some(offer);
            return;
        }
        match answer {
            SaveAnswer::NotNow => return,
            SaveAnswer::Never => {
                let _ = self.storage.set_never_save(&offer.origin, true);
            }
            SaveAnswer::Save => {
                self.store_login(window_id, offer.origin, offer.username, &offer.password);
            }
        }
        self.push_passwords();
        self.push_page_logins(window_id);
    }

    fn store_login(&self, window_id: WindowId, origin: String, username: String, password: &str) {
        let saved = passwords::encrypt(password)
            .is_some_and(|sealed| self.storage.save_logins(&[(origin, username, sealed)]).is_ok());
        self.say(
            window_id,
            if saved {
                "Password saved"
            } else {
                "The password could not be saved"
            },
        );
    }

    pub(super) fn add_password(
        &mut self,
        window_id: WindowId,
        url: &str,
        username: String,
        password: &str,
    ) {
        let address = if url.contains("://") {
            url.to_string()
        } else {
            format!("https://{url}")
        };
        match passwords::origin_of(&address) {
            Some(origin) if !password.is_empty() => {
                self.store_login(window_id, origin, username, password);
                self.push_passwords();
            }
            _ => self.say(window_id, "Enter a website address and a password"),
        }
    }

    pub(super) fn import_passwords(&mut self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(path) = webview::pick_password_file(&win.window).map(PathBuf::from) else {
            return;
        };
        match passwords::import_file(&self.storage, &path) {
            Ok(event) => {
                self.logins.import_file = Some(path);
                self.emit_to(window_id, &event);
                self.push_passwords();
            }
            Err(message) => self.say(window_id, message),
        }
    }

    pub(super) fn delete_import_file(&mut self, window_id: WindowId) {
        let Some(path) = self.logins.import_file.take() else {
            return;
        };
        let message = match std::fs::remove_file(&path) {
            Ok(()) => "The exported file was deleted",
            Err(_) => "The file could not be deleted. Please delete it yourself.",
        };
        self.say(window_id, message);
    }

    fn secret(&self, id: i64) -> Option<(SavedLogin, String)> {
        let (login, sealed) = self.storage.get_login(id).ok()??;
        Some((login, passwords::decrypt(&sealed)?))
    }

    /// Reveal or copy a password once Windows has confirmed who is asking.
    pub(super) fn request_secret(&mut self, window_id: WindowId, action: SecretAction) {
        let recent = self
            .logins
            .verified_at
            .is_some_and(|at| at.elapsed() < VERIFIED_FOR);
        if recent {
            self.hand_out_secret(window_id, action);
            return;
        }
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let proxy = self.proxy.clone();
        webview::verify_user(&win.window, "Confirm it's you to see saved passwords", move |ok| {
            let _ = proxy.send_event(AppEvent::UserVerified {
                window_id,
                action,
                ok,
            });
        });
    }

    pub(super) fn user_verified(&mut self, window_id: WindowId, action: SecretAction, ok: bool) {
        if ok {
            self.logins.verified_at = Some(Instant::now());
            self.hand_out_secret(window_id, action);
        } else {
            self.say(window_id, "Windows could not confirm it's you");
        }
    }

    fn hand_out_secret(&self, window_id: WindowId, action: SecretAction) {
        let (SecretAction::Reveal(id) | SecretAction::Copy(id)) = action;
        let Some((_, password)) = self.secret(id) else {
            self.say(window_id, "That password cannot be read on this Windows account");
            return;
        };
        match action {
            SecretAction::Reveal(_) => {
                self.emit_to(window_id, &UiEvent::PasswordRevealed { id, password });
            }
            SecretAction::Copy(_) => {
                let copied = self
                    .windows
                    .get(&window_id)
                    .is_some_and(|w| webview::copy_secret(&w.window, &password));
                self.say(
                    window_id,
                    if copied {
                        "Password copied"
                    } else {
                        "The password could not be copied"
                    },
                );
            }
        }
    }

    /// Fill the active page, if the login belongs to the site it is on.
    pub(super) fn fill_password(&self, window_id: WindowId, id: i64) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(tab) = win.active_tab_ref() else {
            return;
        };
        let (Some(webview), Some(origin)) = (&tab.webview, passwords::origin_of(&tab.url)) else {
            return;
        };
        let Some((login, password)) = self.secret(id) else {
            self.say(window_id, "That password cannot be read on this Windows account");
            return;
        };
        if passwords::fit(&login.origin, &origin).is_some() {
            webview.fill_login(&origin, &login.username, &password);
            let _ = webview.focus();
        }
    }
}
