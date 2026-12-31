//! Downloads in several parts at once. Many servers limit how fast each connection may
//! be, so a large file arrives sooner over a few of them. The engine is only relieved of
//! a download after the server has proven that it hands out parts of that very file.
//!
//! Parts go straight to their place in a sparse file next to the destination, and what
//! is there already is written down, so that a download can go on after a restart.

use crate::downloads::free_path;
use crate::net;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use ureq::{http::Response, Body, BodyReader};

/// Below this a second connection is not worth its set-up.
pub const MIN_SIZE: u64 = 4 * 1024 * 1024;
pub const MAX_CONNECTIONS: u64 = 8;
const SIZE_PER_CONNECTION: u64 = 2 * 1024 * 1024;
/// A part that is left half as big as this is not divided any further.
const MIN_SPLIT: u64 = 2 * 1024 * 1024;
const BUFFER: usize = 128 * 1024;
const MAX_REDIRECTS: usize = 8;
/// About a dozen seconds. After that the download manager tries again more rarely.
const MAX_TRIES: u32 = 6;
const LONGEST_PAUSE: Duration = Duration::from_secs(8);
const TICK: Duration = Duration::from_millis(50);
const REPORT_EVERY: Duration = Duration::from_millis(250);
const SAVE_EVERY: Duration = Duration::from_secs(10);

/// Bytes per second for all downloads together, 0 for no limit.
static SPEED_LIMIT: AtomicU64 = AtomicU64::new(0);
/// When the next piece may arrive.
static NEXT_TURN: Mutex<Option<Instant>> = Mutex::new(None);

pub fn set_speed_limit(bytes_per_second: u64) {
    SPEED_LIMIT.store(bytes_per_second, Ordering::Relaxed);
    *lock(&NEXT_TURN) = None;
}

/// How long to wait after `length` bytes, so that all downloads together keep the limit.
fn wait_after(length: u64) -> Duration {
    let limit = SPEED_LIMIT.load(Ordering::Relaxed);
    if limit == 0 {
        return Duration::ZERO;
    }
    let now = Instant::now();
    let mut next = lock(&NEXT_TURN);
    let turn = next.unwrap_or(now).max(now) + Duration::from_secs_f64(length as f64 / limit as f64);
    *next = Some(turn);
    turn - now
}

/// It may well go on once the computer is online again.
pub const LOST: &str = "The connection was lost";
pub const BUSY: &str = "The website is busy";
/// There is no going on with a download after this.
pub const CHANGED: &str = "The file has changed on the website";

/// What the engine would tell the server.
#[derive(Debug, Clone, Default)]
pub struct Source {
    pub url: String,
    pub user_agent: String,
    pub cookies: String,
    pub referrer: String,
}

/// How far a download has come: enough to go on with it later.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    size: u64,
    /// The server's mark for this version of the file.
    tag: String,
    /// Where the finished file goes.
    path: PathBuf,
    /// Where its parts are collected.
    partial: PathBuf,
    /// Beginning and end of what is missing.
    missing: Vec<(u64, u64)>,
}

impl Plan {
    pub fn load(file: &Path) -> Option<Self> {
        let plan: Self = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        plan.is_usable().then_some(plan)
    }

    /// Whether what has arrived is still there.
    pub fn is_usable(&self) -> bool {
        std::fs::metadata(&self.partial).is_ok_and(|file| file.len() == self.size)
    }

    pub fn received(&self) -> u64 {
        self.size - self.missing.iter().map(|(from, end)| end - from).sum::<u64>()
    }

    /// Give up on it for good.
    pub fn discard(&self) {
        let _ = std::fs::remove_file(&self.partial);
    }

    fn save(&self, file: &Path) -> io::Result<()> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = file.with_extension("new");
        std::fs::write(&new, serde_json::to_vec(self)?)?;
        std::fs::rename(new, file)
    }
}

/// The first connection of a download, already open.
pub struct Opened {
    agent: ureq::Agent,
    url: String,
    tag: String,
    from: u64,
    body: BodyReader<'static>,
}

#[derive(Debug)]
pub enum Report {
    Progress { received: u64, connections: usize },
    Done(PathBuf),
    Stopped(Plan),
    Failed(String, Plan),
}

#[derive(Debug, PartialEq)]
enum Problem {
    Refused(u16),
    Lost,
    /// Not the same file any more.
    Changed,
}

