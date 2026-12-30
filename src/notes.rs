//! What changed in a version, as `CHANGELOG.md` tells it.

const CHANGELOG: &str = include_str!("../CHANGELOG.md");

/// The notes of `version` in Markdown, without their heading. Empty for a version the
/// file does not know.
pub fn of(version: &str) -> &'static str {
    section(CHANGELOG, version)
}

fn section<'a>(changelog: &'a str, version: &str) -> &'a str {
    let heading = format!("\n## [{version}]");
    let Some(at) = changelog.find(&heading) else {
        return "";
    };
    let rest = &changelog[at + heading.len()..];
    let body = rest.split_once('\n').map_or("", |(_, body)| body);
    body.split("\n## [").next().unwrap_or(body).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_notes_of_one_version() {
        let text = "# Changelog\n\n## [1.1.0] - 2026-01-02\n\n### New\n- A\n\n## [1.0.0] - 2026-01-01\n- B\n";
        assert_eq!(section(text, "1.1.0"), "### New\n- A");
        assert_eq!(section(text, "1.0.0"), "- B");
        assert_eq!(section(text, "1.0"), "");
    }

    #[test]
    fn this_version_has_notes() {
        assert!(!of(env!("CARGO_PKG_VERSION")).is_empty());
    }
}
