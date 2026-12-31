//! Installing and removing the browser for one Windows account, without administrator
//! rights. The installer is the browser itself under another name, so what gets
//! installed is exactly what runs here.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Foundation::{CloseHandle, HINSTANCE, WIN32_ERROR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LoadLibraryW, SetDefaultDllDirectories,
    LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER,
    REG_DWORD, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Controls::{
    TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TASKDIALOG_BUTTON, TDCBF_CANCEL_BUTTON,
    TDCBF_CLOSE_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_USE_HICON_MAIN,
};
use windows::Win32::UI::Shell::{
    ApplicationAssociationRegistration, IApplicationAssociationRegistration, AL_EFFECTIVE,
    AT_URLPROTOCOL, IShellLinkW, SHChangeNotify, ShellLink, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    LoadIconW, MessageBoxW, IDOK, MB_ICONINFORMATION, MB_OK, MB_OKCANCEL,
};
use windows_core::{s, w, Interface, BOOL, HRESULT, HSTRING, PCSTR, PCWSTR, PWSTR};

use crate::config::AppConfig;
use crate::former;
use crate::{instance, webview};

mod access;
mod page;
mod paint;
pub mod trial;
mod window;

const NAME: &str = "Brave Rust";
const ABOUT: &str = "Lightweight, Brave-inspired desktop browser written in Rust";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const EXE: &str = "brave-rust.exe";
/// Only present when the browser was built with the GNU toolchain.
const LOADER: &str = "WebView2Loader.dll";

const FILE_TYPE: &str = r"Software\Classes\BraveRustHTML";
const CLIENT: &str = r"Software\Clients\StartMenuInternet\BraveRust";
const APP_ID: &str = r"Software\Classes\AppUserModelId\BraveRust";
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\BraveRust";
const REGISTERED: &str = r"Software\RegisteredApplications";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

const RUNTIME_PAGE: &str = "https://developer.microsoft.com/microsoft-edge/webview2/consumer/";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const SELF_CHECK: &str = "--self-check";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mode {
    uninstall: bool,
    quiet: bool,
    /// Show everything and change nothing, as if this version were installed now (or
    /// none, when empty). For looking at the window and testing it.
    rehearse: Option<String>,
}

/// Whether this start is about installing rather than browsing.
pub fn requested(exe: &Path, args: &[String]) -> Option<Mode> {
    let has = |flag: &str| args.iter().any(|a| a.eq_ignore_ascii_case(flag));
    let named_setup = exe
        .file_stem()
        .is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().contains("setup"));
    let uninstall = has("--uninstall");
    let wanted = uninstall || has("--install") || named_setup;
    wanted.then(|| Mode {
        uninstall,
        quiet: has("--quiet") || has("/S"),
        rehearse: args.iter().find_map(|a| {
            let rest = a.strip_prefix("--rehearse")?;
            Some(rest.trim_start_matches('=').to_string())
        }),
    })
}

/// Returns the exit code.
pub fn run(mode: &Mode) -> i32 {
    if !mode.quiet {
        match window::run(mode) {
            Ok(exit_code) => return exit_code,
            Err(e) => crate::log_error!("setup: no window: {e}"),
        }
    }
    // Asked not to show anything, or Windows could not draw it.
    let result = with_com(|| match (mode.quiet, mode.uninstall) {
        _ if mode.rehearse.is_some() => Ok(()),
        (true, false) => install(Options::default(), &|_| {}).map(drop),
        (true, true) => uninstall(false, &|_| {}),
        (false, false) => install_with_dialogs(),
        (false, true) => uninstall_with_dialogs(),
    });
    match result {
        Ok(()) => 0,
        Err(message) => {
            crate::log_error!("setup: {message}");
            if !mode.quiet {
                Dialog::new("That did not work", &message).show();
            }
            1
        }
    }
}

/// Shortcuts are made by a part of Windows that every thread has to sign up for.
fn with_com<T>(work: impl FnOnce() -> T) -> T {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    work()
}

/// Started again after an engine was in the way. Once is enough.
const SECOND_TRY: &str = "--second-try";