impl Problem {
    fn text(&self) -> &'static str {
        match self {
            Self::Refused(401 | 403) => "The website does not allow this download",
            Self::Refused(404 | 410) => "The file is no longer on the website",
            Self::Refused(408 | 429 | 500..=599) => BUSY,
            Self::Refused(_) => "The website stopped the download",
            Self::Lost => LOST,
            Self::Changed => CHANGED,
        }
    }
}

fn agent(user_agent: &str) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .tls_config(net::tls())
            .user_agent(user_agent)
            // Compressed parts could not be put together.
            .accept_encoding("identity")
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .max_idle_connections_per_host(MAX_CONNECTIONS as usize)
            .input_buffer_size(BUFFER)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(20)))
            .timeout_per_read(Some(Duration::from_secs(20)))
            .build(),
    )
}

fn ask(
    agent: &ureq::Agent,
    source: &Source,
    url: &str,
    range: (u64, u64),
    tag: &str,
) -> Result<Response<Body>, Problem> {
    let (from, end) = range;
    let mut request = agent.get(url).header("Range", format!("bytes={from}-{}", end - 1));
    if !tag.is_empty() {
        request = request.header("If-Range", tag);
    }
    if !source.referrer.is_empty() {
        request = request.header("Referer", &source.referrer);
    }
    // Cookies belong to the site they were read for, not to where it sends us.
    if !source.cookies.is_empty() && host(url) == host(&source.url) {
        request = request.header("Cookie", &source.cookies);
    }
    request.call().map_err(|_| Problem::Lost)
}

fn host(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    Some(format!("{}://{}", url.scheme(), url.host_str()?))
}

fn header<'a>(response: &'a Response<Body>, name: &str) -> &'a str {
    response.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default()
}

/// The mark that tells versions of a file apart, if the server gives a dependable one.
fn tag_of(response: &Response<Body>) -> Option<String> {
    let tag = header(response, "etag");
    let date = header(response, "last-modified");
    let found = if tag.starts_with('"') { tag } else { date };
    (!found.is_empty()).then(|| found.to_string())
}

/// Whether an answer is the part `from..` of a file of `size` bytes.
fn is_part(response: &Response<Body>, from: u64, size: u64) -> bool {
    let range = header(response, "content-range").strip_prefix("bytes ").unwrap_or_default();
    response.status() == 206
        && header(response, "content-encoding").is_empty()
        && range.split_once('-').is_some_and(|(start, _)| start.trim().parse() == Ok(from))
        && range.rsplit_once('/').is_some_and(|(_, total)| total.trim().parse() == Ok(size))
}

/// Open the first connection, following redirects. An error means that the engine
/// should do this one.
pub fn open(source: &Source, size: u64, plan: Option<&Plan>) -> Result<Opened, String> {
    let range = plan.and_then(|p| p.missing.first().copied()).unwrap_or((0, size));
    let agent = agent(&source.user_agent);
    let mut url = source.url.clone();
    for _ in 0..MAX_REDIRECTS {
        let response = ask(&agent, source, &url, range, "").map_err(|p| p.text().to_string())?;
        if response.status().is_redirection() {
            let next = url::Url::parse(&url)
                .and_then(|base| base.join(header(&response, "location")))
                .map_err(|_| Problem::Changed.text().to_string())?;
            if url.starts_with("https:") && next.scheme() != "https" {
                return Err("The website leads to an unencrypted connection".to_string());
            }
            url = next.to_string();
            continue;
        }
        if response.status().is_client_error() || response.status().is_server_error() {
            return Err(Problem::Refused(response.status().as_u16()).text().to_string());
        }
        let tag = tag_of(&response).filter(|_| is_part(&response, range.0, size));
        let Some(tag) = tag.filter(|tag| plan.is_none_or(|p| p.tag == *tag)) else {
            return Err(Problem::Changed.text().to_string());
        };
        // Links that only work once, and servers that serve one connection at a time.
        if plan.is_none() {
            let last = (size - 1, size);
            let mut second = ask(&agent, source, &url, last, &tag).map_err(|p| p.text().to_string())?;
            if !is_part(&second, last.0, size) || second.body_mut().read_to_vec().is_err() {
                return Err("The website only sends the file once".to_string());
            }
        }
        let body = response.into_body().into_reader();
        return Ok(Opened { agent, url, tag, from: range.0, body });
    }
    Err("The website sent us round in circles".to_string())
}

