//! Puts the icon, the version and the manifest into the program.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Drawn from `assets/brave-rust.svg`, for each size on its own.
const ICON: &str = "assets/brave-rust.ico";

/// Current system controls, sharp text on every display, and no request for more
/// rights than the user has.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
      processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
  </windowsSettings></application>
</assembly>
"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // Libraries that the program needs from the start come from Windows, never from the
    // folder it was downloaded to.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }

    // MSVC links the `.res` that rc.exe writes; GNU ld needs windres' COFF object.
    let is_gnu = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu");
    let rc_path = if is_gnu {
        PathBuf::from("windres")
    } else if let Some(path) = find_rc_exe() {
        path
    } else {
        println!("cargo:warning=Windows SDK rc.exe not found; skipping icon & version resource embedding");
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let ico_path = out_dir.join("brave_rust.ico");
    let rc_file = out_dir.join("brave_rust.rc");
    let res_file = out_dir.join(if is_gnu { "brave_rust_res.o" } else { "brave_rust.res" });
    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION missing");
    let version_commas = format!("{},0", version.replace('.', ","));

    if let Err(err) = fs::copy(ICON, &ico_path) {
        println!("cargo:warning=failed copying {ICON}: {err}");
        return;
    }

    let manifest = out_dir.join("brave_rust.manifest");
    if let Err(err) = fs::write(&manifest, MANIFEST) {
        println!("cargo:warning=failed writing the manifest: {err}");
        return;
    }
    let manifest = manifest.to_string_lossy().replace('\\', "/");

    // Use forward slashes in `.rc` so rc.exe parses paths cleanly on Windows.
    let ico_escaped = ico_path.to_string_lossy().replace('\\', "/");
    let rc_content = format!(
        r#"1 ICON "{ico_escaped}"
1 24 "{manifest}"

1 VERSIONINFO
FILEVERSION {version_commas}
PRODUCTVERSION {version_commas}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "AdhaRafi"
            VALUE "FileDescription", "Brave Rust"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "brave-rust"
            VALUE "OriginalFilename", "brave-rust.exe"
            VALUE "ProductName", "Brave Rust"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    if let Err(err) = fs::write(&rc_file, rc_content) {
        println!("cargo:warning=failed writing brave_rust.rc: {err}");
        return;
    }

    let mut compile = Command::new(&rc_path);
    if is_gnu {
        compile.arg(&rc_file).args(["-O", "coff", "-o"]).arg(&res_file);
    } else {
        compile.arg("/nologo").arg("/fo").arg(&res_file).arg(&rc_file);
    }
    match compile.output() {
        Ok(out) if out.status.success() && res_file.exists() => {
            println!("cargo:rustc-link-arg-bins={}", res_file.display());
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            println!(
                "cargo:warning=resource compiler failed ({}): {} {}",
                out.status,
                stdout.trim(),
                stderr.trim()
            );
        }
        Err(err) => {
            println!("cargo:warning=failed executing {}: {err}", rc_path.display());
        }
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    // 1. Check PATH first
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }

    // 2. Scan standard Windows 10/11 SDK kits directory (newest version first)
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => "x64",
    };

    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = fs::read_dir(kits_bin).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    versions.reverse();

    for ver_dir in versions {
        let candidate = ver_dir.join(arch).join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}
