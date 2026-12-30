//! The rules every page is held to, shared by all page views: what a site may use
//! and whether it may load without encryption.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::shields::{self, ShieldsEngine};
use crate::types::{AppSettings, SitePermission};

/// A site that asks for what was taken out of its address gets it.
/// Likewise a site that sends an upgraded page straight back to `http` has no secure version.
const LOOP_WINDOW: Duration = Duration::from_secs(10);

/// What to do with an address a tab is about to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Load,
    /// Load this encrypted address instead.
    Upgrade(String),
    /// HTTPS-only is on and the site has no secure version: warn first.
    Warn,
}

#[derive(Default)]
struct Rules {
    upgrade: bool,
    https_only: bool,
    send_gpc: bool,
    clean_links: bool,
    blocked_kinds: Vec<String>,
    /// Answers by origin and kind; private windows have their own.
    permissions: HashMap<(String, String), bool>,
    private_permissions: HashMap<(String, String), bool>,
    /// Hosts that may stay on `http` until the browser closes.
    plain_hosts: HashSet<String>,
    last_upgrade: Option<(String, Instant)>,
    last_clean: Option<(String, Instant)>,
}

#[derive(Clone)]
pub struct Guard {
    shields: ShieldsEngine,
    rules: Rc<RefCell<Rules>>,
}

impl Guard {
    pub fn new(shields: ShieldsEngine, saved: Vec<SitePermission>) -> Self {
        let rules = Rules {
            permissions: saved
                .into_iter()
                .map(|p| ((p.origin, p.kind), p.allowed))
                .collect(),
            ..Rules::default()
        };
        Self {
            shields,
            rules: Rc::new(RefCell::new(rules)),
        }
    }

    pub fn shields(&self) -> &ShieldsEngine {
        &self.shields
    }

    pub fn apply(&self, settings: &AppSettings) {
        let mut r = self.rules.borrow_mut();
        r.upgrade = settings.https_upgrade_enabled;
        r.https_only = settings.privacy.https_only;
        r.send_gpc = settings.privacy.send_gpc;
        r.clean_links = settings.privacy.clean_links;
        r.blocked_kinds.clone_from(&settings.privacy.blocked_permissions);
    }

    pub fn sends_gpc(&self) -> bool {
        self.rules.borrow().send_gpc
    }

    pub fn https_only(&self) -> bool {
        self.rules.borrow().https_only
    }

    /// The address without what follows people, if there was any of it.
    pub fn clean(&self, url: &str) -> Option<String> {
        let mut r = self.rules.borrow_mut();
        if !r.clean_links {
            return None;
        }
        let cleaned = shields::links::clean(url)?;
        if !self.shields.is_up(&cleaned) || self.shields.rule(&cleaned).allow_trackers {
            return None;
        }
        let came_back = r
            .last_clean
            .as_ref()
            .is_some_and(|(url, at)| *url == cleaned && at.elapsed() < LOOP_WINDOW);
        r.last_clean = (!came_back).then(|| (cleaned.clone(), Instant::now()));
        (!came_back).then_some(cleaned)
    }

    pub fn allows_scripts(&self, url: &str) -> bool {
        !self.shields.rule(url).block_scripts
    }

    fn secure_form(&self, r: &Rules, url: &str) -> Option<String> {
        let may_stay = self.shields.rule(url).allow_http;
        let wanted = !may_stay && (r.https_only || (r.upgrade && self.shields.is_up(url)));
        shields::maybe_upgrade_https(url, wanted)
    }

    /// Whether `url` needs no upgrade. Unlike `route` this leaves no trace, so it can be
    /// asked before the user has decided to go there.
    pub fn loads_as_is(&self, url: &str) -> bool {
        self.secure_form(&self.rules.borrow(), url).is_none()
    }

    pub fn route(&self, url: &str) -> Route {
        let mut r = self.rules.borrow_mut();
        let Some(secure) = self.secure_form(&r, url) else {
            return Route::Load;
        };
        let host = shields::extract_host_slice(&secure).unwrap_or_default();
        if r.plain_hosts.contains(host) {
            return Route::Load;
        }
        let came_back = r
            .last_upgrade
            .as_ref()
            .is_some_and(|(url, at)| *url == secure && at.elapsed() < LOOP_WINDOW);
        if !came_back {
            r.last_upgrade = Some((secure.clone(), Instant::now()));
            return Route::Upgrade(secure);
        }
        if r.https_only {
            return Route::Warn;
        }
        let host = host.to_string();
        r.plain_hosts.insert(host);
        Route::Load
    }