/// Make room for another start if something keeps the engine busy, or tell the user why
/// the browser did not start.
pub fn after_failed_start(engine_dir: &Path, reason: &str) {
    let args: Vec<String> = std::env::args().skip(1).filter(|a| a != SECOND_TRY).collect();
    let is_second_try = std::env::args().any(|a| a == SECOND_TRY);
    let holder = webview::free_engine_folder(engine_dir);
    if holder.is_some() {
        // That says nothing about whether this version works.
        trial::forgive();
    }
    let start_again = || {
        let started = std::env::current_exe()
            .and_then(|exe| std::process::Command::new(exe).args(&args).arg(SECOND_TRY).spawn());
        if let Err(e) = started {
            crate::log_error!("starting again failed: {e}");
        }
    };
    match holder {
        Some(webview::Holder::Leftover) if !is_second_try => {
            crate::log_info!("an engine was left over, starting again");
            start_again();
        }
        Some(webview::Holder::Program(program)) => {
            crate::log_info!("the engine is used by {}", program.display());
            let text = format!(
                "Another version is open and uses the same bookmarks and settings:\n{}\n\n\
                 Close it, then try again.",
                program.display()
            );
            let mut dialog = Dialog::new("Brave Rust is open already", &text);
            dialog.buttons = vec![(1, "Try again")];
            dialog.can_close = true;
            if dialog.show().0 == 1 {
                start_again();
            }
        }
        _ => report_failed_start(reason),
    }
}

/// Tell the user why the browser did not start.
pub fn report_failed_start(reason: &str) {
    if webview::engine_version().is_empty() {
        offer_runtime();
    } else {
        Dialog::new("Brave Rust could not start", reason).show();
    }
}

struct Places {
    folder: PathBuf,
    exe: PathBuf,
    start_menu: PathBuf,
    desktop: Option<PathBuf>,
}

impl Places {
    fn find() -> Result<Self, String> {
        let missing = "Windows did not say where your programs belong";
        let folder = dirs::data_local_dir().ok_or(missing)?.join("BraveRust");
        let menu = dirs::config_dir().ok_or(missing)?;
        let link = format!("{NAME}.lnk");
        Ok(Self {
            exe: folder.join(EXE),
            folder,
            start_menu: menu.join(r"Microsoft\Windows\Start Menu\Programs").join(&link),
            desktop: dirs::desktop_dir().map(|d| d.join(&link)),
        })
    }
}

/// The stages of installing and removing, as the window shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// End copies that wait in the background.
    Prepare,
    /// Copy or delete the program.
    Program,
    /// Tell Windows about it, or have it forget.
    Register,
    /// The shortcuts and, when removing, the user's data.
    Finish,
}

impl Step {
    const ALL: [Self; 4] = [Self::Prepare, Self::Program, Self::Register, Self::Finish];
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Options {
    desktop_link: bool,
}

struct Installed {
    /// A copy of the version before is still open.
    was_running: bool,
}

fn install(options: Options, on_step: &dyn Fn(Step)) -> Result<Installed, String> {
    let places = Places::find()?;
    on_step(Step::Prepare);
    end_waiting_browsers();
    let was_running = is_running(&places.exe);
    on_step(Step::Program);
    copy_program(&places).map_err(|e| match e.kind() {
        io::ErrorKind::StorageFull => "There is not enough space on the disk".to_string(),
        io::ErrorKind::PermissionDenied => {
            "Windows or a security program does not allow writing to the program's folder".to_string()
        }
        _ => format!("The program could not be copied: {e}"),
    })?;
    on_step(Step::Register);
    write_registry(&places)?;
    associations_changed();
    on_step(Step::Finish);
    link(&places.exe, &places.start_menu).map_err(|e| format!("No Start menu entry: {}", e.message()))?;
    if let (true, Some(desktop)) = (options.desktop_link, &places.desktop) {
        link(&places.exe, desktop).map_err(|e| format!("No shortcut on the desktop: {}", e.message()))?;
    }
    Ok(Installed { was_running })
}

fn open_browser() -> Result<(), String> {
    let places = Places::find()?;
    let started = Command::new(&places.exe).current_dir(&places.folder).spawn();
    started.map(drop).map_err(|e| format!("It could not be opened: {e}"))
}

/// Only the user can choose the default browser, on this page of Windows.
pub fn choose_default_browser() {
    webview::open_file(Path::new("ms-settings:defaultapps?registeredAppUser=Brave%20Rust"));
}

/// Whether Windows opens web pages with this browser. `None` for a copy that is not
/// installed, which Windows does not offer.
/// Have Windows start the installed browser, out of sight, when the user signs in, or not.
/// `false` when this one is not installed or Windows does not allow it.
pub fn start_with_windows(on: bool) -> bool {
    let own = std::env::current_exe().ok();
    let exe = Places::find().ok().map(|p| p.exe).filter(|exe| own.as_ref() == Some(exe));
    let Some(exe) = exe else {
        return false;
    };
    let (key, name) = (HSTRING::from(RUN), HSTRING::from(NAME));
    if !on {
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name) };
        return true;
    }
    let value = HSTRING::from(run_command(&exe));
    let bytes = (value.len() as u32 + 1) * 2;
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, Some(value.as_ptr().cast()), bytes) }.is_ok()
}

