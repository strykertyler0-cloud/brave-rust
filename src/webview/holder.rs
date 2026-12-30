//! Who keeps the engine's folder busy. Two programs can share it only when they start the
//! engine with the same options, so a different version of this browser cannot start
//! beside a running one.

use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RestartManager::{
    RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY, RM_PROCESS_INFO,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

const ENGINE: &str = "msedgewebview2.exe";
/// How long an engine may take to end by itself after its program has.
const LEAVES_WITHIN_MS: u32 = 3000;

#[derive(Debug, PartialEq, Eq)]
pub enum Holder {
    /// An engine that was left over. It has ended now.
    Leftover,
    /// A program that is still running.
    Program(PathBuf),
}

/// Find out who uses the engine's folder, and end an engine that outlived its program.
pub fn free_engine_folder(data_dir: &Path) -> Option<Holder> {
    let mut found = None;
    for engine in users_of(&data_dir.join("EBWebView").join("lockfile")) {
        let Some(process) = Process::open(engine) else {
            continue;
        };
        if !process.path().is_some_and(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(ENGINE))) {
            continue;
        }
        match host_of(engine, &process) {
            // Our own engine is not what is in the way.
            Some((pid, _)) if pid == std::process::id() => {}
            Some((_, program)) => return Some(Holder::Program(program)),
            None => {
                process.end();
                found = Some(Holder::Leftover);
            }
        }
    }
    found
}

/// The program that started an engine, if it still runs.
fn host_of(engine: u32, process: &Process) -> Option<(u32, PathBuf)> {
    let pid = parent_of(engine)?;
    let host = Process::open(pid)?;
    // Windows gives the numbers of ended programs to new ones.
    (host.started()? <= process.started()?).then_some((pid, host.path()?))
}

struct Process(HANDLE);

impl Process {
    fn open(pid: u32) -> Option<Self> {
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) };
        // One that has ended can still be opened while somebody holds on to it.
        process.ok().map(Self).filter(|p| unsafe { WaitForSingleObject(p.0, 0) }.0 != 0)
    }

    fn path(&self) -> Option<PathBuf> {
        let mut name = [0u16; 1024];
        let mut len = name.len() as u32;
        unsafe { QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut len) }.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&name[..len as usize])))
    }

    fn started(&self) -> Option<u64> {
        let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        unsafe { GetProcessTimes(self.0, &mut start, &mut end, &mut kernel, &mut user) }.ok()?;
        Some((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime))
    }

    /// It may be busy writing cookies and the like, so it gets the time to finish.
    fn end(&self) {
        unsafe {
            if WaitForSingleObject(self.0, LEAVES_WITHIN_MS).0 == 0 {
                return;
            }
            let pid = windows::Win32::System::Threading::GetProcessId(self.0);
            if let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let _ = TerminateProcess(process, 1);
                let _ = CloseHandle(process);
            }
            let _ = WaitForSingleObject(self.0, LEAVES_WITHIN_MS);
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The processes that have `file` open.
fn users_of(file: &Path) -> Vec<u32> {
    let mut session = 0;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    if unsafe { RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())) }.is_err() {
        return Vec::new();
    }
    let name = HSTRING::from(file);
    let mut users = [RM_PROCESS_INFO::default(); 8];
    let (mut needed, mut count, mut reasons) = (0, users.len() as u32, 0);
    let is_known = unsafe {
        RmRegisterResources(session, Some(&[PCWSTR(name.as_ptr())]), None, None).is_ok()
            && RmGetList(session, &mut needed, &mut count, Some(users.as_mut_ptr()), &mut reasons).is_ok()
    };
    let _ = unsafe { RmEndSession(session) };
    let count = if is_known { count as usize } else { 0 };
    users.iter().take(count).map(|u| u.Process.dwProcessId).collect()
}

fn parent_of(pid: u32) -> Option<u32> {
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut next = Process32FirstW(all, &mut entry);
        while next.is_ok() && entry.th32ProcessID != pid {
            next = Process32NextW(all, &mut entry);
        }
        let _ = CloseHandle(all);
        next.ok()?;
    }
    Some(entry.th32ParentProcessID)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_who_has_a_file_open() {
        let file = std::env::temp_dir().join(format!("brave-rust-holder-{}", std::process::id()));
        let open = std::fs::File::create(&file).unwrap();
        assert_eq!(users_of(&file), [std::process::id()]);
        drop(open);
        assert!(users_of(&file).is_empty());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_program_that_is_no_engine_is_left_alone() {
        let folder = std::env::temp_dir().join(format!("brave-rust-held-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("EBWebView")).unwrap();
        let open = std::fs::File::create(folder.join("EBWebView").join("lockfile")).unwrap();
        assert_eq!(free_engine_folder(&folder), None);
        drop(open);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn knows_the_program_that_started_another() {
        let mut child = std::process::Command::new("ping").args(["-n", "9", "127.0.0.1"])
            .stdout(std::process::Stdio::null()).spawn().unwrap();
        let process = Process::open(child.id()).unwrap();
        let host = host_of(child.id(), &process);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(host.map(|h| h.0), Some(std::process::id()));
        assert!(Process::open(child.id()).is_none());
    }
}
