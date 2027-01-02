<div align="center">

<img src="assets/brave-rust.svg" width="96" alt="Brave Rust logo" />

# Brave Rust

A small, fast browser for Windows that blocks ads and steps aside while you play. Written in Rust.

[![Release](https://img.shields.io/github/v/release/strykertyler0-cloud/brave-rust?label=release&color=f2502f)](https://github.com/strykertyler0-cloud/brave-rust/releases/latest)
[![CI](https://github.com/strykertyler0-cloud/brave-rust/actions/workflows/ci.yml/badge.svg)](https://github.com/strykertyler0-cloud/brave-rust/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-555)](LICENSE)

<img src="docs/screenshots/new-tab.png" width="900" alt="The new tab page of Brave Rust" />

</div>

## Install

1. Download `BraveRust-Setup-1.0.1.exe` from the [latest release](https://github.com/strykertyler0-cloud/brave-rust/releases/latest).
2. Run it. It needs no administrator rights.

Works on 64-bit Windows 10 and 11. Windows 10 may also need Microsoft's free [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/consumer/).

The program is not code signed, so Windows may warn you the first time. To use it without installing, download the zip and run `brave-rust.exe --portable`.

## What is better than the original

This is a fork of [AdhaRafi/brave-rust](https://github.com/AdhaRafi/brave-rust). Compared with its version 0.2.0:

| | Original 0.2.0 | This version, 1.0.1 |
|---|---|---|
| **Start: something to see and type in** | 0.87 s | **0.06 s** |
| **Start: fully drawn** | 0.87 s | **0.44 s** |
| **Memory**, new tab page / YouTube | 235 / 702 MB | 230 / 694 MB, about the same |
| **Installing** | A PowerShell script | An installer, and updates from inside the browser |
| **Tabs** | Pin and sleep | Also groups, two pages side by side, tabs down the side, previews, search, and your tabs back after a restart |
| **Sleeping tabs** | After a fixed time | Heavy ones first, and they wake when you point at them |
| **Gaming mode** | – | Starts with your game, frees memory and limits downloads |
| **Passwords** | – | Saved, filled in and encrypted, new ones made for you, a check-up, import and export |
| **Ad blocking** | On or off for each site | Off, Standard or Strict for each site, harmless stand-ins for ad scripts, and your own rules |
| **Privacy** | HTTPS upgrade | Also fingerprinting protection, encrypted DNS, cookie blocking and a privacy report |
| **Bookmarks** | A list | A bar with icons, dragging into tabs, and import from other browsers |
| **Downloads** | A list | Several parts at once, going on after a lost connection or a restart, and a checksum check |
| **Extensions** | From a folder | Also straight from the Chrome Web Store |
| **Look** | One dark theme, 6 wallpapers | 13 themes in light and dark, 12 new wallpapers |
| **Settings** | A side panel | Full pages with a search, and shortcuts you can change |
| **Safety net** | – | Tabs come back after a crash, a daily safety copy, and a bad update undoes itself |
| **Tests** | 52 | 198, and 23 areas tested in the real browser |

Measured on one Windows 11 PC, both the same way, the memory with 0.10.1, which 1.0.0 matches. From the second start on, the window first shows a picture of your new tab page. You can type and click in it while the engine loads. If you want a window at once, turn on **Get ready when Windows starts** in Settings, Performance. It costs about 143 MB of memory while it waits.

The [engineering report](docs/engineering-report-1.0.0.md) has all measurements, tests and known limits of 1.0.

<img src="docs/screenshots/split-view.png" width="49%" alt="Two pages side by side and a tab group" /> <img src="docs/screenshots/side-tabs-light.png" width="49%" alt="Light theme with tabs down the side" />
<img src="docs/screenshots/themes.png" width="49%" alt="Themes" /> <img src="docs/screenshots/privacy.png" width="49%" alt="The privacy report" />
<img src="docs/screenshots/gaming.png" width="49%" alt="Gaming mode" /> <img src="docs/screenshots/shields.png" width="49%" alt="Shields for one site" />
<img src="docs/screenshots/downloads.png" width="49%" alt="Downloads" /> <img src="docs/screenshots/passwords.png" width="49%" alt="The password check-up" />

## Good to know

- The program, the tabs, the toolbar and the installer are written in Rust. Menus, settings and the new tab page are still drawn by web code inside the browser.
- Pages run in Microsoft's WebView2 engine, which is based on Chromium. Most of the memory is the engine and the websites.
- Not every Chrome extension works. Ones that need the side panel, sync or full control of tabs do not, and none run in private windows.
- Fingerprinting protection makes you harder to recognize, not anonymous.
- Your data stays on your PC. There is no account.

## Shortcuts

| Keys | Action |
|---|---|
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | New tab / close tab / reopen closed tab |
| `Ctrl+Shift+P` | Search everything: tabs, commands, bookmarks, history |
| `Ctrl+Shift+E` | Two pages side by side |
| `Ctrl+Shift+N` | Private window |
| `Alt+S` | Shields for this site |
| `Ctrl+Shift+M` | Performance |
| `Ctrl+/` | All shortcuts |

## Build

With Rust and the MSVC toolchain:

```powershell
cargo build --release
cargo test
./scripts/test-app.ps1 target/release/brave-rust.exe
```

[CONTRIBUTING.md](CONTRIBUTING.md) explains how to take part, [CHANGELOG.md](CHANGELOG.md) lists every change, and [SECURITY.md](SECURITY.md) covers security.

## License

[MIT](LICENSE). Copyright (c) 2026 AdhaRafi and contributors.

Brave Rust is an independent project. It is not affiliated with, endorsed by or sponsored by Brave Software, Inc. "Brave" is a trademark of Brave Software, Inc.