struct Part {
    next: AtomicU64,
    end: AtomicU64,
    is_taken: AtomicBool,
}

impl Part {
    fn new((from, end): (u64, u64)) -> Arc<Self> {
        Arc::new(Self {
            next: from.into(),
            end: end.into(),
            is_taken: false.into(),
        })
    }

    fn left(&self) -> (u64, u64) {
        let end = self.end.load(Ordering::SeqCst);
        (self.next.load(Ordering::SeqCst).min(end), end)
    }

    fn size(&self) -> u64 {
        let (from, end) = self.left();
        end - from
    }
}

struct Shared {
    agent: ureq::Agent,
    source: Source,
    url: String,
    tag: String,
    size: u64,
    file: File,
    parts: Mutex<Vec<Arc<Part>>>,
    connections: AtomicUsize,
    is_stopped: AtomicBool,
    is_discarded: AtomicBool,
    is_over: AtomicBool,
    problem: Mutex<Option<String>>,
}

/// A running download. Dropping it does not stop it.
pub struct Transfer(Arc<Shared>);

impl Transfer {
    /// Stop loading. What has arrived stays.
    pub fn stop(&self) {
        self.0.is_stopped.store(true, Ordering::SeqCst);
    }

    /// Whether everything is written down and nothing more happens.
    pub fn is_over(&self) -> bool {
        self.0.is_over.load(Ordering::SeqCst)
    }

    /// Stop loading and delete what has arrived. Nothing more is reported.
    pub fn discard(&self) {
        self.0.is_discarded.store(true, Ordering::SeqCst);
        self.stop();
    }
}

/// The parts to begin with.
fn divide(size: u64, connections: u64) -> Vec<(u64, u64)> {
    let count = (size / SIZE_PER_CONNECTION).clamp(1, connections);
    let step = size.div_ceil(count);
    (0..count).map(|i| (i * step, ((i + 1) * step).min(size))).filter(|(a, b)| a < b).collect()
}

/// Go on with `opened`, saving to `path`, or continue `plan`. `notes` is where the
/// progress is written down; without it the download ends with the browser.
#[allow(clippy::too_many_arguments)]
pub fn start(
    opened: Opened,
    source: Source,
    size: u64,
    path: &Path,
    plan: Option<Plan>,
    notes: Option<PathBuf>,
    connections: u64,
    report: impl Fn(Report) + Send + 'static,
) -> Result<Transfer, &'static str> {
    let is_new = plan.is_none();
    let plan = plan.unwrap_or_else(|| Plan {
        size,
        tag: opened.tag.clone(),
        path: path.to_path_buf(),
        partial: partial_path(path),
        missing: divide(size, connections),
    });
    let file = OpenOptions::new().create_new(is_new).write(true).open(&plan.partial);
    let file = file.map_err(|e| if is_new { write_problem(&e) } else { "What was there of the file is gone" })?;
    if is_new {
        if let Err(e) = set_sparse(&file, true).and_then(|()| file.set_len(size)) {
            drop(file);
            plan.discard();
            return Err(write_problem(&e));
        }
    }
    let parts: Vec<_> = plan.missing.iter().map(|range| Part::new(*range)).collect();
    let shared = Arc::new(Shared {
        agent: opened.agent,
        source,
        url: opened.url,
        tag: opened.tag,
        size,
        file,
        connections: AtomicUsize::new(0),
        is_stopped: false.into(),
        is_discarded: false.into(),
        is_over: false.into(),
        problem: Mutex::default(),
        parts: Mutex::new(parts),
    });
    let transfer = Transfer(Arc::clone(&shared));
    std::thread::spawn(move || {
        let ending = shared.run(opened.from, opened.body, connections, plan, notes, &report);
        shared.is_over.store(true, Ordering::SeqCst);
        if let Some(ending) = ending {
            report(ending);
        }
    });
    Ok(transfer)
}

