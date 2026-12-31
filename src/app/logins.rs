//! Password manager: import, list, reveal, fill and offers to save.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::BrowserApp;
use crate::passwords::{self, Fit, ImportedLogin, Looked, Recipe, SealedLogin};
use crate::types::{PasswordCheckup, SaveAnswer, SavedLogin, TabId, UiEvent, WindowId};
use crate::webview::{self, Login, LoginHint};

/// Asking Windows again for every password would make copying a few a chore.
const VERIFIED_FOR: Duration = Duration::from_secs(60);
/// So long a copied password stays in the clipboard.
const COPIED_FOR: Duration = Duration::from_secs(60);
/// Between the first and the second step of a login, or of making an account.
const STEPS_WITHIN: Duration = Duration::from_secs(10 * 60);
/// So long after a login was sent the next page may take. As in `login.js`.
const SENT_WITHIN: Duration = Duration::from_secs(10);

/// What the user asked for before Windows confirmed who they are.
#[derive(Clone, Copy)]
pub enum SecretAction {
    Reveal(i64),
    Copy(i64),
    /// Write all of them to a file.
    Export,
}

/// A password that was offered for a page's form.
struct Suggestion {
    tab_id: TabId,
    origin: String,
    username: String,
    password: String,
    is_used: bool,
    at: Instant,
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
    suggestion: Option<Suggestion>,
    /// Who the user said they are, where, when the page did not ask for a password yet.
    name: Option<(String, String, Instant)>,
    /// A login that was just sent, from which tab, where to and when.
    tried: Option<(TabId, String, Login, Instant)>,
    /// What was put into the clipboard last.
    copied: Option<u32>,
}

impl BrowserApp {
    pub(super) fn push_passwords(&self) {
        let event = UiEvent::PasswordsList {
            logins: self.storage.list_logins().unwrap_or_default(),
            never: self.storage.list_never_save().unwrap_or_default(),
        };
        for win in self.windows.values() {
            win.emit(&event);
        }
    }

    /// Origin of the page a tab shows, as WebView2 reports it.
    fn page_origin(&self, window_id: WindowId, tab_id: TabId) -> Option<String> {
        let win = self.windows.get(&window_id)?;
        let tab = win.tabs.get(tab_id)?;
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
        let Some(tab_id) = self.active_tab_id(window_id) else {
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
            LoginHint::Name { first_step: name } => {
                self.logins.name = Some((passwords::site_of(&origin), name, Instant::now()));
            }
            LoginHint::Field { field, is_new, most, name } => {
                let is_active = self
                    .windows
                    .get(&window_id)
                    .is_some_and(|w| w.tabs.active == Some(tab_id));
                if !is_active {
                    return;
                }
                let logins = match field {
                    Some(_) if !is_new => self.logins_for(&origin),
                    _ => Vec::new(),
                };
                let suggestion = (is_new && field.is_some() && !self.is_private(window_id))
                    .then(|| self.suggest(tab_id, &origin, name, most));
                let event = UiEvent::LoginField {
                    tab_id,
                    field,
                    logins,
                    suggestion,
                };
                self.emit_to(window_id, &event);
            }
            LoginHint::Tried { tried } => {
                self.logins.tried = Some((tab_id, origin, tried, Instant::now()));
            }
            LoginHint::Sent { username, password } => {
                self.logins.tried = None;
                self.login_sent(window_id, origin, username, password);
            }
        }
    }

    fn login_sent(&mut self, window_id: WindowId, origin: String, username: String, password: String) {
        let username = if username.is_empty() { self.name_from_before(&origin) } else { username };
        if !self.finish_suggestion(&origin, &username, &password) {
            self.offer_to_save(window_id, origin, username, password);
        }
    }

    /// Another page is there. If the last one sent a login and did not get to say that it
    /// worked, this says so.
    pub(super) fn page_after_login(&mut self, window_id: WindowId, tab_id: TabId) {
        if let Some((_, origin, Login { username, password }, at)) = self.logins.tried.take_if(|(tab, ..)| *tab == tab_id) {
            if at.elapsed() < SENT_WITHIN {
                self.login_sent(window_id, origin, username, password);
            }
        }
    }

    fn name_from_before(&mut self, origin: &str) -> String {
        match self.logins.name.take() {
            Some((site, name, at)) if at.elapsed() < STEPS_WITHIN && site == passwords::site_of(origin) => name,
            _ => String::new(),
        }
    }

    /// The same password each time the user comes back to the field.
    fn suggest(&mut self, tab_id: TabId, origin: &str, username: String, most: Option<usize>) -> String {
        let is_known = |s: &&mut Suggestion| s.tab_id == tab_id && s.origin == origin && s.at.elapsed() < STEPS_WITHIN;
        if let Some(known) = self.logins.suggestion.as_mut().filter(is_known) {
            known.username = username;
            return known.password.clone();
        }
        let length = most.unwrap_or(passwords::USUAL_LENGTH).min(passwords::USUAL_LENGTH);
        let password = passwords::generate(Recipe { length, ..Recipe::default() });
        let origin = origin.to_string();
        self.logins.suggestion = Some(Suggestion { tab_id, origin, username, password: password.clone(), is_used: false, at: Instant::now() });
        password
    }