    /// The user, or a failed upgrade, decided that this host may stay on `http`.
    pub fn allow_plain(&self, url: &str) {
        if let Some(host) = shields::extract_host_slice(url) {
            self.rules.borrow_mut().plain_hosts.insert(host.to_string());
        }
    }

    /// `None` when the user has to be asked.
    pub fn permission(&self, origin: &str, kind: &str, private: bool) -> Option<bool> {
        let r = self.rules.borrow();
        if r.blocked_kinds.iter().any(|k| k == kind) {
            return Some(false);
        }
        let answers = if private {
            &r.private_permissions
        } else {
            &r.permissions
        };
        answers.get(&(origin.to_string(), kind.to_string())).copied()
    }

    pub fn set_permission(&self, origin: &str, kind: &str, allowed: Option<bool>, private: bool) {
        let mut r = self.rules.borrow_mut();
        let answers = if private {
            &mut r.private_permissions
        } else {
            &mut r.permissions
        };
        let key = (origin.to_string(), kind.to_string());
        match allowed {
            Some(allowed) => answers.insert(key, allowed),
            None => answers.remove(&key),
        };
    }

    pub fn permissions(&self, private: bool) -> Vec<SitePermission> {
        let r = self.rules.borrow();
        let answers = if private {
            &r.private_permissions
        } else {
            &r.permissions
        };
        let mut list: Vec<_> = answers
            .iter()
            .map(|((origin, kind), allowed)| SitePermission {
                origin: origin.clone(),
                kind: kind.clone(),
                allowed: *allowed,
            })
            .collect();
        list.sort_by(|a, b| (&a.origin, &a.kind).cmp(&(&b.origin, &b.kind)));
        list
    }

    /// Called when the last private window closes.
    pub fn forget_private(&self) {
        self.rules.borrow_mut().private_permissions.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shields::rules::{Level, SiteRule};

    fn guard(https_only: bool) -> Guard {
        let guard = Guard::new(ShieldsEngine::new_bundled(), Vec::new());
        let mut settings = AppSettings::default();
        settings.privacy.https_only = https_only;
        settings.privacy.blocked_permissions = vec!["sensors".to_string()];
        guard.apply(&settings);
        guard
    }

    #[test]
    fn http_is_upgraded_and_falls_back_once_a_site_insists() {
        let g = guard(false);
        // Asking beforehand must not count as the first try.
        assert!(!g.loads_as_is("http://a.example/x"));
        assert!(g.loads_as_is("https://a.example/x"));
        let secure = Route::Upgrade("https://a.example/x".to_string());
        assert_eq!(g.route("http://a.example/x"), secure);
        assert_eq!(g.route("https://a.example/x"), Route::Load);
        // The secure page redirected back: a second upgrade would never end.
        assert_eq!(g.route("http://a.example/x"), Route::Load);
        assert_eq!(g.route("http://a.example/other"), Route::Load);
        assert_eq!(g.route("http://127.0.0.1:80/"), Route::Load);

        let off = SiteRule { level: Some(Level::Off), ..SiteRule::default() };
        g.shields().set_rule("off.example", off);
        assert_eq!(g.route("http://off.example/"), Route::Load);
    }

    #[test]
    fn a_link_is_cleaned_once_in_a_row() {
        let g = guard(false);
        let link = "https://a.example/?gclid=1";
        assert_eq!(g.clean(link).as_deref(), Some("https://a.example/"));
        // The site insists on it: going round in circles helps nobody.
        assert_eq!(g.clean(link), None);
        assert!(g.clean(link).is_some());
        assert_eq!(g.clean("https://a.example/"), None);
    }

    #[test]
    fn https_only_warns_until_the_user_accepts() {
        let g = guard(true);
        let off = SiteRule { level: Some(Level::Off), ..SiteRule::default() };
        g.shields().set_rule("a.example", off);
        assert!(matches!(g.route("http://a.example/"), Route::Upgrade(_)));
        assert_eq!(g.route("http://a.example/"), Route::Warn);
        g.allow_plain("http://a.example/");
        assert_eq!(g.route("http://a.example/"), Route::Load);
    }

    #[test]
    fn private_answers_stay_private() {
        let g = guard(false);
        let site = "https://meet.example";
        assert_eq!(g.permission(site, "camera", false), None);
        g.set_permission(site, "camera", Some(true), true);
        assert_eq!(g.permission(site, "camera", false), None);
        assert_eq!(g.permission(site, "camera", true), Some(true));
        assert_eq!(g.permission(site, "sensors", true), Some(false), "blocked for all");
        g.forget_private();
        assert_eq!(g.permission(site, "camera", true), None);
        g.set_permission(site, "camera", Some(false), false);
        assert_eq!(g.permissions(false).len(), 1);
    }
}
