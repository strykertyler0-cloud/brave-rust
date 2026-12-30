//! A new version has to show that it starts. Until then the one before stays beside it,
//! and comes back if the new one fails.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACE_FILE_FLAGS};
use windows_core::HSTRING;

const PREVIOUS: &str = "brave-rust.previous.exe";
const TRIAL: &str = "brave-rust.trial";
const FRESH: &str = "brave-rust.new.exe";
/// Starts that may fail before the version before comes back.
const CHANCES: u32 = 2;

pub fn previous(folder: &Path) -> PathBuf {
    folder.join(PREVIOUS)
}

/// What this module may have in the program's folder.
pub fn files(folder: &Path) -> [PathBuf; 3] {
    [PREVIOUS, TRIAL, FRESH].map(|name| folder.join(name))
}

/// Put the program `source` in the place of `target`, and keep what was there. A running
/// program cannot be overwritten, but it can be moved, so no window has to be closed.
pub fn replace_program(source: &Path, target: &Path) -> io::Result<()> {
    let folder = target.parent().unwrap_or(Path::new("."));
    let fresh = folder.join(FRESH);
    copy_whole(source, &fresh).inspect_err(|_| drop(fs::remove_file(&fresh)))?;
    if !target.exists() {
        return fs::rename(&fresh, target);
    }
    if same_content(&fresh, target) {
        // Installed again. What is there may be damaged elsewhere, but it is the same.
        return fs::remove_file(&fresh);
    }
    let kept = folder.join(PREVIOUS);
    if kept.exists() && fs::remove_file(&kept).is_err() {
        // It still runs, two versions behind. `tidy` finds it by this name.
        let _ = fs::rename(&kept, folder.join(format!("brave-rust.{}.old.exe", std::process::id())));
    }
    // Written first: a trial without a new version does no harm.
    fs::write(folder.join(TRIAL), "0")?;
    let [to, from, aside] = [target, &fresh, &kept].map(HSTRING::from);
    // One step for Windows, so that there is a program at every moment.
    let replaced = unsafe { ReplaceFileW(&to, &from, &aside, REPLACE_FILE_FLAGS(0), None, None) };
    if replaced.is_ok() {
        return Ok(());
    }
    fs::rename(target, &kept)?;
    fs::rename(&fresh, target).inspect_err(|_| {
        let _ = fs::rename(&kept, target);
        let _ = fs::remove_file(folder.join(TRIAL));
    })
}

/// A copy that is on the disk when this returns, and not only on its way there: the
/// version before must not go because of one that a power cut could empty.
fn copy_whole(source: &Path, target: &Path) -> io::Result<()> {
    let bytes = fs::read(source)?;
    let mut file = fs::File::create(target)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    if fs::read(target)? != bytes {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the copy differs from the program"));
    }
    Ok(())
}

fn same_content(a: &Path, b: &Path) -> bool {
    matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

#[derive(Debug, PartialEq, Eq)]
enum Start {
    /// This version has proven itself, or there is nothing to go back to.
    Usual,
    OnTrial,
    Failed,
}

fn count_start(folder: &Path) -> Start {
    let trial = folder.join(TRIAL);
    let Ok(text) = fs::read_to_string(&trial) else {
        return Start::Usual;
    };
    if !folder.join(PREVIOUS).exists() {
        let _ = fs::remove_file(trial);
        return Start::Usual;
    }
    let failed: u32 = text.trim().parse().unwrap_or(0);
    if failed >= CHANCES {
        return Start::Failed;
    }
    match fs::write(trial, (failed + 1).to_string()) {
        Ok(()) => Start::OnTrial,
        Err(_) => Start::Usual,
    }
}

fn go_back(folder: &Path, program: &Path) -> io::Result<()> {
    let aside = folder.join(format!("brave-rust.{}.old.exe", std::process::id()));
    fs::rename(program, &aside)?;
    if let Err(e) = fs::rename(folder.join(PREVIOUS), program) {
        let _ = fs::rename(aside, program);
        return Err(e);
    }
    let _ = fs::remove_file(folder.join(TRIAL));
    Ok(())
}

/// Count this start of a new version. `true` means that it failed before, and that the
/// version before is back and has been started with the same arguments.
pub fn begin(args: &[String]) -> bool {
    let Ok(program) = std::env::current_exe() else {
        return false;
    };
    let Some(folder) = program.parent() else {
        return false;
    };
    if count_start(folder) != Start::Failed {
        return false;
    }
    crate::log_error!("this version did not start, going back to the one before");
    match go_back(folder, &program) {
        Ok(()) => Command::new(&program).args(args).spawn().is_ok(),
        Err(e) => {
            crate::log_error!("the version before could not be put back: {e}");
            false
        }
    }
}

/// Do not count this start: something else was in its way.
pub fn forgive() {
    if let Some(folder) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        forgive_in(folder);
    }
}