fn partial_path(path: &Path) -> PathBuf {
    let named = |n: u32| {
        let mut name = path.as_os_str().to_os_string();
        name.push(if n == 0 { ".part".to_string() } else { format!(".{n}.part") });
        PathBuf::from(name)
    };
    (0..1000).map(named).find(|p| !p.exists()).unwrap_or_else(|| named(0))
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn run(
        self: &Arc<Self>,
        from: u64,
        body: BodyReader<'static>,
        connections: u64,
        mut plan: Plan,
        notes: Option<PathBuf>,
        report: &impl Fn(Report),
    ) -> Option<Report> {
        let first = lock(&self.parts).iter().find(|p| p.left().0 == from).cloned();
        let mut first = first.inspect(|p| p.is_taken.store(true, Ordering::SeqCst)).map(|p| (p, body));
        let count = (self.missing() / SIZE_PER_CONNECTION).clamp(1, connections);
        self.connections.store(count as usize, Ordering::SeqCst);
        for _ in 0..count {
            let (shared, first) = (Arc::clone(self), first.take());
            std::thread::spawn(move || shared.work(first));
        }

        let (mut told, mut saved) = (Instant::now(), Instant::now());
        self.note(&mut plan, notes.as_deref());
        while self.missing() > 0 && !self.is_stopped() {
            std::thread::sleep(TICK);
            // The last ones may have let go of a part at the same moment.
            if self.connections.load(Ordering::SeqCst) == 0 && !self.is_stopped() {
                self.connections.store(1, Ordering::SeqCst);
                let shared = Arc::clone(self);
                std::thread::spawn(move || shared.work(None));
            }
            if told.elapsed() >= REPORT_EVERY {
                told = Instant::now();
                report(Report::Progress {
                    received: self.size - self.missing(),
                    connections: self.connections.load(Ordering::SeqCst),
                });
            }
            if saved.elapsed() >= SAVE_EVERY {
                saved = Instant::now();
                self.note(&mut plan, notes.as_deref());
            }
        }
        if self.is_discarded.load(Ordering::SeqCst) {
            plan.discard();
            if let Some(notes) = notes {
                let _ = std::fs::remove_file(notes);
            }
            return None;
        }
        if self.missing() == 0 {
            let done = self.finish(&plan);
            if let Some(notes) = notes {
                let _ = std::fs::remove_file(notes);
            }
            return Some(done.map_or_else(|why| Report::Failed(why, plan), Report::Done));
        }
        self.note(&mut plan, notes.as_deref());
        let problem = lock(&self.problem).take();
        Some(match problem {
            Some(why) => Report::Failed(why, plan),
            None => Report::Stopped(plan),
        })
    }

    /// Write down what has arrived, but only what Windows has really put on the disk.
    fn note(&self, plan: &mut Plan, notes: Option<&Path>) {
        let parts = lock(&self.parts).clone();
        plan.missing = parts.iter().map(|p| p.left()).filter(|(from, end)| from < end).collect();
        plan.missing.sort_unstable();
        if let Some(notes) = notes {
            if let Err(e) = self.file.sync_data().and_then(|()| plan.save(notes)) {
                crate::log_error!("the progress of a download could not be saved: {e}");
            }
        }
    }

    /// Give the file its name and let Windows look at it.
    fn finish(&self, plan: &Plan) -> Result<PathBuf, String> {
        let _ = set_sparse(&self.file, false);
        let unsaved = |e: io::Error| write_problem(&e).to_string();
        let folder = plan.path.parent().unwrap_or(Path::new("."));
        let name = crate::downloads::file_name(&plan.path);
        let path = free_path(folder, &name, &Default::default());
        // Virus scanners like to hold on to files that were just written.
        let mut result = std::fs::rename(&plan.partial, &path);
        for _ in 0..20 {
            if result.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            result = std::fs::rename(&plan.partial, &path);
        }
        result.map_err(unsaved)?;
        crate::webview::mark_as_downloaded(&path, &self.source.url, &self.source.referrer)?;
        Ok(path)
    }

    fn is_stopped(&self) -> bool {
        self.is_stopped.load(Ordering::SeqCst)
    }

    fn missing(&self) -> u64 {
        lock(&self.parts).iter().map(|p| p.size()).sum()
    }

    fn fail(&self, why: &str) {
        lock(&self.problem).get_or_insert_with(|| why.to_string());
        self.is_stopped.store(true, Ordering::SeqCst);
    }

    /// One connection: load parts until none are left.
    fn work(&self, mut first: Option<(Arc<Part>, BodyReader<'static>)>) {
        loop {
            let (part, body) = match first.take() {
                Some((part, body)) => (part, Some(body)),
                None => match self.next_part() {
                    Some(part) => (part, None),
                    None => break,
                },
            };
            let goes_on = self.load(&part, body);
            part.is_taken.store(false, Ordering::SeqCst);
            if !goes_on {
                return;
            }
        }
        self.connections.fetch_sub(1, Ordering::SeqCst);
    }

    /// A part nobody works on, or half of the largest one.
    fn next_part(&self) -> Option<Arc<Part>> {
        let mut parts = lock(&self.parts);
        if self.is_stopped() {
            return None;
        }
        let is_free = |p: &&Arc<Part>| !p.is_taken.load(Ordering::SeqCst) && p.size() > 0;
        if let Some(part) = parts.iter().find(is_free) {
            part.is_taken.store(true, Ordering::SeqCst);
            return Some(Arc::clone(part));
        }
        let largest = parts.iter().max_by_key(|p| p.size()).filter(|p| p.size() >= MIN_SPLIT)?;
        let (from, end) = largest.left();
        let middle = from + (end - from) / 2;
        largest.end.store(middle, Ordering::SeqCst);
        let part = Part::new((middle, end));
        part.is_taken.store(true, Ordering::SeqCst);
        parts.push(Arc::clone(&part));
        Some(part)
    }

    /// `false` when this connection is over, with or without its part.
    fn load(&self, part: &Part, mut body: Option<BodyReader<'static>>) -> bool {
        let mut tries = 0;
        loop {
            let before = part.left();
            if self.is_stopped() {
                return false;
            }
            if before.0 >= before.1 {
                return true;
            }
            let problem = match body.take().map_or_else(|| self.reopen(before), Ok) {
                Ok(body) => match self.copy(part, body) {
                    Ok(()) => Problem::Lost,
                    Err(e) => {
                        self.fail(write_problem(&e));
                        return false;
                    }
                },
                Err(problem) => problem,
            };
            if part.left().0 > before.0 {
                tries = 0;
                continue;
            }
            tries += 1;
            if problem == Problem::Changed || tries >= MAX_TRIES {
                self.fail(problem.text());
                return false;
            }
            // Some servers only allow a few connections; the others go on.
            if matches!(problem, Problem::Refused(_)) && self.leave() {
                return false;
            }
            self.pause(tries);
        }
    }

    /// End this connection unless it is the last one.
    fn leave(&self) -> bool {
        let mut now = self.connections.load(Ordering::SeqCst);
        while now > 1 {
            match self.connections.compare_exchange(now, now - 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return true,
                Err(other) => now = other,
            }
        }
        false
    }

    fn pause(&self, tries: u32) {
        let until = Instant::now() + LONGEST_PAUSE.min(Duration::from_millis(200 << tries.min(6)));
        while Instant::now() < until && !self.is_stopped() {
            std::thread::sleep(TICK);
        }
    }

    fn reopen(&self, range: (u64, u64)) -> Result<BodyReader<'static>, Problem> {
        let response = ask(&self.agent, &self.source, &self.url, range, &self.tag)?;
        match response.status().as_u16() {
            206 if is_part(&response, range.0, self.size) => Ok(response.into_body().into_reader()),
            200 | 206 | 416 => Err(Problem::Changed),
            other => Err(Problem::Refused(other)),
        }
    }

    /// Put what arrives where it belongs. Only trouble with the disk is an error.
    fn copy(&self, part: &Part, mut body: BodyReader<'static>) -> io::Result<()> {
        let mut buffer = vec![0; BUFFER];
        loop {
            let mut filled = 0;
            let started = Instant::now();
            // Few large writes are cheaper, but the numbers on screen have to move.
            while filled < BUFFER && (filled == 0 || started.elapsed() < TICK) {
                match body.read(&mut buffer[filled..]) {
                    Ok(read) if read > 0 => filled += read,
                    _ => break,
                }
            }
            let (at, end) = part.left();
            let length = (filled as u64).min(end - at) as usize;
            if length == 0 || self.is_stopped() {
                return Ok(());
            }
            let mut written = 0;
            while written < length {
                written += self.file.seek_write(&buffer[written..length], at + written as u64)?;
            }
            part.next.store(at + length as u64, Ordering::SeqCst);
            let until = Instant::now() + wait_after(length as u64);
            // In short steps, so that Pause and a new limit count at once.
            while Instant::now() < until && !self.is_stopped() && SPEED_LIMIT.load(Ordering::Relaxed) > 0 {
                std::thread::sleep((until - Instant::now()).min(TICK));
            }
        }
    }
}

