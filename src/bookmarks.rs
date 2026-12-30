//! Bookmarks of the other browsers on this PC. They are only read, and only after the
//! user asks: each browser keeps them in a plain file of its own.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Id, name and where its user data is, below the local or the roaming app data.
const BROWSERS: [(&str, &str, bool, &str); 9] = [
    ("brave", "Brave", false, "BraveSoftware/Brave-Browser/User Data"),
    ("chrome", "Chrome", false, "Google/Chrome/User Data"),
    ("edge", "Edge", false, "Microsoft/Edge/User Data"),
    ("firefox", "Firefox", true, "Mozilla/Firefox/Profiles"),
    ("opera", "Opera", true, "Opera Software/Opera Stable"),
    ("opera-gx", "Opera GX", true, "Opera Software/Opera GX Stable"),
    ("vivaldi", "Vivaldi", false, "Vivaldi/User Data"),
    ("chromium", "Chromium", false, "Chromium/User Data"),
    ("thorium", "Thorium", false, "Thorium/User Data"),
];
const BAR: &str = "Bookmarks Bar";
const OTHER: &str = "Other bookmarks";
/// Deeper folders than this are not made by people.
const MAX_DEPTH: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub title: String,
    pub url: String,
    pub folder: String,
}

/// A browser that has bookmarks to bring over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub count: usize,
}

/// Where Windows keeps the data of programs, as this process was told.
pub fn data_roots() -> (PathBuf, PathBuf) {
    let root = |name| std::env::var_os(name).map(PathBuf::from).unwrap_or_default();
    (root("LOCALAPPDATA"), root("APPDATA"))
}

pub fn sources(local: &Path, roaming: &Path) -> Vec<Source> {
    let mut out = Vec::new();
    for (id, name, _, _) in BROWSERS {
        let count = read(local, roaming, id).len();
        if count > 0 {
            out.push(Source { id: id.to_string(), name: name.to_string(), count });
        }
    }
    out
}

/// All bookmarks of a browser, those of its bar first, each address once.
pub fn read(local: &Path, roaming: &Path, id: &str) -> Vec<Found> {
    let Some((_, _, is_roaming, path)) = BROWSERS.into_iter().find(|b| b.0 == id) else {
        return Vec::new();
    };
    let root = if is_roaming { roaming } else { local }.join(path);
    let mut found = Vec::new();
    // Opera keeps its only profile in the folder itself.
    for dir in std::iter::once(root.clone()).chain(folders(&root)) {
        if id == "firefox" {
            found.extend(read_firefox(&dir.join("places.sqlite")).unwrap_or_default());
        } else if let Ok(text) = std::fs::read_to_string(dir.join("Bookmarks")) {
            found.extend(parse_chromium(&text));
        }
    }
    let mut seen = HashSet::new();
    found.retain(|b| seen.insert(b.url.clone()));
    found.sort_by_key(|b| b.folder != BAR);
    found
}

fn folders(root: &Path) -> Vec<PathBuf> {
    let list = std::fs::read_dir(root).into_iter().flatten().flatten();
    let mut out: Vec<PathBuf> = list.map(|e| e.path()).filter(|p| p.is_dir()).collect();
    out.sort();
    out
}

/// The icons that browser has for the websites of `found`: an address and the picture, one
/// for each website. Nothing has to be loaded for them.
pub fn read_icons(local: &Path, roaming: &Path, id: &str, found: &[Found]) -> Vec<(String, Vec<u8>)> {
    let Some((_, _, is_roaming, path)) = BROWSERS.into_iter().find(|b| b.0 == id) else {
        return Vec::new();
    };
    let root = if is_roaming { roaming } else { local }.join(path);
    let (file, query) = match id {
        "firefox" => (
            "favicons.sqlite",
            "SELECT p.page_url, i.width, i.data FROM moz_pages_w_icons p
             JOIN moz_icons_to_pages m ON m.page_id = p.id JOIN moz_icons i ON i.id = m.icon_id",
        ),
        _ => (
            "Favicons",
            "SELECT m.page_url, b.width, b.image_data FROM icon_mapping m
             JOIN favicon_bitmaps b ON b.icon_id = m.icon_id",
        ),
    };
    let wanted: HashSet<String> = found.iter().filter_map(|b| crate::shields::extract_domain(&b.url)).collect();
    let pages: HashSet<&str> = found.iter().map(|b| b.url.as_str()).collect();
    let mut best: HashMap<String, (i64, String, Vec<u8>)> = HashMap::new();
    for dir in std::iter::once(root.clone()).chain(folders(&root)) {
        // Whatever cannot be read is asked of the website instead.
        let _ = collect_icons(&dir.join(file), query, &wanted, &pages, &mut best);
    }
    best.into_values().map(|(_, url, picture)| (url, picture)).collect()
}

