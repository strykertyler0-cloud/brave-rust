//! The download manager: where files go, how many run at once, and their history.

use super::pages::PageView;
use super::strip::TabState;
use super::*;
use crate::downloads::{category, category_folder, file_name, free_path, new_name, original_name, Speed};
use crate::fetch::{self, Plan, Report, Source, Transfer};
use crate::types::{DownloadAction, DownloadItem, DownloadState};
use crate::webview::{DownloadControl, DownloadOffer, DownloadProgress, EngineState};

const MAX_KEPT: usize = 500;
/// How long after a page load its download may still be announced.
const OFFER_WAIT: Duration = Duration::from_millis(1500);
/// Addresses taken at once: each needs a page of its own for a moment.
const MAX_ADDRESSES: usize = 20;
/// How long to wait before a download whose connection was lost is tried again.
const RECONNECT_AFTER: [u64; 8] = [5, 15, 30, 60, 120, 300, 600, 900];

struct Entry {
    item: DownloadItem,
    window_id: WindowId,
    /// Kept in memory only, and shown only in private windows.
    is_private: bool,
    speed: Speed,
    /// The page it was started from.
    referrer: String,
    transfer: Loader,
    /// How often it was tried again without getting anywhere, while it waits for a
    /// connection.
    waits_for_line: Option<usize>,
}

/// Who loads the bytes.
#[derive(Default)]
enum Loader {
    #[default]
    Engine,
    /// We asked the server for parts of the file; the engine still waits.
    Asking,
    Parts(Transfer),
    /// Can go on from what is there.
    Stopped(Box<Plan>),
}

/// A page without a tab: one that a download was started from again, or whose tab was
/// closed while its download still ran.
struct Fetcher {
    view: PageView,
    window_id: WindowId,
    /// What it is for, until the site offers a file.
    wants: Option<Wanted>,
}

enum Wanted {
    /// The file of a failed download, to replace that one.
    Again(u64),
    /// A file at an address the user typed.
    New,
}

#[derive(Default)]
pub struct Downloads {
    list: Vec<Entry>,
    fetchers: HashMap<TabId, Fetcher>,
    /// Which tab a download belongs to.
    sources: HashMap<u64, TabId>,
    /// Everything was paused, so nothing that waits may take its place.
    is_held: bool,
}

