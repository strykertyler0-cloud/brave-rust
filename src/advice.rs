//! What the user could do for their privacy, judged by what websites really did here.

use serde::{Deserialize, Serialize};

use crate::settings::AppSettings;
use crate::shields::rules::{Level, SiteRule};
use crate::types::{PrivacyReport, SitePermission};

/// So many blocked trackers on one website in a month are not an accident.
const MANY_TRACKERS: u64 = 60;
const LONG_AGO: i64 = 45 * 86_400;
/// More than that would be read by nobody.
const MOST_OF_A_KIND: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdviceKind {
    /// Shields are off for all websites.
    ShieldsOff,
    /// Trackers are around, and third-party cookies are allowed.
    ForeignCookies,
    Fingerprinting,
    /// Shields are off on this website.
    ShieldsUp,
    /// This website tries to follow the user more than others.
    Strict,
    /// It may still use something although the user has not been there for long.
    OldPermission,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advice {
    /// Stays the same as long as the suggestion does.
    pub key: String,
    pub kind: AdviceKind,
    /// A host, or an origin for permissions.
    pub site: String,
    pub permission: String,
    /// Trackers, or the time of the last visit.
    pub count: i64,
}

impl Advice {
    fn new(kind: AdviceKind, site: &str, permission: &str, count: i64) -> Self {
        let name = serde_json::to_value(kind).ok().and_then(|v| Some(v.as_str()?.to_string()));
        let key = format!("{} {site} {permission}", name.unwrap_or_default());
        Self { key: key.trim_end().to_string(), kind, site: site.to_string(), permission: permission.to_string(), count }
    }
}

/// `report` is of the last month. `last_visit` says when an origin was open last, if the
/// history knows.
pub fn advise(
    settings: &AppSettings,
    report: &PrivacyReport,
    rules: &[(String, SiteRule)],
    permissions: &[SitePermission],
    last_visit: impl Fn(&str) -> Option<i64>,
    now: i64,
) -> Vec<Advice> {
    let trackers: u64 = report.days.iter().map(|d| d.trackers).sum();
    let rule_of = |host: &str| rules.iter().find(|(h, _)| h == host).map(|(_, rule)| *rule).unwrap_or_default();
    let usual = Level::from_name(&settings.shields_level).unwrap_or_default();
    let mut list = Vec::new();

    if usual == Level::Off {
        list.push(Advice::new(AdviceKind::ShieldsOff, "", "", 0));
    }
    if trackers > 0 {
        let of_all = [
            (AdviceKind::ForeignCookies, settings.privacy.block_third_party_cookies),
            (AdviceKind::Fingerprinting, settings.privacy.fingerprint_protection),
        ];
        list.extend(of_all.iter().filter(|(_, is_on)| !is_on).map(|(kind, _)| Advice::new(*kind, "", "", trackers as i64)));
    }

    let is_wanted = |advice: &Advice| !settings.privacy.declined_advice.contains(&advice.key);
    let strict = report
        .sites
        .iter()
        .filter(|s| s.trackers >= MANY_TRACKERS && rule_of(&s.host).level.unwrap_or(usual) == Level::Standard)
        .map(|s| Advice::new(AdviceKind::Strict, &s.host, "", s.trackers as i64));
    let mut worst: Vec<_> = strict.filter(is_wanted).collect();
    worst.sort_by_key(|a| -a.count);
    worst.truncate(MOST_OF_A_KIND);
    list.append(&mut worst);

    if usual != Level::Off {
        let down = rules.iter().filter(|(_, rule)| rule.level == Some(Level::Off));
        let down = down.map(|(host, _)| Advice::new(AdviceKind::ShieldsUp, host, "", 0));
        list.extend(down.filter(is_wanted).take(MOST_OF_A_KIND));
    }

    let unused = permissions.iter().filter(|p| p.allowed).filter_map(|p| {
        let visit = last_visit(&p.origin).filter(|at| now - at > LONG_AGO)?;
        Some(Advice::new(AdviceKind::OldPermission, &p.origin, &p.kind, visit))
    });
    list.extend(unused.filter(is_wanted).take(MOST_OF_A_KIND));
    list.retain(is_wanted);
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{DayCount, SiteTotal};

    #[test]
    fn advice_follows_what_happened() {
        let site = |host: &str, trackers| SiteTotal { host: host.to_string(), ads: 9, trackers, upgrades: 0 };
        let report = PrivacyReport {
            days: vec![DayCount { day: 20261230, ads: 9, trackers: 500, upgrades: 0 }],
            sites: vec![site("news.example", 400), site("strict.example", 90), site("calm.example", 3)],
            blocked: Vec::new(),
        };
        let level = |level| SiteRule { level: Some(level), ..SiteRule::default() };
        let rules = [("strict.example".to_string(), level(Level::Strict)), ("down.example".to_string(), level(Level::Off))];
        let allowed = |origin: &str, allowed| SitePermission { origin: origin.to_string(), kind: "camera".to_string(), allowed };
        let permissions = [
            allowed("https://old.example", true),
            allowed("https://new.example", true),
            allowed("https://never.example", true),
            allowed("https://blocked.example", false),
        ];
        let now = 100 * 86_400;
        let visit = |origin: &str| match origin {
            "https://new.example" => Some(now - 86_400),
            "https://never.example" => None,
            _ => Some(0),
        };
        let mut settings = AppSettings::default();
        let kinds = |settings: &AppSettings| {
            let list = advise(settings, &report, &rules, &permissions, visit, now);
            list.into_iter().map(|a| a.key).collect::<Vec<_>>()
        };
        assert_eq!(
            kinds(&settings),
            ["strict news.example", "shields_up down.example", "old_permission https://old.example camera"],
        );
        settings.privacy.block_third_party_cookies = false;
        settings.privacy.declined_advice = vec!["shields_up down.example".to_string()];
        assert_eq!(kinds(&settings)[0], "foreign_cookies");
        assert_eq!(kinds(&settings).len(), 3);
        assert!(advise(&AppSettings::default(), &PrivacyReport::default(), &[], &[], |_| None, now).is_empty());
    }
}
