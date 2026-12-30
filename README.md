<div align="center">

<img src="assets/brave-rust.svg" width="96" alt="Brave Rust logo" />

# Brave Rust

A small, fast desktop browser for Windows with ad blocking built in, written in Rust.

[![Release](https://img.shields.io/github/v/release/strykertyler0-cloud/brave-rust?label=release&color=f2502f)](https://github.com/strykertyler0-cloud/brave-rust/releases/latest)
[![CI](https://github.com/strykertyler0-cloud/brave-rust/actions/workflows/ci.yml/badge.svg)](https://github.com/strykertyler0-cloud/brave-rust/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-555)](LICENSE)

<img src="docs/screenshots/new-tab.png" width="900" alt="The new tab page of Brave Rust" />

</div>

> [!NOTE]
> Brave Rust is an independent project. It is not affiliated with, endorsed by or sponsored by Brave Software, Inc. "Brave" is a trademark of Brave Software, Inc.
>
> This is a fork of [AdhaRafi/brave-rust](https://github.com/AdhaRafi/brave-rust), with a new interface since 0.3.0.

## Install

You need 64-bit Windows 10 or 11 with the Microsoft Edge WebView2 Runtime. Windows 11 includes it.

Download `BraveRust-Setup-0.6.0.exe` from the [latest release](https://github.com/strykertyler0-cloud/brave-rust/releases/latest) and run it. It installs for your Windows account only, without administrator rights, and lets you choose the look on the way in. From then on the browser tells you when there is a new version and installs it if you say so. You can remove it in Windows Settings; it asks whether your data should go too.

To use it without installing, download the zip, extract it and run `brave-rust.exe`. Your data lives in `%LOCALAPPDATA%\brave-rust` either way. To keep it next to the program instead, run `brave-rust.exe --portable`.

The program is not code signed, so Windows SmartScreen may warn you the first time. Each file has a `.sha256` file you can compare with `Get-FileHash`.

## What it does

**Tabs**
- Across the top or down the side, with groups that have names and colors.
- Two pages side by side in one window.
- A panel to search open tabs, reopen closed ones, close duplicates, save sets of tabs, and see how much memory each one uses.
- Pin, lock, mute, duplicate, preview, drag to reorder or into a window of its own.
- Unused tabs sleep after five minutes and give all their memory back after half an hour, or sooner when more than six are loaded or the PC runs short of memory. Back, Forward and your place on the page are kept. You choose the times. Pinned tabs, tabs playing sound, tabs you typed something in and sites you name stay loaded.

**Profiles**
- Separate history, cookies, bookmarks, passwords, settings, extensions, permissions and sessions. Each profile runs as its own process on its own folder. Profiles are not locked: anyone using your Windows account can open them.

**Getting around**
- The command palette (`Ctrl+Shift+P`) searches open tabs, commands, bookmarks and history.
- The address bar suggests open tabs, bookmarks and history, completes site names, and knows search words such as `yt cats`.
- A new tab page you arrange yourself: greeting, clock, shortcuts, weather, notes, to-do list, countdown, bookmarks and recent pages, in front of one of eight scenes or your own image.
- Every search box shows the icon of your search engine. Click it to switch.

**Your own look**
- Light or dark, eight accent colors or one you mix yourself, a tinted window, sharp, soft or round corners, tabs on top or at the side.

**Downloads**
- Larger files are loaded in up to 8 parts at once when the website allows it.
- A page of their own with search, kinds, speed and time left. Pause and resume one or all, also after a lost connection or a restart of the browser.
- Asks before saving the same file twice, and can sort files into folders by kind.

**History**
- A page of its own, by day or by site, with quick ranges, search by words or `site:example.com`, and deleting several entries at once.

**Passwords**
- Import the passwords you have in Brave, Chrome, Edge or Firefox from the file they export.
- Fill a login from the field itself or from the key button in the toolbar, and save new ones as you sign in.
- Passwords are encrypted with your Windows account and never leave the PC. If Windows Hello is set up, it is asked before one is shown or copied.

**Privacy**
- Ads and trackers are blocked with [adblock-rust](https://github.com/brave/adblock-rust), EasyList and EasyPrivacy. You can turn blocking off per site.
- `https` where a site has it, or `https` only. Third-party cookies are blocked. DNS can be encrypted.
- Every permission a site gets is asked for once and listed in Settings.
- Fingerprinting protection adds noise to what pages read back from canvas and audio, different for every site and every start. It makes you harder to recognize, not anonymous: your address, screen, language, fonts and hardware stay visible, and background workers are not covered.
- Private windows write nothing to the history database, and their cookies and cache are discarded on close.

**Extensions**
- Browse, search and add them from the Chrome Web Store inside the browser, or add a `.crx` or `.zip` file or a folder. You see what an extension may do first.
- They have toolbar buttons and options pages, and can be updated.
- They run in Microsoft's WebView2 engine, which supports part of what Chrome offers. Extensions that work inside pages, block content or open a small window usually work. Ones that need Chrome's side panel, sync, sign-in or full control of tabs do not, and none run in private windows.

<img src="docs/screenshots/split-view.png" width="49%" alt="Two pages side by side and a tab group" /> <img src="docs/screenshots/side-tabs-light.png" width="49%" alt="Light theme with tabs down the side and the Tabs panel" />
<img src="docs/screenshots/downloads.png" width="49%" alt="The downloads page with two running downloads" /> <img src="docs/screenshots/extensions.png" width="49%" alt="Discovering extensions" />
<img src="docs/screenshots/settings.png" width="49%" alt="Appearance settings" /> <img src="docs/screenshots/installer.png" width="49%" alt="The installer" />

## Speed

Measured on one Windows 11 PC, 0.5.2 and 0.6.0 taking turns.

| | 0.5.2 | 0.6.0 |
|---|---:|---:|
| Start until the window has its shape | 53 ms | 52 ms |
| Start until the new tab page is complete, median of nine | 502 ms | 501 ms |
| The same with "Keep ready in the background" on | about 40 ms | about 40 ms |
| New tab page to a local page drawn | 67 ms | 68 ms |
| Private memory with 1 / 10 tabs, lowest of two | 188 / 508 MB | 190 / 515 MB |
| Processor time for four kinds of busy pages, 6 s each | 4.3 s | 4.0 s |
| 60 MB from a server that gives each connection 2 MB/s | 10.5 s | 4.0 s |
| 600 MB from a server without a limit, on the same PC | 1.1 s | 0.6 s |

Nearly all of a full start is Microsoft's WebView2 engine and the graphics driver getting ready. Memory levels off because at most six pages stay loaded. Nearly all of it is the engine as well; the browser's own process takes about 10 MB.

## Keyboard shortcuts

| Keys | Action |
|---|---|
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | New tab / close tab / reopen closed tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+1` to `Ctrl+8`, `Ctrl+9` | Go to that tab, or the last one |
| `Ctrl+N` / `Ctrl+Shift+N` | New window / new private window |
| `Ctrl+L` or `Alt+D` | Address bar |
| `Ctrl+Shift+P` | Command palette |
| `Ctrl+Shift+A` | Search tabs, closed tabs and saved sessions |
| `Ctrl+Shift+E` / `F6` | Split view on or off / other side |
| `Ctrl+Shift+G` | Put the tab in a new group |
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

You can change these in Settings.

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
| `src/app.rs` | Windows, layout and the event loop |
| `src/app/` | One file per area: tabs, tab strip, pages, profiles, extensions, downloads, updates, privacy, logins |
| `src/ui/` | The interface: plain HTML, CSS and JavaScript embedded in the program |
| `src/webview/` | Page WebViews and the Windows WebView2 calls |
| `src/shields/` | Filter engine, list updates and fingerprinting protection |
| `src/guard.rs` | What happens to each page and request before it loads |
| `src/engine_prefs.rs` | Settings that only the engine itself can apply |
| `src/memory_saver.rs` | When tabs sleep and unload |
| `src/profiles.rs`, `src/instance.rs` | Profile folders, and one process for each |
| `src/setup/` | The installer: its window, installing, updating and removing |
| `src/updates.rs` | Asking GitHub for new versions, checking and fetching them |
| `src/fetch.rs` | Downloads in several parts |
| `src/store.rs`, `src/extensions.rs` | The Chrome Web Store, and unpacking extensions |
| `src/storage.rs` | SQLite: bookmarks, history, settings, sessions, downloads |
| `src/types.rs` | Shared types, layout sizes, messages between interface and host |

See [CONTRIBUTING.md](CONTRIBUTING.md), [CHANGELOG.md](CHANGELOG.md) and [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE). Copyright (c) 2026 AdhaRafi and contributors.