fn write_problem(e: &io::Error) -> &'static str {
    match e.raw_os_error() {
        Some(39 | 112) => "The disk is full",
        Some(5 | 19) => "Windows does not allow saving to that folder",
        _ => "The file could not be saved",
    }
}

/// Without this, writing the last part first would fill everything before it with zeros.
fn set_sparse(file: &File, on: bool) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Ioctl::FSCTL_SET_SPARSE;
    use windows::Win32::System::IO::DeviceIoControl;
    let input = [u8::from(on)];
    let mut returned = 0;
    unsafe {
        DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            FSCTL_SET_SPARSE,
            Some(input.as_ptr().cast()),
            1,
            None,
            0,
            Some(&mut returned),
            None,
        )
    }
    .map_err(io::Error::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;

    fn byte(at: u64) -> u8 {
        (at.wrapping_mul(2_654_435_761) >> 13) as u8
    }

    /// Serves `/file` in parts, at most `limit` at a time, breaking off early now and then.
    struct Server {
        port: u16,
        tag: Arc<Mutex<String>>,
        asked: Arc<AtomicUsize>,
        /// Milliseconds between two pieces of 64 KB.
        pause: Arc<AtomicUsize>,
    }

    fn serve(size: u64, limit: usize) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let tag = Arc::new(Mutex::new("\"one\"".to_string()));
        let (asked, open) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let pause = Arc::new(AtomicUsize::new(1));
        let (tag2, asked2, pause2) = (Arc::clone(&tag), Arc::clone(&asked), Arc::clone(&pause));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (tag, asked, open) = (Arc::clone(&tag2), Arc::clone(&asked2), Arc::clone(&open));
                let pause = Arc::clone(&pause2);
                std::thread::spawn(move || {
                    let busy = open.fetch_add(1, Ordering::SeqCst) >= limit;
                    let turn = asked.fetch_add(1, Ordering::SeqCst);
                    let tag = tag.lock().unwrap().clone();
                    let _ = answer(stream, size, busy, &tag, turn, &pause);
                    open.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Server { port, tag, asked, pause }
    }

    fn answer(mut stream: TcpStream, size: u64, busy: bool, tag: &str, turn: usize, pause: &AtomicUsize) -> io::Result<()> {
        let mut lines = BufReader::new(stream.try_clone()?).lines();
        let first = lines.next().unwrap_or(Ok(String::new()))?;
        let head: Vec<String> = lines.map_while(Result::ok).take_while(|l| !l.is_empty()).collect();
        let value = |name: &str| {
            let line = head.iter().find(|l| l.to_lowercase().starts_with(name));
            line.map_or("", |l| l.split_once(": ").unwrap().1)
        };
        if first.contains("/start") {
            return write!(stream, "HTTP/1.1 302 Found\r\nLocation: /file\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        if busy {
            return write!(stream, "HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        let (from, last) = value("range").strip_prefix("bytes=").unwrap().split_once('-').unwrap();
        let (from, last): (u64, u64) = (from.parse().unwrap(), last.parse().unwrap());
        let same = value("if-range").is_empty() || value("if-range") == tag;
        let status = if same { "206 Partial Content" } else { "200 OK" };
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{last}/{size}\r\nETag: {tag}\r\nConnection: close\r\n\r\n",
            last + 1 - from
        )?;
        // Every third answer is cut short.
        let end = if turn % 3 == 2 && last > from { from + (last - from) / 2 } else { last + 1 };
        let content: Vec<u8> = (from..end).map(byte).collect();
        for chunk in content.chunks(64 * 1024) {
            stream.write_all(chunk)?;
            std::thread::sleep(Duration::from_millis(pause.load(Ordering::SeqCst) as u64));
        }
        Ok(())
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("brave_rust_fetch_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn source(server: &Server, path: &str) -> Source {
        Source {
            url: format!("http://127.0.0.1:{}{path}", server.port),
            user_agent: "test".to_string(),
            ..Source::default()
        }
    }

    fn check(path: &Path, size: u64) {
        let content = std::fs::read(path).unwrap();
        assert_eq!(content.len() as u64, size);
        assert!(content.iter().enumerate().all(|(i, b)| *b == byte(i as u64)));
    }

    fn ending(reports: &mpsc::Receiver<Report>) -> Report {
        loop {
            match reports.recv_timeout(Duration::from_secs(20)).expect("an ending") {
                Report::Progress { .. } => {}
                other => return other,
            }
        }
    }

    #[test]
    fn a_file_is_put_together_from_its_parts() {
        const SIZE: u64 = 9 * 1024 * 1024 + 123;
        let (server, dir) = (serve(SIZE, 2), folder("parts"));
        let from = source(&server, "/start");
        let opened = open(&from, SIZE, None).unwrap();
        assert!(opened.url.ends_with("/file"));
        let (tell, reports) = mpsc::channel();
        let path = dir.join("a.bin");
        start(opened, from, SIZE, &path, None, None, 8, move |r| drop(tell.send(r))).unwrap();
        match ending(&reports) {
            Report::Done(done) => assert_eq!(done, path),
            other => panic!("{other:?}"),
        }
        check(&path, SIZE);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing else is left");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_stopped_download_goes_on_where_it_was() {
        const SIZE: u64 = 24 * 1024 * 1024;
        let (server, dir) = (serve(SIZE, 32), folder("stop"));
        server.pause.store(100, Ordering::SeqCst);
        let (from, notes, path) = (source(&server, "/file"), dir.join("n/1.json"), dir.join("a.bin"));
        let run = |plan: Option<Plan>| {
            let (tell, reports) = mpsc::channel();
            let opened = open(&from, SIZE, plan.as_ref()).unwrap();
            let report = move |r| drop(tell.send(r));
            (start(opened, from.clone(), SIZE, &path, plan, Some(notes.clone()), 8, report).unwrap(), reports)
        };
        let (transfer, reports) = run(None);
        while !matches!(reports.recv().unwrap(), Report::Progress { received, .. } if received > 0) {}
        transfer.stop();
        assert!(matches!(ending(&reports), Report::Stopped(_)));
        server.pause.store(1, Ordering::SeqCst);
        let plan = Plan::load(&notes).unwrap();
        assert!(plan.received() > 0 && plan.received() < SIZE);
        assert!(!path.exists());

        // Another file under the same address is not mixed in.
        *server.tag.lock().unwrap() = "\"two\"".to_string();
        assert!(open(&from, SIZE, Some(&plan)).is_err());
        *server.tag.lock().unwrap() = "\"one\"".to_string();
        let before = server.asked.load(Ordering::SeqCst);
        let plan_is_left = plan.clone();
        let (_, reports) = run(Some(plan));
        assert!(matches!(ending(&reports), Report::Done(_)));
        assert!(server.asked.load(Ordering::SeqCst) > before);
        check(&path, SIZE);
        assert!(!notes.exists());
        assert!(!plan_is_left.is_usable(), "its part has become the file");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn finished_files_carry_the_mark_of_the_web() {
        let dir = folder("mark");
        let path = dir.join("a.txt");
        std::fs::write(&path, "text").unwrap();
        let (url, page) = ("https://example.com/a.txt", "https://example.com/");
        crate::webview::mark_as_downloaded(&path, url, page).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "text");
        // The owner of a PC can tell Windows not to mark anything.
        let keys = ["HKCU", "HKLM"].map(|root| {
            let key = r"Software\Microsoft\Windows\CurrentVersion\Policies\Attachments";
            let args = ["query", &format!(r"{root}\{key}"), "/v", "SaveZoneInformation"];
            std::process::Command::new("reg").args(args).output().unwrap().stdout
        });
        if !keys.iter().any(|out| String::from_utf8_lossy(out).contains("0x1")) {
            let mark = format!("{}:Zone.Identifier", path.display());
            let mark = std::fs::read_to_string(mark).unwrap();
            assert!(mark.contains("ZoneId=3") && mark.contains(url), "{mark}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn servers_without_parts_are_left_to_the_engine() {
        let server = serve(5000, 8);
        assert!(open(&source(&server, "/file"), 5001, None).is_err(), "another size");
        // Large enough that the first answer is still under way at the second request.
        let (single, large) = (serve(MIN_SIZE * 2, 1), MIN_SIZE * 2);
        assert!(open(&source(&single, "/file"), large, None).is_err(), "one at a time");
        *server.tag.lock().unwrap() = "W/\"weak\"".to_string();
        assert!(open(&source(&server, "/file"), 5000, None).is_err(), "no dependable mark");
        assert_eq!(divide(MIN_SIZE, 8).len(), 2);
        assert_eq!(divide(1 << 30, 8).len(), 8);
        assert_eq!(divide(1 << 30, 8).last().unwrap().1, 1 << 30);
    }
}
