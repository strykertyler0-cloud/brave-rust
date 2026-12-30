<div align="center">

<img src="assets/brave-rust.svg" width="96" alt="Brave Rust logo" />

# Brave Rust

A small, fast desktop browser for Windows with ad blocking built in, written in Rust.

[![Release](https://img.shields.io/github/v/release/strykertyler0-cloud/brave-rust?label=release&color=b8431a)](https://github.com/strykertyler0-cloud/brave-rust/releases/latest)
[![CI](https://github.com/strykertyler0-cloud/brave-rust/actions/workflows/ci.yml/badge.svg)](https://github.com/strykertyler0-cloud/brave-rust/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-555)](LICENSE)

<img src="docs/screenshots/command-palette.png" width="900" alt="A page open in Brave Rust with side tabs and the command palette on top" />

</div>

> [!NOTE]
> Brave Rust is an independent project. It is not affiliated with, endorsed by or sponsored by Brave Software, Inc. "Brave" is a trademark of Brave Software, Inc.
>
> This is a fork of [AdhaRafi/brave-rust](https://github.com/AdhaRafi/brave-rust), with a new interface since 0.3.0.

## Install

You need 64-bit Windows 10 or 11 with the Microsoft Edge WebView2 Runtime. Windows 11 includes it.

1. Download the zip from the [latest release](https://github.com/strykertyler0-cloud/brave-rust/releases/latest).
2. Extract it and run `brave-rust.exe`.

Your profile lives in `%LOCALAPPDATA%\brave-rust`. To keep everything next to the program instead, run `brave-rust.exe --portable`.

The program is not code signed, so Windows SmartScreen may warn you the first time. Each release has a `.sha256` file you can compare with `Get-FileHash`.

To offer Brave Rust as a default browser, without admin rights:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\install-default-browser.ps1
```

`uninstall-default-browser.ps1` reverses it and keeps your profile unless you pass `-RemoveData`.

## What it does

**Tabs**
- Tabs down the side or across the top. The sidebar collapses to icons.
- Drag to reorder, pin, mute, duplicate, close the others, and reopen closed tabs.
- Reopen the tabs from last time, on request or at every start.
- Memory Saver puts unused tabs to sleep after a minute. It unloads them after five minutes, or sooner when more than four are awake. Pinned tabs and tabs playing sound stay awake.

**Getting around**
- The command palette (`Ctrl+Shift+P`) searches open tabs, commands, bookmarks and history.
- The address bar suggests open tabs, bookmarks and history, and completes site names.
- Find in page shows the match count.
- The new tab page has your shortcuts and the pages you visit often.

**Privacy**
- Ads and trackers are blocked with [adblock-rust](https://github.com/brave/adblock-rust), EasyList and EasyPrivacy. You can turn blocking off per site.
- `http` pages are switched to `https` where possible.
- Private windows write nothing to the history database, and their cookies and cache are discarded on close.

**Everything else**
- Light, dark and system themes, five accent colours, and new tab backgrounds including your own image.
- Bookmarks, history, downloads, zoom, printing, full screen and developer tools.
- Unpacked Manifest V3 extensions, plus four built-in page tweaks.
- Google, Brave Search, DuckDuckGo or any search address you enter.

<img src="docs/screenshots/new-tab.png" width="49%" alt="New tab page, dark theme" /> <img src="docs/screenshots/top-tabs-light.png" width="49%" alt="Light theme with tabs across the top" />
<img src="docs/screenshots/settings.png" width="49%" alt="Settings panel beside a page" /> <img src="docs/screenshots/private-window.png" width="49%" alt="Private window" />

## Speed

0.3.0 against 0.2.0 on the same Windows 11 PC, with the full filter lists loaded and one new tab open. Figures are medians of six starts each, run alternately.

| | 0.2.0 | 0.3.0 |
|---|---:|---:|
| Start to first paint | 861 ms | 461 ms |
| Private memory, whole process tree | 335 MB | 209 MB |

The program file grew by about a third, because the filter engine is now compiled for speed instead of size.

## Keyboard shortcuts

| Keys | Action |
|---|---|
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | New tab / close tab / reopen closed tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+1` to `Ctrl+8`, `Ctrl+9` | Go to that tab, or the last one |
| `Ctrl+N` / `Ctrl+Shift+N` | New window / new private window |
| `Ctrl+L` or `Alt+D` | Address bar |
| `Ctrl+Shift+P` | Command palette |
| `Ctrl+Shift+B` | Collapse or expand the sidebar |
| `Ctrl+D` / `Ctrl+Shift+O` | Bookmark this page / show bookmarks |
| `Ctrl+H` / `Ctrl+J` | History / downloads |
| `Ctrl+F` | Find in page |
| `Ctrl+M` | Mute or unmute the tab |
| `Ctrl+R` or `F5` / `Ctrl+Shift+R` or `Ctrl+F5` | Reload / reload without the cache |
| `Alt+Left` / `Alt+Right` | Back / forward |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom in / out / reset |
| `Ctrl+P` / `F11` / `F12` | Print / full screen / developer tools |
| `Ctrl+Shift+Del` | Delete browsing data |

## Build

You need Rust with the MSVC toolchain (`x86_64-pc-windows-msvc`).

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
```

The GNU toolchain also works, but `WebView2Loader.dll` then has to sit beside the program.

### How it fits together

One WebView draws the whole interface, including the new tab page. Each open page is its own WebView placed above it. Menus and the palette appear over a page through holes cut in that page's window, so nothing on the page moves.

| Path | Contents |
|---|---|
| `src/app.rs` | Windows, tabs, layout, sessions and the event loop |
| `src/ui/` | The interface: plain HTML, CSS and JavaScript embedded in the program |
| `src/webview/` | Page WebViews and the Windows WebView2 calls |
| `src/shields/` | Filter engine and list updates |
| `src/memory_saver.rs` | When tabs sleep and unload |
| `src/storage.rs` | SQLite: bookmarks, history, settings, session |
| `src/types.rs` | Shared types, layout sizes, messages between interface and host |

See [CONTRIBUTING.md](CONTRIBUTING.md), [CHANGELOG.md](CHANGELOG.md) and [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE). Copyright (c) 2026 AdhaRafi and contributors.