fn run_command(exe: &Path) -> String {
    format!("\"{}\" {}", exe.display(), crate::config::READY)
}

pub fn is_default_browser() -> Option<bool> {
    let own = std::env::current_exe().ok()?;
    if Places::find().ok()?.exe != own {
        return None;
    }
    let program = unsafe {
        let associations: IApplicationAssociationRegistration =
            CoCreateInstance(&ApplicationAssociationRegistration, None, CLSCTX_INPROC_SERVER).ok()?;
        webview2_com::take_pwstr(
            associations.QueryCurrentDefault(w!("https"), AT_URLPROTOCOL, AL_EFFECTIVE).ok()?,
        )
    };
    Some(FILE_TYPE.ends_with(&program))
}

/// If the window cannot be drawn, Windows asks the questions.
fn install_with_dialogs() -> Result<(), String> {
    let before = installed_version();
    let title = match &before {
        Some(v) if v == VERSION => format!("Install {NAME} {VERSION} again?"),
        Some(v) => format!("Update {NAME} from {v} to {VERSION}?"),
        None => format!("Install {NAME} {VERSION}?"),
    };
    let mut dialog = Dialog::new(
        &title,
        "It is installed for your Windows account only and needs no administrator rights. \
         Bookmarks, history, passwords and settings you already have in it are kept.",
    );
    dialog.buttons = vec![(1, "Install")];
    dialog.can_cancel = true;
    if before.is_none() {
        dialog.check = Some("Add a shortcut to the desktop");
    }
    let (choice, desktop_link) = dialog.show();
    if choice != 1 {
        return Ok(());
    }
    let done = install(Options { desktop_link }, &|_| {})?;
    if webview::engine_version().is_empty() {
        offer_runtime();
        return Ok(());
    }
    let mut dialog = Dialog::new(
        "Brave Rust is installed",
        if done.was_running {
            "It is still running in its previous version. Close all its windows and open it \
             again to use the new one."
        } else {
            "You find it in the Start menu."
        },
    );
    if !done.was_running {
        dialog.buttons = vec![(1, "Open Brave Rust")];
    }
    dialog.can_close = true;
    match dialog.show().0 {
        1 => open_browser(),
        _ => Ok(()),
    }
}

fn offer_runtime() {
    let mut dialog = Dialog::new(
        "One part is missing",
        "Brave Rust shows websites with Microsoft's WebView2 runtime, which is not on this PC. \
         It is a free download from Microsoft.",
    );
    dialog.buttons = vec![(1, "Go to Microsoft's page")];
    dialog.can_close = true;
    if dialog.show().0 == 1 {
        webview::open_file(Path::new(RUNTIME_PAGE));
    }
}

/// Put this program in its folder.
fn copy_program(places: &Places) -> io::Result<()> {
    let source = std::env::current_exe()?;
    std::fs::create_dir_all(&places.folder)?;
    remove_old_versions(&places.folder);
    if source != places.exe {
        trial::replace_program(&source, &places.exe)?;
        let loader = source.with_file_name(LOADER);
        if loader.exists() {
            // In use by a running copy, which then has the right one already.
            let _ = std::fs::copy(loader, places.folder.join(LOADER));
        }
    }
    Ok(())
}