fn forgive_in(folder: &Path) {
    let trial = folder.join(TRIAL);
    if let Some(failed) = fs::read_to_string(&trial).ok().and_then(|t| t.trim().parse::<u32>().ok()) {
        let _ = fs::write(trial, failed.saturating_sub(1).to_string());
    }
}

/// The browser is on screen: this version works.
pub fn passed() {
    if let Some(folder) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        pass_in(folder);
    }
}

fn pass_in(folder: &Path) {
    if fs::remove_file(folder.join(TRIAL)).is_ok() {
        crate::log_info!("the new version works");
    }
    clear(folder);
}

/// Without a trial, nobody needs the version before.
pub fn clear(folder: &Path) {
    if !folder.join(TRIAL).exists() {
        let _ = fs::remove_file(folder.join(PREVIOUS));
        let _ = fs::remove_file(folder.join(FRESH));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("brave-rust-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, text).unwrap();
            path
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join(name)).unwrap_or_default()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_version_that_works_stays() {
        let f = Folder::new("works");
        let (package, program) = (f.write("setup.exe", "two"), f.write("brave-rust.exe", "one"));
        replace_program(&package, &program).unwrap();
        assert_eq!((f.read("brave-rust.exe"), f.read(PREVIOUS)), ("two".into(), "one".into()));
        assert_eq!(count_start(&f.0), Start::OnTrial);
        clear(&f.0);
        assert_eq!(f.read(PREVIOUS), "one", "not before it has shown that it works");
        pass_in(&f.0);
        assert!(!previous(&f.0).exists());
        assert_eq!(count_start(&f.0), Start::Usual);
    }

    #[test]
    fn a_version_that_fails_goes() {
        let f = Folder::new("fails");
        let (package, program) = (f.write("setup.exe", "two"), f.write("brave-rust.exe", "one"));
        replace_program(&package, &program).unwrap();
        assert_eq!(count_start(&f.0), Start::OnTrial);
        assert_eq!(count_start(&f.0), Start::OnTrial);
        assert_eq!(count_start(&f.0), Start::Failed);
        go_back(&f.0, &program).unwrap();
        assert_eq!(f.read("brave-rust.exe"), "one");
        assert!(!previous(&f.0).exists());
        assert_eq!(count_start(&f.0), Start::Usual, "the old one is not on trial");
    }

    #[test]
    fn a_start_that_something_else_prevented_does_not_count() {
        let f = Folder::new("blocked");
        let (package, program) = (f.write("setup.exe", "two"), f.write("brave-rust.exe", "one"));
        replace_program(&package, &program).unwrap();
        for _ in 0..5 {
            assert_eq!(count_start(&f.0), Start::OnTrial);
            forgive_in(&f.0);
        }
        pass_in(&f.0);
        forgive_in(&f.0);
        assert!(!f.0.join(TRIAL).exists(), "nothing is on trial any more");
    }

    #[test]
    fn installing_the_same_again_changes_nothing() {
        let f = Folder::new("same");
        let (package, program) = (f.write("setup.exe", "one"), f.write("brave-rust.exe", "one"));
        replace_program(&package, &program).unwrap();
        assert!(!previous(&f.0).exists() && !f.0.join(TRIAL).exists() && !f.0.join(FRESH).exists());
        let empty = Folder::new("first");
        replace_program(&package, &empty.0.join("brave-rust.exe")).unwrap();
        assert_eq!(empty.read("brave-rust.exe"), "one");
        assert_eq!(count_start(&empty.0), Start::Usual, "nothing to go back to");
    }

    #[test]
    fn replaces_a_program_that_runs() {
        let f = Folder::new("runs");
        let package = f.write("setup.exe", "two");
        let program = f.0.join("brave-rust.exe");
        fs::copy(r"C:\Windows\System32\PING.EXE", &program).unwrap();
        let mut child = Command::new(&program)
            .args(["-n", "30", "127.0.0.1"])
            .creation_flags(0x0800_0000)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let first = replace_program(&package, &program);
        // And once more while the first one still runs.
        let second = replace_program(&f.write("setup2.exe", "three"), &program);
        let _ = child.kill();
        let _ = child.wait();
        first.unwrap();
        second.unwrap();
        assert_eq!((f.read("brave-rust.exe"), f.read(PREVIOUS)), ("three".into(), "two".into()));
    }

    #[test]
    fn a_failed_copy_leaves_the_program_alone() {
        let f = Folder::new("missing");
        let program = f.write("brave-rust.exe", "one");
        assert!(replace_program(&f.0.join("nothing.exe"), &program).is_err());
        assert_eq!(f.read("brave-rust.exe"), "one");
        assert!(!f.0.join(TRIAL).exists() && !f.0.join(FRESH).exists());
    }
}
