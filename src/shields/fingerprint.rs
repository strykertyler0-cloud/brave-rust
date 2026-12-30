//! Fingerprinting protection: the script that runs before each page's own.

use super::ShieldsEngine;

const SCRIPT: &str = include_str!("fingerprint.js");

/// The script for pages in one kind of window, empty when there is nothing to do.
/// `salt` must be new for every session and differ for private windows.
pub fn script(shields: &ShieldsEngine, enabled: bool, send_gpc: bool, salt: u64) -> String {
    let protect = enabled && shields.default_enabled();
    if !protect && !send_gpc {
        return String::new();
    }
    let off = serde_json::Value::from(shields.disabled_domains());
    format!("{}(\"{salt:016x}\", {off}, {protect}, {send_gpc});", SCRIPT.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_shields_switches() {
        let shields = ShieldsEngine::new_bundled();
        shields.set_site_shields("example.com", false);
        let js = script(&shields, true, true, 1);
        assert!(js.ends_with(r#"("0000000000000001", ["example.com"], true, true);"#), "{js}");
        assert_ne!(js, script(&shields, true, true, 2));
        assert!(script(&shields, false, false, 1).is_empty());
        shields.set_default_enabled(false);
        assert!(script(&shields, true, false, 1).is_empty());
        assert!(script(&shields, true, true, 1).ends_with("false, true);"));
    }
}
