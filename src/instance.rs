//! One running browser per profile. Starting it again hands the request to the
//! running one over a loopback socket, guarded by a token in the profile folder.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::config;

const LOCK_FILE: &str = "instance.lock";
const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
const IO_TIMEOUT: Duration = Duration::from_millis(500);
/// How long a browser without windows may take to end.
const LEAVES_WITHIN: Duration = Duration::from_secs(2);
const MAX_BYTES: u64 = 64 * 1024;

/// What a second launch asks the running browser to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Open(String),
    NewWindow { private: bool },
    /// End, unless a window is open. See [`dismiss`].
    QuitIfIdle,
}

impl Request {
    fn encode(&self) -> Option<String> {
        match self {
            Self::Open(url) => {
                let url = url.trim();
                (!url.is_empty() && !url.contains(['\n', '\r'])).then(|| format!("OPEN {url}\n"))
            }
            Self::NewWindow { private: false } => Some("WINDOW\n".to_string()),
            Self::NewWindow { private: true } => Some("PRIVATE\n".to_string()),
            Self::QuitIfIdle => Some("QUIT-IF-IDLE\n".to_string()),
        }
    }

    fn decode(line: &str) -> Option<Self> {
        match line {
            "WINDOW" => Some(Self::NewWindow { private: false }),
            "PRIVATE" => Some(Self::NewWindow { private: true }),
            "QUIT-IF-IDLE" => Some(Self::QuitIfIdle),
            _ => config::parse_startup_url(line.strip_prefix("OPEN ")?).map(Self::Open),
        }
    }
}

/// Removes the lock file on shutdown if it still belongs to this instance.
pub struct Guard {
    lock_path: PathBuf,
    content: String,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if std::fs::read_to_string(&self.lock_path).is_ok_and(|c| c.trim() == self.content) {
            let _ = std::fs::remove_file(&self.lock_path);
        }
    }
}

/// Hand `requests` to the browser already running in `data_dir`. `true` only once
/// it has checked the token and answered; an empty list just asks if it is there.
pub fn forward(data_dir: &Path, requests: &[Request]) -> bool {
    let Some((port, token)) = read_lock(data_dir) else {
        return false;
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    let mut payload = format!("TOKEN {token}\n");
    payload.extend(requests.iter().filter_map(Request::encode));
    payload.push_str("END\n");
    if stream.write_all(payload.as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(stream.take(64)).read_line(&mut reply).is_ok() && reply.trim() == "OK"
}

pub fn is_running(data_dir: &Path) -> bool {
    forward(data_dir, &[])
}

/// End a browser that only waits in the background to be opened again. `true` if none
/// is left running in `data_dir`.
pub fn dismiss(data_dir: &Path) -> bool {
    if !forward(data_dir, &[Request::QuitIfIdle]) {
        return true;
    }
    let until = Instant::now() + LEAVES_WITHIN;
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
        if read_lock(data_dir).is_none() {
            return true;
        }
    }
    false
}

/// Claim `data_dir` for this process and pass on what later launches ask for.
pub fn listen<F>(data_dir: &Path, on_request: F) -> Option<Guard>
where
    F: Fn(Request) + Send + 'static,
{
    let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let token = new_token();
    let content = format!("{port}:{token}");
    let lock_path = data_dir.join(LOCK_FILE);
    std::fs::write(&lock_path, &content).ok()?;

    std::thread::Builder::new()
        .name("instance-ipc".to_string())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                if let Some(requests) = read_requests(&stream, &token) {
                    requests.into_iter().for_each(&on_request);
                    let _ = stream.write_all(b"OK\n");
                }
            }
        })
        .ok()?;
    Some(Guard { lock_path, content })
}

/// `None` unless the sender knows the token.
fn read_requests(stream: &TcpStream, token: &str) -> Option<Vec<Request>> {
    let mut lines = BufReader::new(stream.take(MAX_BYTES)).lines();
    let hello = lines.next()?.ok()?;
    let presented = hello.strip_prefix("TOKEN ")?;
    if !constant_time_eq(presented.as_bytes(), token.as_bytes()) {
        return None;
    }
    Some(
        lines
            .map_while(Result::ok)
            .take_while(|line| line != "END")
            .filter_map(|line| Request::decode(&line))
            .collect(),
    )
}

fn read_lock(data_dir: &Path) -> Option<(u16, String)> {
    let raw = std::fs::read_to_string(data_dir.join(LOCK_FILE)).ok()?;
    let (port, token) = raw.trim().split_once(':')?;
    let port: u16 = port.parse().ok().filter(|p| *p != 0)?;
    let valid = token.len() >= 16 && token.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| (port, token.to_string()))
}

fn new_token() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    // `RandomState` is seeded from the operating system's random source.
    let part = |salt: u32| {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(now);
        h.write_u32(std::process::id() ^ salt);
        h.finish()
    };
    format!("{:016x}{:016x}", part(1), part(2))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn requests_reach_the_running_browser_only_with_the_token() {
        let dir = std::env::temp_dir().join(format!("brave_rust_instance_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_running(&dir), "nothing has claimed the folder yet");

        let (tx, rx) = mpsc::channel();
        let guard = listen(&dir, move |r| drop(tx.send(r))).expect("listener should start");
        assert!(is_running(&dir));
        let sent = [
            Request::Open("https://example.com/docs".to_string()),
            Request::NewWindow { private: true },
        ];
        assert!(forward(&dir, &sent));
        for want in &sent {
            assert_eq!(rx.recv_timeout(Duration::from_secs(1)).as_ref(), Ok(want));
        }

        let (port, _) = read_lock(&dir).unwrap();
        let mut intruder = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _ = intruder.set_read_timeout(Some(Duration::from_millis(300)));
        let _ = intruder.write_all(b"TOKEN 0000000000000000\nOPEN https://evil.example/\nEND\n");
        let mut reply = String::new();
        let _ = BufReader::new(intruder).read_line(&mut reply);
        assert_ne!(reply.trim(), "OK");
        assert!(rx.try_recv().is_err(), "a wrong token must not open anything");

        drop(guard);
        assert!(!is_running(&dir), "the lock goes with the guard");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
