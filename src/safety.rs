//! A second copy of what the user would miss most, and what to do when the database is
//! damaged. The copy has bookmarks, passwords (sealed as ever), settings and rules, but
//! nothing about where the user has been.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, Error, ErrorCode, OpenFlags};

use crate::storage::Storage;

const COPY_EVERY: Duration = Duration::from_secs(20 * 60 * 60);
const KEEP_DAMAGED: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// What happened to the data at this start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repair {
    /// The copy took the place of the damaged database.
    FromCopy,
    /// There was no copy, so it starts empty.
    Empty,
}

impl Repair {
    pub fn message(self) -> &'static str {
        match self {
            Self::FromCopy => "Your data was damaged. Bookmarks, passwords and settings are back from a safety copy",
            Self::Empty => "Your data was damaged and could not be read. The old file is kept for 30 days",
        }
    }
}

fn beside(db: &Path, ending: &str) -> PathBuf {
    let mut name = db.as_os_str().to_owned();
    name.push(ending);
    name.into()
}

fn copy_of(db: &Path) -> PathBuf {
    beside(db, ".copy")
}

fn damaged(db: &Path) -> PathBuf {
    beside(db, ".damaged")
}

/// The next start has to repair the database.
fn mark(db: &Path) -> PathBuf {
    beside(db, ".repair")
}

fn is_damage(error: &Error) -> bool {
    matches!(error.sqlite_error_code(), Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase))
}

/// Open the database, and mend it first when it is damaged.
pub fn open(db: &Path) -> rusqlite::Result<(Storage, Option<Repair>)> {
    if !mark(db).exists() {
        match Storage::open(db) {
            Ok(storage) => return Ok((storage, None)),
            Err(e) if is_damage(&e) => crate::log_error!("the database is damaged: {e}"),
            Err(e) => return Err(e),
        }
    }
    for ending in ["", "-wal", "-shm"] {
        let (from, to) = (beside(db, ending), beside(&damaged(db), ending));
        let _ = fs::remove_file(&to);
        if fs::rename(&from, to).is_err() {
            let _ = fs::remove_file(from);
        }
    }
    let _ = fs::remove_file(mark(db));
    let copy = copy_of(db);
    let is_good = copy.exists() && look(&copy).and_then(|c| check(&c)).is_ok();
    let repair = match is_good && fs::copy(copy, db).is_ok() {
        true => Repair::FromCopy,
        false => Repair::Empty,
    };
    Storage::open(db).map(|storage| (storage, Some(repair)))
}

fn look(db: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(conn)
}

/// Read all of it, to find damage where nobody has looked yet.
fn check(conn: &Connection) -> rusqlite::Result<()> {
    let answer: String = conn.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if answer == "ok" {
        Ok(())
    } else {
        let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT);
        Err(Error::SqliteFailure(code, Some(answer)))
    }
}

fn is_older(path: &Path, than: Duration) -> bool {
    let changed = fs::metadata(path).and_then(|m| m.modified());
    changed.map_or(true, |at| SystemTime::now().duration_since(at).is_ok_and(|age| age > than))
}

/// Once a day: see that the database is sound, and copy it. Takes its own connection,
/// so it can run beside everything else.
pub fn keep_copy(db: &Path) {
    let old = damaged(db);
    if old.exists() && is_older(&old, KEEP_DAMAGED) {
        forget_damaged(db);
    }
    if !is_older(&copy_of(db), COPY_EVERY) {
        return;
    }
    match make_copy(db) {
        Ok(()) => {}
        Err(e) if is_damage(&e) => {
            crate::log_error!("the database is damaged and will be mended at the next start: {e}");
            let _ = fs::write(mark(db), "");
        }
        Err(e) => crate::log_error!("no safety copy could be made: {e}"),
    }
}

fn make_copy(db: &Path) -> rusqlite::Result<()> {
    let fresh = beside(db, ".copy.new");
    let _ = fs::remove_file(&fresh);
    let conn = look(db)?;
    check(&conn)?;
    conn.execute("VACUUM INTO ?1", [fresh.to_string_lossy()])?;
    drop(conn);
    let made = look(&fresh).and_then(|copy| {
        copy.execute_batch(
            "PRAGMA secure_delete = ON;
             DELETE FROM history; DELETE FROM visits; DELETE FROM downloads;
             DELETE FROM settings WHERE key = 'last_session';
             VACUUM;",
        )
    });
    if made.is_err() || fs::rename(&fresh, copy_of(db)).is_err() {
        let _ = fs::remove_file(&fresh);
    }
    made
}

/// The user deleted something, which must not come back. The next day brings a new copy.
pub fn forget_copy(db: &Path) {
    let _ = fs::remove_file(copy_of(db));
    forget_damaged(db);
}

/// It has the history that was there at the time.
pub fn forget_damaged(db: &Path) {
    for ending in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(beside(&damaged(db), ending));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database(name: &str) -> (PathBuf, PathBuf) {
        let folder = std::env::temp_dir().join(format!("brave-rust-safety-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        (folder.join("browser.db"), folder)
    }

    fn fill(db: &Path) {
        let storage = Storage::open(db).unwrap();
        storage.add_bookmark("Kept", "https://kept.example/", None).unwrap();
        storage.record_visit("Been there", "https://secret.example/").unwrap();
    }

    #[test]
    fn damage_is_mended_from_the_copy() {
        let (db, folder) = database("mend");
        fill(&db);
        keep_copy(&db);
        let copy = fs::read(copy_of(&db)).unwrap();
        assert!(!String::from_utf8_lossy(&copy).contains("secret.example"), "no history in the copy");

        for ending in ["-wal", "-shm"] {
            let _ = fs::remove_file(beside(&db, ending));
        }
        fs::write(&db, vec![0x55; 40_000]).unwrap();
        let (storage, repair) = open(&db).unwrap();
        assert_eq!(repair, Some(Repair::FromCopy));
        assert!(storage.is_bookmarked("https://kept.example/").unwrap());
        assert!(damaged(&db).exists());
        drop(storage);
        assert_eq!(open(&db).unwrap().1, None, "all is well again");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn starts_empty_without_a_copy() {
        let (db, folder) = database("empty");
        fs::write(&db, "this is not a database, and long enough to be looked at as one").unwrap();
        let (storage, repair) = open(&db).unwrap();
        assert_eq!(repair, Some(Repair::Empty));
        assert!(!storage.is_bookmarked("https://kept.example/").unwrap());
        drop(storage);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn hidden_damage_is_found_and_never_copied() {
        let (db, folder) = database("hidden");
        fill(&db);
        keep_copy(&db);
        let good = fs::read(copy_of(&db)).unwrap();
        // Everything behind the first pages, while the file still opens.
        let conn = look(&db).unwrap();
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE;").unwrap();
        drop(conn);
        let mut bytes = fs::read(&db).unwrap();
        for byte in bytes.iter_mut().skip(3 * 4096) {
            *byte = 0xAA;
        }
        fs::write(&db, bytes).unwrap();
        assert!(is_damage(&make_copy(&db).unwrap_err()));
        assert_eq!(fs::read(copy_of(&db)).unwrap(), good);
        fs::write(mark(&db), "").unwrap();
        assert_eq!(open(&db).unwrap().1, Some(Repair::FromCopy));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_was_deleted_stays_deleted() {
        let (db, folder) = database("forget");
        fill(&db);
        keep_copy(&db);
        assert!(copy_of(&db).exists());
        forget_copy(&db);
        assert!(!copy_of(&db).exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
