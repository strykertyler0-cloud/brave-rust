//! The websites that `scripts/test-app.ps1` tests the browser with. Every address from
//! 127.0.0.1 to 127.0.0.60 is a site of its own.
//!
//! `test-server <port> <folder>` also serves the files of `folder` under `/files/`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Result, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Request {
    path: String,
    query: HashMap<String, String>,
    headers: Vec<String>,
    /// The last number of the address: site 7 is 127.0.0.7.
    site: u8,
}

impl Request {
    fn read(stream: &TcpStream, site: u8) -> Option<Self> {
        let mut lines = BufReader::new(stream).lines().map_while(Result::ok);
        let first = lines.next()?;
        let address = first.split(' ').nth(1)?;
        let (path, query) = address.split_once('?').unwrap_or((address, ""));
        Some(Self {
            path: path.to_string(),
            query: query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            headers: lines.take_while(|line| !line.is_empty()).collect(),
            site,
        })
    }

    fn number(&self, name: &str, otherwise: u64) -> u64 {
        self.query.get(name).and_then(|v| v.parse().ok()).unwrap_or(otherwise)
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find_map(|line| {
            let (found, value) = line.split_once(':')?;
            found.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().and_then(|p| p.parse().ok()).expect("a port");
    let folder = Arc::new(PathBuf::from(args.next().expect("a folder")));
    let log = Arc::new(Mutex::new(Vec::new()));
    let sites: Vec<_> = (1..=60)
        .map(|site| {
            // One address each, and never all of them: that would open it to the network.
            let listener = TcpListener::bind((Ipv4Addr::new(127, 0, 0, site), port)).expect("a free port");
            let (folder, log) = (folder.clone(), log.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (folder, log) = (folder.clone(), log.clone());
                    std::thread::spawn(move || {
                        if let Some(request) = Request::read(&stream, site) {
                            let _ = answer(stream, &request, &folder, &log);
                        }
                    });
                }
            })
        })
        .collect();
    println!("ready");
    for site in sites {
        let _ = site.join();
    }
}

fn answer(mut to: TcpStream, request: &Request, folder: &std::path::Path, log: &Mutex<Vec<String>>) -> Result<()> {
    let site = request.site;
    match request.path.as_str() {
        "/log" => {
            let lines = std::mem::take(&mut *log.lock().unwrap());
            return send(&mut to, "200 OK", "text/plain", "", lines.join("\n").as_bytes());
        }
        "/download" => return download(to, request),
        path if path.starts_with("/files/") => {
            let name = path.trim_start_matches("/files/");
            return match std::fs::read(folder.join(name)) {
                Ok(bytes) if !name.contains("..") => send(&mut to, "200 OK", "application/octet-stream", "", &bytes),
                _ => send(&mut to, "404 Not Found", "text/plain", "", b""),
            };
        }
        _ => {}
    }
    log.lock().unwrap().push(format!("127.0.0.{site}{}", request.path));
    let (extra, page) = match request.path.as_str() {
        "/page" => ("", page(&format!("Page {site}"), &long_text())),
        "/headers" => ("", page("Headers", &format!("<pre>{}</pre>", request.headers.join("\n")))),
        // Shows whether a site inside another one can store something.
        "/outer" => {
            let port = request.header("host").and_then(|h| h.split(':').nth(1)).unwrap_or("80");
            let frame = format!("<iframe src=\"http://127.0.0.50:{port}/inner\"></iframe>");
            ("Set-Cookie: own=1; Max-Age=999\r\n", page("Outer", &frame))
        }
        "/inner" => {
            let script = "<script>document.cookie='third=1;max-age=999';\
                          parent.postMessage(document.cookie,'*')</script>";
            ("", script.to_string())
        }
        // The page itself is named after its banner, as on gamespot.com.
        "/banner" => {
            let body = "<main>The page</main><div id=\"cookie-banner\">Cookies?</div>";
            ("", page("Banner", body).replace("<html>", "<html class=\"cookie-banner-visible\">"))
        }
        // The icon of site 41 is in the usual place, that of 42 where its front page says.
        "/favicon.ico" if site == 41 => return send(&mut to, "200 OK", "image/svg+xml", "", ICON.as_bytes()),
        "/named.svg" if site == 42 => return send(&mut to, "200 OK", "image/svg+xml", "", ICON.as_bytes()),
        "/" if site == 42 => ("Set-Cookie: seen=1; Max-Age=999\r\n", "<head><link rel=\"icon\" href=\"named.svg\"></head>".to_string()),
        "/form" => ("", page("Form", "<textarea id=\"text\"></textarea>")),
        // A page with many small files, as large websites have.
        "/many" => {
            let pictures: String = (0..400).map(|n| format!("<img src=\"/dot.svg?{n}\" width=\"8\" height=\"8\">")).collect();
            ("", page("Many", &pictures))
        }
        "/dot.svg" => return send(&mut to, "200 OK", "image/svg+xml", "Cache-Control: no-store\r\n", ICON.as_bytes()),
        // Notes when the engine takes the page for clicked.
        "/activation" => {
            let script = "<script>const marks = []; let was = null; const look = () => { const now = navigator.userActivation.isActive; if (now !== was) marks.push(`${Math.round(performance.now())}:${now}`); was = now; }; look(); setInterval(look, 5)</script>";
            ("", page("Activation", script))
        }
        // Forms as websites have them, for the passwords.
        "/login" => ("", page("Login", r#"<form action="/done"><input name="username"><input type="password" name="pw"><button>Log in</button></form>"#)),
        "/login-parts" => {
            let script = r#"<x-form></x-form><script>customElements.define("x-form", class extends HTMLElement { connectedCallback() {
                this.attachShadow({ mode: "open" }).innerHTML = '<input name="email"><div><input type="password"></div><button>Go</button>'; } });</script>"#;
            ("", page("Login", script))
        }
        "/step1" => ("", page("Step 1", r#"<form action="/step2"><input name="identifier"><button>Next</button></form>"#)),
        "/step2" => ("", page("Step 2", r#"<form action="/done"><input type="password"><button>Log in</button></form>"#)),
        "/signup" => ("", page("Sign up", r#"<form action="/done"><input name="email"><input type="password" maxlength="16"><input type="password"><button>Sign up</button></form>"#)),
        "/change" => ("", page("Change", r#"<form action="/done"><input type="password"><input type="password"><input type="password"><button>Change</button></form>"#)),
        "/done" => ("", page("Done", "")),
        // Tries what Shields are to stop.
        "/ads" => {
            let port = request.header("host").and_then(|h| h.split(':').nth(1)).unwrap_or("80");
            ("", include_str!("ads.html").replace("PORT", port))
        }
        "/ads.json" => return send(&mut to, "200 OK", "application/json", "", br#"{"video":1,"adPlacements":[1]}"#),
        "/ad-request" => return send(&mut to, "200 OK", "text/plain", "", b"an advert"),
        _ => return send(&mut to, "404 Not Found", "text/plain", "", b""),
    };
    send(&mut to, "200 OK", "text/html; charset=utf-8", extra, page.as_bytes())
}

fn page(title: &str, body: &str) -> String {
    format!("<!doctype html>\n<html><head><title>{title}</title></head><body>{body}</body></html>")
}

const ICON: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\"><circle cx=\"16\" cy=\"16\" r=\"14\" fill=\"#c2287f\"/></svg>";

fn long_text() -> String {
    (0..200).map(|n| format!("<p>Line {n}, so that there is something to scroll.</p>")).collect()
}

fn send(to: &mut TcpStream, status: &str, kind: &str, extra: &str, body: &[u8]) -> Result<()> {
    write!(
        to,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
        body.len()
    )?;
    to.write_all(body)
}

/// What the byte at one place of a download is, so that a test can check any part.
fn byte_at(place: u64) -> u8 {
    (place.wrapping_mul(2_654_435_761) >> 13) as u8
}

/// `/download?name=a.bin&kb=1000&kbps=500&ranges=0&cut=300`: a file of `kb`, at `kbps` for
/// each connection, in one piece only without `ranges`, that breaks off after `cut`.
fn download(mut to: TcpStream, request: &Request) -> Result<()> {
    // Like a connection that is gone for a while: `gap` milliseconds after the `cut`.
    static GAPS: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());
    let gap = Duration::from_millis(request.number("gap", 0));
    let name = request.query.get("name").cloned().unwrap_or_default();
    if GAPS.lock().unwrap().iter().any(|(n, since)| *n == name && since.elapsed() < gap) {
        return Ok(());
    }
    let size = request.number("kb", 100) * 1024;
    let has_ranges = request.number("ranges", 1) == 1;
    let range = request.header("range").filter(|_| has_ranges).and_then(|r| r.strip_prefix("bytes="));
    let (from, until) = range.and_then(|r| r.split_once('-')).map_or((0, size), |(from, last)| {
        let last: u64 = last.parse().unwrap_or(size - 1);
        (from.parse().unwrap_or(0), size.min(last + 1))
    });
    let mut head = String::from(if range.is_some() { "HTTP/1.1 206 Partial Content\r\n" } else { "HTTP/1.1 200 OK\r\n" });
    if range.is_some() {
        head += &format!("Content-Range: bytes {from}-{}/{size}\r\n", until - 1);
    }
    if has_ranges {
        head += "Accept-Ranges: bytes\r\nETag: \"one\"\r\n";
    }
    let name = if name.is_empty() { "file.bin".to_string() } else { name };
    write!(
        to,
        "{head}Content-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        until - from
    )?;

    let speed = request.number("kbps", 0) * 1024;
    // Only the first connection breaks off, so that the rest can be asked for.
    let cut = request.number("cut", 0) * 1024;
    let end = if cut > 0 && from == 0 { until.min(cut) } else { until };
    let started = Instant::now();
    let mut at = from;
    while at < end && !GAPS.lock().unwrap().iter().any(|(n, since)| *n == name && since.elapsed() < gap) {
        let next = end.min(at + 16 * 1024);
        let part: Vec<u8> = (at..next).map(byte_at).collect();
        to.write_all(&part)?;
        at = next;
        if let Some(due) = ((at - from) * 1000).checked_div(speed) {
            std::thread::sleep(Duration::from_millis(due).saturating_sub(started.elapsed()));
        }
    }
    if cut > 0 && from == 0 && range.is_some() && !gap.is_zero() {
        GAPS.lock().unwrap().push((name, Instant::now()));
    }
    Ok(())
}
