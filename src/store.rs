//! Looking around in the Chrome Web Store. There is no public interface for that, so
//! this reads the data its own pages carry. When Google changes them, searching stops
//! working with a clear message; installing uses another address and goes on working.

use crate::net;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

const STORE: &str = "https://chromewebstore.google.com";
const MAX_PAGE: u64 = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_TEXT: usize = 80;

/// An extension the store offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    /// 0 to 5; 0 when nobody rated it.
    pub rating: f64,
    pub ratings: u64,
    pub users: u64,
    /// A part of it that cannot work in this browser.
    pub limit: Option<String>,
}

/// The kinds the page shows, as the store names them.
const CATEGORIES: &[(&str, &str)] = &[
    ("popular", ""),
    ("privacy", "/make_chrome_yours/privacy"),
    ("functionality", "/make_chrome_yours/functionality"),
    ("accessibility", "/make_chrome_yours/accessibility"),
    ("tools", "/productivity/tools"),
    ("developer", "/productivity/developer"),
    ("communication", "/productivity/communication"),
    ("education", "/productivity/education"),
    ("entertainment", "/lifestyle/entertainment"),
    ("shopping", "/lifestyle/shopping"),
    ("social", "/lifestyle/social"),
];

/// What the store has for some words, or in a category when `text` is empty.
pub fn browse(text: &str, category: &str) -> Result<Vec<Offer>, String> {
    let text: String = text.trim().chars().take(MAX_TEXT).collect();
    let url = if text.is_empty() {
        let (_, path) = CATEGORIES
            .iter()
            .find(|(name, _)| *name == category)
            .ok_or("There is no such category")?;
        format!("{STORE}/category/extensions{path}?hl=en")
    } else {
        let mut url = url::Url::parse(STORE).map_err(|e| e.to_string())?;
        url.path_segments_mut()
            .map_err(|()| "Not an address".to_string())?
            .extend(["search", &text]);
        url.set_query(Some("hl=en"));
        url.to_string()
    };
    let page = net::get(&url, MAX_PAGE, TIMEOUT)?;
    let offers = read_page(&String::from_utf8_lossy(&page));
    match offers {
        Some(mut offers) => {
            if text.is_empty() {
                // The store mixes in what it promotes; what people use and like comes first.
                offers.retain(|o| o.rating >= 3.5 && o.users >= 1000);
                offers.sort_by_key(|o| std::cmp::Reverse(o.users));
            }
            Ok(offers)
        }
        None => Err("The Web Store answered in a way this version does not understand".to_string()),
    }
}

/// The extensions in the data blocks of a store page. `None` when there are no blocks.
fn read_page(page: &str) -> Option<Vec<Offer>> {
    let mut offers = Vec::new();
    let mut blocks = 0;
    for part in page.split("AF_initDataCallback({").skip(1) {
        let data = part
            .split_once("data:")
            .and_then(|(_, rest)| rest.split_once(", sideChannel:"));
        if let Some(value) = data.and_then(|(json, _)| serde_json::from_str::<Value>(json).ok()) {
            blocks += 1;
            collect(&value, &mut offers);
        }
    }
    (blocks > 0).then_some(offers)
}

/// Offers are lists that begin with an ID, an icon and a name, however deep they are.
fn collect(value: &Value, offers: &mut Vec<Offer>) {
    let Value::Array(items) = value else {
        return;
    };
    match offer(items) {
        Some(found) => {
            if !offers.iter().any(|o| o.id == found.id) {
                offers.push(found);
            }
        }
        None => items.iter().for_each(|item| collect(item, offers)),
    }
}

fn offer(items: &[Value]) -> Option<Offer> {
    let text = |at: usize| items.get(at).and_then(Value::as_str);
    let id = text(0).filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_lowercase()))?;
    let icon = text(1).filter(|s| s.starts_with("https://"))?;
    let name = text(2)?;
    let manifest = items
        .iter()
        .filter_map(Value::as_str)
        .find(|s| s.trim_start().starts_with('{'))
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or_default();
    if manifest.get("theme").is_some() || manifest.get("app").is_some() {
        return None;
    }
    let number = |at: usize| items.get(at).and_then(Value::as_u64).unwrap_or(0);
    Some(Offer {
        id: id.to_string(),
        name: name.to_string(),
        description: text(6).unwrap_or_default().to_string(),
        icon: format!("{icon}=s96"),
        rating: items.get(3).and_then(Value::as_f64).unwrap_or(0.0),
        ratings: number(4),
        users: number(14),
        limit: limit(&manifest).map(String::from),
    })
}

/// Parts of Chrome that extensions can use and that are not in this browser.
fn limit(manifest: &Value) -> Option<&'static str> {
    let has = |name: &str| manifest.get(name).is_some();
    let asks = |name: &str| {
        manifest["permissions"]
            .as_array()
            .is_some_and(|list| list.iter().any(|p| p == name))
    };
    if manifest["manifest_version"] == 2 {
        Some("Made for older browsers")
    } else if manifest["chrome_url_overrides"]["newtab"].is_string() {
        Some("Cannot replace the new tab page here")
    } else if has("side_panel") || asks("sidePanel") {
        Some("Its side panel does not open here")
    } else if has("omnibox") {
        Some("Its address bar keyword does not work here")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "eimadpbcbfnmbkopoojfekhnkhdbieeh";

    fn page(manifest: &str) -> String {
        let manifest = serde_json::to_string(manifest).unwrap();
        let item = format!(
            r#"["{ID}","https://lh3.example/a","Dark",4.5,20,"https://x.example/b","For the night.",null,null,1,null,["a",null],1,1,3000000,null,"x",[1,2],{manifest}]"#
        );
        format!(
            "<script>AF_initDataCallback({{key: 'ds:0', hash: '1', data:[], sideChannel: {{}}}});</script>\
             <script>AF_initDataCallback({{key: 'ds:1', hash: '2', data:[[[{item}],[{item}]]], sideChannel: {{}}}});</script>"
        )
    }

    #[test]
    fn offers_are_found_in_a_store_page() {
        let offers = read_page(&page(r#"{"manifest_version": 3}"#)).unwrap();
        assert_eq!(offers.len(), 1, "the same one is listed once");
        let offer = &offers[0];
        assert_eq!((offer.id.as_str(), offer.name.as_str()), (ID, "Dark"));
        assert_eq!((offer.ratings, offer.users), (20, 3_000_000));
        assert_eq!(offer.icon, "https://lh3.example/a=s96");
        assert_eq!(offer.description, "For the night.");
        assert!(offer.limit.is_none());
        assert_eq!(read_page("<html>a login page</html>"), None);
    }

    #[test]
    fn what_cannot_work_is_named() {
        let limit_of = |manifest: &str| read_page(&page(manifest)).unwrap()[0].limit.clone();
        assert!(limit_of(r#"{"manifest_version": 2}"#).is_some());
        assert!(limit_of(r#"{"permissions": ["storage", "sidePanel"]}"#).is_some());
        assert!(limit_of(r#"{"chrome_url_overrides": {"newtab": "a.html"}}"#).is_some());
        assert!(read_page(&page(r#"{"theme": {}}"#)).unwrap().is_empty());
    }
}