/// Bring this copy of the browser up to the version in `package`, an installer that has
/// been checked. An installed copy is installed anew; any other is replaced where it is.
pub fn update_from(package: &Path) -> Result<(), String> {
    let own = std::env::current_exe().map_err(|e| format!("The program was not found: {e}"))?;
    if Places::find().is_ok_and(|places| places.exe == own) {
        let done = Command::new(package).args(["--install", "--quiet"]).status();
        return match done {
            Ok(status) if status.success() => Ok(()),
            Ok(_) => Err("The new version could not be put in place".to_string()),
            Err(e) => Err(format!("The installer could not be started: {e}")),
        };
    }
    let starts = Command::new(package).arg(SELF_CHECK).status();
    if !starts.is_ok_and(|status| status.success()) {
        return Err("The new version does not start on this PC, so nothing was changed".to_string());
    }
    trial::replace_program(package, &own).map_err(|e| match e.kind() {
        io::ErrorKind::PermissionDenied => {
            "Windows does not allow changing files in the folder of this copy".to_string()
        }
        _ => format!("The new version could not be put in place: {e}"),
    })
}

fn old_versions(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("brave-rust.") && name.ends_with(".old.exe")
        })
        .collect()
}

/// Delete what an update left behind while the version before was still running.
fn remove_old_versions(folder: &Path) {
    for path in old_versions(folder) {
        let _ = std::fs::remove_file(path);
    }
}

/// Libraries come from Windows alone. The installer mostly runs in the downloads folder,
/// where a website may have put a file with the name of one.
pub fn load_system_libraries_only() {
    let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
}

/// The same for the folder of this copy of the browser.
pub fn tidy() {
    if let Some(folder) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        remove_old_versions(folder);
        trial::clear(folder);
    }
}

/// Windows lists the version that was installed last. After going back it is this one.
pub fn correct_listing() {
    let (Ok(own), Ok(places)) = (std::env::current_exe(), Places::find()) else {
        return;
    };
    if places.exe == own && installed_version().is_some_and(|listed| listed != VERSION) {
        if let Err(e) = write_registry(&places) {
            crate::log_error!("{e}");
        }
    }
}

/// A browser without windows that waits to be opened again is not in anybody's way.
fn end_waiting_browsers() {
    let folders = former::all_folders(&AppConfig::with_portable(false).data_dir);
    if folders.iter().filter(|dir| instance::dismiss(dir)).count() > 0 {
        // Its process is still on the way out when it has let go of the folder.
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
}

fn uninstall_with_dialogs() -> Result<(), String> {
    let mut dialog = Dialog::new(
        "Remove Brave Rust?",
        "The program, its shortcuts and its place in the list of browsers are removed.",
    );
    dialog.buttons = vec![(1, "Remove")];
    dialog.can_cancel = true;
    dialog.check = Some("Also delete my bookmarks, history, passwords and settings");
    let (choice, with_data) = dialog.show();
    if choice != 1 {
        return Ok(());
    }
    uninstall(with_data, &|_| {})?;
    let text = if with_data {
        "Your data was deleted as well."
    } else {
        "Your data is still on this PC, in case you install it again."
    };
    Dialog::new("Brave Rust is removed", text).show();
    Ok(())
}

fn uninstall(with_data: bool, on_step: &dyn Fn(Step)) -> Result<(), String> {
    let places = Places::find()?;
    on_step(Step::Prepare);
    end_waiting_browsers();
    let still_open = || Err("Close all windows of Brave Rust first, then try again.".to_string());
    let mut others = old_versions(&places.folder);
    others.push(trial::previous(&places.folder));
    if is_running(&places.exe) || others.iter().any(|p| is_running(p)) {
        return still_open();
    }
    let data = AppConfig::with_portable(false);
    if with_data && former::all_folders(&data.data_dir).iter().any(|dir| instance::is_running(dir)) {
        return still_open();
    }

    on_step(Step::Register);
    for link in [Some(&places.start_menu), places.desktop.as_ref()].into_iter().flatten() {
        let _ = std::fs::remove_file(link);
    }
    unsafe {
        for key in [FILE_TYPE, CLIENT, APP_ID, UNINSTALL] {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
        }
        for key in [REGISTERED, RUN] {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(NAME));
        }
    }
    associations_changed();
    on_step(Step::Program);
    remove_old_versions(&places.folder);
    for file in trial::files(&places.folder) {
        let _ = std::fs::remove_file(file);
    }
    remove_program(&places);
    on_step(Step::Finish);
    if with_data && data.data_dir.exists() {
        std::fs::remove_dir_all(&data.data_dir).map_err(|e| {
            format!("The program is removed, but some of your data could not be deleted: {e}")
        })?;
    }
    Ok(())
}

