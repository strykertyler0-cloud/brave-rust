//! Versions 0.5 and 0.6 could keep several profiles, each in a folder of its own.
//! There is one now. What the others held is copied into it once; their folders stay
//! as they were until the user has them deleted.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::instance;
use crate::storage::Storage;
use crate::types::FormerProfile;

const REGISTRY_FILE: &str = "profiles.json";
const FOLDER: &str = "profiles";

#[derive(Deserialize)]
struct Entry {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct Registry {
    profiles: Vec<Entry>,
}

/// The folders of former profiles in `root`, with their names.
fn folders(root: &Path) -> Vec<(String, PathBuf)> {
    let parent = root.join(FOLDER);
    let Ok(entries) = fs::read_dir(&parent) else {
        return Vec::new();
    };
    let names: BTreeMap<String, String> = fs::read(root.join(REGISTRY_FILE))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Registry>(&raw).ok())
        .map(|r| r.profiles.into_iter().map(|p| (p.id, p.name)).collect())
        .unwrap_or_default();
    let mut found: Vec<_> = entries
        .flatten()
        // A link could lead out of the data folder.
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            (names.get(&id).cloned().unwrap_or(id), e.path())
        })
        .collect();
    found.sort();
    found
}

/// The folders in which a browser of this or an earlier version may be running.
pub fn all_folders(root: &Path) -> Vec<PathBuf> {
    let former = folders(root).into_iter().map(|(_, path)| path);
    std::iter::once(root.to_path_buf()).chain(former).collect()
}

