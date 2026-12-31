//! What the filter lists cost and bring, in numbers. Not a test of anything:
//!
//!     set BRAVE_RUST_LISTS=<folder with the lists as text>
//!     cargo test --release --lib shields::cost -- --ignored --nocapture

use std::time::Instant;

use adblock::lists::ParseOptions;
use adblock::{Engine, FilterSet};

use super::{stand_ins, updater, ShieldsEngine};

fn private_bytes() -> usize {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = std::mem::size_of_val(&counters) as u32;
    let own = unsafe { windows::Win32::System::Threading::GetCurrentProcess() };
    let _ = unsafe { K32GetProcessMemoryInfo(own, (&raw mut counters).cast(), size) };
    counters.PrivateUsage
}

const PAGES: [&str; 4] = ["https://www.youtube.com/watch?v=1", "https://www.nytimes.com/", "https://www.reddit.com/r/rust/", "https://example.com/"];
const REQUESTS: [(&str, &str); 12] = [
    ("https://securepubads.g.doubleclick.net/tag/js/gpt.js", "script"),
    ("https://www.google-analytics.com/g/collect?v=2&tid=G-1", "xmlhttprequest"),
    ("https://cdn.example.com/assets/app.3f9c2.js", "script"),
    ("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg", "image"),
    ("https://www.youtube.com/youtubei/v1/player?prettyPrint=false", "xmlhttprequest"),
    ("https://fonts.gstatic.com/s/inter/v13/a.woff2", "font"),
    ("https://static.nytimes.com/vi-assets/static-assets/main-9f8.js", "script"),
    ("https://c.amazon-adsystem.com/aax2/apstag.js", "script"),
    ("https://www.redditstatic.com/shreddit/en-US/app.css", "stylesheet"),
    ("https://example.com/images/logo.svg", "image"),
    ("https://connect.facebook.net/en_US/fbevents.js", "script"),
    ("https://api.example.com/v2/items?page=2&sort=new", "xmlhttprequest"),
];

fn compile(files: &[&str]) -> Engine {
    let folder = std::env::var("BRAVE_RUST_LISTS").expect("BRAVE_RUST_LISTS");
    let mut set = FilterSet::new(false);
    for file in files {
        let raw = std::fs::File::open(format!("{folder}/{file}")).unwrap();
        let permissions = if file.starts_with("ubo") { stand_ins::TRUSTED } else { Default::default() };
        set.add_filter_list(updater::compact_filter_reader(raw).unwrap(), ParseOptions { permissions, ..Default::default() });
    }
    Engine::new_with_filter_set(set)
}

fn report(name: &str, files: &[&str]) {
    let from = Instant::now();
    let bytes = compile(files).serialize();
    let compiled = from.elapsed();
    let before = private_bytes();
    let from = Instant::now();
    let engine = updater::deserialize_engine(&bytes).unwrap();
    let loaded = from.elapsed();
    let shields = ShieldsEngine::from_engine(engine);
    let ask = || {
        let mut blocked = 0;
        for page in PAGES {
            for (url, kind) in REQUESTS {
                blocked += usize::from(shields.look_at(url, page, kind, "get").is_some());
            }
        }
        blocked
    };
    let blocked = ask();
    let rounds = 2000;
    let from = Instant::now();
    for _ in 0..rounds {
        std::hint::black_box(ask());
    }
    let each = from.elapsed().as_nanos() / (rounds * PAGES.len() * REQUESTS.len()) as u128;
    let from = Instant::now();
    for page in PAGES {
        std::hint::black_box((shields.site_script(page), shields.hide_script(page)));
    }
    let page_cost = from.elapsed().as_micros() / PAGES.len() as u128;
    let after = private_bytes();
    println!(
        "{name}: compile {} ms, kept {:.1} MB, load {:.1} ms, memory {:.1} MB, a request {each} ns, a page {page_cost} us, {blocked} of 48 blocked, script for YouTube {} KB",
        compiled.as_millis(),
        bytes.len() as f64 / 1e6,
        loaded.as_secs_f64() * 1e3,
        (after.saturating_sub(before)) as f64 / 1e6,
        shields.site_script(PAGES[0]).map_or(0, |s| s.len()) / 1000,
    );
}

#[test]
#[ignore = "takes lists from a folder and only prints numbers"]
fn what_the_lists_cost() {
    report("EasyList and EasyPrivacy", &["easylist.txt", "easyprivacy.txt"]);
    report("with uBlock's", &["easylist.txt", "easyprivacy.txt", "ubo-filters.min.txt", "ubo-privacy.min.txt", "ubo-quick-fixes.min.txt", "ubo-unbreak.min.txt"]);
}