/// A running program cannot delete itself, so it moves out of its folder and leaves
/// the last step to the command line.
fn remove_program(places: &Places) {
    let own = std::env::current_exe().is_ok_and(|p| p == places.exe);
    if own {
        let aside = std::env::temp_dir().join(format!("brave-rust-removed-{}.exe", std::process::id()));
        if std::fs::rename(&places.exe, &aside).is_ok() {
            let last_step = format!(
                "/d /c \"for /l %i in (1,1,60) do @if exist \"{0}\" (ping -n 3 127.0.0.1 >nul & del /q \"{0}\" 2>nul)\"",
                aside.display()
            );
            let _ = Command::new("cmd")
                .raw_arg(last_step)
                .current_dir(std::env::temp_dir())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    } else {
        let _ = std::fs::remove_file(&places.exe);
    }
    // Mapped into this process, so it can only be moved.
    let loader = places.folder.join(LOADER);
    if loader.exists() {
        let aside = std::env::temp_dir().join(format!("brave-rust-removed-{}.dll", std::process::id()));
        let _ = std::fs::rename(loader, aside);
    }
    // Leaves the folder alone if somebody put something of their own in it.
    let _ = std::fs::remove_dir(&places.folder);
}

/// Everything Windows needs to know: `(key, value name, value)`.
fn registry_entries(exe: &str, folder: &str) -> Vec<(String, &'static str, String)> {
    let icon = format!("{exe},0");
    let mut out = Vec::new();
    let mut add = |key: String, name: &'static str, value: &str| {
        out.push((key, name, value.to_string()));
    };
    add(FILE_TYPE.into(), "", "Brave Rust HTML Document");
    add(format!(r"{FILE_TYPE}\DefaultIcon"), "", &icon);
    add(format!(r"{FILE_TYPE}\shell\open\command"), "", &format!("\"{exe}\" \"%1\""));
    add(format!(r"{FILE_TYPE}\Application"), "ApplicationName", NAME);
    add(format!(r"{FILE_TYPE}\Application"), "ApplicationIcon", &icon);
    add(format!(r"{FILE_TYPE}\Application"), "ApplicationDescription", ABOUT);

    add(CLIENT.into(), "", NAME);
    add(format!(r"{CLIENT}\DefaultIcon"), "", &icon);
    add(format!(r"{CLIENT}\shell\open\command"), "", &format!("\"{exe}\""));
    add(format!(r"{CLIENT}\Capabilities"), "ApplicationName", NAME);
    add(format!(r"{CLIENT}\Capabilities"), "ApplicationDescription", ABOUT);
    add(format!(r"{CLIENT}\Capabilities"), "ApplicationIcon", &icon);
    for scheme in ["http", "https"] {
        add(format!(r"{CLIENT}\Capabilities\URLAssociations"), scheme, "BraveRustHTML");
    }
    for ending in [".htm", ".html"] {
        add(format!(r"{CLIENT}\Capabilities\FileAssociations"), ending, "BraveRustHTML");
    }
    add(REGISTERED.into(), NAME, &format!(r"{CLIENT}\Capabilities"));

    // Notifications are shown under this name.
    add(APP_ID.into(), "DisplayName", NAME);

    add(UNINSTALL.into(), "DisplayName", NAME);
    add(UNINSTALL.into(), "DisplayVersion", VERSION);
    add(UNINSTALL.into(), "DisplayIcon", &icon);
    add(UNINSTALL.into(), "Publisher", "Brave Rust project");
    add(UNINSTALL.into(), "InstallLocation", folder);
    add(UNINSTALL.into(), "UninstallString", &format!("\"{exe}\" --uninstall"));
    add(UNINSTALL.into(), "QuietUninstallString", &format!("\"{exe}\" --uninstall --quiet"));
    out
}

fn write_registry(places: &Places) -> Result<(), String> {
    let (exe, folder) = (places.exe.display().to_string(), places.folder.display().to_string());
    let failed = |e: WIN32_ERROR| format!("Windows did not accept the registration ({})", e.0);
    for (key, name, value) in registry_entries(&exe, &folder) {
        let value = HSTRING::from(value);
        let bytes = (value.len() as u32 + 1) * 2;
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        let data = Some(value.as_ptr().cast());
        let done = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, data, bytes) };
        done.ok().map_err(|_| failed(done))?;
    }
    let size = std::fs::metadata(&places.exe).map_or(0, |m| (m.len() / 1024) as u32);
    for (name, value) in [("NoModify", 1u32), ("NoRepair", 1), ("EstimatedSize", size)] {
        let (key, name) = (HSTRING::from(UNINSTALL), HSTRING::from(name));
        let data = Some((&raw const value).cast());
        let done = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_DWORD.0, data, 4) };
        done.ok().map_err(|_| failed(done))?;
    }
    Ok(())
}

