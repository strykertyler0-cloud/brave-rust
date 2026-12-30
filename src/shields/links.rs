//! Takes out of addresses what is only there to follow people: the numbers that
//! advertisers add to links, and the detour through a counter on the way.

use std::borrow::Cow;

use url::Url;

/// Parameters that stand for one person or one click. Those that merely name a
/// campaign stay, because they tell nobody apart.
const CLICK_IDS: [&str; 44] = [
    "fbclid", "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "msclkid", "twclid", "ttclid",
    "yclid", "ysclid", "igshid", "igsh", "li_fat_id", "epik", "rdt_cid", "scclid", "sccid",
    "mc_eid", "mkt_tok", "_hsenc", "_hsmi", "__hssc", "__hstc", "__hsfp", "hsctatracking",
    "vero_id", "vero_conv", "oly_anon_id", "oly_enc_id", "wickedid", "_openstat", "_kx",
    "ml_subscriber", "ml_subscriber_hash", "s_cid", "irclickid", "ndclid", "guccounter",
    "guce_referrer", "guce_referrer_sig", "bbeml", "dpg_source", "unicorn_click_id",
];

/// Pages that only count the click and send the visitor on. Those that warn about
/// where a link leads are left alone.
const DETOURS: [(&str, &str, &[&str]); 9] = [
    ("www.google.com", "/url", &["q", "url"]),
    ("google.com", "/url", &["q", "url"]),
    ("l.facebook.com", "/l.php", &["u"]),
    ("lm.facebook.com", "/l.php", &["u"]),
    ("l.instagram.com", "/", &["u"]),
    ("out.reddit.com", "/", &["url"]),
    ("t.umblr.com", "/redirect", &["z"]),
    ("duckduckgo.com", "/l/", &["uddg"]),
    ("slack-redir.net", "/link", &["url"]),
];

/// How often one address may lead to another before it is taken as it is.
const MAX_DETOURS: usize = 4;

/// The address without them, or `None` when there is nothing to take out.
pub fn clean(address: &str) -> Option<String> {
    // Most addresses have no parameters, and this is asked for every page.
    let (_, query) = address.split_once('?')?;
    if !query.contains('=') {
        return None;
    }
    let mut url = Url::parse(address).ok()?;
    let mut is_changed = false;
    for _ in 0..MAX_DETOURS {
        let Some(next) = destination(&url) else { break };
        url = next;
        is_changed = true;
    }
    is_changed |= strip(&mut url);
    is_changed.then(|| url.into())
}

fn destination(url: &Url) -> Option<Url> {
    let host = url.host_str()?;
    let (_, _, names) = DETOURS.iter().find(|(h, path, _)| *h == host && *path == url.path())?;
    let target = names
        .iter()
        .find_map(|name| url.query_pairs().find(|(key, _)| key == name))
        .and_then(|(_, value)| Url::parse(&value).ok())?;
    let leads_out = matches!(target.scheme(), "http" | "https")
        && target.host_str().is_some_and(|h| h.contains('.') && !super::is_local_or_private_host(h));
    leads_out.then_some(target)
}

fn is_click_id(pair: &str) -> bool {
    let name = pair.split('=').next().unwrap_or_default();
    let name: Cow<str> = match name.bytes().any(|b| b.is_ascii_uppercase()) {
        true => name.to_ascii_lowercase().into(),
        false => name.into(),
    };
    CLICK_IDS.contains(&name.as_ref())
}

/// Works on the text, so that what stays is not written differently.
fn strip(url: &mut Url) -> bool {
    let Some(query) = url.query() else {
        return false;
    };
    if !query.split('&').any(is_click_id) {
        return false;
    }
    let rest: Vec<&str> = query.split('&').filter(|pair| !is_click_id(pair)).collect();
    let rest = rest.join("&");
    url.set_query((!rest.is_empty()).then_some(rest.as_str()));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_out_only_what_follows_people() {
        let is = |from: &str, to: &str| assert_eq!(clean(from).as_deref(), Some(to), "{from}");
        is("https://a.com/x?fbclid=1", "https://a.com/x");
        is("https://a.com/x?a=1&GCLID=2&b=%20c+d#top", "https://a.com/x?a=1&b=%20c+d#top");
        is("https://l.facebook.com/l.php?u=https%3A%2F%2Fb.com%2F%3Fid%3D7%26fbclid%3D1&h=x", "https://b.com/?id=7");
        is("https://www.google.com/url?sa=t&url=https%3A%2F%2Fb.com%2Fp&usg=1", "https://b.com/p");

        for same in [
            "https://a.com/",
            "https://a.com/?",
            "https://a.com/?utm_source=news&q=fbclid",
            "https://www.google.com/search?q=https://b.com",
            // Never to another program, nor into the user's own network.
            "https://www.google.com/url?q=javascript:alert(1)",
            "https://l.facebook.com/l.php?u=http%3A%2F%2F192.168.0.1%2F",
            "https://l.facebook.com/l.php?u=http%3A%2F%2Flocalhost%2F",
        ] {
            assert_eq!(clean(same), None, "{same}");
        }
    }
}
