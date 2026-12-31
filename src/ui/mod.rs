//! The browser UI (toolbar, tabs, panels, popovers and New Tab Page): one
//! self-contained HTML page, plus the events that drive it.

pub mod look;
mod motion;

use crate::types::{AppSettings, UiEvent};

const CHROME_HTML: &str = include_str!("chrome.html");
/// The pages of the browser itself, inert until they are opened.
const PAGES_HTML: &str = concat!(
    include_str!("pages/settings.html"),
    include_str!("pages/history.html"),
    include_str!("pages/downloads.html"),
    include_str!("pages/extensions.html"),
    include_str!("pages/passwords.html"),
    include_str!("pages/privacy.html"),
    include_str!("pages/welcome.html"),
);
const PAGES_SLOT: &str = "<!--pages-->";
/// The logo, drawn into the page's set of icons.
const MARK_SVG: &str = include_str!("../../assets/brave-rust.svg");
const MARK_SLOT: &str = "<!--mark-->";
const CHROME_CSS: &str = concat!(include_str!("chrome.css"), include_str!("pages.css"));
/// One script in one scope, kept in a file per area.
const CHROME_JS: &str = concat!(
    include_str!("js/head.js"),
    include_str!("js/core.js"),
    include_str!("js/motion.js"),
    include_str!("js/privacy.js"),
    include_str!("js/tabs.js"),
    include_str!("js/toolbar.js"),
    include_str!("js/panels.js"),
    include_str!("js/performance.js"),
    include_str!("js/downloads.js"),
    include_str!("js/history.js"),
    include_str!("js/extensions.js"),
    include_str!("js/markdown.js"),
    include_str!("js/updates.js"),
    include_str!("js/settings.js"),
    include_str!("js/passwords.js"),
    include_str!("js/newtab.js"),
    include_str!("js/welcome.js"),
    include_str!("js/events.js"),
);

const SETUP_HTML: &str = include_str!("setup/setup.html");
const SETUP_CSS: &str = include_str!("setup/setup.css");
const SETUP_JS: &str = include_str!("setup/setup.js");
const MARKDOWN_JS: &str = include_str!("js/markdown.js");

const SPRINGS_SLOT: &str = "{/*springs*/}";
const BOOT_SLOT: &str = "/*boot*/";
/// Only the script that knows this password of the page may run.
const NONCE_SLOT: &str = "{nonce}";

/// What is inside the logo's `<svg>`.
fn mark() -> &'static str {
    let inner = MARK_SVG.split_once('>').map_or("", |(_, rest)| rest);
    inner.split_once("</svg>").map_or("", |(inner, _)| inner)
}