fn id_of(folder: &Path) -> String {
    folder.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Bring over what has not been yet. Returns the names of the profiles that were.
pub fn merge(root: &Path, storage: &Storage) -> Vec<String> {
    let folders = folders(root);
    if folders.is_empty() {
        return Vec::new();
    }
    let done = storage.merged_profiles().unwrap_or_default();
    let mut merged = Vec::new();
    for (name, folder) in folders {
        let (id, db) = (id_of(&folder), folder.join("brave-rust.db"));
        // One that is still open in the version before has its turn at the next start.
        if done.contains(&id) || !db.is_file() || !instance::dismiss(&folder) {
            continue;
        }
        match bring_over(root, storage, &id, &name, &folder, &db) {
            Ok(()) => merged.push(name),
            Err(e) => crate::log_error!("the profile {id} could not be brought over: {e}"),
        }
    }
    merged
}

fn bring_over(root: &Path, storage: &Storage, id: &str, name: &str, folder: &Path, db: &Path) -> Result<(), String> {
    // Opening it brings its tables up to date.
    let old = Storage::open(db).map_err(|e| e.to_string())?;
    let mut extensions = Vec::new();
    for (path, _) in old.list_unpacked_extensions().map_err(|e| e.to_string())? {
        extensions.push(bring_extension(root, folder, Path::new(&path)).map_err(|e| e.to_string())?);
    }
    drop(old);
    storage.merge_from(db, id, name, &extensions).map_err(|e| e.to_string())
}

/// Copy an extension that lives in the old folder. Returns where it is now.
fn bring_extension(root: &Path, folder: &Path, path: &Path) -> io::Result<String> {
    let parent = root.join("extensions");
    let Ok(inside) = path.strip_prefix(folder.join("extensions")) else {
        return Ok(path.to_string_lossy().into_owned());
    };
    let target = parent.join(inside);
    if !target.exists() {
        let half = parent.join(format!(".{}", id_of(path)));
        let _ = fs::remove_dir_all(&half);
        copy_folder(path, &half)?;
        fs::rename(&half, &target)?;
    }
    Ok(target.to_string_lossy().into_owned())
}

fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn size_of(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => size_of(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// What is left on the disk of former profiles. `merged` holds the ids of those that
/// were brought over.
pub fn describe(root: &Path, merged: &[String]) -> Vec<FormerProfile> {
    let folders = folders(root).into_iter();
    folders
        .map(|(name, folder)| FormerProfile {
            name,
            is_merged: merged.contains(&id_of(&folder)),
            bytes: size_of(&folder),
        })
        .collect()
}

/// Delete the old folders of the profiles that were brought over.
pub fn delete(root: &Path, merged: &[String]) -> Result<(), String> {
    for (name, folder) in folders(root) {
        if !merged.contains(&id_of(&folder)) {
            continue;
        }
        if !instance::dismiss(&folder) {
            return Err(format!("{name} is still open in the version before. Close it first"));
        }
        fs::remove_dir_all(&folder)
            .map_err(|_| "Some of the files are still in use. Try again shortly".to_string())?;
    }
    if folders(root).is_empty() {
        let _ = fs::remove_dir(root.join(FOLDER));
        let _ = fs::remove_file(root.join(REGISTRY_FILE));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::passwords::{decrypt, SealedLogin};
    use crate::shields::rules::{Level, SiteRule};

    #[test]
    fn a_former_profile_is_brought_over_once_and_loses_nothing() {
        let root = std::env::temp_dir().join(format!("brave_rust_former_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let folder = root.join("profiles").join("work-1");
        let ext = folder.join("extensions").join("abc");
        fs::create_dir_all(&ext).unwrap();
        fs::write(ext.join("manifest.json"), "{}").unwrap();
        fs::write(
            root.join(REGISTRY_FILE),
            r#"{"last_used":"work-1","profiles":[{"id":"default","name":"Personal"},{"id":"work-1","name":"Work"}]}"#,
        )
        .unwrap();
        let login = |user: &str, word: &str| SealedLogin::new("https://a.com".into(), user.into(), word, "").unwrap();

        let old = Storage::open(&folder.join("brave-rust.db")).unwrap();
        old.add_bookmark("Both", "https://both.com", None).unwrap();
        old.add_bookmark("Work", "https://work.com", None).unwrap();
        old.record_visit("Both", "https://both.com").unwrap();
        old.save_logins(&[login("ada", "other"), login("bob", "same"), login("cy", "new")]).unwrap();
        old.set_site_permission("https://a.com", "camera", Some(true)).unwrap();
        old.set_site_permission("https://a.com", "microphone", Some(false)).unwrap();
        old.set_site_rule("a.com", SiteRule { level: Some(Level::Off), ..SiteRule::default() }).unwrap();
        old.upsert_unpacked_extension(&ext.to_string_lossy(), true).unwrap();
        drop(old);

        let new = Storage::open(&root.join("brave-rust.db")).unwrap();
        new.add_bookmark("Mine", "https://both.com", None).unwrap();
        new.record_visit("Both", "https://both.com").unwrap();
        new.save_logins(&[login("ada", "mine"), login("bob", "same")]).unwrap();

        assert_eq!(merge(&root, &new), ["Work"]);
        assert!(merge(&root, &new).is_empty(), "a second start must not add it again");

        let bookmarks = new.list_bookmarks().unwrap();
        assert_eq!(bookmarks.len(), 2);
        assert!(bookmarks.iter().any(|b| b.title == "Mine"));
        assert_eq!(new.recent_pages(9).unwrap()[0].visit_count, 2);
        let word = |user: &str| new.find_login("https://a.com", user).unwrap().and_then(|s| decrypt(&s));
        assert_eq!(word("ada").as_deref(), Some("mine"));
        assert_eq!(word("ada (Work)").as_deref(), Some("other"));
        assert_eq!(word("bob").as_deref(), Some("same"));
        assert_eq!(word("bob (Work)"), None);
        assert_eq!(word("cy").as_deref(), Some("new"));
        // What was blocked stays blocked. What was allowed is asked again.
        let permissions = new.list_site_permissions().unwrap();
        assert!(permissions.len() == 1 && permissions[0].kind == "microphone");
        assert!(new.list_site_rules().unwrap().is_empty());
        // An extension waits until it is switched on here.
        let moved = root.join("extensions").join("abc");
        assert_eq!(new.list_unpacked_extensions().unwrap(), [(moved.to_string_lossy().into_owned(), false)]);
        assert!(moved.join("manifest.json").is_file());

        let done = new.merged_profiles().unwrap();
        assert!(folder.exists() && describe(&root, &done)[0].is_merged);
        delete(&root, &done).unwrap();
        assert!(!root.join("profiles").exists());
        drop(new);
        let _ = fs::remove_dir_all(&root);
    }
}
