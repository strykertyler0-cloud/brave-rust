//! The icon of every website the browser shows somewhere: tabs hand theirs over, and
//! bookmarks and shortcuts that never had a tab ask their website for it, once.

use std::collections::VecDeque;

use super::pages::PageView;
use super::*;
use crate::icons::{self, MAX_BYTES};
use crate::passwords::origin_of;

/// So many websites are asked at the same time.
const AT_ONCE: usize = 4;
/// A website that takes longer than this has no icon for now.
const ASK_PATIENCE: Duration = Duration::from_secs(15);
/// One that had no icon is asked again after two weeks.
const ASK_AGAIN: i64 = 14 * 86_400;
/// As much of the front page as is read to find out where the icon is.
const MAX_PAGE: usize = 256 * 1024;
/// Besides those of the bookmarks.
const MAX_KNOWN: usize = 400;
/// As many as versions before 0.8 remembered.
const MAX_ADOPTED: usize = 120;
const ADOPT_PATIENCE: Duration = Duration::from_secs(6);

#[derive(Default)]
pub struct SiteIcons {
    /// By host as in [`host_of`], the address the UI loads the icon from.
    known: HashMap<String, String>,
    /// Hosts that were noted as in use since the start.
    noted: HashSet<String>,
    /// Host and origin of those to ask.
    waiting: VecDeque<(String, String)>,
    asking: HashSet<String>,
    /// An empty page that asks. The UI must not: its own rules keep it from the internet.
    page: Option<PageView>,
}

impl SiteIcons {
    pub fn new(known: Vec<(String, String)>) -> Self {
        Self { known: known.into_iter().collect(), ..Self::default() }
    }

    pub fn known(&self) -> &HashMap<String, String> {
        &self.known
    }

    /// What `url` had for an icon when it was open last.
    pub fn of(&self, url: &str) -> Option<String> {
        self.known.get(&host_of(url)?).cloned()
    }

    /// The one the UI draws for a kept address: that of its website or, without one, of a
    /// part of it, like `iconOf` in `core.js`.
    pub fn shown_for(&self, url: &str) -> Option<&String> {
        let host = host_of(url)?;
        self.known.get(&host).or_else(|| {
            let ending = format!(".{host}");
            let parts = self.known.iter().filter(|(known, _)| known.ends_with(&ending));
            parts.min().map(|(_, icon)| icon)
        })
    }
}

/// The name icons are kept by: the host without `www.`, as in `hostOf` of the UI.
pub(super) fn host_of(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    let host = url.host_str()?;
    Some(host.strip_prefix("www.").unwrap_or(host).to_string())
}

impl BrowserApp {
    /// Give a tab the icon that is at `address`.
    pub(super) fn show_icon(&mut self, window_id: WindowId, tab_id: TabId, address: String) {
        let is_private = self.is_private(window_id);
        if let Some(icon) = self.icons.known(&address, is_private) {
            self.set_icon(window_id, tab_id, icon);
            return;
        }
        let site = self.tab_mut(tab_id).and_then(|t| origin_of(&t.url));
        // The tab may be somewhere else by the time it is there.
        let done = self.then(move |app, picture: Vec<u8>| {
            let Some(icon) = app.icons.keep(&address, &picture, is_private) else {
                return;
            };
            if app.tab_mut(tab_id).is_some_and(|t| origin_of(&t.url) == site) {
                app.set_icon(window_id, tab_id, icon);
            }
        });
        if let Some(view) = self.tab_mut(tab_id).and_then(|t| t.view.as_ref()) {
            view.web.fetch_icon(done);
        }
    }

    fn set_icon(&mut self, window_id: WindowId, tab_id: TabId, icon: String) {
        let Some(tab) = self.tab_mut(tab_id).filter(|t| !t.is_internal()) else {
            return;
        };
        tab.is_icon_old = false;
        let host = host_of(&tab.url);
        if tab.favicon.as_ref() != Some(&icon) {
            tab.favicon = Some(icon.clone());
            self.push_tab(window_id, tab_id);
        }
        if let Some(host) = host.filter(|_| !self.is_private(window_id)) {
            self.remember_icon(host, icon);
        }
    }

    fn remember_icon(&mut self, host: String, icon: String) {
        let is_new = self.site_icons.known.get(&host) != Some(&icon);
        if self.site_icons.noted.insert(host.clone()) || is_new {
            if let Err(e) = self.storage.set_site_icon(&host, Some(&icon)) {
                log_error!("an icon could not be noted: {e}");
            }
        }
        if is_new {
            self.site_icons.known.insert(host.clone(), icon.clone());
            self.emit_to_all(&UiEvent::IconKept { host, icon });
        }
    }

    /// Hosts whose icons stay: the bookmarks name these websites anyway.
    fn bookmarked_hosts(&self) -> HashSet<String> {
        let bookmarks = self.storage.list_bookmarks().unwrap_or_default();
        bookmarks.iter().filter_map(|b| host_of(&b.url)).collect()
    }

    /// Icons tell which websites were visited, so they go with the history.
    pub(super) fn forget_icons(&mut self, since: Option<i64>) {
        let stay = self.bookmarked_hosts();
        self.stored(self.storage.forget_site_icons(since, &stay));
        self.site_icons = SiteIcons::new(self.storage.list_site_icons().unwrap_or_default());
        self.icons.forget(since, &self.icon_names());
        self.emit_to_all(&UiEvent::SiteIcons { icons: self.site_icons.known.clone() });
    }

