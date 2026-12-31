//! A start waits for the disk again and again: the engine is some 600 MB of files, and
//! its processes ask for a few pages of them at a time, one after the other. So the
//! browser remembers which pages the last start used, and asks for all of them at once
//! while its window is being made. Nothing is run or kept: Windows only has the pages
//! in memory by the time the engine wants them.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetFileSizeEx, FILE_ATTRIBUTE_NORMAL, FILE_EXECUTE, FILE_GENERIC_READ, FILE_SHARE_DELETE,
    FILE_SHARE_READ, OPEN_EXISTING,
};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, PrefetchVirtualMemory, UnmapViewOfFile, VirtualQuery,
    VirtualQueryEx, FILE_MAP_READ, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_IMAGE, MEM_MAPPED,
    PAGE_PROTECTION_FLAGS, PAGE_READONLY, SEC_IMAGE, WIN32_MEMORY_RANGE_ENTRY,
};
use windows::Win32::System::ProcessStatus::{
    K32GetMappedFileNameW, K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
};
use windows_core::{HSTRING, PCWSTR};

const FILE_NAME: &str = "engine-pages.txt";
const PAGE: usize = 4096;
/// Pages this close to each other are read in one go, with what is between them.
const GAP: u32 = 8;
/// A list that is longer than this is not one of ours.
const MAX_FILE: u64 = 4 * 1024 * 1024;
const MAX_REGIONS: usize = 200_000;
const READERS: usize = 4;
/// The engine has its own hold on the pages by then.
const HELD: Duration = Duration::from_secs(4);

/// First page and number of pages.
type Runs = Vec<(u32, u32)>;

#[derive(Debug, Default, PartialEq, Eq)]
struct Pages {
    /// Which build of the engine they belong to.
    engine: String,
    /// By the name Windows gives the file, and whether it is loaded as a program.
    files: BTreeMap<(String, bool), Runs>,
}

impl Pages {
    fn write(&self) -> String {
        let mut text = format!("{}\n", self.engine);
        for ((name, is_program), runs) in &self.files {
            let runs: Vec<_> = runs.iter().map(|(at, n)| format!("{at}+{n}")).collect();
            text += &format!("{}\t{name}\t{}\n", if *is_program { 'p' } else { 'd' }, runs.join(","));
        }
        text
    }

    fn read(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let mut pages = Self { engine: lines.next()?.to_string(), ..Self::default() };
        for line in lines {
            let mut parts = line.split('\t');
            let (kind, name, runs) = (parts.next()?, parts.next()?, parts.next()?);
            let runs = runs.split(',').map(|r| {
                let (at, n) = r.split_once('+')?;
                Some((at.parse().ok()?, n.parse().ok()?))
            });
            pages.files.insert((name.to_string(), kind == "p"), runs.collect::<Option<_>>()?);
        }
        Some(pages)
    }
}

/// Page numbers in order, as runs.
fn runs_of(numbers: impl IntoIterator<Item = u32>) -> Runs {
    let mut runs: Runs = Vec::new();
    for number in numbers {
        match runs.last_mut() {
            Some((at, n)) if number <= *at + *n + GAP => *n = number + 1 - *at,
            _ => runs.push((number, 1)),
        }
    }
    runs
}

fn load(data_dir: &Path) -> Option<Pages> {
    let path = data_dir.join(FILE_NAME);
    if std::fs::metadata(&path).ok()?.len() > MAX_FILE {
        return None;
    }
    Pages::read(&std::fs::read_to_string(path).ok()?)
}

/// Ask for what the last start used. Returns at once.
pub fn begin(data_dir: PathBuf) {
    let read = move || {
        let Some(pages) = load(&data_dir) else { return };
        // The largest first, and several at a time: a fast disk likes many questions.
        let mut files: Vec<_> = pages.files.iter().collect();
        files.sort_by_key(|(_, runs)| std::cmp::Reverse(runs.iter().map(|(_, n)| n).sum::<u32>()));
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..READERS {
                scope.spawn(|| {
                    let mut maps = Vec::new();
                    while let Some(((name, is_program), runs)) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        maps.extend(Mapped::open(name, *is_program, runs));
                    }
                    std::thread::sleep(HELD);
                });
            }
        });
    };
    let _ = std::thread::Builder::new().name("read-ahead".to_string()).spawn(read);
}

/// A file in this process's address space, only to be read.
struct Mapped(*const c_void);

impl Mapped {
    fn open(name: &str, is_program: bool, runs: &Runs) -> Option<Self> {
        // The name comes from Windows and starts with a device, never with a server.
        if !name.starts_with("\\Device\\HarddiskVolume") {
            return None;
        }
        let path = HSTRING::from(format!("\\\\?\\GLOBALROOT{name}"));
        unsafe {
            let share = FILE_SHARE_READ | FILE_SHARE_DELETE;
            // The same kind of view the engine gets, or Windows keeps two copies. It can
            // only be read here: nothing in the file runs.
            let access = FILE_GENERIC_READ.0 | if is_program { FILE_EXECUTE.0 } else { 0 };
            let file = CreateFileW(&path, access, share, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None).ok()?;
            let mut size = 0;
            let _ = GetFileSizeEx(file, &mut size);
            let kind = if is_program { SEC_IMAGE.0 } else { 0 };
            let how = PAGE_PROTECTION_FLAGS(PAGE_READONLY.0 | kind);
            let section = CreateFileMappingW(file, None, how, 0, 0, PCWSTR::null());
            let _ = CloseHandle(file);
            let section = section.ok()?;
            let view = MapViewOfFile(section, FILE_MAP_READ, 0, 0, 0);
            let _ = CloseHandle(section);
            if view.Value.is_null() {
                return None;
            }
            let mapped = Self(view.Value);
            let end = mapped.len().min(if is_program { usize::MAX } else { size as usize });
            let wanted: Vec<_> = runs
                .iter()
                .map(|(at, n)| (*at as usize * PAGE, *n as usize * PAGE))
                .filter(|(at, _)| *at < end)
                .map(|(at, len)| WIN32_MEMORY_RANGE_ENTRY {
                    VirtualAddress: view.Value.byte_add(at),
                    NumberOfBytes: len.min(end - at),
                })
                .collect();
            if !wanted.is_empty() {
                let _ = PrefetchVirtualMemory(GetCurrentProcess(), &wanted, 0);
            }
            Some(mapped)
        }
    }

