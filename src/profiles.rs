//! Browser profiles. Each is a folder of its own holding a complete browser: its
//! database, settings, cookies, cache and extensions. Each also runs as a process of
//! its own, so no code path exists through which one could read another's data.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::instance;

const REGISTRY_FILE: &str = "profiles.json";
const FOLDER: &str = "profiles";
/// The profile that lives in the data folder itself, as in versions before 0.5.
pub const DEFAULT_ID: &str = "default";
const MAX_NAME: usize = 32;
const MAX_PROFILES: usize = 24;
const AVATARS: [&str; 9] = [
    "letter", "home", "work", "study", "game", "music", "code", "travel", "shop",
];
const COLORS: [&str; 8] = [
    "iris", "oxide", "amber", "fern", "tide", "plum", "rose", "slate",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub avatar: String,
    #[serde(default)]
    pub color: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct File {
    last_used: String,
    profiles: Vec<Profile>,
}

/// The list of profiles in `root`. It is read afresh each time, because another
/// profile's process may have changed it.
#[derive(Debug, Clone)]
pub struct Registry {
    root: PathBuf,
}

impl Registry {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    pub fn data_dir(&self, id: &str) -> PathBuf {
        if id == DEFAULT_ID {
            self.root.clone()
        } else {
            self.root.join(FOLDER).join(id)
        }
    }

    pub fn list(&self) -> Vec<Profile> {
        self.read().profiles
    }

    pub fn get(&self, id: &str) -> Option<Profile> {
        self.list().into_iter().find(|p| p.id == id)
    }

    pub fn last_used(&self) -> String {
        let file = self.read();
        if file.profiles.iter().any(|p| p.id == file.last_used) {
            file.last_used
        } else {
            DEFAULT_ID.to_string()
        }
    }

    pub fn set_last_used(&self, id: &str) {
        let mut file = self.read();
        if file.last_used != id {
            file.last_used = id.to_string();
            if let Err(err) = self.write(&file) {
                crate::log_error!("could not remember the profile in use: {err}");
            }
        }
    }

    pub fn create(&self, name: &str, avatar: &str, color: &str) -> Result<Profile, String> {
        let mut file = self.read();
        if file.profiles.len() >= MAX_PROFILES {
            return Err(format!("You can have up to {MAX_PROFILES} profiles"));
        }
        let profile = Profile {
            id: self.free_id(&file, name),
            ..clean(name, avatar, color)?
        };
        fs::create_dir_all(self.data_dir(&profile.id))
            .map_err(|e| format!("Could not create the profile folder: {e}"))?;
        file.profiles.push(profile.clone());
        self.write(&file)
            .map_err(|e| format!("Could not save the profile: {e}"))?;
        Ok(profile)
    }

    pub fn update(&self, id: &str, name: &str, avatar: &str, color: &str) -> Result<(), String> {
        let mut file = self.read();
        let profile = file
            .profiles
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("That profile no longer exists")?;
        *profile = Profile {
            id: id.to_string(),
            ..clean(name, avatar, color)?
        };
        self.write(&file)
            .map_err(|e| format!("Could not save the profile: {e}"))
    }

    /// Delete a profile and everything in it.
    pub fn delete(&self, id: &str) -> Result<(), String> {
        if id == DEFAULT_ID {
            return Err("The first profile cannot be deleted".to_string());
        }
        let mut file = self.read();
        let Some(at) = file.profiles.iter().position(|p| p.id == id) else {
            return Err("That profile no longer exists".to_string());
        };
        let dir = self.data_dir(id);
        if instance::is_running(&dir) {
            return Err("Close that profile's windows first".to_string());
        }
        match fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err("Some of its files are still in use. Try again shortly".into()),
        }
        file.profiles.remove(at);
        self.write(&file)
            .map_err(|e| format!("Could not save the list of profiles: {e}"))
    }

    fn read(&self) -> File {
        let mut file = fs::read(self.root.join(REGISTRY_FILE))
            .ok()
            .and_then(|raw| serde_json::from_slice::<File>(&raw).ok())
            .unwrap_or_else(|| File {
                last_used: DEFAULT_ID.to_string(),
                profiles: Vec::new(),
            });
        // The names become folders, so nothing else may get through.
        file.profiles.retain(|p| is_valid_id(&p.id));
        if !file.profiles.iter().any(|p| p.id == DEFAULT_ID) {
            let first = Profile {
                id: DEFAULT_ID.to_string(),
                name: "Personal".to_string(),
                avatar: AVATARS[0].to_string(),
                color: COLORS[0].to_string(),
            };
            file.profiles.insert(0, first);
        }
        file
    }

    fn write(&self, file: &File) -> io::Result<()> {
        write_atomically(
            &self.root.join(REGISTRY_FILE),
            &serde_json::to_vec_pretty(file)?,
        )
    }

    fn free_id(&self, file: &File, name: &str) -> String {
        let slug: String = name
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(16)
            .collect::<String>()
            .to_ascii_lowercase();
        let slug = if slug.is_empty() { "profile" } else { &slug };
        (1..)
            .map(|n| format!("{slug}-{n}"))
            .find(|id| !file.profiles.iter().any(|p| p.id == *id) && !self.data_dir(id).exists())
            .unwrap_or_default()
    }
}

pub fn is_valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn clean(name: &str, avatar: &str, color: &str) -> Result<Profile, String> {
    let name: String = name.trim().chars().take(MAX_NAME).collect();
    if name.is_empty() {
        return Err("Give the profile a name".to_string());
    }
    let known = |list: &[&str], value: &str| {
        let found = list.iter().find(|v| **v == value).unwrap_or(&list[0]);
        (*found).to_string()
    };
    Ok(Profile {
        id: String::new(),
        name,
        avatar: known(&AVATARS, avatar),
        color: known(&COLORS, color),
    })
}

/// Replace `path` in one step, so a crash leaves the old file or the new one.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_have_separate_folders_and_survive_reloading() {
        let root = std::env::temp_dir().join(format!("brave_rust_profiles_{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let reg = Registry::new(&root);
        assert_eq!(reg.list().len(), 1);
        assert_eq!(reg.data_dir(DEFAULT_ID), root);

        let work = reg.create(" Work ", "work", "tide").unwrap();
        let twin = reg.create("Work", "bogus", "bogus").unwrap();
        assert_eq!((work.id.as_str(), twin.id.as_str()), ("work-1", "work-2"));
        assert_eq!((work.name.as_str(), twin.avatar.as_str()), ("Work", "letter"));
        assert_ne!(reg.data_dir(&work.id), reg.data_dir(&twin.id));

        reg.set_last_used("work-1");
        reg.update("work-1", "Office", "code", "fern").unwrap();
        let again = Registry::new(&root);
        assert_eq!(again.last_used(), "work-1");
        assert_eq!(again.get("work-1").unwrap().name, "Office");
        assert!(again.create("  ", "", "").is_err());

        fs::write(reg.data_dir("work-1").join("x"), "x").unwrap();
        reg.delete("work-1").unwrap();
        assert!(!reg.data_dir("work-1").exists());
        assert_eq!(reg.last_used(), DEFAULT_ID, "falls back when it is gone");
        assert!(reg.delete(DEFAULT_ID).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ids_cannot_leave_the_profiles_folder() {
        for bad in ["", "..", "a/b", "a\\b", "A", "-x", "c:", "x.y"] {
            assert!(!is_valid_id(bad), "{bad}");
        }
        assert!(is_valid_id("work-1"));
    }
}
