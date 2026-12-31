use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Result};

use crate::passwords::{decrypt, SealedLogin};
use crate::shields::rules::{Level, SiteRule};
use crate::types::{
    AppSettings, AutocompleteSource, AutocompleteSuggestion, Bookmark, DownloadItem, DownloadState,
    HistoryEntry, HistoryQuery, SavedLogin, SavedSession, SessionWindow, ShieldStats, SitePermission,
};

mod reports;
pub use reports::SiteCount;

const DEFAULT_BOOKMARK_FOLDER: &str = "Bookmarks Bar";
const SETTINGS_KEY: &str = "app_settings";
const SESSION_KEY: &str = "last_session";
/// The former profiles whose data is in here already.
const MERGED_KEY: &str = "merged_profiles";
/// Raise this together with a step in `migrate` when a table's columns change.
const SCHEMA_VERSION: i64 = 10;
/// The local day a time belongs to, such as 20261230.
const DAY_OF: &str = "CAST(strftime('%Y%m%d', ?1, 'unixepoch', 'localtime') AS INTEGER)";
const MAX_DOWNLOADS: i64 = 500;

pub struct Storage {
    conn: Connection,
}

impl Storage {
    /// Open or create the SQLite database at `path` with lightweight performance PRAGMAs.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_millis(3000))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.pragma_update(None, "cache_size", -4000)?;
        conn.pragma_update(None, "mmap_size", 16_777_216_i64)?;
        let storage = Self { conn };
        storage.init_schema()?;
        Ok(storage)
    }

    #[cfg(test)]
    /// Open an isolated in-memory SQLite database (useful for tests).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.pragma_update(None, "cache_size", -4000)?;
        let storage = Self { conn };
        storage.init_schema()?;
        Ok(storage)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS bookmarks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                url TEXT NOT NULL UNIQUE,
                folder TEXT NOT NULL DEFAULT 'Bookmarks Bar',
                created_at INTEGER NOT NULL,
                position INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_bookmarks_created
                ON bookmarks (created_at DESC, id DESC);

            CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                url TEXT NOT NULL UNIQUE,
                visit_count INTEGER NOT NULL DEFAULT 1,
                last_visited_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_history_last_visited
                ON history (last_visited_at DESC);
            CREATE INDEX IF NOT EXISTS idx_history_visit_rank
                ON history (visit_count DESC, last_visited_at DESC);
            -- One row for each page and day, for the history page.
            CREATE TABLE IF NOT EXISTS visits (
                id INTEGER PRIMARY KEY,
                page INTEGER NOT NULL,
                day INTEGER NOT NULL,
                visited_at INTEGER NOT NULL,
                UNIQUE (page, day)
            );
            CREATE INDEX IF NOT EXISTS idx_visits_time
                ON visits (visited_at DESC, id DESC);

            CREATE TABLE IF NOT EXISTS shields_exceptions (
                domain TEXT PRIMARY KEY,
                shields_enabled INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL,
                level INTEGER,
                block_scripts INTEGER NOT NULL DEFAULT 0,
                forget INTEGER NOT NULL DEFAULT 0,
                details INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS stats (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                total_blocked INTEGER NOT NULL DEFAULT 0,
                ads_blocked INTEGER NOT NULL DEFAULT 0,
                trackers_blocked INTEGER NOT NULL DEFAULT 0,
                https_upgrades INTEGER NOT NULL DEFAULT 0
            );
            INSERT OR IGNORE INTO stats (id, total_blocked, ads_blocked, trackers_blocked, https_upgrades)
                VALUES (1, 0, 0, 0, 0);

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS passwords (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                origin TEXT NOT NULL,
                username TEXT NOT NULL,
                sealed BLOB NOT NULL,
                note BLOB,
                updated_at INTEGER NOT NULL,
                used_at INTEGER,
                UNIQUE (origin, username)
            );
            CREATE TABLE IF NOT EXISTS password_never (
                origin TEXT PRIMARY KEY
            );

            CREATE TABLE IF NOT EXISTS unpacked_extensions (
                path TEXT PRIMARY KEY,
                enabled INTEGER NOT NULL DEFAULT 1,
                added_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS downloads (
                id INTEGER PRIMARY KEY,
                url TEXT NOT NULL,
                path TEXT NOT NULL,
                received INTEGER NOT NULL,
                total INTEGER NOT NULL,
                state TEXT NOT NULL,
                note TEXT,
                added_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS site_permissions (
                origin TEXT NOT NULL,
                kind TEXT NOT NULL,
                allowed INTEGER NOT NULL,
                PRIMARY KEY (origin, kind)
            );
            -- Without an icon: the website was asked and had none.
            CREATE TABLE IF NOT EXISTS site_icons (
                host TEXT PRIMARY KEY,
                icon TEXT,
                seen_at INTEGER NOT NULL
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS site_days (
                host TEXT NOT NULL,
                day INTEGER NOT NULL,
                ads INTEGER NOT NULL,
                trackers INTEGER NOT NULL,
                upgrades INTEGER NOT NULL,
                PRIMARY KEY (host, day)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS site_blocked (
                host TEXT NOT NULL,
                blocked TEXT NOT NULL,
                is_ad INTEGER NOT NULL,
                count INTEGER NOT NULL,
                day INTEGER NOT NULL,
                PRIMARY KEY (host, blocked)
            ) WITHOUT ROWID;
            CREATE INDEX IF NOT EXISTS idx_site_blocked ON site_blocked (blocked);
            CREATE TABLE IF NOT EXISTS saved_sessions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                data TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            ",
        )?;
        self.migrate()
    }

    fn migrate(&self) -> Result<()> {
        let found: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        if found >= SCHEMA_VERSION {
            return Ok(());
        }
        // All of it or nothing, even if the power goes.
        let change = self.conn.unchecked_transaction()?;
        if found < 6 {
            // Before 0.6 only the last visit to a page was kept.
            self.conn.execute(
                &format!(
                    "INSERT OR IGNORE INTO visits (page, day, visited_at)
                     SELECT id, {DAY_OF}, last_visited_at FROM history"
                )
                .replace("?1", "last_visited_at"),
                [],
            )?;
        }
        if found < 7 {
            // Before 0.7 Shields were on or off for a site. A new database has the columns.
            let has_level = self.conn.prepare("SELECT level FROM shields_exceptions").is_ok();
            if !has_level {
                self.conn.execute_batch(
                    "ALTER TABLE shields_exceptions ADD COLUMN level INTEGER;
                     ALTER TABLE shields_exceptions ADD COLUMN block_scripts INTEGER NOT NULL DEFAULT 0;
                     ALTER TABLE shields_exceptions ADD COLUMN forget INTEGER NOT NULL DEFAULT 0;",
                )?;
            }
            self.conn.execute_batch(
                "UPDATE shields_exceptions SET level = 0 WHERE shields_enabled = 0;
                 DELETE FROM shields_exceptions WHERE shields_enabled = 1;
                 DROP INDEX IF EXISTS idx_shields_disabled;",
            )?;
        }
        // 0.9 has finer switches for a site.
        if self.conn.prepare("SELECT details FROM shields_exceptions").is_err() {
            self.conn.execute(
                "ALTER TABLE shields_exceptions ADD COLUMN details INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        // Since 1.0 a login can have a note, and shows when it was used.
        if self.conn.prepare("SELECT used_at FROM passwords").is_err() {
            self.conn.execute_batch(
                "ALTER TABLE passwords ADD COLUMN note BLOB;
                 ALTER TABLE passwords ADD COLUMN used_at INTEGER;",
            )?;
        }
        // Since 0.10 bookmarks can be put in any order. Up to then it was the one they came in.
        if self.conn.prepare("SELECT position FROM bookmarks").is_err() {
            self.conn.execute_batch(
                "ALTER TABLE bookmarks ADD COLUMN position INTEGER;
                 UPDATE bookmarks SET position = o.nr FROM
                    (SELECT id, row_number() OVER (ORDER BY created_at, id) AS nr FROM bookmarks) o
                    WHERE o.id = bookmarks.id;",
            )?;
        }
        self.conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        change.commit()
    }

    // -------------------------------------------------------------------------
    // Downloads
    // -------------------------------------------------------------------------

    /// Newest first. One that was still running when the browser stopped has failed.
    pub fn list_downloads(&self) -> Result<Vec<DownloadItem>> {
        self.conn
            .prepare_cached(
                "SELECT id, url, path, received, total, state, note, added_at
                 FROM downloads ORDER BY added_at DESC, id DESC",
            )?
            .query_map([], |row| {
                let save_path: String = row.get(2)?;
                let path = Path::new(&save_path);
                let state = match row.get::<_, String>(5)?.as_str() {
                    "completed" => DownloadState::Completed,
                    "cancelled" => DownloadState::Cancelled,
                    _ => DownloadState::Failed,
                };
                Ok(DownloadItem {
                    id: row.get::<_, i64>(0)? as u64,
                    filename: crate::downloads::file_name(path),
                    category: crate::downloads::category(path).to_string(),
                    url: row.get(1)?,
                    received_bytes: row.get::<_, i64>(3)? as u64,
                    total_bytes: row.get::<_, i64>(4)? as u64,
                    note: row.get(6)?,
                    added_at: row.get(7)?,
                    exists: state == DownloadState::Completed && path.is_file(),
                    state,
                    save_path,
                    bytes_per_second: 0,
                    seconds_left: None,
                    connections: 0,
                    open_when_done: false,
                })
            })?
            .collect()
    }

    pub fn save_download(&self, item: &DownloadItem) -> Result<()> {
        let state = match item.state {
            DownloadState::Completed => "completed",
            DownloadState::Cancelled => "cancelled",
            DownloadState::Failed => "failed",
            _ => "unfinished",
        };
        let note = match item.state {
            DownloadState::Failed => item.note.as_deref(),
            DownloadState::Completed | DownloadState::Cancelled => None,
            _ => Some("The browser was closed"),
        };
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO downloads
                 (id, url, path, received, total, state, note, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?
            .execute(params![
                item.id as i64,
                item.url,
                item.save_path,
                item.received_bytes as i64,
                item.total_bytes as i64,
                state,
                note,
                item.added_at,
            ])?;
        self.conn
            .prepare_cached(
                "DELETE FROM downloads WHERE id NOT IN
                 (SELECT id FROM downloads ORDER BY added_at DESC, id DESC LIMIT ?1)",
            )?
            .execute([MAX_DOWNLOADS])
            .map(drop)
    }

    pub fn delete_download(&self, id: u64) -> Result<()> {
        self.conn
            .execute("DELETE FROM downloads WHERE id = ?1", [id as i64])
            .map(drop)
    }

    // -------------------------------------------------------------------------
    // Site permissions
    // -------------------------------------------------------------------------

    pub fn list_site_permissions(&self) -> Result<Vec<SitePermission>> {
        self.conn
            .prepare_cached(
                "SELECT origin, kind, allowed FROM site_permissions ORDER BY origin, kind",
            )?
            .query_map([], |row| {
                Ok(SitePermission {
                    origin: row.get(0)?,
                    kind: row.get(1)?,
                    allowed: row.get(2)?,
                })
            })?
            .collect()
    }

    /// `None` forgets the answer, so that the site has to ask again.
    pub fn set_site_permission(
        &self,
        origin: &str,
        kind: &str,
        allowed: Option<bool>,
    ) -> Result<()> {
        match allowed {
            Some(allowed) => self.conn.execute(
                "INSERT OR REPLACE INTO site_permissions (origin, kind, allowed)
                 VALUES (?1, ?2, ?3)",
                params![origin, kind, allowed],
            ),
            None => self.conn.execute(
                "DELETE FROM site_permissions WHERE origin = ?1 AND kind = ?2",
                params![origin, kind],
            ),
        }
        .map(drop)
    }

    // -------------------------------------------------------------------------
    // Sessions saved under a name
    // -------------------------------------------------------------------------

    pub fn list_saved_sessions(&self) -> Result<Vec<SavedSession>> {
        self.conn
            .prepare_cached("SELECT id, name, created_at, data FROM saved_sessions ORDER BY id DESC")?
            .query_map([], |row| {
                let data: String = row.get(3)?;
                let windows: Vec<SessionWindow> = serde_json::from_str(&data).unwrap_or_default();
                Ok(SavedSession {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    created_at: row.get(2)?,
                    tabs: windows.iter().map(|w| w.tabs.len()).sum(),
                    windows: windows.len(),
                })
            })?
            .collect()
    }

    pub fn add_saved_session(&self, name: &str, windows: &[SessionWindow]) -> Result<()> {
        let data = serde_json::to_string(windows).unwrap_or_else(|_| "[]".to_string());
        self.conn
            .execute(
                "INSERT INTO saved_sessions (name, data, created_at) VALUES (?1, ?2, unixepoch())",
                params![name, data],
            )
            .map(drop)
    }

    pub fn get_saved_session(&self, id: i64) -> Result<Vec<SessionWindow>> {
        let data: Option<String> = self
            .conn
            .query_row("SELECT data FROM saved_sessions WHERE id = ?1", [id], |r| r.get(0))
            .optional()?;
        Ok(data
            .and_then(|d| serde_json::from_str(&d).ok())
            .unwrap_or_default())
    }

    pub fn delete_saved_session(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM saved_sessions WHERE id = ?1", [id])
            .map(drop)
    }

    // -------------------------------------------------------------------------
    // Bookmarks
    // -------------------------------------------------------------------------

    pub fn add_bookmark(
        &self,
        title: &str,
        url: &str,
        folder: Option<&str>,
    ) -> Result<Bookmark> {
        let now = unix_timestamp();
        let folder = folder.unwrap_or(DEFAULT_BOOKMARK_FOLDER);
        let clean_title = if title.trim().is_empty() { url } else { title.trim() };

        {
            let mut stmt = self.conn.prepare_cached(
                "INSERT INTO bookmarks (title, url, folder, created_at, position)
                 VALUES (?1, ?2, ?3, ?4, (SELECT ifnull(max(position), 0) + 1 FROM bookmarks))
                 ON CONFLICT(url) DO UPDATE SET
                    title = excluded.title,
                    folder = excluded.folder",
            )?;
            stmt.execute(params![clean_title, url, folder, now])?;
        }

        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, url, folder, created_at FROM bookmarks WHERE url = ?1",
        )?;
        stmt.query_row(params![url], |row| {
            Ok(Bookmark {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                folder: row.get(3)?,
                created_at: row.get(4)?,
            })
        })
    }

    /// Add what is not there yet, in the given order. Returns how many were new.
    pub fn import_bookmarks(&self, found: &[crate::bookmarks::Found]) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let mut added = 0;
        {
            let mut insert = tx.prepare(
                "INSERT OR IGNORE INTO bookmarks (title, url, folder, created_at, position)
                    VALUES (?1, ?2, ?3, ?4, (SELECT ifnull(max(position), 0) + 1 FROM bookmarks))",
            )?;
            for b in found {
                let title = if b.title.is_empty() { &b.url } else { &b.title };
                added += insert.execute(params![title, b.url, b.folder, unix_timestamp()])?;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    pub fn remove_bookmark(&self, id: i64) -> Result<bool> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM bookmarks WHERE id = ?1")?;
        let changed = stmt.execute(params![id])?;
        Ok(changed > 0)
    }

    pub fn remove_bookmark_by_url(&self, url: &str) -> Result<bool> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM bookmarks WHERE url = ?1")?;
        let changed = stmt.execute(params![url])?;
        Ok(changed > 0)
    }

    pub fn is_bookmarked(&self, url: &str) -> Result<bool> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT 1 FROM bookmarks WHERE url = ?1 LIMIT 1")?;
        let exists: Option<i64> = stmt.query_row(params![url], |row| row.get(0)).optional()?;
        Ok(exists.is_some())
    }

    /// Put a bookmark right behind another one, or before all if there is none.
    pub fn move_bookmark(&self, id: i64, after: Option<i64>) -> Result<bool> {
        let mut order: Vec<i64> = self.list_bookmarks()?.iter().rev().map(|b| b.id).collect();
        let Some(from) = order.iter().position(|known| *known == id) else {
            return Ok(false);
        };
        order.remove(from);
        let to = after.and_then(|a| order.iter().position(|known| *known == a)).map_or(0, |at| at + 1);
        order.insert(to, id);
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut place = tx.prepare("UPDATE bookmarks SET position = ?2 WHERE id = ?1")?;
            for (position, id) in (1i64..).zip(order) {
                place.execute(params![id, position])?;
            }
        }
        tx.commit()?;
        Ok(true)
    }

    /// The last one of the bar first.
    pub fn list_bookmarks(&self) -> Result<Vec<Bookmark>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, url, folder, created_at
             FROM bookmarks
             ORDER BY position IS NULL DESC, position DESC, created_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Bookmark {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                folder: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        rows.collect()
    }

    // -------------------------------------------------------------------------
    // Icons of websites
    // -------------------------------------------------------------------------

    /// Host and icon of every website that has one.
    pub fn list_site_icons(&self) -> Result<Vec<(String, String)>> {
        self.conn
            .prepare("SELECT host, icon FROM site_icons WHERE icon IS NOT NULL")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    }

    /// `None` notes that the website was asked and has none.
    pub fn set_site_icon(&self, host: &str, icon: Option<&str>) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO site_icons (host, icon, seen_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (host) DO UPDATE SET
                     icon = COALESCE(excluded.icon, icon), seen_at = excluded.seen_at",
            )?
            .execute(params![host, icon, unix_timestamp()])
            .map(drop)
    }

    /// Whether the website was asked after `since` and had no icon.
    pub fn has_no_icon(&self, host: &str, since: i64) -> Result<bool> {
        self.conn
            .prepare_cached("SELECT 1 FROM site_icons WHERE host = ?1 AND icon IS NULL AND seen_at >= ?2")?
            .exists(params![host, since])
    }

    /// Delete what was seen after `since`, or everything. The hosts in `stay` only lose the
    /// time they were seen.
    pub fn forget_site_icons(&self, since: Option<i64>, stay: &HashSet<String>) -> Result<()> {
        let change = self.conn.unchecked_transaction()?;
        for (host, _) in self.site_icons_since(since.unwrap_or(0))? {
            let sql = match stay.contains(&host) {
                true => "UPDATE site_icons SET seen_at = 0 WHERE host = ?1",
                false => "DELETE FROM site_icons WHERE host = ?1",
            };
            self.conn.prepare_cached(sql)?.execute([host])?;
        }
        change.commit()
    }

    /// Keep the `most` that were seen last, and those in `stay`.
    pub fn tidy_site_icons(&self, most: usize, stay: &HashSet<String>) -> Result<()> {
        let mut others = self.site_icons_since(0)?;
        others.retain(|(host, _)| !stay.contains(host));
        if others.len() <= most {
            return Ok(());
        }
        others.sort_unstable_by_key(|(_, seen_at)| std::cmp::Reverse(*seen_at));
        let change = self.conn.unchecked_transaction()?;
        for (host, _) in &others[most..] {
            self.conn.prepare_cached("DELETE FROM site_icons WHERE host = ?1")?.execute([host])?;
        }
        change.commit()
    }

    fn site_icons_since(&self, since: i64) -> Result<Vec<(String, i64)>> {
        self.conn
            .prepare_cached("SELECT host, seen_at FROM site_icons WHERE seen_at >= ?1")?
            .query_map([since], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    }

    // -------------------------------------------------------------------------
    // Passwords (sealed by `crate::passwords`; this layer never sees the secret)
    // -------------------------------------------------------------------------

    pub fn list_logins(&self) -> Result<Vec<SavedLogin>> {
        self.conn
            .prepare_cached(
                "SELECT id, origin, username, note IS NOT NULL, updated_at, used_at
                 FROM passwords ORDER BY origin, username",
            )?
            .query_map([], Self::read_login)?
            .collect()
    }

    fn read_login(row: &rusqlite::Row) -> Result<SavedLogin> {
        Ok(SavedLogin {
            id: row.get(0)?,
            origin: row.get(1)?,
            username: row.get(2)?,
            has_note: row.get(3)?,
            updated_at: row.get(4)?,
            used_at: row.get(5)?,
        })
    }

    pub fn get_login(&self, id: i64) -> Result<Option<(SavedLogin, SealedLogin)>> {
        self.conn
            .prepare_cached(
                "SELECT id, origin, username, note IS NOT NULL, updated_at, used_at, sealed, note
                 FROM passwords WHERE id = ?1",
            )?
            .query_row([id], |row| {
                let login = Self::read_login(row)?;
                let sealed = SealedLogin {
                    origin: login.origin.clone(),
                    username: login.username.clone(),
                    password: row.get(6)?,
                    note: row.get(7)?,
                };
                Ok((login, sealed))
            })
            .optional()
    }

    pub fn find_login(&self, origin: &str, username: &str) -> Result<Option<Vec<u8>>> {
        self.conn
            .prepare_cached("SELECT sealed FROM passwords WHERE origin = ?1 AND username = ?2")?
            .query_row(params![origin, username], |row| row.get(0))
            .optional()
    }

    /// Add logins, replacing the password where the site and username exist.
    pub fn save_logins(&self, logins: &[SealedLogin]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for login in logins {
            tx.prepare_cached(
                "INSERT INTO passwords (origin, username, sealed, note, updated_at)
                 VALUES (?1, ?2, ?3, ?4, unixepoch())
                 ON CONFLICT (origin, username)
                 DO UPDATE SET sealed = excluded.sealed, updated_at = excluded.updated_at,
                               note = coalesce(excluded.note, note)",
            )?
            .execute(params![login.origin, login.username, login.password, login.note])?;
        }
        tx.commit()
    }

    /// Change everything about a login. `false` if another one has this site and username.
    pub fn change_login(&self, id: i64, login: &SealedLogin, is_new_password: bool) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE OR IGNORE passwords SET origin = ?2, username = ?3, sealed = ?4, note = ?5,
                        updated_at = iif(?6, unixepoch(), updated_at)
                 WHERE id = ?1",
            )?
            .execute(params![id, login.origin, login.username, login.password, login.note, is_new_password])?;
        Ok(changed > 0)
    }

    pub fn login_was_used(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE passwords SET used_at = unixepoch() WHERE id = ?1", [id]).map(drop)
    }

    pub fn delete_login(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM passwords WHERE id = ?1", [id])
            .map(drop)
    }

    pub fn delete_all_logins(&self) -> Result<()> {
        self.conn.execute("DELETE FROM passwords", []).map(drop)
    }

    /// Sites the user asked never to save a password for.
    pub fn list_never_save(&self) -> Result<Vec<String>> {
        self.conn
            .prepare_cached("SELECT origin FROM password_never ORDER BY origin")?
            .query_map([], |row| row.get(0))?
            .collect()
    }

    pub fn set_never_save(&self, origin: &str, never: bool) -> Result<()> {
        let sql = if never {
            "INSERT OR IGNORE INTO password_never (origin) VALUES (?1)"
        } else {
            "DELETE FROM password_never WHERE origin = ?1"
        };
        self.conn.execute(sql, [origin]).map(drop)
    }

    // -------------------------------------------------------------------------
    // History
    // -------------------------------------------------------------------------

    pub fn record_visit(&self, title: &str, url: &str) -> Result<()> {
        self.record_visit_at(title, url, unix_timestamp())
    }

    fn record_visit_at(&self, title: &str, url: &str, at: i64) -> Result<()> {
        let title = if title.trim().is_empty() { url } else { title.trim() };
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO history (title, url, visit_count, last_visited_at)
             VALUES (?1, ?2, 1, ?3)
             ON CONFLICT(url) DO UPDATE SET
                title = excluded.title,
                visit_count = history.visit_count + 1,
                last_visited_at = excluded.last_visited_at
             RETURNING id",
        )?;
        let page: i64 = stmt.query_row(params![title, url, at], |row| row.get(0))?;
        let mut stmt = self.conn.prepare_cached(&format!(
            "INSERT INTO visits (page, day, visited_at) VALUES (?2, {DAY_OF}, ?1)
             ON CONFLICT(page, day) DO UPDATE SET visited_at = excluded.visited_at"
        ))?;
        stmt.execute(params![at, page]).map(drop)
    }

    pub fn rename_page(&self, url: &str, title: &str) -> Result<()> {
        let mut stmt = self.conn.prepare_cached("UPDATE history SET title = ?2 WHERE url = ?1")?;
        stmt.execute([url, title.trim()]).map(drop)
    }

    /// The pages visited last, each of them once.
    pub fn recent_pages(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, url, visit_count, last_visited_at
             FROM history
             ORDER BY last_visited_at DESC, id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.clamp(1, 500) as i64], history_entry)?;
        rows.collect()
    }

    /// One page of the visits that match, newest first. Every word has to be in the
    /// title or the address; `site:example.com` stands for everything on that site.
    pub fn find_visits(&self, query: &HistoryQuery) -> Result<Vec<HistoryEntry>> {
        let mut sql = String::from(
            "SELECT v.id, h.title, h.url, h.visit_count, v.visited_at
             FROM visits v JOIN history h ON h.id = v.page
             WHERE v.visited_at >= ?1 AND v.visited_at < ?2
               AND (v.visited_at, v.id) < (?3, ?4)",
        );
        let (at, id) = query.before.unwrap_or((i64::MAX, i64::MAX));
        let mut values: Vec<rusqlite::types::Value> = vec![
            query.since.unwrap_or(0).into(),
            query.until.unwrap_or(i64::MAX).into(),
            at.into(),
            id.into(),
        ];
        for word in query.text.split_whitespace().take(8) {
            let n = values.len() + 1;
            if let Some(site) = word.strip_prefix("site:").filter(|s| !s.is_empty()) {
                let site = escape_like(site);
                let is_there: Vec<_> = (n..n + 4).map(|n| format!("h.url LIKE ?{n} ESCAPE '\\'")).collect();
                sql += &format!(" AND ({})", is_there.join(" OR "));
                for (sub, port) in [("", ""), ("%.", ""), ("", ":%"), ("%.", ":%")] {
                    values.push(format!("http%://{sub}{site}{port}/%").into());
                }
            } else {
                sql += &format!(
                    " AND (h.title LIKE ?{n} ESCAPE '\\' OR h.url LIKE ?{n} ESCAPE '\\')"
                );
                values.push(format!("%{}%", escape_like(word)).into());
            }
        }
        sql += &format!(
            " ORDER BY v.visited_at DESC, v.id DESC LIMIT {}",
            query.limit.clamp(1, 500)
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), history_entry)?;
        rows.collect()
    }

    /// Most visited pages first, for the New Tab Page.
    pub fn list_frequent(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, url, visit_count, last_visited_at
             FROM history
             ORDER BY visit_count DESC, last_visited_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.clamp(1, 50) as i64], history_entry)?;
        rows.collect()
    }

    pub fn delete_visits(&self, ids: &[i64]) -> Result<()> {
        let change = self.conn.unchecked_transaction()?;
        {
            let mut stmt = self.conn.prepare_cached("DELETE FROM visits WHERE id = ?1")?;
            for id in ids {
                stmt.execute([id])?;
            }
        }
        self.forget_unvisited_pages()?;
        change.commit()
    }

    /// Delete what was visited after `since`, or everything.
    pub fn clear_history(&self, since: Option<i64>) -> Result<()> {
        let change = self.conn.unchecked_transaction()?;
        match since {
            Some(since) => {
                self.conn.execute("DELETE FROM visits WHERE visited_at >= ?1", [since])?;
                self.forget_unvisited_pages()?;
            }
            None => self.conn.execute_batch("DELETE FROM visits; DELETE FROM history;")?,
        }
        change.commit()
    }

    /// Bring the pages in line with the visits that are left.
    fn forget_unvisited_pages(&self) -> Result<()> {
        self.conn.execute_batch(
            "DELETE FROM history WHERE id NOT IN (SELECT page FROM visits);
             UPDATE history SET last_visited_at = latest.at
             FROM (SELECT page, MAX(visited_at) AS at FROM visits GROUP BY page) AS latest
             WHERE latest.page = history.id AND latest.at != history.last_visited_at;",
        )
    }

    // -------------------------------------------------------------------------
    // Omnibox Autocomplete (Bookmarks + History ranked by frequency & recency)
    // -------------------------------------------------------------------------

    pub fn autocomplete(&self, query: &str, limit: usize) -> Result<Vec<AutocompleteSuggestion>> {
        let q = query.trim();
        if q.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }

        let q_lower = ascii_lower_cow(q);
        let pattern = format!("%{}%", escape_like(&q_lower));
        let fetch_limit = (limit.clamp(1, 20) * 3) as i64;
        let now = unix_timestamp();

        let mut merged: HashMap<String, AutocompleteSuggestion> =
            HashMap::with_capacity(limit.min(20) * 2);

        // 1. History candidates (uses idx_history_visit_rank)
        {
            let mut stmt = self.conn.prepare_cached(
                "SELECT title, url, visit_count, last_visited_at
                 FROM history
                 WHERE url LIKE ?1 ESCAPE '\\'
                    OR title LIKE ?1 ESCAPE '\\'
                 ORDER BY visit_count DESC, last_visited_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![&pattern, fetch_limit], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })?;

            for row in rows {
                let (title, url, visit_count, last_visited_at) = row?;
                let score = compute_autocomplete_score(
                    &q_lower,
                    &title,
                    &url,
                    false,
                    visit_count,
                    last_visited_at,
                    now,
                );
                merged.insert(
                    url.clone(),
                    AutocompleteSuggestion {
                        title,
                        url,
                        source: AutocompleteSource::History,
                        score,
                    },
                );
            }
        }

        // 2. Bookmark candidates (boost & prefer Bookmark source on URL collision)
        {
            let mut stmt = self.conn.prepare_cached(
                "SELECT title, url, created_at
                 FROM bookmarks
                 WHERE url LIKE ?1 ESCAPE '\\'
                    OR title LIKE ?1 ESCAPE '\\'
                 ORDER BY created_at DESC, id DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![&pattern, fetch_limit], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?;

            for row in rows {
                let (title, url, created_at) = row?;
                let bm_score = compute_autocomplete_score(
                    &q_lower,
                    &title,
                    &url,
                    true,
                    1,
                    created_at,
                    now,
                );
                merged
                    .entry(url.clone())
                    .and_modify(|existing| {
                        existing.source = AutocompleteSource::Bookmark;
                        existing.title = title.clone();
                        existing.score = existing.score.max(bm_score) + 40;
                    })
                    .or_insert(AutocompleteSuggestion {
                        title,
                        url,
                        source: AutocompleteSource::Bookmark,
                        score: bm_score,
                    });
            }
        }

        let mut results: Vec<AutocompleteSuggestion> = merged.into_values().collect();
        results.sort_unstable_by(|a, b| b.score.cmp(&a.score).then_with(|| a.url.cmp(&b.url)));
        results.truncate(limit);
        Ok(results)
    }

    // -------------------------------------------------------------------------
    // Shields rules for single sites
    // -------------------------------------------------------------------------

    pub fn set_site_rule(&self, domain: &str, rule: SiteRule) -> Result<()> {
        let domain = ascii_lower_cow(domain.trim());
        if domain.is_empty() {
            return Ok(());
        }
        if rule.is_empty() {
            let sql = "DELETE FROM shields_exceptions WHERE domain = ?1";
            return self.conn.execute(sql, [domain.as_ref()]).map(drop);
        }
        self.conn
            .execute(
                "INSERT OR REPLACE INTO shields_exceptions
                 (domain, shields_enabled, updated_at, level, block_scripts, forget, details)
                 VALUES (?1, ?2, unixepoch(), ?3, ?4, ?5, ?6)",
                params![
                    domain.as_ref(),
                    rule.level != Some(Level::Off),
                    rule.level.map(|l| l as u8),
                    rule.block_scripts,
                    rule.forget,
                    rule.details(),
                ],
            )
            .map(drop)
    }

    /// When a page of a website, given as `https://example.com`, was last open.
    pub fn last_visit(&self, origin: &str) -> Result<Option<i64>> {
        // Everything between `origin/` and what comes after it in the alphabet.
        self.conn
            .prepare_cached("SELECT MAX(last_visited_at) FROM history WHERE url >= ?1 AND url < ?2")?
            .query_row([format!("{origin}/"), format!("{origin}0")], |row| row.get(0))
    }

    pub fn list_site_rules(&self) -> Result<Vec<(String, SiteRule)>> {
        self.conn
            .prepare("SELECT domain, level, block_scripts, forget, details FROM shields_exceptions")?
            .query_map([], |row| {
                let rule = SiteRule {
                    level: row.get::<_, Option<u8>>(1)?.map(Level::from_number),
                    block_scripts: row.get(2)?,
                    forget: row.get(3)?,
                    ..SiteRule::default()
                };
                Ok((row.get(0)?, rule.with_details(row.get(4)?)))
            })?
            .collect()
    }

    // -------------------------------------------------------------------------
    // Global Shield Stats
    // -------------------------------------------------------------------------

    pub fn get_stats(&self) -> Result<ShieldStats> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT total_blocked, ads_blocked, trackers_blocked, https_upgrades
             FROM stats WHERE id = 1",
        )?;
        stmt.query_row([], |row| {
            Ok(ShieldStats {
                total_blocked: row.get::<_, i64>(0)? as u64,
                ads_blocked: row.get::<_, i64>(1)? as u64,
                trackers_blocked: row.get::<_, i64>(2)? as u64,
                https_upgrades: row.get::<_, i64>(3)? as u64,
            })
        })
    }

    /// Batch-friendly stats increment. Skips the SQLite write entirely when all deltas are zero.
    pub fn increment_stats(
        &self,
        ads_delta: u64,
        trackers_delta: u64,
        https_upgrades_delta: u64,
    ) -> Result<ShieldStats> {
        if ads_delta == 0 && trackers_delta == 0 && https_upgrades_delta == 0 {
            return self.get_stats();
        }
        let total_delta = ads_delta.saturating_add(trackers_delta);
        let mut stmt = self.conn.prepare_cached(
            "UPDATE stats
             SET total_blocked = total_blocked + ?1,
                 ads_blocked = ads_blocked + ?2,
                 trackers_blocked = trackers_blocked + ?3,
                 https_upgrades = https_upgrades + ?4
             WHERE id = 1",
        )?;
        stmt.execute(params![
            total_delta as i64,
            ads_delta as i64,
            trackers_delta as i64,
            https_upgrades_delta as i64
        ])?;
        self.get_stats()
    }

    // -------------------------------------------------------------------------
    // App Settings
    // -------------------------------------------------------------------------

    pub fn get_settings(&self) -> Result<AppSettings> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")?;
        let raw: Option<String> = stmt
            .query_row(params![SETTINGS_KEY], |row| row.get(0))
            .optional()?;
        let mut settings = raw
            .and_then(|json| serde_json::from_str::<AppSettings>(&json).ok())
            .unwrap_or_default();
        settings.sanitize();
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let mut sanitized = settings.clone();
        sanitized.sanitize();
        let json = serde_json::to_string(&sanitized).unwrap_or_else(|_| "{}".to_string());
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )?;
        stmt.execute(params![SETTINGS_KEY, json])?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Session (tabs open in normal windows, for "reopen last session")
    // -------------------------------------------------------------------------

    pub fn get_session(&self) -> Result<Vec<SessionWindow>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")?;
        let raw: Option<String> = stmt
            .query_row(params![SESSION_KEY], |row| row.get(0))
            .optional()?;
        Ok(raw
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    pub fn save_session(&self, windows: &[SessionWindow]) -> Result<()> {
        let json = serde_json::to_string(windows).unwrap_or_else(|_| "[]".to_string());
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )?;
        stmt.execute(params![SESSION_KEY, json])?;
        Ok(())
    }

    pub fn clear_session(&self) -> Result<()> {
        self.conn
            .execute("DELETE FROM settings WHERE key = ?1", params![SESSION_KEY])?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Former profiles
    // -------------------------------------------------------------------------

    pub fn merged_profiles(&self) -> Result<Vec<String>> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [MERGED_KEY], |row| row.get(0))
            .optional()?;
        Ok(raw.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default())
    }

    /// Add what the database at `path` holds, all of it or nothing. What is here
    /// already wins, and nothing that was allowed over there is allowed here.
    pub fn merge_from(&self, path: &Path, id: &str, name: &str, extensions: &[String]) -> Result<()> {
        self.conn.execute("ATTACH DATABASE ?1 AS old", [path.to_string_lossy()])?;
        let result = self.copy_attached(id, name, extensions);
        let detached = self.conn.execute_batch("DETACH DATABASE old");
        result.and(detached)
    }

    fn copy_attached(&self, id: &str, name: &str, extensions: &[String]) -> Result<()> {
        let mut merged = self.merged_profiles()?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute_batch(
            "INSERT OR IGNORE INTO main.bookmarks (title, url, folder, created_at, position)
                SELECT title, url, folder, created_at,
                    row_number() OVER (ORDER BY id) + (SELECT ifnull(max(position), 0) FROM main.bookmarks)
                FROM old.bookmarks ORDER BY id;
             INSERT INTO main.history (title, url, visit_count, last_visited_at)
                SELECT title, url, visit_count, last_visited_at FROM old.history WHERE true
                ON CONFLICT (url) DO UPDATE SET
                    visit_count = visit_count + excluded.visit_count,
                    last_visited_at = max(last_visited_at, excluded.last_visited_at);
             INSERT INTO main.visits (page, day, visited_at)
                SELECT here.id, v.day, v.visited_at FROM old.visits v
                JOIN old.history there ON there.id = v.page
                JOIN main.history here ON here.url = there.url WHERE true
                ON CONFLICT (page, day) DO UPDATE SET visited_at = max(visited_at, excluded.visited_at);
             INSERT OR IGNORE INTO main.password_never SELECT origin FROM old.password_never;
             INSERT OR IGNORE INTO main.site_permissions (origin, kind, allowed)
                SELECT origin, kind, 0 FROM old.site_permissions WHERE allowed = 0;
             INSERT INTO main.downloads (id, url, path, received, total, state, note, added_at)
                SELECT (SELECT coalesce(max(id), 0) FROM main.downloads) + row_number() OVER (ORDER BY id),
                    url, path, received, total, state, note, added_at FROM old.downloads;
             INSERT INTO main.saved_sessions (name, data, created_at)
                SELECT name, data, created_at FROM old.saved_sessions ORDER BY id;
             UPDATE main.stats SET
                total_blocked = total_blocked + (SELECT total_blocked FROM old.stats WHERE id = 1),
                ads_blocked = ads_blocked + (SELECT ads_blocked FROM old.stats WHERE id = 1),
                trackers_blocked = trackers_blocked + (SELECT trackers_blocked FROM old.stats WHERE id = 1),
                https_upgrades = https_upgrades + (SELECT https_upgrades FROM old.stats WHERE id = 1)
                WHERE id = 1;",
        )?;
        tx.execute(
            "INSERT INTO main.saved_sessions (name, data, created_at)
                SELECT ?1, value, unixepoch() FROM old.settings WHERE key = ?2 AND value LIKE '[{%}]'",
            params![format!("Last open in {name}"), SESSION_KEY],
        )?;
        for path in extensions {
            tx.execute(
                "INSERT OR IGNORE INTO main.unpacked_extensions (path, enabled, added_at)
                 VALUES (?1, 0, unixepoch())",
                [path],
            )?;
        }
        Self::copy_logins(&tx, name)?;
        merged.push(id.to_string());
        tx.execute(
            "INSERT OR REPLACE INTO main.settings (key, value) VALUES (?1, ?2)",
            params![MERGED_KEY, serde_json::to_string(&merged).unwrap_or_default()],
        )?;
        tx.commit()
    }

    /// A second password for the same user of a site is kept, marked with where it
    /// comes from.
    fn copy_logins(tx: &Connection, name: &str) -> Result<()> {
        // Before 1.0 there were no notes.
        let note = if tx.prepare("SELECT note FROM old.passwords").is_ok() { "note" } else { "NULL" };
        type Row = (String, String, Vec<u8>, i64, Option<Vec<u8>>);
        let rows: Vec<Row> = tx
            .prepare(&format!("SELECT origin, username, sealed, updated_at, {note} FROM old.passwords ORDER BY id"))?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?
            .collect::<Result<_>>()?;
        for (origin, username, sealed, at, note) in rows {
            let here: Option<Vec<u8>> = tx
                .prepare_cached("SELECT sealed FROM main.passwords WHERE origin = ?1 AND username = ?2")?
                .query_row(params![origin, username], |row| row.get(0))
                .optional()?;
            let username = match here {
                None => username,
                Some(here) if decrypt(&here) == decrypt(&sealed) => continue,
                Some(_) => format!("{username} ({name})").trim_start().to_string(),
            };
            tx.prepare_cached(
                "INSERT OR IGNORE INTO main.passwords (origin, username, sealed, updated_at, note)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![origin, username, sealed, at, note])?;
        }
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Unpacked Chromium Extensions Persistence
    // -------------------------------------------------------------------------

    /// Returns `(path, enabled)` tuples ordered by `added_at ASC`.
    pub fn list_unpacked_extensions(&self) -> Result<Vec<(String, bool)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT path, enabled FROM unpacked_extensions ORDER BY added_at ASC, path ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? != 0))
        })?;
        rows.collect()
    }

    pub fn upsert_unpacked_extension(&self, path: &str, enabled: bool) -> Result<()> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let now = unix_timestamp();
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO unpacked_extensions (path, enabled, added_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(path) DO UPDATE SET enabled = excluded.enabled",
        )?;
        stmt.execute(params![trimmed, i64::from(enabled), now])?;
        Ok(())
    }

    pub fn set_unpacked_extension_enabled(&self, path: &str, enabled: bool) -> Result<bool> {
        let mut stmt = self.conn.prepare_cached(
            "UPDATE unpacked_extensions SET enabled = ?2 WHERE path = ?1",
        )?;
        let changed = stmt.execute(params![path.trim(), i64::from(enabled)])?;
        Ok(changed > 0)
    }

    pub fn remove_unpacked_extension(&self, path: &str) -> Result<bool> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM unpacked_extensions WHERE path = ?1")?;
        let changed = stmt.execute(params![path.trim()])?;
        Ok(changed > 0)
    }
}