fn collect_icons(
    file: &Path,
    query: &str,
    wanted: &HashSet<String>,
    pages: &HashSet<&str>,
    best: &mut HashMap<String, (i64, String, Vec<u8>)>,
) -> rusqlite::Result<()> {
    if !file.is_file() {
        return Ok(());
    }
    let db = open_unchanged(file)?;
    let mut list = db.prepare(query)?;
    let mut rows = list.query([])?;
    while let Some(row) = rows.next()? {
        let (url, width): (String, i64) = (row.get(0)?, row.get(1)?);
        let Some(host) = crate::shields::extract_domain(&url).filter(|h| wanted.contains(h)) else {
            continue;
        };
        // Larger ones than 64 pixels bring nothing, and that of the page itself goes first.
        let width = width.min(64) + if pages.contains(url.as_str()) { 1000 } else { 0 };
        if best.get(&host).is_some_and(|(known, _, _)| *known >= width) {
            continue;
        }
        let picture = row.get_ref(2)?.as_blob().unwrap_or_default();
        if crate::icons::is_picture(picture) {
            best.insert(host, (width, url, picture.to_vec()));
        }
    }
    Ok(())
}

fn is_page(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn parse_chromium(text: &str) -> Vec<Found> {
    let data: Value = serde_json::from_str(text).unwrap_or_default();
    let mut out = Vec::new();
    for (root, folder) in [("bookmark_bar", BAR), ("other", OTHER), ("synced", OTHER)] {
        collect(&data["roots"][root], folder, 0, &mut out);
    }
    out
}

fn collect(node: &Value, folder: &str, depth: usize, out: &mut Vec<Found>) {
    for child in node["children"].as_array().into_iter().flatten() {
        let name = child["name"].as_str().unwrap_or_default().trim();
        match child["url"].as_str() {
            Some(url) if is_page(url) => out.push(Found {
                title: name.to_string(),
                url: url.to_string(),
                folder: folder.to_string(),
            }),
            Some(_) => {}
            None if depth < MAX_DEPTH => {
                collect(child, if name.is_empty() { folder } else { name }, depth + 1, out);
            }
            None => {}
        }
    }
}

/// The other browser may be running and hold its file, so it is opened as one that nobody
/// changes.
fn open_unchanged(file: &Path) -> rusqlite::Result<Connection> {
    let path = file.to_string_lossy().replace('\\', "/");
    let path = path.replace('%', "%25").replace('?', "%3f").replace('#', "%23");
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
    Connection::open_with_flags(format!("file:///{path}?immutable=1"), flags)
}

fn read_firefox(file: &Path) -> rusqlite::Result<Vec<Found>> {
    if !file.is_file() {
        return Ok(Vec::new());
    }
    let db = open_unchanged(file)?;
    let mut list = db.prepare(
        "SELECT coalesce(b.title, p.title, ''), p.url, coalesce(f.title, ''), f.guid
         FROM moz_bookmarks b JOIN moz_places p ON p.id = b.fk
         JOIN moz_bookmarks f ON f.id = b.parent
         WHERE b.type = 1 ORDER BY f.id, b.position",
    )?;
    let found = list.query_map([], |row| {
        let (folder, guid): (String, String) = (row.get(2)?, row.get(3)?);
        Ok(Found {
            title: row.get(0)?,
            url: row.get(1)?,
            folder: match guid.as_str() {
                "toolbar_____" => BAR.to_string(),
                "menu________" | "unfiled_____" | "mobile______" => OTHER.to_string(),
                _ => folder,
            },
        })
    })?;
    Ok(found.flatten().filter(|b| is_page(&b.url)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROMIUM: &str = r#"{"roots":{
        "other":{"children":[{"name":"Late","type":"url","url":"https://late.example/"}]},
        "bookmark_bar":{"children":[
            {"name":"One","type":"url","url":"https://one.example/"},
            {"name":"Script","type":"url","url":"javascript:alert(1)"},
            {"name":"Games","type":"folder","children":[
                {"name":"Two","type":"url","url":"http://two.example/"},
                {"name":"One again","type":"url","url":"https://one.example/"}]}]}}}"#;

    #[test]
    fn reads_chromium_bookmarks() {
        let base = std::env::temp_dir().join(format!("brave-rust-marks-{}", std::process::id()));
        let profile = base.join("Google/Chrome/User Data/Default");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("Bookmarks"), CHROMIUM).unwrap();
        let list = read(&base, &base, "chrome");
        let short: Vec<_> = list.iter().map(|b| (b.title.as_str(), b.folder.as_str())).collect();
        assert_eq!(short, [("One", BAR), ("Two", "Games"), ("Late", OTHER)]);
        let found = sources(&base, &base);
        assert_eq!((found.len(), found[0].name.as_str(), found[0].count), (1, "Chrome", 3));
        assert!(read(&base, &base, "../chrome").is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn brings_the_icons_along() {
        let base = std::env::temp_dir().join(format!("brave-rust-marked-{}", std::process::id()));
        let profile = base.join("Google/Chrome/User Data/Default");
        std::fs::create_dir_all(&profile).unwrap();
        let _ = std::fs::remove_file(profile.join("Favicons"));
        let db = Connection::open(profile.join("Favicons")).unwrap();
        db.execute_batch(
            "CREATE TABLE icon_mapping (page_url TEXT, icon_id INTEGER);
             CREATE TABLE favicon_bitmaps (icon_id INTEGER, width INTEGER, image_data BLOB);
             INSERT INTO icon_mapping VALUES ('https://one.example/deep', 1), ('https://one.example/', 2), ('https://other.example/', 1);
             INSERT INTO favicon_bitmaps VALUES (1, 32, x'89504e4701'), (2, 16, x'89504e4702'), (2, 32, x'89504e4703'), (2, 64, x'3c703e');",
        )
        .unwrap();
        drop(db);
        let found = [Found { title: String::new(), url: "https://one.example/".into(), folder: BAR.into() }];
        let icons = read_icons(&base, &base, "chrome", &found);
        assert_eq!(icons, [("https://one.example/".to_string(), b"\x89PNG\x03".to_vec())]);
        assert!(read_icons(&base, &base, "firefox", &found).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn reads_firefox_bookmarks() {
        let file = std::env::temp_dir().join(format!("brave-rust-places-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let db = Connection::open(&file).unwrap();
        db.execute_batch(
            "CREATE TABLE moz_places (id INTEGER, url TEXT, title TEXT);
             CREATE TABLE moz_bookmarks (id INTEGER, type INTEGER, fk INTEGER, parent INTEGER, position INTEGER, title TEXT, guid TEXT);
             INSERT INTO moz_places VALUES (1, 'https://fox.example/', 'Fox'), (2, 'place:sort=8', 'Recent');
             INSERT INTO moz_bookmarks VALUES (3, 2, NULL, 1, 0, 'toolbar', 'toolbar_____'),
                (9, 1, 1, 3, 0, NULL, 'a'), (10, 1, 2, 3, 1, 'Recent', 'b');",
        )
        .unwrap();
        drop(db);
        let list = read_firefox(&file).unwrap();
        assert_eq!(list, [Found { title: "Fox".into(), url: "https://fox.example/".into(), folder: BAR.into() }]);
        let _ = std::fs::remove_file(&file);
    }
}
