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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SiteRule {
    /// `None` follows the setting for all sites.
    pub level: Option<Level>,
    pub block_scripts: bool,
    /// Delete what the site stored once its last tab closes.
    pub forget: bool,
}

impl SiteRule {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