    /// The names of the files that are in use.
    fn icon_names(&self) -> HashSet<String> {
        self.site_icons.known.values().filter_map(|i| icons::name_of(i)).map(String::from).collect()
    }

    /// Drop what was not needed for long.
    pub(super) fn tidy_icons(&mut self) {
        let stay = self.bookmarked_hosts();
        if let Err(e) = self.storage.tidy_site_icons(MAX_KNOWN, &stay) {
            log_error!("old icons could not be removed: {e}");
        }
        if let Err(e) = self.storage.tidy_reports(unix_now()) {
            log_error!("old reports could not be removed: {e}");
        }
        let (icons, names) = (self.icons.clone(), self.icon_names());
        std::thread::spawn(move || icons.tidy(&names));
    }

    // ---- Icons of websites that are not open -----------------------------------------

    /// The UI shows bookmarks or shortcuts without an icon.
    pub(super) fn find_icons(&mut self, window_id: WindowId, urls: Vec<String>) {
        if !self.settings.privacy.find_icons || self.is_private(window_id) {
            return;
        }
        let since = unix_now() - ASK_AGAIN;
        for url in urls {
            let (Some(host), Some(origin)) = (host_of(&url), origin_of(&url)) else {
                continue;
            };
            let icons = &self.site_icons;
            let is_known = icons.known.get(&host).is_some_and(|icon| self.icons.has(icon))
                || icons.asking.contains(&host)
                || icons.waiting.iter().any(|(waiting, _)| *waiting == host);
            if is_known || self.storage.has_no_icon(&host, since).unwrap_or(true) {
                continue;
            }
            let is_local = crate::shields::is_local_or_private_host(&host);
            let origin = match origin.strip_prefix("http://") {
                Some(rest) if !is_local && !rest.contains(':') => format!("https://{rest}"),
                _ => origin,
            };
            self.site_icons.waiting.push_back((host, origin));
        }
        self.ask_for_icons();
    }

    fn ask_for_icons(&mut self) {
        while self.site_icons.asking.len() < AT_ONCE {
            let Some((host, origin)) = self.site_icons.waiting.pop_front() else {
                return;
            };
            if self.site_icons.page.is_none() {
                self.site_icons.page = self.normal_window().map(|(id, _)| id).and_then(|id| self.create_page(id));
            }
            let Some(page) = &self.site_icons.page else {
                self.site_icons.waiting.clear();
                return;
            };
            let name = host.clone();
            let done = self.then(move |app: &mut Self, found| app.icon_found(name, found));
            page.web.find_icon(&origin, MAX_PAGE, done);
            self.site_icons.asking.insert(host.clone());
            self.after(ASK_PATIENCE, move |app| app.icon_found(host, None));
        }
    }

    fn icon_found(&mut self, host: String, found: Option<Vec<u8>>) {
        // Only the first answer counts, be it that the time is up.
        if !self.site_icons.asking.remove(&host) {
            return;
        }
        match found.and_then(|bytes| self.icons.keep(&format!("icon of {host}"), &bytes, false)) {
            Some(icon) => self.remember_icon(host, icon),
            None => {
                let _ = self.storage.set_site_icon(&host, None);
            }
        }
        self.ask_for_icons();
        if self.site_icons.asking.is_empty() {
            // Not at once: the answer came from it.
            self.after(Duration::from_secs(2), |app| {
                if app.site_icons.asking.is_empty() {
                    app.site_icons.page = None;
                }
            });
        }
    }

    /// Icons that came along with bookmarks from another browser.
    pub(super) fn take_icons(&mut self, found: Vec<(String, Vec<u8>)>) {
        for (url, bytes) in found {
            let Some(host) = host_of(&url).filter(|h| !self.site_icons.known.contains_key(h)) else {
                continue;
            };
            if let Some(icon) = self.icons.keep(&format!("icon of {host}"), &bytes, false) {
                self.remember_icon(host, icon);
            }
        }
    }

    /// What the UI kept itself before 0.9. Versions before 0.8 loaded icons from their
    /// websites again and again; those are fetched once.
    pub(super) fn adopt_icons(&mut self, window_id: WindowId, found: HashMap<String, String>) {
        if self.is_private(window_id) {
            return;
        }
        let (kept, old): (Vec<_>, Vec<_>) =
            found.into_iter().partition(|(_, icon)| icons::is_address(icon));
        for (host, icon) in kept {
            if !self.site_icons.known.contains_key(&host) {
                self.remember_icon(host, icon);
            }
        }
        // These requests would not go through the proxy of an extension.
        if self.uses_proxy() {
            return;
        }
        let icons = self.icons.clone();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            for (host, url) in old.into_iter().take(MAX_ADOPTED) {
                if !url.starts_with("https://") {
                    continue;
                }
                let picture = crate::net::get(&url, MAX_BYTES as u64, ADOPT_PATIENCE);
                if let Some(icon) = picture.ok().and_then(|p| icons.keep(&url, &p, false)) {
                    let job = move |app: &mut Self| app.remember_icon(host, icon);
                    let _ = proxy.send_event(AppEvent::Run(Box::new(job)));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_named_as_in_the_ui() {
        assert_eq!(host_of("https://www.example.com/a").as_deref(), Some("example.com"));
        assert_eq!(host_of("http://127.0.0.1:8080/").as_deref(), Some("127.0.0.1"));
        assert_eq!(host_of("brave://settings"), None);
        assert_eq!(host_of("javascript:1"), None);
    }
}
