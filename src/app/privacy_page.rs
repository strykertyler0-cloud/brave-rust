//! The privacy page: what Shields did over the last days, and the cookies of each website.

use super::*;
use crate::advice::advise;
use crate::shields::site_of;
use crate::types::{Cookie, CookieKey, CookieSite};

/// Suggestions look at a month, whatever the page shows.
const ADVICE_DAYS: i64 = 30;
const MOST_DAYS: i64 = 90;

/// How many cookies each website has, the most first.
fn count_by_site(cookies: &[Cookie]) -> Vec<CookieSite> {
    let mut sites: HashMap<&str, CookieSite> = HashMap::new();
    for cookie in cookies {
        let site = site_of(&cookie.key.domain);
        let entry = sites.entry(site).or_insert_with(|| CookieSite { site: site.to_string(), count: 0, kept: 0 });
        entry.count += 1;
        entry.kept += usize::from(cookie.expires_at.is_some());
    }
    let mut list: Vec<_> = sites.into_values().collect();
    list.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.site.cmp(&b.site)));
    list
}

impl BrowserApp {
    pub(super) fn push_privacy_report(&mut self, window_id: WindowId, days: i64) {
        self.save_stats();
        let (now, days) = (unix_now(), days.clamp(1, MOST_DAYS));
        let report = self.storage.privacy_report(days, now).unwrap_or_default();
        let month = match days {
            ADVICE_DAYS => report.clone(),
            _ => self.storage.privacy_report(ADVICE_DAYS, now).unwrap_or_default(),
        };
        let rules = self.storage.list_site_rules().unwrap_or_default();
        let visit = |origin: &str| self.storage.last_visit(origin).ok().flatten();
        let advice = advise(&self.settings, &month, &rules, &self.guard.permissions(false), visit, now);
        self.emit_to(window_id, &UiEvent::PrivacyReported { days, report, advice });
    }

    pub(super) fn push_site_report(&mut self, window_id: WindowId, host: String) {
        self.save_stats();
        // A private window knows nothing of what the others did.
        let is_private = self.is_private(window_id);
        let report = if is_private { None } else { self.storage.site_report(&host).ok() };
        let visits = ["https", "http"].map(|scheme| self.storage.last_visit(&format!("{scheme}://{host}")).ok().flatten());
        let rule = self.shields.rule(&host);
        let default_level = self.shields.default_level();
        let event = UiEvent::SiteReported {
            report: report.unwrap_or_default(),
            level: rule.level.unwrap_or(default_level),
            default_level,
            rule,
            last_visit: visits.into_iter().flatten().max().filter(|_| !is_private),
            host,
        };
        self.emit_to(window_id, &event);
    }

    pub(super) fn forget_report(&mut self, window_id: WindowId, host: String) {
        self.save_stats();
        if self.stored(self.storage.forget_report_of(&host)) {
            self.push_site_report(window_id, host);
        }
    }

    pub(super) fn push_cookies(&self, window_id: WindowId, site: Option<String>) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let done = self.then(move |app, mut cookies: Vec<Cookie>| {
            let event = match site {
                None => UiEvent::CookieSites { sites: count_by_site(&cookies) },
                Some(host) => {
                    cookies.retain(|c| site_of(&c.key.domain) == site_of(&host));
                    cookies.sort_by(|a, b| (&a.key.domain, &a.key.name).cmp(&(&b.key.domain, &b.key.name)));
                    UiEvent::SiteCookies { site: host, cookies }
                }
            };
            app.emit_to(window_id, &event);
        });
        win.chrome.cookies(done);
    }

    /// Delete one cookie of a website, or everything it has stored.
    pub(super) fn delete_cookies(&self, window_id: WindowId, site: String, cookie: Option<CookieKey>) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        if let Some(cookie) = cookie {
            win.chrome.delete_cookie(&cookie);
            return self.push_cookies(window_id, Some(site));
        }
        let done = self.then(move |app, cookies: Vec<Cookie>| {
            let Some(win) = app.windows.get(&window_id) else {
                return;
            };
            for cookie in cookies.iter().filter(|c| site_of(&c.key.domain) == site_of(&site)) {
                win.chrome.delete_cookie(&cookie.key);
            }
            // Everything else a website keeps belongs to the exact address.
            win.chrome.clear_site_data(&format!("http://{site}"), |_| {});
            win.chrome.clear_site_data(&format!("https://www.{site}"), |_| {});
            let origin = format!("https://{site}");
            let answered = app.then(move |app, _: bool| {
                app.push_cookies(window_id, Some(site));
                app.push_cookies(window_id, None);
            });
            win.chrome.clear_site_data(&origin, answered);
        });
        win.chrome.cookies(done);
    }
}
