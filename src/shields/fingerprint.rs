//! Fingerprinting protection: the script that runs before each page's own.

use super::ShieldsEngine;

const SCRIPT: &str = include_str!("fingerprint.js");

/// The script for pages in one kind of window, empty when there is nothing to do.
/// `salt` must be new for every session and differ for private windows.
pub fn script(shields: &ShieldsEngine, enabled: bool, send_gpc: bool, salt: u64) -> String {
    if !enabled && !send_gpc {
        return String::new();
    }
    let levels = serde_json::json!(shields.disguises());
    let base = shields.default_level() as u8;
    format!("{}(\"{salt:016x}\", {base}, {levels}, {enabled}, {send_gpc});", SCRIPT.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shields::rules::{Level, SiteRule};

    #[test]
    fn follows_the_shields_switches() {
        let shields = ShieldsEngine::new_bundled();
        shields.set_rule("example.com", SiteRule { level: Some(Level::Strict), ..SiteRule::default() });
        let js = script(&shields, true, true, 1);
        assert!(js.ends_with(r#"("0000000000000001", 1, {"example.com":2}, true, true);"#), "{js}");
        assert_ne!(js, script(&shields, true, true, 2));
        assert!(script(&shields, false, false, 1).is_empty());
        shields.set_default_level(Level::Off);
        assert!(script(&shields, true, true, 1).contains("0001\", 0, {"));
    }
}