    /// How much address space the view takes: a program has regions of several kinds.
    fn len(&self) -> usize {
        let mut len = 0;
        loop {
            let mut region = MEMORY_BASIC_INFORMATION::default();
            let size = size_of::<MEMORY_BASIC_INFORMATION>();
            let found = unsafe { VirtualQuery(Some(self.0.byte_add(len)), &mut region, size) };
            if found == 0 || region.AllocationBase.cast_const() != self.0 {
                return len;
            }
            len += region.RegionSize;
        }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        use windows::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS;
        let _ = unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.0.cast_mut() }) };
    }
}

/// Note what the start that has just finished used, unless that is known. Slow.
pub fn learn(data_dir: &Path, engine: &str) {
    if engine.is_empty() || load(data_dir).is_some_and(|p| p.engine == engine) {
        return;
    }
    let mut found: BTreeMap<(String, bool), Vec<u32>> = BTreeMap::new();
    for pid in super::windows::collect_process_tree_pids() {
        if let Ok(process) = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) } {
            look_through(process, &mut found);
            let _ = unsafe { CloseHandle(process) };
        }
    }
    let files = found.into_iter().map(|(file, mut numbers)| {
        numbers.sort_unstable();
        (file, runs_of(numbers))
    });
    let pages = Pages { engine: engine.to_string(), files: files.collect() };
    if let Err(e) = std::fs::write(data_dir.join(FILE_NAME), pages.write()) {
        crate::log_error!("what the start used could not be noted: {e}");
    }
}

/// Add the pages of files that `process` has in memory now.
fn look_through(process: HANDLE, found: &mut BTreeMap<(String, bool), Vec<u32>>) {
    let mut at = 0usize;
    for _ in 0..MAX_REGIONS {
        let mut region = MEMORY_BASIC_INFORMATION::default();
        let size = size_of::<MEMORY_BASIC_INFORMATION>();
        if unsafe { VirtualQueryEx(process, Some(at as *const c_void), &mut region, size) } == 0 {
            return;
        }
        let base = region.BaseAddress as usize;
        at = base + region.RegionSize;
        let is_program = region.Type == MEM_IMAGE;
        if region.State != MEM_COMMIT || !(is_program || region.Type == MEM_MAPPED) {
            continue;
        }
        let mut name = [0u16; 1024];
        let len = unsafe { K32GetMappedFileNameW(process, base as *const c_void, &mut name) };
        if len == 0 {
            continue;
        }
        let name = String::from_utf16_lossy(&name[..len as usize]);
        // A profile's own files are small and change all the time.
        if !is_program && !(name.ends_with(".pak") || name.ends_with(".dat") || name.ends_with(".bin")) {
            continue;
        }
        let from = ((base - region.AllocationBase as usize) / PAGE) as u32;
        let mut pages: Vec<_> = (0..region.RegionSize / PAGE)
            .map(|i| PSAPI_WORKING_SET_EX_INFORMATION {
                VirtualAddress: (base + i * PAGE) as *mut c_void,
                ..Default::default()
            })
            .collect();
        let bytes = size_of_val(pages.as_slice()) as u32;
        if unsafe { K32QueryWorkingSetEx(process, pages.as_mut_ptr().cast(), bytes) }.as_bool() {
            let present = pages.iter().enumerate().filter(|(_, p)| unsafe { p.VirtualAttributes.Flags } & 1 == 1);
            found.entry((name, is_program)).or_default().extend(present.map(|(i, _)| from + i as u32));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_are_read_together() {
        assert_eq!(runs_of([1, 2, 3, 3, 9, 100]), [(1, 9), (100, 1)]);
        assert!(runs_of([]).is_empty());
    }

    #[test]
    fn a_list_comes_back_as_it_was_written() {
        let mut pages = Pages { engine: "159.0".to_string(), ..Pages::default() };
        pages.files.insert(("\\Device\\HarddiskVolume3\\a b.dll".to_string(), true), vec![(0, 4), (90, 2)]);
        pages.files.insert(("\\Device\\HarddiskVolume3\\r.pak".to_string(), false), vec![(7, 1)]);
        assert_eq!(Pages::read(&pages.write()), Some(pages));
        assert_eq!(Pages::read("159.0\np\tx"), None, "cut off");
        assert_eq!(Pages::read(""), None);
    }

    #[test]
    fn sees_and_reads_the_files_of_a_program() {
        let mut found = BTreeMap::new();
        look_through(unsafe { GetCurrentProcess() }, &mut found);
        let ((name, is_program), numbers) =
            found.iter().find(|((name, _), _)| name.ends_with("\\ntdll.dll")).unwrap();
        assert!(*is_program && !numbers.is_empty());
        let mapped = Mapped::open(name, true, &runs_of(numbers.iter().copied())).unwrap();
        assert!(mapped.len() > 1_000_000);
        assert!(Mapped::open("\\\\server\\share\\x.dll", true, &vec![(0, 1)]).is_none());
    }
}