/// Build the UI page with its styles and script inlined, so it loads in a single
/// request, and with the look already set, so the first paint is the right one.
///
/// With `poses`, the page stands still for a picture before it shows the time and the like.
pub fn render_chrome_page(settings: &AppSettings, is_private: bool, poses: bool) -> String {
    // The interpolated settings are all `sanitize()`d to fixed keywords.
    let attributes = format!(
        r#"<html lang="en" data-first="{}" data-look="{}" data-theme="{}" data-accent="{}" data-layout="{}" data-private="{is_private}" data-collapsed="{}" data-bookmarks="{}" data-tint="{}" data-corners="{}" style="--own-light:#{:06x};--own-dark:#{:06x}""#,
        if poses { "pose" } else { "show" },
        settings.look,
        if is_private { "dark" } else { &settings.theme },
        settings.accent,
        settings.tab_layout,
        settings.sidebar_collapsed,
        settings.show_bookmarks_bar,
        settings.tint,
        settings.corners,
        settings.accent_rgb(false),
        settings.accent_rgb(true),
    );
    CHROME_HTML
        .replacen(PAGES_SLOT, PAGES_HTML, 1)
        .replacen(MARK_SLOT, mark(), 1)
        .replacen(r#"<html lang="en""#, &attributes, 1)
        .replacen(
            r#"<link rel="stylesheet" href="chrome.css" />"#,
            &format!("<style>{}{}{CHROME_CSS}</style>", look::css(), motion::css()),
            1,
        )
        .replacen(
            r#"<script src="chrome.js"></script>"#,
            &format!(r#"<script nonce="{NONCE_SLOT}">{}</script>"#, CHROME_JS.replacen(SPRINGS_SLOT, &motion::script(), 1)),
            1,
        )
}

/// The page of the installer's window, with `start` as its first state. It borrows the
/// styles, icons and pictures of the browser.
pub fn render_setup_page(start: &impl serde::Serialize) -> Result<String, serde_json::Error> {
    let icons = CHROME_HTML
        .split_once("<svg class=\"sprite\"")
        .and_then(|(_, rest)| rest.split_once("\n  </svg>"))
        .map_or("", |(icons, _)| icons);
    let icons = icons.replacen(MARK_SLOT, mark(), 1);
    let start = sanitize_json_for_inline_script(&serde_json::to_string(start)?);
    Ok(SETUP_HTML
        .replacen("<!--icons-->", &format!("<svg class=\"sprite\"{icons}</svg>"), 1)
        // Here the logo's parts move on their own, which a referenced icon cannot.
        .replacen(MARK_SLOT, mark(), 1)
        .replacen(
            r#"<link rel="stylesheet" href="setup.css" />"#,
            &format!("<style>{}{}{CHROME_CSS}{SETUP_CSS}</style>", look::css(), motion::css()),
            1,
        )
        .replacen(
            r#"<script src="setup.js"></script>"#,
            &format!(r#"<script nonce="{NONCE_SLOT}">const START = {start};{MARKDOWN_JS}{SETUP_JS}</script>"#),
            1,
        )
        .replacen(NONCE_SLOT, &crate::webview::random_token(), 2))
}

/// Tell the installer's page something.
pub fn setup_event_script(news: &impl serde::Serialize) -> Result<String, serde_json::Error> {
    let json = sanitize_json_for_inline_script(&serde_json::to_string(news)?);
    Ok(format!("window.__SETUP__ && window.__SETUP__({json});"))
}

/// Fill in what is new each time the page loads: the password of its script and the events
/// it handles before it draws anything, see `head.js`.
pub fn with_boot_state(page: &str, state: &str) -> String {
    page.replacen(NONCE_SLOT, &crate::webview::random_token(), 2).replacen(BOOT_SLOT, state, 1)
}

/// `events` as the content of a JS array, for [`with_boot_state`].
pub fn boot_state(events: &[UiEvent]) -> Result<String, serde_json::Error> {
    let json = serde_json::to_string(events)?;
    Ok(sanitize_json_for_inline_script(json.trim_matches(['[', ']'])))
}

/// `true` when a `chrome-ui` request is for the UI page itself.
pub fn is_chrome_page(uri: &str) -> bool {
    let without_query = uri.split(['?', '#']).next().unwrap_or(uri);
    let path = match without_query.split_once("://") {
        Some((_, rest)) => rest.split_once('/').map_or("", |(_, path)| path),
        None => without_query.trim_start_matches('/'),
    };
    matches!(path, "" | "index.html" | "app/index.html")
}

/// Escape characters that are unsafe inside inline `<script>` tags or JS strings.
fn sanitize_json_for_inline_script(json: &str) -> String {
    json.replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// Format a JS snippet that delivers a serialized `UiEvent` to `window.__BRAVE_EVENT__`.
pub fn ui_event_script(event: &UiEvent) -> Result<String, serde_json::Error> {
    let json = serde_json::to_string(event)?;
    let safe = sanitize_json_for_inline_script(&json);
    Ok(format!(
        "window.__BRAVE_EVENT__ && window.__BRAVE_EVENT__({safe});"
    ))
}

#[cfg(test)]
mod tests {
    use crate::settings::SCENES;
    use super::*;
    use crate::types::{
        IpcCommand, PAGE_INSET, SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_WIDTH, SIDE_PANEL_WIDTH,
        BOOKMARKS_BAR_HEIGHT, TOOLBAR_HEIGHT, TOP_TABS_HEIGHT,
    };
    use std::collections::BTreeSet;

    /// Everything between `open` and `close`, wherever `open` occurs in `text`.
    fn all_between<'a>(text: &'a str, open: &str, close: char) -> BTreeSet<&'a str> {
        text.split(open)
            .skip(1)
            .filter_map(|rest| rest.split_once(close).map(|(name, _)| name))
            .collect()
    }

    fn whole_page() -> String {
        CHROME_HTML.replacen(PAGES_SLOT, PAGES_HTML, 1)
    }

    #[test]
    fn page_is_self_contained_and_carries_the_look() {
        let settings = AppSettings {
            theme: "light".to_string(),
            tab_layout: "top".to_string(),
            ..AppSettings::default()
        };
        let page = render_chrome_page(&settings, false, false);
        assert!(page.contains(r#"data-theme="light""#));
        assert!(page.contains(r#"data-layout="top""#));
        assert!(!page.contains(r#"src="chrome.js""#));
        assert!(!page.contains(r#"href="chrome.css""#));
        assert!(page.contains("__BRAVE_EVENT__"));

        // Private windows are dark whatever the setting says.
        let private = render_chrome_page(&settings, true, false);
        assert!(private.contains(r#"data-theme="dark""#));
        assert!(private.contains(r#"data-private="true""#));

        // Either would end the inline element early.
        assert!(!CHROME_JS.contains("</script"));
        assert!(!CHROME_CSS.contains("</style"));
    }

    #[test]
    fn the_page_starts_with_the_state_it_is_given() {
        let events = [UiEvent::OpenFindBar, UiEvent::Toast { message: "</script>[x]".to_string() }];
        let state = boot_state(&events).unwrap();
        let page = with_boot_state(&render_chrome_page(&AppSettings::default(), false, false), &state);
        assert!(page.contains(r#"const BOOT = [{"event":"open_find_bar"},{"event":"toast""#));
        assert!(page.contains("\\u003c/script\\u003e[x]\"}];"));
        assert!(!with_boot_state(&page, "x").contains(BOOT_SLOT));
        assert!(!page.contains(NONCE_SLOT), "both places are filled in");
        assert_eq!(page.matches("nonce").count(), CHROME_JS.matches("nonce").count() + 2);
        assert_eq!(boot_state(&[]).unwrap(), "");
    }

    #[test]
    fn the_installer_page_is_complete() {
        let page = render_setup_page(&["</script>"]).unwrap();
        assert!(!page.contains("setup.js\"") && !page.contains("setup.css\""));
        assert!(page.contains(r#"const START = ["\u003c/script\u003e"];"#));
        for id in all_between(SETUP_JS, "$('", '\'') {
            assert!(SETUP_HTML.contains(&format!(r#"id="{id}""#)), "setup.js looks up missing #{id}");
        }
        for id in all_between(SETUP_HTML, "href=\"#", '"') {
            assert!(page.contains(&format!(r#"id="{id}""#)), "missing icon #{id}");
        }
        for icon in all_between(SETUP_JS, "'i-", '\'') {
            assert!(page.contains(&format!(r#"id="i-{icon}""#)), "missing icon i-{icon}");
        }
    }

    #[test]
    fn only_the_page_itself_is_served() {
        for uri in [
            "chrome-ui://app/index.html",
            "http://chrome-ui.app/index.html",
            "http://chrome-ui.localhost/app/index.html?x=1",
            "http://chrome-ui.app/",
        ] {
            assert!(is_chrome_page(uri), "{uri}");
        }
        assert!(!is_chrome_page("http://chrome-ui.app/favicon.ico"));
        assert!(!is_chrome_page("http://chrome-ui.app/wallpaper"));
    }

    #[test]
    fn events_are_serialized_safely() {
        let script = ui_event_script(&UiEvent::FocusOmnibox).expect("serialize");
        assert!(script.contains("window.__BRAVE_EVENT__"));
        assert!(script.contains("\"focus_omnibox\""));

        let script = ui_event_script(&UiEvent::Toast {
            message: "</script>\u{2028}".to_string(),
        })
        .expect("serialize");
        assert!(!script.contains("</script>"));
        assert!(!script.contains('\u{2028}'));
    }

    #[test]
    fn stylesheet_and_native_layout_agree() {
        for (name, value) in [
            ("--toolbar-h", TOOLBAR_HEIGHT),
            ("--tabs-h", TOP_TABS_HEIGHT),
            ("--bookmarks-h", BOOKMARKS_BAR_HEIGHT),
            ("--sidebar-w", SIDEBAR_WIDTH),
            ("--sidebar-w-collapsed", SIDEBAR_COLLAPSED_WIDTH),
            ("--panel-w", SIDE_PANEL_WIDTH),
            ("--inset", PAGE_INSET),
        ] {
            let declaration = format!("{name}: {value}px;");
            assert!(CHROME_CSS.contains(&declaration), "missing `{declaration}`");
        }
    }

    #[test]
    fn every_scene_and_theme_can_be_chosen() {
        let html = whole_page();
        for scene in SCENES {
            assert!(html.contains(&format!("data-value=\"{scene}\"")), "{scene} cannot be chosen");
        }
        let list = format!("const SCENES = ['{}'];", SCENES.join("', '"));
        assert!(CHROME_JS.contains(&list), "newtab.js needs {list}");
        for (id, ..) in look::ACCENTS {
            assert!(CHROME_JS.contains(&format!(" {id}: '")), "{id} has no name");
        }
        let (_, looks) = CHROME_JS.split_once("const LOOKS = {").unwrap();
        let (looks, _) = looks.split_once("};").unwrap();
        let named: Vec<_> = looks.split(',').filter_map(|part| part.split_once(':')).map(|(id, _)| id.trim()).collect();
        assert_eq!(named, look::THEMES.map(|t| t.id));
    }

    #[test]
    fn every_search_engine_has_an_icon() {
        for engine in ["google", "brave", "duck_duck_go", "bing", "ecosia", "startpage"] {
            assert!(include_str!("chrome.html").contains(&format!("<symbol id=\"e-{engine}\"")), "{engine}");
        }
    }

    #[test]
    fn every_command_the_ui_sends_exists() {
        let commands = all_between(CHROME_JS, "send('", '\'');
        assert!(commands.len() > 30, "found only {commands:?}");
        for name in commands {
            let json = format!(r#"{{"cmd":"{name}"}}"#);
            if let Err(err) = serde_json::from_str::<IpcCommand>(&json) {
                assert!(
                    !err.to_string().contains("unknown variant"),
                    "chrome.js sends unknown command `{name}`"
                );
            }
        }
    }

    #[test]
    fn every_element_the_script_looks_up_exists() {
        let html = whole_page();
        let ids = all_between(CHROME_JS, "$('", '\'');
        assert!(ids.len() > 30, "found only {ids:?}");
        for id in ids {
            assert!(
                html.contains(&format!(r#"id="{id}""#)),
                "chrome.js looks up missing #{id}"
            );
        }
        for id in all_between(&html, "href=\"#", '"') {
            assert!(
                html.contains(&format!(r#"id="{id}""#)),
                "missing icon #{id}"
            );
        }
        for icon in all_between(CHROME_JS, "'i-", '\'') {
            assert!(html.contains(&format!(r#"id="i-{icon}""#)), "missing icon i-{icon}");
        }
    }

    /// The script without comments and plain strings.
    fn only_code(script: &str) -> String {
        let mut code = String::new();
        for line in script.lines().filter(|l| !l.trim_start().starts_with("//")) {
            let line = line.split(" // ").next().unwrap_or(line);
            let mut quote = false;
            for part in line.split('\'') {
                if !quote {
                    code.push_str(part);
                }
                // An escaped quote does not end a string.
                quote = !quote || part.ends_with('\\');
                code.push(' ');
            }
            code.push('\n');
        }
        code
    }

    #[test]
    fn every_function_the_script_calls_exists() {
        // The browser's own ones, and what CSS in templates looks like.
        const KNOWN: &str = "DOMRect Date F FileReader Highlight Image IntersectionObserver ResizeObserver Map WeakMap \
            Number Range Set String URL addEventListener clearInterval clearTimeout decodeURI \
            encodeURIComponent getComputedStyle gradient parseFloat parseInt \
            matchMedia removeEventListener requestAnimationFrame scaleX setInterval translate setTimeout if for while switch catch return \
            function typeof await of in new JSON Math Object Array Promise Event";
        let code = only_code(CHROME_JS);
        let is_name = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        let mut missing: Vec<&str> = Vec::new();
        for (at, _) in code.match_indices('(') {
            let before = &code[..at];
            let start = before.rfind(|c| !is_name(c)).map_or(0, |i| i + 1);
            let name = &before[start..];
            let lead = &before[..start];
            if name.is_empty() || name.starts_with(char::is_numeric) || lead.ends_with(['.', '#', '-']) {
                continue;
            }
            let is_method = lead.rsplit('\n').next().is_some_and(|l| l.trim().is_empty())
                && code[at..].lines().next().is_some_and(|l| l.contains(") {"));
            let is_declared = ["function ", "const ", "let ", "class "]
                .iter()
                .any(|word| {
                    let whole = format!("{word}{name}");
                    let ends = |(at, _): (usize, &str)| !code[at + whole.len()..].starts_with(is_name);
                    code.match_indices(&whole).any(ends)
                })
                || [", ", "(", "{ "].iter().any(|b| {
                    [",", ")", " }", " ="].iter().any(|a| code.contains(&format!("{b}{name}{a}")))
                });
            if !is_method && !is_declared && !KNOWN.split_whitespace().any(|k| k == name) {
                missing.push(name);
            }
        }
        assert!(missing.is_empty(), "called but defined nowhere: {missing:?}");
    }
}