fn installed_version() -> Option<String> {
    let mut text = [0u16; 64];
    let mut size = std::mem::size_of_val(&text) as u32;
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(UNINSTALL),
            w!("DisplayVersion"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let len = text.iter().position(|c| *c == 0)?;
    found.is_ok().then(|| String::from_utf16_lossy(&text[..len]))
}

fn associations_changed() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

fn link(target: &Path, at: &Path) -> windows_core::Result<()> {
    let folder = target.parent().unwrap_or(target);
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target))?;
        link.SetWorkingDirectory(&HSTRING::from(folder))?;
        link.SetDescription(&HSTRING::from(ABOUT))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(at), true)
    }
}

/// Whether another process runs the program at `exe`.
fn is_running(exe: &Path) -> bool {
    // Resolved, because one file can be reached through several paths.
    let Ok(exe) = exe.canonicalize() else {
        return false;
    };
    let own = std::process::id();
    let same = |path: String| Path::new(&path).canonicalize().is_ok_and(|p| p == exe);
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = false;
        let mut more = Process32FirstW(list, &mut entry).is_ok();
        while more && !found {
            let pid = entry.th32ProcessID;
            found = pid != own && image_path(pid).is_some_and(same);
            more = Process32NextW(list, &mut entry).is_ok();
        }
        let _ = CloseHandle(list);
        found
    }
}

fn image_path(pid: u32) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let read = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        read.ok()?;
    }
    Some(String::from_utf16_lossy(&path[..len as usize]))
}

struct Dialog<'a> {
    title: &'a str,
    text: &'a str,
    /// Extra buttons as `(answer, label)`.
    buttons: Vec<(i32, &'a str)>,
    can_cancel: bool,
    can_close: bool,
    check: Option<&'a str>,
}

/// A function of a system library that not every start needs, or that not every Windows
/// has. `F` has to be its type.
fn system_call<F: Copy>(library: PCWSTR, name: PCSTR) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    unsafe {
        let library = LoadLibraryW(library).ok()?;
        let found = GetProcAddress(library, name)?;
        Some(std::mem::transmute_copy(&found))
    }
}

type ShowTaskDialog =
    unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

impl<'a> Dialog<'a> {
    fn new(title: &'a str, text: &'a str) -> Self {
        Self {
            title,
            text,
            buttons: Vec::new(),
            can_cancel: false,
            can_close: false,
            check: None,
        }
    }

    /// The answer, and whether the box was ticked.
    fn show(&self) -> (i32, bool) {
        self.show_task_dialog().unwrap_or_else(|| {
            let kind = if self.can_cancel { MB_OKCANCEL } else { MB_OK };
            let text = HSTRING::from(format!("{}\n\n{}", self.title, self.text));
            let answer = unsafe { MessageBoxW(None, &text, w!("Brave Rust"), kind | MB_ICONINFORMATION) };
            let first = self.buttons.first().map_or(0, |b| b.0);
            (if answer == IDOK { first } else { 0 }, false)
        })
    }

