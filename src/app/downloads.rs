//! The download manager: where files go, how many run at once, and their history.

use std::time::{SystemTime, UNIX_EPOCH};

use super::pages::PageView;
use super::strip::TabState;
use super::*;
use crate::downloads::{category, category_folder, file_name, free_path, Speed};
use crate::types::{DownloadAction, DownloadItem, DownloadState};
use crate::webview::{DownloadControl, DownloadOffer, DownloadProgress, EngineState};

const MAX_KEPT: usize = 500;
/// How long after a page load its download may still be announced.
const OFFER_WAIT: Duration = Duration::from_millis(1500);

struct Entry {
    item: DownloadItem,
    window_id: WindowId,
    /// Kept in memory only, and shown only in private windows.
    is_private: bool,
    speed: Speed,
}

/// A page without a tab: one that a download was started from again, or whose tab was
/// closed while its download still ran.
struct Fetcher {
    view: PageView,
    window_id: WindowId,
    /// The failed download this one replaces, until the site offers the file.
    replaces: Option<u64>,
}

#[derive(Default)]
pub struct Downloads {
    list: Vec<Entry>,
    fetchers: HashMap<TabId, Fetcher>,
    /// Which tab a download belongs to.
    sources: HashMap<u64, TabId>,
}

impl Downloads {
    pub fn new(saved: Vec<DownloadItem>) -> Self {
        webview::set_last_download_id(saved.iter().map(|d| d.id).max().unwrap_or(0));
        let entry = |item| Entry {
            item,
            window_id: WindowId(0),
            is_private: false,
            speed: Speed::default(),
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

/// Still in the engine's hands.
fn is_open(state: DownloadState) -> bool {
    !matches!(
        state,
        DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
    )
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl BrowserApp {
    // ---- Starting ------------------------------------------------------------------

    /// A page wants to save a file. The engine waits until it is told where, or not to.
    pub(super) fn download_offered(&mut self, window_id: WindowId, offer: DownloadOffer) {
        let offered = PathBuf::from(&offer.path);
        let note = self.concern(window_id, &offer.url, &offered);
        let item = DownloadItem {
            id: offer.id,
            filename: file_name(&offered),
            category: category(&offered).to_string(),
            url: offer.url,
            save_path: offer.path,
            received_bytes: 0,
            total_bytes: offer.total,
            state: if note.is_some() {
                DownloadState::Asking
            } else {
                DownloadState::Queued
            },
            note,
            added_at: now(),
            exists: false,
            bytes_per_second: 0,
            seconds_left: None,
        };
        let is_private = self.is_private(window_id);
        self.downloads.list.insert(
            0,
            Entry {
                item,
                window_id,
                is_private,
                speed: Speed::default(),
            },
        );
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
        if webview::begin_download(id, &path) {
            self.save_download(id);
        } else {
            let note = "Windows does not allow saving to that folder".to_string();
            self.finish_download(id, DownloadState::Failed, Some(note));
        }
        self.downloads_changed();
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
        let (window_id, filename) = (entry.window_id, entry.item.filename.clone());
        self.save_download(id);
        if state != DownloadState::Cancelled {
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
        match action {
            DownloadAction::Accept if state == DownloadState::Asking => {
                entry.item.state = DownloadState::Queued;
                self.start_queued_downloads();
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
        if matches!(state, DownloadState::Asking | DownloadState::Queued) {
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
        let tab_id = self.alloc_tab_id();
        let Some(view) = self.take_page(window_id, tab_id) else {
            return;
        };
        if view.web.load_url(&url).is_ok() {
            let fetcher = Fetcher {
                view,
                window_id,
                replaces: Some(id),
            };
            self.downloads.fetchers.insert(tab_id, fetcher);
            if let Some(entry) = self.downloads.get_mut(id) {
                entry.item.note = Some("Asking the website again…".to_string());
            }
        }
    }

    pub(super) fn fetcher_reported(&mut self, tab_id: TabId, event: PageEvent) {
        let Some(fetcher) = self.downloads.fetchers.get_mut(&tab_id) else {
            return;
        };
        let window_id = fetcher.window_id;
        match event {
            PageEvent::DownloadOffered(offer) => {
                if let Some(old) = fetcher.replaces.take() {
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
        let Some(old) = fetcher.and_then(|f| f.replaces.take()) else {
            return;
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
                replaces: None,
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
            .retain(|tab_id, f| f.replaces.is_some() || busy.contains(tab_id));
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
            self.stored(self.storage.delete_download(id));
        }
        self.push_downloads();
    }

    pub(super) fn forget_private_downloads(&mut self) {
        let mut open = Vec::new();
        self.downloads.list.retain(|e| {
            if e.is_private && is_open(e.item.state) {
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
        let running = self.downloads.running();
        let warned = self
            .warned_at
            .is_some_and(|at| at.elapsed() < CLOSE_AGAIN_WITHIN);
        if running == 0 || warned || self.is_exiting {
            return false;
        }
        self.warned_at = Some(Instant::now());
        let what = match running {
            1 => "A download is".to_string(),
            n => format!("{n} downloads are"),
        };
        self.say(window_id, format!("{what} still running. Close again to stop and quit."));
        true
    }
}
