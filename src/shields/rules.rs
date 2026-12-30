//! How strictly each site is treated.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum Level {
    Off = 0,
    #[default]
    Standard = 1,
    Strict = 2,
}

impl Level {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "off" => Some(Self::Off),
            "standard" => Some(Self::Standard),
            "strict" => Some(Self::Strict),
            _ => None,
        }
    }

    pub fn from_number(number: u8) -> Self {
        match number {
            0 => Self::Off,
            2 => Self::Strict,
            _ => Self::Standard,
        }
    }
}

/// What the user decided for one site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SiteRule {
    /// `None` follows the setting for all sites.
    pub level: Option<Level>,
    pub block_scripts: bool,
    /// Delete what the site stored once its last tab closes.
    pub forget: bool,
    pub allow_ads: bool,
    pub allow_trackers: bool,
    /// Let the site read back exactly what it draws and plays.
    pub allow_fingerprinting: bool,
    /// Stay on `http` where a link says so.
    pub allow_http: bool,
    /// Block scripts that come from other sites.
    pub block_foreign_scripts: bool,
}

/// What the user changes about the rule for a site. The rest stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleChange {
    pub level: Option<String>,
    pub block_scripts: Option<bool>,
    pub forget: Option<bool>,
    pub allow_ads: Option<bool>,
    pub allow_trackers: Option<bool>,
    pub allow_fingerprinting: Option<bool>,
    pub allow_http: Option<bool>,
    pub block_foreign_scripts: Option<bool>,
}

impl SiteRule {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// A site that is treated like all others, at the level `usual`, needs no rule.
    pub fn changed(mut self, change: &RuleChange, usual: Level) -> Self {
        if let Some(level) = change.level.as_deref().and_then(Level::from_name) {
            self.level = Some(level).filter(|l| *l != usual);
        }
        let switches = [
            (&mut self.block_scripts, change.block_scripts),
            (&mut self.forget, change.forget),
            (&mut self.allow_ads, change.allow_ads),
            (&mut self.allow_trackers, change.allow_trackers),
            (&mut self.allow_fingerprinting, change.allow_fingerprinting),
            (&mut self.allow_http, change.allow_http),
            (&mut self.block_foreign_scripts, change.block_foreign_scripts),
        ];
        for (switch, wanted) in switches {
            *switch = wanted.unwrap_or(*switch);
        }
        self
    }

    /// Whether pages load the same way under both rules.
    pub fn loads_like(&self, other: &Self) -> bool {
        Self { forget: false, ..*self } == Self { forget: false, ..*other }
    }

    /// The finer switches as the database keeps them, one bit each.
    pub fn details(&self) -> u8 {
        u8::from(self.allow_ads)
            | (u8::from(self.allow_trackers) << 1)
            | (u8::from(self.allow_fingerprinting) << 2)
            | (u8::from(self.allow_http) << 3)
            | (u8::from(self.block_foreign_scripts) << 4)
    }

    pub fn with_details(self, bits: u8) -> Self {
        let has = |bit: u8| bits & (1 << bit) != 0;
        Self {
            allow_ads: has(0),
            allow_trackers: has(1),
            allow_fingerprinting: has(2),
            allow_http: has(3),
            block_foreign_scripts: has(4),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_changes_one_thing_at_a_time() {
        let off = RuleChange { level: Some("off".to_string()), allow_ads: Some(true), ..RuleChange::default() };
        let rule = SiteRule::default().changed(&off, Level::Standard);
        assert_eq!((rule.level, rule.allow_ads, rule.allow_trackers), (Some(Level::Off), true, false));
        assert_eq!(SiteRule { level: rule.level, ..SiteRule::default() }.with_details(rule.details()), rule);
        let back = RuleChange { level: Some("standard".to_string()), allow_ads: Some(false), ..RuleChange::default() };
        assert!(rule.changed(&back, Level::Standard).is_empty());
        assert!(rule.loads_like(&SiteRule { forget: true, ..rule }));
    }
}