    /// Fill in the new password and keep it at once: it would be lost with the page if its
    /// form is sent in a way that nobody notices.
    pub(super) fn use_suggestion(&mut self, window_id: WindowId) {
        let Some(suggestion) = &mut self.logins.suggestion else {
            return;
        };
        let tab = self.windows.get(&window_id).and_then(|w| w.tabs.active_tab());
        let Some(tab) = tab.filter(|t| t.id == suggestion.tab_id && passwords::origin_of(&t.url).as_ref() == Some(&suggestion.origin)) else {
            return;
        };
        let Some(view) = &tab.view else {
            return;
        };
        view.web.fill_login(&suggestion.origin, "", &suggestion.password, true);
        let _ = view.web.focus();
        suggestion.is_used = true;
        let (origin, username, password) = (suggestion.origin.clone(), suggestion.username.clone(), suggestion.password.clone());
        // An account that is there already keeps its password until the page has the new one.
        if matches!(self.storage.find_login(&origin, &username), Ok(None)) {
            self.store_login(window_id, origin, username, &password, "");
            self.push_passwords();
        }
    }

    /// The form with a suggested password was sent: now its username is known for sure.
    fn finish_suggestion(&mut self, origin: &str, username: &str, password: &str) -> bool {
        let is_it = |s: &mut Suggestion| s.is_used && s.origin == origin && s.password == password;
        let Some(made) = self.logins.suggestion.take_if(is_it) else {
            return false;
        };
        if made.username == username || username.is_empty() {
            return matches!(self.storage.find_login(origin, &made.username), Ok(Some(old)) if passwords::decrypt(&old).as_deref() == Some(password));
        }
        let kept = self.storage.list_logins().unwrap_or_default().into_iter().find(|l| l.origin == origin && l.username == made.username);
        let Some((kept, sealed)) = kept.and_then(|l| self.storage.get_login(l.id).ok()?) else {
            return false;
        };
        if passwords::decrypt(&sealed.password).as_deref() != Some(password) {
            return false;
        }
        let named = SealedLogin { username: username.to_string(), ..sealed };
        // `false` when there is a login with that name already: then the user is asked.
        let is_done = matches!(self.storage.change_login(kept.id, &named, false), Ok(true));
        self.push_passwords();
        is_done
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
                && self.secret(login.id).is_some_and(|(_, l)| l.password == password)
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
                self.stored(self.storage.set_never_save(&offer.origin, true));
            }
            SaveAnswer::Save => {
                self.store_login(window_id, offer.origin, offer.username, &offer.password, "");
            }
        }
        self.push_passwords();
        self.push_page_logins(window_id);
    }

    fn store_login(&self, window_id: WindowId, origin: String, username: String, password: &str, note: &str) {
        let saved = SealedLogin::new(origin, username, password, note)
            .is_some_and(|login| self.storage.save_logins(&[login]).is_ok());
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
        note: &str,
    ) {
        match typed_origin(url) {
            Some(origin) if !password.is_empty() => {
                self.store_login(window_id, origin, username, password, note);
                self.push_passwords();
                self.push_page_logins(window_id);
            }
            _ => self.say(window_id, "Enter a website address and a password"),
        }
    }

    pub(super) fn edit_password(&mut self, window_id: WindowId, id: i64, url: &str, username: String, password: &str, note: &str) {
        // Only what was shown to somebody Windows knows may be written over.
        if !self.is_verified() {
            self.say(window_id, "That took a while. Open the password again to change it");
            return;
        }
        let Some(origin) = typed_origin(url).filter(|_| !password.is_empty()) else {
            self.say(window_id, "Enter a website address and a password");
            return;
        };
        let is_new = self.secret(id).is_some_and(|(_, old)| old.password != password);
        let changed = SealedLogin::new(origin, username, password, note).map(|login| self.storage.change_login(id, &login, is_new));
        self.say(window_id, match changed {
            Some(Ok(true)) => "Changes saved",
            Some(Ok(false)) => "There is another password for this website and username",
            _ => "The password could not be saved",
        });
        self.push_passwords();
        self.push_page_logins(window_id);
    }

    /// Look for passwords that should be changed, and with `leaks` ask for those known from a
    /// leak, of which only the first five characters of a hash are sent.
    pub(super) fn check_passwords(&self, window_id: WindowId, leaks: bool) {
        let logins = self.storage.list_logins().unwrap_or_default();
        let all: Vec<Looked> = logins
            .iter()
            .filter_map(|l| Some(Looked::at(l.id, passwords::site_of(&l.origin), &self.secret(l.id)?.1.password)))
            .collect();
        let slow = move || {
            let mut checkup: PasswordCheckup = passwords::look(&all);
            let mut error = None;
            if leaks {
                match passwords::leaked(&all) {
                    Ok(found) => checkup.leaked = Some(found),
                    Err(why) => error = Some(why),
                }
            }
            (checkup, error)
        };
        self.work(slow, move |app, (checkup, error)| {
            app.emit_to(window_id, &UiEvent::PasswordCheckup { checkup, error });
        });
    }

    fn export_passwords(&self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(path) = webview::pick_save_path(&win.window, std::path::Path::new("Passwords.csv")) else {
            return;
        };
        let logins = self.storage.list_logins().unwrap_or_default();
        let all: Vec<ImportedLogin> = logins.iter().filter_map(|l| Some(self.secret(l.id)?.1)).collect();
        let message = match std::fs::write(&path, passwords::write_export(&all)) {
            Ok(()) if all.len() < logins.len() => format!("{} of {} passwords saved to the file. The others cannot be read on this Windows account", all.len(), logins.len()),
            Ok(()) => "Passwords saved. Anyone who opens the file can read them".to_string(),
            Err(_) => "The file could not be saved".to_string(),
        };
        self.say(window_id, message);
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

    fn secret(&self, id: i64) -> Option<(SavedLogin, ImportedLogin)> {
        let (login, sealed) = self.storage.get_login(id).ok()??;
        let open = ImportedLogin {
            origin: login.origin.clone(),
            username: login.username.clone(),
            password: passwords::decrypt(&sealed.password)?,
            note: sealed.note.and_then(|note| passwords::decrypt(&note)).unwrap_or_default(),
        };
        Some((login, open))
    }

    fn is_verified(&self) -> bool {
        self.logins.verified_at.is_some_and(|at| at.elapsed() < VERIFIED_FOR.max(STEPS_WITHIN))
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
        let done = self.then(move |app, ok| app.user_verified(window_id, action, ok));
        webview::verify_user(&win.window, "Confirm it's you to see saved passwords", done);
    }

    fn user_verified(&mut self, window_id: WindowId, action: SecretAction, ok: bool) {
        if ok {
            self.logins.verified_at = Some(Instant::now());
            self.hand_out_secret(window_id, action);
        } else {
            self.say(window_id, "Windows could not confirm it's you");
        }
    }

    fn hand_out_secret(&mut self, window_id: WindowId, action: SecretAction) {
        let (SecretAction::Reveal(id) | SecretAction::Copy(id)) = action else {
            self.export_passwords(window_id);
            return;
        };
        let Some((_, ImportedLogin { password, note, .. })) = self.secret(id) else {
            self.say(window_id, "That password cannot be read on this Windows account");
            return;
        };
        match action {
            SecretAction::Reveal(_) => {
                self.emit_to(window_id, &UiEvent::PasswordRevealed { id, password, note });
            }
            _ => {
                self.copy_password(window_id, &password);
            }
        }
    }

    pub(super) fn copy_password(&mut self, window_id: WindowId, password: &str) {
        self.logins.copied = self.windows.get(&window_id).and_then(|w| webview::copy_secret(&w.window, password));
        let Some(copy) = self.logins.copied else {
            self.say(window_id, "The password could not be copied");
            return;
        };
        self.say(window_id, "Password copied. The clipboard forgets it in a minute");
        self.after(COPIED_FOR, move |app| {
            if app.logins.copied == Some(copy) {
                app.forget_copied();
            }
        });
    }

    /// Nothing else that runs here has any business with a password that was copied.
    pub(super) fn forget_copied(&mut self) {
        let Some(copy) = self.logins.copied.take() else {
            return;
        };
        if let Some(win) = self.windows.values().next().or(self.standby.as_ref().map(|(_, win)| win)) {
            webview::forget_copied(&win.window, copy);
        }
    }

    /// Fill the active page, if the login belongs to the site it is on.
    pub(super) fn fill_password(&self, window_id: WindowId, id: i64) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(tab) = win.tabs.active_tab() else {
            return;
        };
        let (Some(view), Some(origin)) = (&tab.view, passwords::origin_of(&tab.url)) else {
            return;
        };
        let Some((login, open)) = self.secret(id) else {
            self.say(window_id, "That password cannot be read on this Windows account");
            return;
        };
        if passwords::fit(&login.origin, &origin).is_some() {
            view.web.fill_login(&origin, &login.username, &open.password, false);
            let _ = view.web.focus();
            self.stored(self.storage.login_was_used(id));
        }
    }
}

/// `example.com` as people type it, or an address.
fn typed_origin(url: &str) -> Option<String> {
    let url = url.trim();
    if url.contains("://") {
        passwords::origin_of(url)
    } else {
        passwords::origin_of(&format!("https://{url}"))
    }
}