impl Downloads {
    /// `folder` has the notes of the ones that can go on.
    pub fn new(saved: Vec<DownloadItem>, folder: &Path) -> Self {
        webview::set_last_download_id(saved.iter().map(|d| d.id).max().unwrap_or(0));
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = file.path();
            let is_known = |d: &DownloadItem| d.state == DownloadState::Failed && notes_of(folder, d.id) == path;
            if !saved.iter().any(is_known) {
                forget_notes(&path);
            }
        }
        let entry = |mut item: DownloadItem| {
            let is_unfinished = item.state == DownloadState::Failed;
            let plan = is_unfinished.then(|| Plan::load(&notes_of(folder, item.id))).flatten();
            let transfer = plan.map_or(Loader::Engine, |plan| {
                item.state = DownloadState::Paused;
                item.note = None;
                item.received_bytes = plan.received();
                Loader::Stopped(Box::new(plan))
            });
            Entry { transfer, ..Entry::new(item, WindowId(0), false) }
        };
        Self {
            list: saved.into_iter().map(entry).collect(),
            ..Self::default()
        }
    }

    pub fn is_fetcher(&self, tab_id: TabId) -> bool {
        self.fetchers.contains_key(&tab_id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Entry> {
        self.list.iter_mut().find(|e| e.item.id == id)
    }

    fn running(&self) -> usize {
        let is_running = |e: &&Entry| e.item.state == DownloadState::InProgress;
        self.list.iter().filter(is_running).count()
    }

    pub fn any_running(&self) -> bool {
        self.running() > 0
    }

    fn is_open(&self, id: u64) -> bool {
        self.list
            .iter()
            .any(|e| e.item.id == id && is_open(e.item.state))
    }
}

impl Entry {
    fn new(item: DownloadItem, window_id: WindowId, is_private: bool) -> Self {
        Self {
            item,
            window_id,
            is_private,
            speed: Speed::default(),
            referrer: String::new(),
            transfer: Loader::Engine,
            waits_for_line: None,
        }
    }
}

fn notes_of(folder: &Path, id: u64) -> PathBuf {
    folder.join(format!("{id}.json"))
}

/// Give up on what an unfinished download has left.
fn forget_notes(notes: &Path) {
    if let Some(plan) = Plan::load(notes) {
        plan.discard();
    }
    let _ = std::fs::remove_file(notes);
}

/// Whether waiting may help.
fn may_pass(why: &str) -> bool {
    matches!(why, fetch::LOST | fetch::BUSY)
}

/// Not over yet.
fn is_open(state: DownloadState) -> bool {
    !matches!(
        state,
        DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
    )
}

/// What the page that starts a download would say about itself.
fn referrer_for(page: &str, url: &str) -> String {
    let (Ok(page), Ok(url)) = (url::Url::parse(page), url::Url::parse(url)) else {
        return String::new();
    };
    if !matches!(page.scheme(), "http" | "https") || (page.scheme() == "https" && url.scheme() == "http") {
        return String::new();
    }
    if page.origin() == url.origin() {
        let mut page = page;
        page.set_fragment(None);
        let _ = page.set_username("");
        let _ = page.set_password(None);
        return page.to_string();
    }
    format!("{}/", page.origin().ascii_serialization())
}

impl BrowserApp {
    // ---- Starting ------------------------------------------------------------------

    /// A page wants to save a file. The engine waits until it is told where, or not to.
    pub(super) fn download_offered(&mut self, window_id: WindowId, offer: DownloadOffer) {
        let offered = PathBuf::from(&offer.path);
        let offered = offered.with_file_name(original_name(&offered));
        let note = self.concern(window_id, &offer.url, &offered);
        let item = DownloadItem {
            id: offer.id,
            filename: file_name(&offered),
            category: category(&offered).to_string(),
            url: offer.url,
            save_path: offered.to_string_lossy().into_owned(),
            received_bytes: 0,
            total_bytes: offer.total,
            state: if note.is_some() {
                DownloadState::Asking
            } else {
                DownloadState::Queued
            },
            note,
            added_at: unix_now(),
            exists: false,
            bytes_per_second: 0,
            seconds_left: None,
            connections: 0,
            open_when_done: false,
        };
        let is_private = self.is_private(window_id);
        let entry = Entry { referrer: offer.page, ..Entry::new(item, window_id, is_private) };
        self.downloads.list.insert(0, entry);
        self.downloads.is_held = false;
        self.downloads.list.truncate(MAX_KEPT);
        self.save_download(offer.id);
        self.start_queued_downloads();
        self.push_downloads();
    }

    /// Something to think about before this download starts.
    fn concern(&self, window_id: WindowId, url: &str, path: &Path) -> Option<String> {
        if !self.settings.downloads.check_downloads {
            return None;
        }
        if crate::shields::maybe_upgrade_https(url, true).is_some() {
            return Some(
                "This file comes over an unencrypted connection, so it could be changed on the way"
                    .to_string(),
            );
        }
        let is_private = self.is_private(window_id);
        let again = self.downloads.list.iter().any(|e| {
            e.item.url == url
                && e.is_private == is_private
                && e.item.state == DownloadState::Completed
                && Path::new(&e.item.save_path).is_file()
        });
        again.then(|| format!("You already have {}", file_name(path)))
    }

    /// Start waiting downloads as long as there is room.
    pub(super) fn start_queued_downloads(&mut self) {
        let is_paused = |e: &Entry| e.item.state == DownloadState::Paused;
        self.downloads.is_held &= self.downloads.list.iter().any(is_paused);
        if self.downloads.is_held {
            return;
        }
        let room = usize::from(self.settings.downloads.max_parallel_downloads);
        while self.downloads.running() < room {
            // The list has the newest first; the oldest is next.
            let waiting = |e: &&Entry| e.item.state == DownloadState::Queued;
            let Some(id) = self.downloads.list.iter().rev().find(waiting).map(|e| e.item.id) else {
                return;
            };
            self.start_download(id);
        }
    }

    fn start_download(&mut self, id: u64) {
        let Some(path) = self.place_download(id) else {
            webview::refuse_download(id);
            self.finish_download(id, DownloadState::Cancelled, None);
            return;
        };
        if let Some(entry) = self.downloads.get_mut(id) {
            entry.item.filename = file_name(&path);
            entry.item.category = category(&path).to_string();
            entry.item.save_path = path.display().to_string();
            entry.item.state = DownloadState::InProgress;
            entry.item.note = None;
        }
        if self.can_use_parts(id) {
            self.save_download(id);
            self.load_in_parts(id);
        } else {
            self.begin_in_engine(id);
        }
        self.downloads_changed();
    }

    fn begin_in_engine(&mut self, id: u64) {
        let Some(entry) = self.downloads.get_mut(id) else {
            return;
        };
        entry.transfer = Loader::Engine;
        if webview::begin_download(id, Path::new(&entry.item.save_path)) {
            self.save_download(id);
        } else {
            let note = "Windows does not allow saving to that folder".to_string();
            self.finish_download(id, DownloadState::Failed, Some(note));
        }
    }

    // ---- Several parts at once -----------------------------------------------------

    /// Whether we may load this one ourselves. The engine does it when that is safer: it
    /// checks programs with SmartScreen, and only it knows proxies and encrypted DNS.
    fn can_use_parts(&self, id: u64) -> bool {
        let Some(entry) = self.downloads.list.iter().find(|e| e.item.id == id) else {
            return false;
        };
        let item = &entry.item;
        self.settings.downloads.fast_downloads
            && item.total_bytes >= fetch::MIN_SIZE
            && item.category != "programs"
            && crate::passwords::origin_of(&item.url).is_some()
            && self.settings.privacy.dns_provider == "system"
            && !self.uses_proxy()
    }

    /// Ask for the file with the user's cookies. The engine's own request waits for the
    /// outcome, or is long gone when the download goes on after a pause.
    fn load_in_parts(&mut self, id: u64) {
        let Some(entry) = self.downloads.get_mut(id) else {
            return;
        };
        let plan = match std::mem::replace(&mut entry.transfer, Loader::Asking) {
            Loader::Stopped(plan) => Some(*plan),
            _ => None,
        };
        let (url, page) = (entry.item.url.clone(), entry.referrer.clone());
        let (size, is_private, window_id) = (entry.item.total_bytes, entry.is_private, entry.window_id);
        let view = self.windows.get(&window_id).filter(|w| w.is_private == is_private);
        let Some(win) = view.or_else(|| self.windows.values().find(|w| w.is_private == is_private)) else {
            self.parts_opened(id, plan, Source::default(), Err("There is no window for it".to_string()));
            return;
        };
        let open = self.then(move |app: &mut Self, (cookies, user_agent): (String, String)| {
            let referrer = referrer_for(&page, &url);
            let source = Source { url, user_agent, cookies, referrer };
            app.work(
                move || {
                    let opened = fetch::open(&source, size, plan.as_ref());
                    (opened, source, plan)
                },
                move |app, (opened, source, plan)| app.parts_opened(id, plan, source, opened),
            );
        });
        let url = self.downloads.list.iter().find(|e| e.item.id == id).map(|e| e.item.url.clone());
        win.chrome.identity(&url.unwrap_or_default(), move |cookies, agent| open((cookies, agent)));
    }

    /// The server has answered. From here on we load the file, or the engine does.
    fn parts_opened(
        &mut self,
        id: u64,
        plan: Option<Plan>,
        source: Source,
        opened: Result<fetch::Opened, String>,
    ) {
        let folder = self.config.downloads_dir();
        let proxy = self.proxy.clone();
        // Fewer for each when several files share the line.
        let is_alone = self.downloads.running() <= 1;
        let connections = if is_alone { fetch::MAX_CONNECTIONS } else { fetch::MAX_CONNECTIONS / 2 };
        let Some(entry) = self.downloads.get_mut(id) else {
            if let Some(plan) = plan {
                plan.discard();
            }
            return;
        };
        let (is_resumed, is_paused) = (plan.is_some(), entry.item.state == DownloadState::Paused);
        if let (true, Some(plan)) = (is_paused, &plan) {
            entry.transfer = Loader::Stopped(Box::new(plan.clone()));
            return;
        }
        let is_wanted = is_paused || entry.item.state == DownloadState::InProgress;
        if !is_wanted || !matches!(entry.transfer, Loader::Asking) {
            // Cancelled in the meantime.
            if let Some(plan) = plan {
                entry.transfer = Loader::Stopped(Box::new(plan));
                self.discard_parts(id);
            }
            return;
        }
        let notes = (!entry.is_private).then(|| notes_of(&folder, id));
        let path = PathBuf::from(&entry.item.save_path);
        let size = entry.item.total_bytes;
        let report = move |report: Report| {
            let _ = proxy.send_event(AppEvent::Run(Box::new(move |app: &mut Self| app.parts_reported(id, report))));
        };
        let kept = plan.clone();
        let started = opened.and_then(|opened| {
            fetch::start(opened, source, size, &path, plan, notes, connections, report).map_err(str::to_string)
        });
        match started {
            Ok(transfer) => {
                if is_paused {
                    transfer.stop();
                }
                entry.transfer = Loader::Parts(transfer);
                if !is_resumed {
                    // The page it came from is not needed any more.
                    webview::refuse_download(id);
                    self.downloads.sources.remove(&id);
                    self.after(Duration::ZERO, |app| app.drop_idle_fetchers());
                }
                self.save_download(id);
            }
            Err(why) if is_resumed => {
                // What is there stays, in case it was only the connection.
                entry.transfer = Loader::Engine;
                if let Some(plan) = kept {
                    self.keep_parts(id, plan, &why);
                }
                if is_paused || !may_pass(&why) || !self.wait_for_line(id, &why) {
                    self.finish_download(id, DownloadState::Failed, Some(why));
                }
            }
            Err(why) => {
                log_info!("a download is left to the engine: {why}");
                self.begin_in_engine(id);
                if is_paused {
                    webview::control_download(id, DownloadControl::Pause);
                }
            }
        }
        self.downloads_changed();
    }

    fn parts_reported(&mut self, id: u64, report: Report) {
        let Some(entry) = self.downloads.get_mut(id) else {
            return;
        };
        let item = &mut entry.item;
        match report {
            Report::Progress { received, connections } => {
                if item.state != DownloadState::InProgress {
                    return;
                }
                if received > item.received_bytes {
                    entry.waits_for_line = None;
                }
                item.received_bytes = received;
                item.connections = connections;
                entry.speed.update(Instant::now(), received);
                item.bytes_per_second = entry.speed.bytes_per_second();
                item.seconds_left = entry.speed.seconds_left(received, item.total_bytes);
            }
            Report::Done(path) => {
                item.received_bytes = item.total_bytes;
                item.filename = file_name(&path);
                item.save_path = path.display().to_string();
                item.exists = true;
                entry.transfer = Loader::Engine;
                self.finish_download(id, DownloadState::Completed, None);
            }
            Report::Stopped(plan) => {
                entry.transfer = Loader::Stopped(Box::new(plan));
                // Resumed again before the last connection was closed.
                if item.state == DownloadState::InProgress {
                    self.load_in_parts(id);
                }
            }
            Report::Failed(why, plan) => {
                self.keep_parts(id, plan, &why);
                if !may_pass(&why) || !self.wait_for_line(id, &why) {
                    self.finish_download(id, DownloadState::Failed, Some(why));
                }
            }
        }
        self.downloads_changed();
    }

    /// Go on by itself with a download whose connection was lost, a little later each
    /// time. `false` when that has not helped for long enough.
    fn wait_for_line(&mut self, id: u64, why: &str) -> bool {
        let Some(entry) = self.downloads.get_mut(id).filter(|e| matches!(e.transfer, Loader::Stopped(_))) else {
            return false;
        };
        let tries = entry.waits_for_line.map_or(0, |n| n + 1);
        let Some(seconds) = RECONNECT_AFTER.get(tries) else {
            entry.waits_for_line = None;
            return false;
        };
        self.set_paused(id);
        if let Some(entry) = self.downloads.get_mut(id) {
            entry.waits_for_line = Some(tries);
            entry.item.connections = 0;
            entry.item.note = Some(format!("{why}. It goes on by itself."));
        }
        self.save_download(id);
        self.after(Duration::from_secs(*seconds), move |app| {
            let is_waiting = |e: &&mut Entry| e.waits_for_line == Some(tries) && e.item.state == DownloadState::Paused;
            if let Some(window_id) = app.downloads.get_mut(id).filter(is_waiting).map(|e| e.window_id) {
                app.control_download(window_id, id, DownloadAction::Resume);
            }
        });
        self.start_queued_downloads();
        true
    }

    /// Keep what a failed download has, unless trying again has to start from nothing.
    fn keep_parts(&mut self, id: u64, plan: Plan, why: &str) {
        let is_useful = why != fetch::CHANGED && plan.is_usable();
        if let Some(entry) = self.downloads.get_mut(id) {
            entry.transfer = Loader::Stopped(Box::new(plan));
        }
        if !is_useful {
            self.discard_parts(id);
        }
    }

    /// Delete what an unfinished download has left behind.
    fn discard_parts(&mut self, id: u64) {
        let notes = notes_of(&self.config.downloads_dir(), id);
        if let Some(entry) = self.downloads.get_mut(id) {
            if let Loader::Stopped(plan) = std::mem::take(&mut entry.transfer) {
                plan.discard();
            }
        }
        let _ = std::fs::remove_file(notes);
    }

    /// Let running parts write down how far they are, because the browser is closing.
    pub(super) fn stop_parts(&mut self) {
        let mut running = Vec::new();
        for entry in &self.downloads.list {
            if let Loader::Parts(transfer) = &entry.transfer {
                // Private downloads leave nothing behind.
                if entry.is_private {
                    transfer.discard();
                } else {
                    transfer.stop();
                }
                running.push(transfer);
            }
        }
        let until = Instant::now() + Duration::from_secs(3);
        while running.iter().any(|t| !t.is_over()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Where a download is saved. `None` when the user cancels the file dialog.
    fn place_download(&mut self, id: u64) -> Option<PathBuf> {
        let taken: HashSet<PathBuf> = self
            .downloads
            .list
            .iter()
            .filter(|e| e.item.id != id && is_open(e.item.state))
            .map(|e| PathBuf::from(&e.item.save_path))
            .collect();
        let prefs = self.settings.downloads.clone();
        let entry = self.downloads.get_mut(id)?;
        let offered = PathBuf::from(&entry.item.save_path);
        let window_id = entry.window_id;

        let chosen = prefs.download_dir.map(PathBuf::from);
        let mut folder = chosen.or_else(|| offered.parent().map(Path::to_path_buf))?;
        if prefs.sort_downloads {
            folder.push(category_folder(&offered));
        }
        if let Err(e) = std::fs::create_dir_all(&folder) {
            log_error!("the download folder could not be created: {e}");
        }
        let path = free_path(&folder, &file_name(&offered), &taken);
        if !prefs.ask_where_to_save {
            return Some(path);
        }
        let win = self.windows.get(&window_id)?;
        webview::pick_save_path(&win.window, &path).map(PathBuf::from)
    }

    // ---- Following -----------------------------------------------------------------

    pub(super) fn download_progressed(&mut self, progress: DownloadProgress) {
        let id = progress.id;
        let Some(entry) = self.downloads.get_mut(id) else {
            return;
        };
        if !is_open(entry.item.state) {
            return;
        }
        let item = &mut entry.item;
        item.received_bytes = progress.received;
        if progress.total > 0 {
            item.total_bytes = progress.total;
        }
        match progress.state {
            EngineState::Running => {
                if item.state == DownloadState::InProgress {
                    entry.speed.update(Instant::now(), progress.received);
                    item.bytes_per_second = entry.speed.bytes_per_second();
                    item.seconds_left = entry.speed.seconds_left(item.received_bytes, item.total_bytes);
                }
            }
            EngineState::Paused => {}
            EngineState::Completed => {
                item.total_bytes = item.received_bytes;
                item.exists = true;
                self.finish_download(id, DownloadState::Completed, None);
            }
            EngineState::Cancelled => self.finish_download(id, DownloadState::Cancelled, None),
            EngineState::Failed(why) => {
                self.finish_download(id, DownloadState::Failed, Some(why.to_string()));
            }
        }
        self.downloads_changed();
    }

    pub(super) fn download_continues(&mut self, id: u64) {
        if let Some(entry) = self.downloads.get_mut(id) {
            entry.speed.reset();
        }
        if let Some(path) = webview::saved_at(id) {
            webview::begin_download(id, &path);
        }
    }

    fn finish_download(&mut self, id: u64, state: DownloadState, note: Option<String>) {
        if state == DownloadState::Cancelled {
            self.discard_parts(id);
        }
        if let (DownloadState::Failed, Some(file)) = (state, webview::saved_at(id)) {
            // Half a file under its real name would pass for the whole one.
            let _ = std::fs::remove_file(file);
        }
        webview::release_download(id);
        let Some(entry) = self.downloads.get_mut(id) else {
            return;
        };
        entry.item.state = state;
        entry.item.note = note;
        entry.item.bytes_per_second = 0;
        entry.item.seconds_left = None;
        entry.item.connections = 0;
        let opens = entry.item.open_when_done && state == DownloadState::Completed;
        let path = PathBuf::from(&entry.item.save_path);
        let (window_id, filename) = (entry.window_id, entry.item.filename.clone());
        self.save_download(id);
        if opens {
            if !webview::open_file(&path) {
                self.say(window_id, "Windows has no program for this file");
            }
        } else if state != DownloadState::Cancelled {
            self.announce_download(window_id, id, filename, state == DownloadState::Completed);
        }
        // The view may be the one whose callback is running right now.
        self.after(Duration::ZERO, move |app| app.drop_idle_fetchers());
        self.start_queued_downloads();
        self.downloads_changed();
        self.update_power_state();
    }

    fn announce_download(&self, window_id: WindowId, id: u64, filename: String, ok: bool) {
        if !self.settings.downloads.notify_downloads {
            return;
        }
        let is_private = self.is_private(window_id);
        let away = !self.windows.values().any(|w| w.is_focused);
        if let Some(win) = self.windows.get(&window_id) {
            if away {
                win.window
                    .request_user_attention(Some(tao::window::UserAttentionType::Informational));
                if !is_private {
                    let title = if ok { "Download complete" } else { "Download failed" };
                    webview::notify(title, &filename);
                }
            }
            win.emit(&UiEvent::DownloadFinished { id, filename, ok });
        }
    }

    fn save_download(&mut self, id: u64) {
        if let Some(entry) = self.downloads.list.iter().find(|e| e.item.id == id && !e.is_private) {
            if let Err(e) = self.storage.save_download(&entry.item) {
                log_error!("a download could not be recorded: {e}");
            }
        }
    }

    /// Send every window its downloads, and show the progress on the taskbar.
    pub(super) fn push_downloads(&self) {
        let running = |e: &&Entry| e.item.state == DownloadState::InProgress;
        for (id, win) in &self.windows {
            win.emit(&self.downloads_event(win.is_private));
            let mine = self.downloads.list.iter().filter(|e| e.window_id == *id);
            let (received, total) = mine.filter(running).fold((0, 0), |(r, t), e| {
                (r + e.item.received_bytes, t + e.item.total_bytes.max(e.item.received_bytes))
            });
            let progress = (total > 0).then(|| received * 100 / total);
            webview::show_taskbar_progress(&win.window, progress);
        }
    }

    pub(super) fn downloads_event(&self, is_private: bool) -> UiEvent {
        UiEvent::DownloadsList {
            downloads: self.downloads_of(is_private),
        }
    }

    fn downloads_of(&self, is_private: bool) -> Vec<DownloadItem> {
        let mine = self.downloads.list.iter().filter(|e| e.is_private == is_private);
        mine.map(|e| e.item.clone()).collect()
    }

    /// The user opens the list, so check which files are still there.
    pub(super) fn list_downloads(&mut self, window_id: WindowId) {
        for entry in &mut self.downloads.list {
            entry.item.exists = entry.item.state == DownloadState::Completed
                && Path::new(&entry.item.save_path).is_file();
        }
        self.emit_to(window_id, &self.downloads_event(self.is_private(window_id)));
    }

    // ---- Controls ------------------------------------------------------------------

    pub(super) fn control_download(
        &mut self,
        window_id: WindowId,
        id: u64,
        action: DownloadAction,
    ) {
        let is_private = self.is_private(window_id);
        let Some(entry) = self.downloads.get_mut(id).filter(|e| e.is_private == is_private) else {
            return;
        };
        let state = entry.item.state;
        let path = PathBuf::from(&entry.item.save_path);
        let is_ours = !matches!(entry.transfer, Loader::Engine);
        if matches!(action, DownloadAction::Resume | DownloadAction::Retry) {
            // It may have been started in a window that is gone.
            entry.window_id = window_id;
        }
        match action {
            DownloadAction::Accept if state == DownloadState::Asking => {
                entry.item.state = DownloadState::Queued;
                self.downloads.is_held = false;
                self.start_queued_downloads();
            }
            DownloadAction::StartNow if state == DownloadState::Queued => self.start_download(id),
            DownloadAction::Pause if state == DownloadState::Paused => {
                // It would have gone on by itself.
                entry.waits_for_line = None;
                entry.item.note = None;
            }
            DownloadAction::Pause if state == DownloadState::InProgress && is_ours => {
                if let Loader::Parts(transfer) = &entry.transfer {
                    transfer.stop();
                }
                self.set_paused(id);
                self.start_queued_downloads();
            }
            DownloadAction::Resume if state == DownloadState::Paused && is_ours => {
                entry.item.state = DownloadState::InProgress;
                entry.item.note = None;
                if matches!(entry.transfer, Loader::Stopped(_)) {
                    self.load_in_parts(id);
                }
            }
            DownloadAction::Retry if state == DownloadState::Failed && is_ours => {
                entry.item.state = DownloadState::InProgress;
                entry.item.note = None;
                entry.speed.reset();
                self.load_in_parts(id);
            }
            DownloadAction::OpenWhenDone if is_open(state) => {
                entry.item.open_when_done = !entry.item.open_when_done;
            }
            DownloadAction::DeleteFile if state == DownloadState::Completed => {
                if webview::recycle(&path) {
                    self.list_downloads(window_id);
                } else {
                    self.say(window_id, "The file could not be deleted. It may be in use.");
                }
            }
            DownloadAction::Pause if state == DownloadState::InProgress => {
                if webview::control_download(id, DownloadControl::Pause) {
                    self.set_paused(id);
                    self.start_queued_downloads();
                }
            }
            DownloadAction::Resume if state == DownloadState::Paused => {
                if webview::control_download(id, DownloadControl::Resume) {
                    if let Some(entry) = self.downloads.get_mut(id) {
                        entry.item.state = DownloadState::InProgress;
                    }
                } else {
                    let note = "The website cannot continue a paused download".to_string();
                    self.finish_download(id, DownloadState::Failed, Some(note));
                }
            }
            DownloadAction::Cancel if is_open(state) => self.cancel_download(id, state),
            DownloadAction::Retry if !is_open(state) => self.retry_download(window_id, id),
            DownloadAction::Open if state == DownloadState::Completed => {
                if !path.is_file() {
                    self.say(window_id, "The file has been moved or deleted");
                } else if !webview::open_file(&path) {
                    self.say(window_id, "Windows has no program for this file");
                }
                self.list_downloads(window_id);
            }
            DownloadAction::Show => webview::open_download_folder(&path.display().to_string()),
            DownloadAction::Remove if !is_open(state) => {
                self.discard_parts(id);
                self.downloads.list.retain(|e| e.item.id != id);
                self.stored(self.storage.delete_download(id));
            }
            _ => {}
        }
        self.downloads_changed();
    }

    fn set_paused(&mut self, id: u64) {
        if let Some(entry) = self.downloads.get_mut(id) {
            entry.item.state = DownloadState::Paused;
            entry.item.bytes_per_second = 0;
            entry.item.seconds_left = None;
            entry.speed.reset();
        }
    }

    fn cancel_download(&mut self, id: u64, state: DownloadState) {
        let loader = self.downloads.get_mut(id).map(|e| &e.transfer);
        if let Some(Loader::Parts(transfer)) = loader {
            transfer.discard();
            self.finish_download(id, DownloadState::Cancelled, None);
        } else if matches!(state, DownloadState::Asking | DownloadState::Queued)
            || matches!(loader, Some(Loader::Asking | Loader::Stopped(_)))
        {
            webview::refuse_download(id);
            self.finish_download(id, DownloadState::Cancelled, None);
        } else if !webview::control_download(id, DownloadControl::Cancel) {
            self.finish_download(id, DownloadState::Cancelled, None);
        }
    }

    /// Ask the site for the file again, in a page nobody sees.
    fn retry_download(&mut self, window_id: WindowId, id: u64) {
        let Some(url) = self.downloads.get_mut(id).map(|e| e.item.url.clone()) else {
            return;
        };
        if crate::passwords::origin_of(&url).is_none() {
            // `blob:` and `data:` files only exist in the page that made them.
            self.say(window_id, "Start this download again from the website");
            return;
        }
        if self.ask_for_file(window_id, &url, Wanted::Again(id)) {
            if let Some(entry) = self.downloads.get_mut(id) {
                entry.item.note = Some("Asking the website again…".to_string());
            }
        }
    }

    /// Open an address in a page nobody sees, to get the file it stands for.
    fn ask_for_file(&mut self, window_id: WindowId, url: &str, wanted: Wanted) -> bool {
        let tab_id = self.alloc_tab_id();
        let Some(view) = self.take_page(window_id, tab_id) else {
            return false;
        };
        let is_loading = view.web.load_url(url).is_ok();
        if is_loading {
            let fetcher = Fetcher { view, window_id, wants: Some(wanted) };
            self.downloads.fetchers.insert(tab_id, fetcher);
        }
        is_loading
    }

    pub(super) fn download_addresses(&mut self, window_id: WindowId, urls: &[String]) {
        for url in urls.iter().take(MAX_ADDRESSES) {
            let is_address = crate::passwords::origin_of(url).is_some();
            if !is_address || !self.ask_for_file(window_id, url, Wanted::New) {
                self.say(window_id, "That is not the address of a file");
            }
        }
    }

    /// The finished download with this number, if that window may know about it.
    fn finished(&mut self, window_id: WindowId, id: u64) -> Option<&mut Entry> {
        let is_private = self.is_private(window_id);
        let is_it = |e: &&mut Entry| e.is_private == is_private && e.item.state == DownloadState::Completed;
        self.downloads.get_mut(id).filter(is_it)
    }

    pub(super) fn rename_download(&mut self, window_id: WindowId, id: u64, typed: &str) {
        let Some(entry) = self.finished(window_id, id) else {
            return;
        };
        let old = PathBuf::from(&entry.item.save_path);
        let Some(name) = new_name(typed, &entry.item.filename) else {
            self.say(window_id, "Windows does not allow that name");
            return;
        };
        let new = old.with_file_name(&name);
        if new == old {
            return;
        }
        // Only the case may differ, which is the same file to Windows.
        let is_same = new.to_string_lossy().to_lowercase() == old.to_string_lossy().to_lowercase();
        if new.exists() && !is_same {
            self.say(window_id, "There is already a file with that name");
            return;
        }
        if let Err(e) = std::fs::rename(&old, &new) {
            log_info!("a downloaded file could not be renamed: {e}");
            self.say(window_id, "The file could not be renamed. It may be in use.");
            return;
        }
        entry.item.category = category(&new).to_string();
        entry.item.save_path = new.display().to_string();
        entry.item.filename = name;
        self.save_download(id);
        self.push_downloads();
    }

    pub(super) fn hash_download(&mut self, window_id: WindowId, id: u64) {
        let Some(path) = self.finished(window_id, id).map(|e| PathBuf::from(&e.item.save_path)) else {
            return;
        };
        self.work(
            move || webview::sha256_of_file(&path).ok(),
            move |app, hash| {
                let sha256 = hash.map(|h| h.iter().map(|b| format!("{b:02x}")).collect());
                app.emit_to(window_id, &UiEvent::DownloadHashed { id, sha256 });
            },
        );
    }

    pub(super) fn control_all_downloads(&mut self, window_id: WindowId, action: DownloadAction) {
        let is_private = self.is_private(window_id);
        if !matches!(action, DownloadAction::Pause | DownloadAction::Resume) {
            return;
        }
        let mine = self.downloads.list.iter().filter(|e| e.is_private == is_private);
        // Only what runs or waits for this now: pausing one must not start another.
        let from = if action == DownloadAction::Pause { DownloadState::InProgress } else { DownloadState::Paused };
        let ids: Vec<u64> = mine.filter(|e| e.item.state == from).map(|e| e.item.id).collect();
        self.downloads.is_held = action == DownloadAction::Pause;
        for id in ids {
            self.control_download(window_id, id, action);
        }
        self.start_queued_downloads();
    }

    /// Connections of our own would not go where those of the engine go.
    pub(super) fn uses_proxy(&self) -> bool {
        self.extensions.may_use_proxy() || webview::uses_proxy()
    }

    pub(super) fn open_download_dir(&mut self, window_id: WindowId) {
        let chosen = self.settings.downloads.download_dir.as_ref().map(PathBuf::from);
        let folder = chosen.or_else(dirs::download_dir).filter(|d| d.is_dir());
        if !folder.is_some_and(|d| webview::open_file(&d)) {
            self.say(window_id, "The download folder does not exist yet");
        }
    }

    pub(super) fn fetcher_reported(&mut self, tab_id: TabId, event: PageEvent) {
        let Some(fetcher) = self.downloads.fetchers.get_mut(&tab_id) else {
            return;
        };
        let window_id = fetcher.window_id;
        match event {
            PageEvent::DownloadOffered(offer) => {
                if let Some(Wanted::Again(old)) = fetcher.wants.take() {
                    self.downloads.list.retain(|e| e.item.id != old);
                    self.stored(self.storage.delete_download(old));
                }
                self.downloads.sources.insert(offer.id, tab_id);
                self.download_offered(window_id, offer);
            }
            PageEvent::LoadFinished(_) | PageEvent::LoadFailed { .. } => {
                // The page load also ends when it turns into a download, which is
                // announced only after that.
                self.after(OFFER_WAIT, move |app| app.give_up_on_retry(tab_id));
            }
            PageEvent::NewWindow { id, .. } => webview::refuse_new_window(id),
            PageEvent::PlainHttp { url, secure } => {
                // Downloads are asked about separately, so follow the address.
                if secure.is_none() {
                    self.guard.allow_plain(&url);
                }
                let next = secure.unwrap_or(url);
                let _ = fetcher.view.web.load_url(&next);
            }
            PageEvent::PermissionAsked { id, .. } => webview::answer_permission(id, false),
            _ => {}
        }
    }

    /// A page came instead of the file.
    fn give_up_on_retry(&mut self, tab_id: TabId) {
        let fetcher = self.downloads.fetchers.get_mut(&tab_id);
        let Some(fetcher) = fetcher else {
            return;
        };
        let window_id = fetcher.window_id;
        let old = match fetcher.wants.take() {
            Some(Wanted::Again(old)) => old,
            Some(Wanted::New) => {
                self.say(window_id, "There is a page at that address, not a file");
                self.drop_idle_fetchers();
                return;
            }
            None => return,
        };
        if let Some(entry) = self.downloads.get_mut(old) {
            entry.item.state = DownloadState::Failed;
            entry.item.note = Some("The website no longer offers this file".to_string());
        }
        self.save_download(old);
        self.drop_idle_fetchers();
        self.downloads_changed();
    }

    /// The engine drops a download with the page it came from, so that page stays
    /// until its downloads are done.
    pub(super) fn keep_for_downloads(&mut self, tab: TabState) {
        let sources = &self.downloads.sources;
        let busy = sources
            .iter()
            .any(|(id, tab_id)| *tab_id == tab.id && self.downloads.is_open(*id));
        let window_id = self.window_ids().first().copied();
        if let (true, Some(view), Some(window_id)) = (busy, tab.view, window_id) {
            let _ = view.web.set_visible(false);
            let fetcher = Fetcher {
                view,
                window_id,
                wants: None,
            };
            self.downloads.fetchers.insert(tab.id, fetcher);
        }
    }

    fn drop_idle_fetchers(&mut self) {
        let downloads = &mut self.downloads;
        let open: HashSet<u64> = downloads
            .list
            .iter()
            .filter(|e| is_open(e.item.state))
            .map(|e| e.item.id)
            .collect();
        downloads.sources.retain(|id, _| open.contains(id));
        let busy: HashSet<TabId> = downloads.sources.values().copied().collect();
        downloads
            .fetchers
            .retain(|tab_id, f| f.wants.is_some() || busy.contains(tab_id));
    }

    /// Note the page of a new download. A tab that was only opened for it goes away.
    pub(super) fn download_came_from(&mut self, window_id: WindowId, tab_id: TabId, id: u64) {
        self.downloads.sources.insert(id, tab_id);
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let never_loaded = win.tabs.get(tab_id).is_some_and(|t| {
            !t.can_go_back && !t.is_locked && t.view.as_ref().is_some_and(|v| {
                v.web.url().is_none_or(|u| u.is_empty() || u == "about:blank")
            })
        });
        if never_loaded && win.tabs.len() > 1 {
            self.after(Duration::from_millis(100), move |app| {
                if let Some(window_id) = app.window_of(tab_id) {
                    app.close_tab(window_id, tab_id);
                }
            });
        }
    }

    pub(super) fn clear_downloads(&mut self, window_id: WindowId) {
        let is_private = self.is_private(window_id);
        let mut gone = Vec::new();
        self.downloads.list.retain(|e| {
            let keep = e.is_private != is_private || is_open(e.item.state);
            if !keep {
                gone.push(e.item.id);
            }
            keep
        });
        for id in gone.into_iter().filter(|_| !is_private) {
            forget_notes(&notes_of(&self.config.downloads_dir(), id));
            self.stored(self.storage.delete_download(id));
        }
        self.push_downloads();
    }

    pub(super) fn forget_private_downloads(&mut self) {
        let mut open = Vec::new();
        self.downloads.list.retain(|e| {
            if e.is_private && is_open(e.item.state) {
                match &e.transfer {
                    Loader::Parts(transfer) => transfer.discard(),
                    Loader::Stopped(plan) => plan.discard(),
                    _ => {}
                }
                open.push((e.item.id, e.item.state));
            }
            !e.is_private
        });
        for (id, state) in open {
            if matches!(state, DownloadState::Asking | DownloadState::Queued) {
                webview::refuse_download(id);
            } else {
                webview::control_download(id, DownloadControl::Cancel);
                webview::release_download(id);
            }
        }
        self.after(Duration::ZERO, |app| app.drop_idle_fetchers());
    }

    /// Closing the browser stops downloads. Say so once, and only go on when the user
    /// closes it again.
    pub(super) fn warn_about_downloads(&mut self, window_id: WindowId) -> bool {
        // The ones we load in parts go on after the next start.
        let is_lost = |e: &&Entry| {
            let is_kept = !e.is_private && !matches!(e.transfer, Loader::Engine);
            is_open(e.item.state) && e.item.state != DownloadState::Asking && !is_kept
        };
        let running = self.downloads.list.iter().filter(is_lost).count();
        let warned = self
            .warned_at
            .is_some_and(|at| at.elapsed() < CLOSE_AGAIN_WITHIN);
        if running == 0 || warned || self.is_exiting {
            return false;
        }
        self.warned_at = Some(Instant::now());
        let what = match running {
            1 => "A download is not done and".to_string(),
            n => format!("{n} downloads are not done and"),
        };
        self.say(window_id, format!("{what} would be lost. Do it again to go on."));
        true
    }
}