    fn show_task_dialog(&self) -> Option<(i32, bool)> {
        // Looked up at run time: only the newer of the two system libraries has it.
        let show: ShowTaskDialog = system_call(w!("comctl32.dll"), s!("TaskDialogIndirect"))?;
        let (title, text) = (HSTRING::from(self.title), HSTRING::from(self.text));
        let check = self.check.map(HSTRING::from);
        let labels: Vec<(i32, HSTRING)> =
            self.buttons.iter().map(|(id, label)| (100 + id, HSTRING::from(*label))).collect();
        let buttons: Vec<TASKDIALOG_BUTTON> = labels
            .iter()
            .map(|(id, label)| TASKDIALOG_BUTTON {
                nButtonID: *id,
                pszButtonText: PCWSTR(label.as_ptr()),
            })
            .collect();
        let instance = unsafe { GetModuleHandleW(None) }.ok().map(HINSTANCE::from);
        let icon = unsafe { LoadIconW(instance, PCWSTR(1 as _)) };
        // The structure is packed, so everything is worked out before it is filled in.
        let common = if self.can_cancel {
            TDCBF_CANCEL_BUTTON
        } else if self.can_close || self.buttons.is_empty() {
            TDCBF_CLOSE_BUTTON
        } else {
            Default::default()
        };
        let (flags, icon) = match icon {
            Ok(icon) => (
                TDF_ALLOW_DIALOG_CANCELLATION | TDF_USE_HICON_MAIN,
                TASKDIALOGCONFIG_0 { hMainIcon: icon },
            ),
            Err(_) => (TDF_ALLOW_DIALOG_CANCELLATION, Default::default()),
        };
        let config = TASKDIALOGCONFIG {
            cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
            dwFlags: flags,
            dwCommonButtons: common,
            Anonymous1: icon,
            pszWindowTitle: w!("Brave Rust"),
            pszMainInstruction: PCWSTR(title.as_ptr()),
            pszContent: PCWSTR(text.as_ptr()),
            cButtons: buttons.len() as u32,
            pButtons: buttons.as_ptr(),
            pszVerificationText: check.as_ref().map_or(PCWSTR::null(), |c| PCWSTR(c.as_ptr())),
            ..Default::default()
        };
        let (mut answer, mut ticked) = (0, BOOL::default());
        let shown = unsafe { show(&config, &mut answer, std::ptr::null_mut(), &mut ticked) };
        shown.is_ok().then_some(((answer - 100).max(0), ticked.as_bool()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_starts_it_out_of_sight() {
        let command = run_command(Path::new(r"C:\Users\a b\BraveRust\brave-rust.exe"));
        assert_eq!(command, "\"C:\\Users\\a b\\BraveRust\\brave-rust.exe\" --ready");
        assert!(AppConfig::from_args_iter(["--ready"]).waits_unseen);
    }

    fn mode(exe: &str, args: &[&str]) -> Option<Mode> {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        requested(Path::new(exe), &args)
    }

    #[test]
    fn installs_only_when_asked_to() {
        let wanted = |uninstall, quiet| Some(Mode { uninstall, quiet, rehearse: None });
        assert_eq!(mode(r"C:\x\brave-rust.exe", &["https://example.com/setup"]), None);
        assert_eq!(mode(r"C:\setup\brave-rust.exe", &[]), None, "the folder does not count");
        assert_eq!(mode("BraveRust-Setup-0.5.0.exe", &[]), wanted(false, false));
        assert_eq!(mode("brave-rust.exe", &["--install", "/S"]), wanted(false, true));
        assert_eq!(mode("brave-rust.exe", &["--uninstall"]), wanted(true, false));
        let rehearsed = mode("brave-rust.exe", &["--install", "--rehearse=0.5.2"]).unwrap();
        assert_eq!(rehearsed.rehearse.as_deref(), Some("0.5.2"));
    }

    #[test]
    fn windows_learns_how_to_open_and_remove_it() {
        let entries = registry_entries(r"C:\p\brave-rust.exe", r"C:\p");
        let value = |key: &str, name: &str| {
            let found = entries.iter().find(|(k, n, _)| k == key && *n == name);
            found.map(|(_, _, v)| v.as_str()).unwrap_or_default()
        };
        let open = r"Software\Classes\BraveRustHTML\shell\open\command";
        assert_eq!(value(open, ""), r#""C:\p\brave-rust.exe" "%1""#);
        assert_eq!(value(UNINSTALL, "UninstallString"), r#""C:\p\brave-rust.exe" --uninstall"#);
        assert_eq!(value(REGISTERED, NAME), format!(r"{CLIENT}\Capabilities"));
        assert!(entries.iter().all(|(key, _, _)| key.starts_with(r"Software\")));
    }

    #[test]
    fn finds_running_programs() {
        assert!(!is_running(Path::new(r"C:\nowhere\brave-rust.exe")));
        let own = std::env::current_exe().unwrap();
        assert!(!is_running(&own), "this process does not count");
        assert!(image_path(std::process::id()).is_some_and(|p| Path::new(&p) == own));

        let ping = Path::new(r"C:\Windows\System32\PING.EXE");
        let mut child = Command::new(ping)
            .args(["-n", "30", "127.0.0.1"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let found = is_running(ping);
        let _ = child.kill();
        let _ = child.wait();
        assert!(found);
    }
}