fn history_entry(row: &rusqlite::Row) -> Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: row.get(0)?,
        title: row.get(1)?,
        url: row.get(2)?,
        visit_count: row.get(3)?,
        last_visited_at: row.get(4)?,
    })
}

fn unix_timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn ascii_lower_cow(s: &str) -> Cow<'_, str> {
    if s.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(s.to_ascii_lowercase())
    } else {
        Cow::Borrowed(s)
    }
}

fn escape_like(input: &str) -> Cow<'_, str> {
    if input.bytes().any(|b| matches!(b, b'\\' | b'%' | b'_')) {
        Cow::Owned(
            input
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_"),
        )
    } else {
        Cow::Borrowed(input)
    }
}

fn compute_autocomplete_score(
    q_lower: &str,
    title: &str,
    url: &str,
    is_bookmark: bool,
    visit_count: i64,
    timestamp: i64,
    now: i64,
) -> i64 {
    let mut score: i64 = 0;

    if is_bookmark {
        score += 60;
    }

    let url_lower = ascii_lower_cow(url);
    let host_stripped = url_lower
        .strip_prefix("https://")
        .or_else(|| url_lower.strip_prefix("http://"))
        .unwrap_or(&url_lower);
    let host_no_www = host_stripped.strip_prefix("www.").unwrap_or(host_stripped);

    if host_no_www.starts_with(q_lower) || host_stripped.starts_with(q_lower) {
        score += 120;
    } else if url_lower.contains(q_lower) {
        score += 40;
    }

    let title_lower = ascii_lower_cow(title);
    if title_lower.starts_with(q_lower) {
        score += 80;
    } else if title_lower.contains(q_lower) {
        score += 30;
    }

    // Frequency component (capped so old high-count pages don't overwhelm exact matches).
    score += visit_count.clamp(0, 100) * 5;

    // Recency bonus: up to +50 for visits within the last 24h, decaying over 30 days.
    let age_secs = (now - timestamp).max(0);
    let recency = if age_secs < 86_400 {
        50
    } else if age_secs < 7 * 86_400 {
        30
    } else if age_secs < 30 * 86_400 {
        10
    } else {
        0
    };
    score + recency
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{GroupId, SearchEngine, TabGroup};

    #[test]
    fn saving_a_login_again_replaces_its_password() {
        let db = Storage::open_in_memory().unwrap();
        let login = |user: &str, sealed: &[u8]| {
            SealedLogin { origin: "https://a.com".into(), username: user.into(), password: sealed.to_vec(), note: None }
        };
        db.save_logins(&[login("ada", b"1"), login("eve", b"2")]).unwrap();
        db.save_logins(&[login("ada", b"3")]).unwrap();
        let all = db.list_logins().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(db.find_login("https://a.com", "ada").unwrap().unwrap(), b"3");
        // Changing one keeps its age if the password stays, and never replaces another.
        let noted = SealedLogin { note: Some(b"n".to_vec()), ..login("ada", b"3") };
        assert!(db.change_login(all[0].id, &noted, false).unwrap());
        assert!(!db.change_login(all[0].id, &login("eve", b"9"), true).unwrap());
        // Saving again leaves the note.
        db.save_logins(&[login("ada", b"4")]).unwrap();
        db.login_was_used(all[0].id).unwrap();
        let (shown, sealed) = db.get_login(all[0].id).unwrap().unwrap();
        assert_eq!((sealed.password, sealed.note), (b"4".to_vec(), Some(b"n".to_vec())));
        assert!(shown.has_note && shown.used_at.is_some());
        db.delete_login(all[0].id).unwrap();
        assert!(db.get_login(all[0].id).unwrap().is_none());

        db.set_never_save("https://b.com", true).unwrap();
        db.set_never_save("https://b.com", true).unwrap();
        assert_eq!(db.list_never_save().unwrap(), ["https://b.com"]);
        db.set_never_save("https://b.com", false).unwrap();
        assert!(db.list_never_save().unwrap().is_empty());
    }

    #[test]
    fn icons_of_bookmarks_outlast_the_history() {
        let db = Storage::open_in_memory().unwrap();
        db.set_site_icon("a.example", Some("/icon/a")).unwrap();
        db.set_site_icon("b.example", Some("/icon/b")).unwrap();
        db.set_site_icon("none.example", None).unwrap();
        assert!(db.has_no_icon("none.example", 0).unwrap());
        assert!(!db.has_no_icon("none.example", i64::MAX).unwrap(), "it may be asked again");
        assert!(!db.has_no_icon("a.example", 0).unwrap());
        // A failed attempt does not take away what is there.
        db.set_site_icon("a.example", None).unwrap();
        let stay = HashSet::from(["a.example".to_string()]);
        db.forget_site_icons(Some(i64::MAX), &stay).unwrap();
        assert_eq!(db.list_site_icons().unwrap().len(), 2);
        db.tidy_site_icons(2, &stay).unwrap();
        assert_eq!(db.site_icons_since(0).unwrap().len(), 3);
        db.forget_site_icons(None, &stay).unwrap();
        assert_eq!(db.list_site_icons().unwrap(), [("a.example".to_string(), "/icon/a".to_string())]);
        assert_eq!(db.site_icons_since(1).unwrap(), [], "nothing tells when it was open");
        db.set_site_icon("c.example", Some("/icon/c")).unwrap();
        db.tidy_site_icons(0, &stay).unwrap();
        assert_eq!(db.list_site_icons().unwrap().len(), 1);
    }

    #[test]
    fn bookmarks_crud_works() {
        let db = Storage::open_in_memory().unwrap();
        assert!(!db.is_bookmarked("https://rust-lang.org").unwrap());

        let bm = db
            .add_bookmark("Rust", "https://rust-lang.org", Some("Dev"))
            .unwrap();
        assert_eq!(bm.title, "Rust");
        assert_eq!(bm.folder, "Dev");
        assert!(db.is_bookmarked("https://rust-lang.org").unwrap());

        // Upsert same URL updates title without duplicating
        let bm2 = db
            .add_bookmark("Rust Lang", "https://rust-lang.org", None)
            .unwrap();
        assert_eq!(bm2.id, bm.id);
        assert_eq!(bm2.title, "Rust Lang");
        assert_eq!(db.list_bookmarks().unwrap().len(), 1);

        assert!(db.remove_bookmark(bm.id).unwrap());
        assert!(!db.is_bookmarked("https://rust-lang.org").unwrap());
        assert!(db.list_bookmarks().unwrap().is_empty());
    }

    #[test]
    fn bookmarks_stay_where_they_are_put() {
        let db = Storage::open_in_memory().unwrap();
        let add = |name: &str| db.add_bookmark(name, &format!("https://{name}.example/"), None).unwrap().id;
        let [a, b, c] = ["a", "b", "c"].map(add);
        let bar = || db.list_bookmarks().unwrap().iter().rev().map(|b| b.title.clone()).collect::<String>();
        assert_eq!(bar(), "abc");
        assert!(db.move_bookmark(c, None).unwrap());
        assert_eq!(bar(), "cab");
        assert!(db.move_bookmark(c, Some(a)).unwrap());
        assert_eq!(bar(), "acb");
        assert!(db.move_bookmark(a, Some(b)).unwrap());
        add("d");
        assert_eq!(bar(), "cbad");
        assert!(!db.move_bookmark(99, None).unwrap());
    }

    #[test]
    fn bookmarks_from_before_there_was_an_order_keep_theirs() {
        let db = Storage::open_in_memory().unwrap();
        db.conn
            .execute_batch(
                "ALTER TABLE bookmarks DROP COLUMN position;
                 INSERT INTO bookmarks (title, url, created_at) VALUES ('b', 'b', 2), ('a', 'a', 1), ('c', 'c', 2);
                 PRAGMA user_version = 8;",
            )
            .unwrap();
        db.migrate().unwrap();
        db.add_bookmark("d", "d", None).unwrap();
        let titles: Vec<_> = db.list_bookmarks().unwrap().into_iter().map(|b| b.title).collect();
        assert_eq!(titles, ["d", "c", "b", "a"]);
    }

    /// Titles of the visits that match, newest first.
    fn found(db: &Storage, text: &str) -> Vec<String> {
        let query = HistoryQuery { text: text.to_string(), limit: 50, ..HistoryQuery::default() };
        db.find_visits(&query).unwrap().into_iter().map(|e| e.title).collect()
    }

    #[test]
    fn a_page_is_listed_once_for_each_day() {
        let db = Storage::open_in_memory().unwrap();
        let noon = 1_790_000_000 / 86_400 * 86_400 + 43_200;
        db.record_visit_at("GitHub", "https://github.com/", noon).unwrap();
        db.record_visit_at("GitHub Home", "https://github.com/", noon + 60).unwrap();
        db.record_visit_at("Docs.rs", "https://docs.rs/", noon + 120).unwrap();
        db.record_visit_at("GitHub Home", "https://github.com/", noon + 86_400).unwrap();
        assert_eq!(found(&db, ""), ["GitHub Home", "Docs.rs", "GitHub Home"]);

        let recent = db.recent_pages(20).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!((recent[0].title.as_str(), recent[0].visit_count), ("GitHub Home", 3));

        // Page by page, and within a time.
        let first = HistoryQuery { limit: 1, ..HistoryQuery::default() };
        let one = db.find_visits(&first).unwrap().remove(0);
        let next = HistoryQuery { before: Some((one.last_visited_at, one.id)), ..first.clone() };
        assert_eq!(db.find_visits(&next).unwrap()[0].title, "Docs.rs");
        let day = HistoryQuery { until: Some(noon + 100), limit: 9, ..HistoryQuery::default() };
        assert_eq!(db.find_visits(&day).unwrap().len(), 1);

        // Without its last visit, the page counts as visited the day before.
        db.delete_visits(&[one.id]).unwrap();
        assert_eq!(found(&db, ""), ["Docs.rs", "GitHub Home"]);
        assert_eq!(db.recent_pages(20).unwrap()[0].title, "Docs.rs");
        db.clear_history(Some(noon + 100)).unwrap();
        assert_eq!(found(&db, ""), ["GitHub Home"]);
        db.clear_history(None).unwrap();
        assert!(found(&db, "").is_empty() && db.recent_pages(20).unwrap().is_empty());
    }

    #[test]
    fn history_is_searched_by_words_and_sites() {
        let db = Storage::open_in_memory().unwrap();
        db.record_visit("Loading", "https://doc.rust-lang.org/Book/").unwrap();
        db.rename_page("https://doc.rust-lang.org/Book/", "The Rust Book").unwrap();
        db.record_visit("100% pure", "https://example.org/a_b").unwrap();
        db.record_visit("My site", "http://localhost:3000/x").unwrap();
        db.record_visit("Not that site", "https://rust-lang.org.example.com/").unwrap();
        assert_eq!(found(&db, "book RUST"), ["The Rust Book"]);
        assert_eq!(found(&db, "/book/"), ["The Rust Book"]);
        assert_eq!(found(&db, "0%"), ["100% pure"]);
        assert_eq!(found(&db, "site:rust-lang.org"), ["The Rust Book"]);
        assert_eq!(found(&db, "site:doc.rust-lang.org book"), ["The Rust Book"]);
        assert_eq!(found(&db, "site:localhost"), ["My site"]);
        assert!(found(&db, "site:rust-lang.org pure").is_empty());
        assert_eq!(db.autocomplete("rUsT", 5).unwrap().len(), 2);
    }

    #[test]
    fn history_from_before_the_visits_is_taken_over() {
        let db = Storage::open_in_memory().unwrap();
        db.record_visit("Old", "https://old.example/").unwrap();
        db.conn.execute_batch("DELETE FROM visits; PRAGMA user_version = 5;").unwrap();
        db.init_schema().unwrap();
        assert_eq!(found(&db, ""), ["Old"]);
    }

    #[test]
    fn frequent_pages_come_back_most_visited_first() {
        let db = Storage::open_in_memory().unwrap();
        db.record_visit("Once", "https://once.example").unwrap();
        for _ in 0..3 {
            db.record_visit("Often", "https://often.example").unwrap();
        }
        let list = db.list_frequent(5).unwrap();
        assert_eq!(list[0].url, "https://often.example");
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn session_roundtrips_and_clears_without_touching_settings() {
        let db = Storage::open_in_memory().unwrap();
        assert!(db.get_session().unwrap().is_empty());
        let session = vec![SessionWindow {
            tabs: vec![crate::types::SessionTab {
                url: "https://example.com/".to_string(),
                title: "Example".to_string(),
                favicon: None,
                is_pinned: false,
                is_locked: true,
                group: Some(GroupId(3)),
            }],
            active: 0,
            groups: vec![TabGroup {
                id: GroupId(3),
                name: "Reading".to_string(),
                color: "tide".to_string(),
                collapsed: true,
            }],
            splits: Vec::new(),
        }];
        db.save_session(&session).unwrap();
        assert_eq!(db.get_session().unwrap(), session);

        db.save_settings(&AppSettings::default()).unwrap();
        db.clear_session().unwrap();
        assert!(db.get_session().unwrap().is_empty());
        assert_eq!(db.get_settings().unwrap(), AppSettings::default());
    }

    #[test]
    fn autocomplete_merges_and_ranks_bookmarks_and_history() {
        let db = Storage::open_in_memory().unwrap();
        db.add_bookmark("Brave Search", "https://search.brave.com", None)
            .unwrap();
        db.record_visit("Brave Browser", "https://brave.com")
            .unwrap();
        for _ in 0..5 {
            db.record_visit("Brave Browser", "https://brave.com")
                .unwrap();
        }
        db.record_visit("Some Blog about Brave", "https://example.org/brave")
            .unwrap();
        // Also visit the bookmarked URL to ensure deduplication keeps Bookmark source
        db.record_visit("Brave Search", "https://search.brave.com")
            .unwrap();

        let results = db.autocomplete("brave", 10).unwrap();
        assert_eq!(results.len(), 3);
        // No duplicate URLs
        let urls: Vec<&str> = results.iter().map(|r| r.url.as_str()).collect();
        assert!(urls.contains(&"https://brave.com"));
        assert!(urls.contains(&"https://search.brave.com"));
        assert!(urls.contains(&"https://example.org/brave"));

        let bm_entry = results
            .iter()
            .find(|r| r.url == "https://search.brave.com")
            .unwrap();
        assert_eq!(bm_entry.source, AutocompleteSource::Bookmark);

        // Domain-prefix / high-frequency matches outrank buried path match
        assert_eq!(results.last().unwrap().url, "https://example.org/brave");
    }

    #[test]
    fn site_rules_are_kept_and_old_switches_become_levels() {
        let db = Storage::open_in_memory().unwrap();
        let rule = SiteRule { level: Some(Level::Strict), block_scripts: true, allow_http: true, ..SiteRule::default() };
        db.set_site_rule("Example.COM", rule).unwrap();
        assert_eq!(db.list_site_rules().unwrap(), [("example.com".to_string(), rule)]);
        db.set_site_rule("example.com", SiteRule::default()).unwrap();
        assert!(db.list_site_rules().unwrap().is_empty());

        // As 0.6 left it.
        db.conn
            .execute_batch(
                "DROP TABLE shields_exceptions;
                 CREATE TABLE shields_exceptions (domain TEXT PRIMARY KEY,
                    shields_enabled INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL);
                 INSERT INTO shields_exceptions VALUES ('off.example', 0, 1), ('on.example', 1, 1);
                 PRAGMA user_version = 6;",
            )
            .unwrap();
        db.migrate().unwrap();
        let off = SiteRule { level: Some(Level::Off), ..SiteRule::default() };
        assert_eq!(db.list_site_rules().unwrap(), [("off.example".to_string(), off)]);
    }

    #[test]
    fn stats_increment_and_settings_roundtrip() {
        let db = Storage::open_in_memory().unwrap();
        assert_eq!(db.get_stats().unwrap(), ShieldStats::default());

        // Zero-delta fast path returns existing stats without mutating
        let s0 = db.increment_stats(0, 0, 0).unwrap();
        assert_eq!(s0, ShieldStats::default());

        let s1 = db.increment_stats(3, 2, 1).unwrap();
        assert_eq!(s1.total_blocked, 5);
        assert_eq!(s1.ads_blocked, 3);
        assert_eq!(s1.trackers_blocked, 2);
        assert_eq!(s1.https_upgrades, 1);

        let s2 = db.increment_stats(1, 0, 2).unwrap();
        assert_eq!(s2.total_blocked, 6);
        assert_eq!(s2.ads_blocked, 4);
        assert_eq!(s2.trackers_blocked, 2);
        assert_eq!(s2.https_upgrades, 3);

        let mut settings = db.get_settings().unwrap();
        assert_eq!(settings.search_engine, SearchEngine::Google);

        settings.search_engine = SearchEngine::Brave;
        settings.max_loaded_tabs = 15;
        db.save_settings(&settings).unwrap();

        let reloaded = db.get_settings().unwrap();
        assert_eq!(reloaded, settings);
    }

    #[test]
    fn open_file_db_applies_pragmas_cleanly() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "brave_rust_storage_test_{}",
            std::process::id()
        ));
        let db_path = tmp_dir.join("test.db");
        let db = Storage::open(&db_path).unwrap();

        let journal_mode: String = db
            .conn
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        assert_eq!(journal_mode.to_ascii_lowercase(), "wal");

        let cache_size: i64 = db
            .conn
            .pragma_query_value(None, "cache_size", |row| row.get(0))
            .unwrap();
        assert_eq!(cache_size, -4000);

        let stats = db.increment_stats(2, 1, 1).unwrap();
        assert_eq!(stats.total_blocked, 3);

        drop(db);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn downloads_permissions_and_named_sessions_round_trip() {
        let db = Storage::open_in_memory().unwrap();
        let mut item = DownloadItem {
            id: 7,
            filename: "a.pdf".to_string(),
            url: "https://example.com/a.pdf".to_string(),
            save_path: r"C:\nowhere\a.pdf".to_string(),
            received_bytes: 5,
            total_bytes: 10,
            state: DownloadState::InProgress,
            note: None,
            category: "documents".to_string(),
            added_at: 100,
            exists: false,
            bytes_per_second: 9,
            seconds_left: Some(1),
            connections: 0,
            open_when_done: false,
        };
        db.save_download(&item).unwrap();
        let found = db.list_downloads().unwrap().remove(0);
        assert_eq!(found.state, DownloadState::Failed, "it cannot still be running");
        assert_eq!((found.category.as_str(), found.filename.as_str()), ("documents", "a.pdf"));
        item.state = DownloadState::Completed;
        db.save_download(&item).unwrap();
        let found = db.list_downloads().unwrap();
        assert_eq!((found.len(), found[0].state), (1, DownloadState::Completed));
        db.delete_download(7).unwrap();
        assert!(db.list_downloads().unwrap().is_empty());

        let site = "https://meet.example";
        db.set_site_permission(site, "camera", Some(false)).unwrap();
        db.set_site_permission(site, "camera", Some(true)).unwrap();
        let all = db.list_site_permissions().unwrap();
        assert_eq!((all.len(), all[0].allowed), (1, true));
        db.set_site_permission(site, "camera", None).unwrap();
        assert!(db.list_site_permissions().unwrap().is_empty());

        let windows: Vec<SessionWindow> = serde_json::from_value(serde_json::json!([
            {"tabs": [{"url": "https://a.example/", "title": "A"}]},
        ]))
        .unwrap();
        db.add_saved_session("Trip", &windows).unwrap();
        let saved = db.list_saved_sessions().unwrap().remove(0);
        assert_eq!((saved.name.as_str(), saved.tabs, saved.windows), ("Trip", 1, 1));
        assert_eq!(db.get_saved_session(saved.id).unwrap(), windows);
        db.delete_saved_session(saved.id).unwrap();
        assert!(db.list_saved_sessions().unwrap().is_empty());
    }

    #[test]
    fn legacy_settings_json_backwards_compat_and_unpacked_extensions_crud() {
        let db = Storage::open_in_memory().unwrap();

        // Simulate a legacy DB row written before Round 9 fields existed
        let legacy_json = r#"{"search_engine":{"kind":"brave"},"https_upgrade_enabled":true,"shields_enabled_default":true,"memory_saver_enabled":true,"suspend_after_secs":60,"unload_after_secs":300,"max_loaded_tabs":4}"#;
        db.conn
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)",
                params![SETTINGS_KEY, legacy_json],
            )
            .unwrap();

        let loaded = db.get_settings().unwrap();
        assert_eq!(loaded.search_engine, SearchEngine::Brave);
        // Settings from before 0.4 move to its look once.
        assert_eq!(loaded.wallpaper_preset, "silk");
        assert_eq!(loaded.custom_wallpaper_file, None);
        assert_eq!(loaded.wallpaper_dim, 30);
        assert_eq!(loaded.theme, "system");
        assert_eq!(loaded.tab_layout, "top");
        assert_eq!(loaded.max_loaded_tabs, 6);
        assert_eq!(loaded.startup_mode, "newtab");
        assert_eq!(loaded.zoom_percent, 100);
        assert_eq!(loaded.enabled_builtin_extensions, vec!["cookie-blocker"]);

        // Unpacked extensions CRUD
        assert!(db.list_unpacked_extensions().unwrap().is_empty());
        db.upsert_unpacked_extension(r"C:\ext\ublock", true).unwrap();
        db.upsert_unpacked_extension(r"C:\ext\darkreader", false)
            .unwrap();
        assert_eq!(
            db.list_unpacked_extensions().unwrap(),
            vec![
                (r"C:\ext\darkreader".to_string(), false),
                (r"C:\ext\ublock".to_string(), true),
            ]
        );

        assert!(db
            .set_unpacked_extension_enabled(r"C:\ext\darkreader", true)
            .unwrap());
        assert_eq!(
            db.list_unpacked_extensions().unwrap()[0],
            (r"C:\ext\darkreader".to_string(), true)
        );

        assert!(db.remove_unpacked_extension(r"C:\ext\ublock").unwrap());
        assert_eq!(db.list_unpacked_extensions().unwrap().len(), 1);
    }
}
