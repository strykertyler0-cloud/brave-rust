//! What a page gets in place of a blocked file, and the small scripts that filter lists may
//! ask for. A page that waits for a blocked script or picture goes on when something
//! harmless answers. All of it is part of the program: lists only say which one to use.

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};

use crate::config::encode_base64;

/// What only the lists made for blockers like this one may use.
pub const TRUSTED: PermissionMask = PermissionMask::from_bits(1);

const SCRIPTLETS: &str = include_str!("../scriptlets.js");
const ANALYTICS: &str = include_str!("analytics.js");

/// Name, other names, kind and content.
const TEXTS: [(&str, &[&str], MimeType, &str); 14] = [
    ("noop.js", &["noopjs", "abp-resource:blank-js", "blank-js"], MimeType::ApplicationJavascript, "(function(){})();"),
    ("noop.txt", &["nooptext", "empty"], MimeType::TextPlain, ""),
    ("noop.html", &["noopframe"], MimeType::TextHtml, "<!DOCTYPE html><title></title>"),
    ("noop.css", &["noopcss", "abp-resource:blank-css", "blank-css"], MimeType::TextCss, ""),
    ("noop.json", &["noopjson"], MimeType::ApplicationJson, "{}"),
    ("noop-vmap1.0.xml", &["noopvmap-1.0"], MimeType::TextXml, r#"<vmap:VMAP xmlns:vmap="http://www.iab.net/videosuite/vmap" version="1.0"></vmap:VMAP>"#),
    ("noop-vast3.xml", &["noopvast-3.0"], MimeType::TextXml, r#"<VAST version="3.0"></VAST>"#),
    (
        "google-analytics_analytics.js",
        &["google-analytics.com/analytics.js", "googletagmanager_gtm.js", "googletagmanager.com/gtm.js", "google-analytics_ga.js", "google-analytics.com/ga.js"],
        MimeType::ApplicationJavascript,
        ANALYTICS,
    ),
    ("googletagservices_gpt.js", &["googletagservices.com/gpt.js", "googletagservices-gpt"], MimeType::ApplicationJavascript, include_str!("gpt.js")),
    ("googlesyndication_adsbygoogle.js", &["googlesyndication.com/adsbygoogle.js"], MimeType::ApplicationJavascript, include_str!("adsbygoogle.js")),
    ("google-ima.js", &["google-ima3"], MimeType::ApplicationJavascript, include_str!("ima3.js")),
    ("amazon_apstag.js", &["amazon-apstag"], MimeType::ApplicationJavascript, include_str!("apstag.js")),
    ("nofab.js", &["fuckadblock.js-3.2.0", "nobab.js", "nobab2.js"], MimeType::ApplicationJavascript, include_str!("noads.js")),
    (
        "prebid-ads.js",
        &["popads.js", "popads.net.js", "popads-dummy.js"],
        MimeType::ApplicationJavascript,
        "window.canRunAds=true;window.isAdBlockActive=false;window.PopAds={};window.popns={};window._pop=[];",
    ),
];

/// Pictures without content, by their width and height.
const PICTURES: [(&str, &[&str], u8, u8); 3] = [
    ("2x2.png", &["2x2-transparent.png"], 2, 2),
    ("3x2.png", &["3x2-transparent.png"], 3, 2),
    ("32x32.png", &["32x32-transparent.png"], 32, 32),
];
const DOT: &[u8] = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\0\0\0!\xf9\x04\x01\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";

fn resource(name: &str, aliases: &[&str], kind: MimeType, content: &[u8]) -> Resource {
    Resource {
        name: name.to_string(),
        aliases: aliases.iter().map(ToString::to_string).collect(),
        kind: ResourceType::Mime(kind),
        content: encode_base64(content),
        dependencies: Vec::new(),
        permission: PermissionMask::default(),
    }
}

/// A clear picture: the browsers here do not care that it is a GIF.
fn picture(width: u8, height: u8) -> Vec<u8> {
    let mut gif = DOT.to_vec();
    // The size of the whole. The one clear dot in it stands for the rest.
    gif[6] = width;
    gif[8] = height;
    gif
}

/// A tenth of a second of silence.
fn silence() -> Vec<u8> {
    const SAMPLES: u32 = 800;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + SAMPLES).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(8000u32.to_le_bytes());
    wav.extend(8000u32.to_le_bytes());
    wav.extend(b"\x01\0\x08\0data");
    wav.extend(SAMPLES.to_le_bytes());
    wav.resize(wav.len() + SAMPLES as usize, 0x80);
    wav
}

/// The parts of `scriptlets.js`, see there.
fn scriptlets() -> impl Iterator<Item = Resource> {
    parts_of(SCRIPTLETS)
}

fn parts_of(text: &str) -> impl Iterator<Item = Resource> {
    // Git can end the lines of a checked out file the way Windows does.
    text.replace("\r\n", "\n").split("\n/// ").skip(1).fold(Vec::<Resource>::new(), |mut all, part| {
        let (head, code) = part.split_once('\n').unwrap_or((part, ""));
        let is_note = head == "trusted" || head.starts_with("needs: ");
        if let (true, Some(last)) = (is_note, all.last_mut()) {
            match head.strip_prefix("needs: ") {
                Some(list) => last.dependencies = list.split(", ").map(String::from).collect(),
                None => last.permission = TRUSTED,
            }
            if !code.trim().is_empty() {
                last.content = encode_base64(code.trim().as_bytes());
            }
            return all;
        }
        let mut names = head.split(", ");
        let name = names.next().unwrap_or_default();
        let kind = if name.ends_with(".fn") { MimeType::FnJavascript } else { MimeType::ApplicationJavascript };
        let aliases: Vec<&str> = names.filter(|n| *n != name).collect();
        all.push(resource(name, &aliases, kind, code.trim().as_bytes()));
        all
    })
    .into_iter()
}

pub fn all() -> Vec<Resource> {
    let texts = TEXTS.iter().map(|(name, other, kind, text)| resource(name, other, kind.clone(), text.as_bytes()));
    let pictures = PICTURES.iter().map(|(name, other, w, h)| resource(name, other, MimeType::ImagePng, &picture(*w, *h)));
    let rest = [
        resource("1x1.gif", &["1x1-transparent.gif", "1x1-transparent-gif", "abp-resource:1x1-transparent-gif"], MimeType::ImageGif, DOT),
        resource("noop-0.1s.mp3", &["noopmp3-0.1s", "abp-resource:blank-mp3", "blank-mp3"], MimeType::AudioMp3, &silence()),
    ];
    texts.chain(pictures).chain(rest).chain(scriptlets()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn lines_may_end_in_either_way() {
        let of = |text: &str| parts_of(text).map(|r| (r.name, r.content)).collect::<Vec<_>>();
        let text = SCRIPTLETS.replace('\r', "");
        assert_eq!(of(&text), of(&text.replace('\n', "\r\n")));
    }

    #[test]
    fn every_script_is_complete_and_has_what_it_needs() {
        let all = all();
        let names: HashSet<&str> = all.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names.len(), all.len(), "a name twice");
        let mut known = HashSet::new();
        for name in all.iter().flat_map(|r| r.aliases.iter().map(String::as_str)).chain(names.iter().copied()) {
            assert!(known.insert(name), "{name} means two things");
        }
        let scripts: Vec<Resource> = scriptlets().collect();
        assert!(scripts.len() > 50, "{}", scripts.len());
        for script in &scripts {
            let code = crate::config::decode_base64_image(&script.content, 99_999).unwrap();
            let code = String::from_utf8(code).unwrap();
            assert!(code.starts_with("function br"), "{}: {code:.40}", script.name);
            assert_eq!(code.matches("\nfunction ").count(), 0, "{} holds two", script.name);
            for need in &script.dependencies {
                assert!(names.contains(need.as_str()), "{} needs {need}", script.name);
            }
            // What it calls is what it says it needs, or needed by that.
            let mut reach: Vec<&str> = vec![&script.name];
            let mut at = 0;
            while at < reach.len() {
                let one = scripts.iter().find(|s| s.name == reach[at]).unwrap();
                for need in &one.dependencies {
                    if !reach.contains(&need.as_str()) { reach.push(need); }
                }
                at += 1;
            }
            for other in &scripts {
                let body = String::from_utf8(crate::config::decode_base64_image(&other.content, 99_999).unwrap()).unwrap();
                let function = body["function ".len()..].split('(').next().unwrap();
                if code.contains(&format!("{function}(")) {
                    assert!(reach.contains(&other.name.as_str()), "{} calls {function}", script.name);
                }
            }
        }
    }

    #[test]
    fn stand_ins_are_what_they_say() {
        assert_eq!(&picture(32, 32)[6..10], b"\x20\0\x20\0");
        let wav = silence();
        assert_eq!(wav.len(), 844);
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize, wav.len() - 8);
    }
}
