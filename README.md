<div align="center">

<img src="assets/brave-rust.svg" width="96" alt="Brave Rust logo" />

# Brave Rust

A small, fast browser for Windows that blocks ads and steps aside while you play. Written in Rust.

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

Download `BraveRust-Setup-0.10.0.exe` from the [latest release](https://github.com/strykertyler0-cloud/brave-rust/releases/latest) and run it. It installs for your Windows account only and needs no administrator rights. The first start helps you pick a look and bring your bookmarks. From then on the browser tells you when there is a new version and installs it if you say so. You can remove it in Windows Settings; it asks whether your data should go too.

To use it without installing, download the zip, extract it and run `brave-rust.exe`. Your data lives in `%LOCALAPPDATA%\brave-rust` either way. To keep it next to the program instead, run `brave-rust.exe --portable`.

The program is not code signed, so Windows SmartScreen may warn you the first time. Each file has a `.sha256` file you can compare with `Get-FileHash`.

## What it does

**Tabs**
- Across the top or down the side, with groups that have names and colors.
- Two pages side by side in one window.
- A panel to search open tabs, reopen closed ones, close duplicates, save sets of tabs, and see how much memory each one uses.
- Pin, lock, mute, duplicate, preview, drag to reorder or into a window of its own.
- Drag a bookmark, a shortcut or an entry of a list to the strip to open it in a new tab.
- Unused tabs sleep after five minutes and give all their memory back after half an hour, or sooner when more than six are loaded or the PC runs short of memory. While it has plenty, two more you just used stay ready. Back, Forward and your place on the page are kept. Heavy tabs go sooner than light ones, and a sleeping tab starts to wake when you point at it. You choose the times. Pinned tabs, tabs playing sound, tabs you typed something in and sites you name stay loaded.

**Gaming mode**
- Starts by itself when a game fills the screen, or when you say so. The browser moves to slow, efficient cores, puts background tabs to sleep, gives memory back, holds downloads to a limit you choose and waits with updates. Tabs that play sound keep playing. When the game ends, everything goes back to normal.
- You choose how far it steps aside, for all games or for one: a little, so that a guide or a stream beside the game goes on, normally, or all the way. Each game can have a download limit of its own.
- Add a program it does not notice, or say that something is not a game.
- Games are recognized from outside: by the list Windows keeps of them, or by a window that fills the screen. The browser never opens a game's process.
- Performance at a glance (`Ctrl+Shift+M`): memory, processor, and the busiest tabs, each with a button to put it to sleep.
- Limits for memory and download speed that also hold outside of games.

**Getting around**
- The command palette (`Ctrl+Shift+P`) searches open tabs, commands, bookmarks and history.
- The address bar suggests open tabs, bookmarks and history, completes site names, and knows search words such as `yt cats`.
- A new tab page with the time, a search box and your shortcuts. If you like, add a greeting, weather, notes, to-do list, countdown, bookmarks and recent pages, in front of one of the eight backgrounds or your own image.
- Every search box shows the icon of your search engine. Click it to switch.

**Your own look**
- Nine themes, each in light and dark, and eight backgrounds that the browser draws for your screen.
- Animations that follow Windows, or on or off as you like.
- Eight accent colors or one you mix yourself, a tinted window, sharp, soft or round corners, tabs on top or at the side.

**Downloads**
- Larger files are loaded in up to 8 parts at once when the website allows it.
- A page of their own with search, kinds, speed and time left. Pause and resume one or all, also after a lost connection or a restart of the browser.
- Asks before saving the same file twice, and can sort files into folders by kind.

**History**
- A page of its own, by day or by site, with quick ranges, search by words or `site:example.com`, and deleting several entries at once.

**Bookmarks**
- Bring them over from Brave, Chrome, Edge, Firefox, Opera, Vivaldi and others on the same PC.

**Passwords**
- Import the passwords you have in Brave, Chrome, Edge or Firefox from the file they export.
- Fill a login from the field itself or from the key button in the toolbar, and save new ones as you sign in.
- Passwords are encrypted with your Windows account and never leave the PC. If Windows Hello is set up, it is asked before one is shown or copied.

**Privacy**
- Ads and trackers are blocked with [adblock-rust](https://github.com/brave/adblock-rust), EasyList and EasyPrivacy, and the gaps they leave are closed. Off, Standard or Strict, for all sites or for one. Optional lists hide cookie notes and social media buttons.
- Tracking numbers are taken out of links. A site can be forgotten as soon as you close it, or kept from running scripts.
- Not covered: trackers that hide behind a site's own address (CNAME), and lists that need to change a page's scripts.
- `https` where a site has it, or `https` only. Third-party cookies are blocked. DNS can be encrypted.
- A privacy report shows what was stopped, day by day and on which websites, and which trackers turned up on several of them. It stays on this PC for 90 days and goes with the history.
- Each website has a page of its own: what it tried, the cookies it stored, what it may use, and switches for ads, trackers, fingerprinting, `https` and the scripts of other sites.
- Suggestions come from what websites really did here, such as Strict for one that tries hard to follow you.
- Every permission a site gets is asked for once and listed in Settings.
- Fingerprinting protection adds noise to what pages read back from canvas and audio, different for every site and every start. Strict also gives general answers about processor, memory and graphics card. It makes you harder to recognize, not anonymous: your address, screen, language and fonts stay visible, and background workers are not covered.
- Private windows write nothing to the history database, and their cookies and cache are discarded on close.

**Extensions**
- Browse, search and add them from the Chrome Web Store inside the browser, or add a `.crx` or `.zip` file or a folder. You see what an extension may do first.
- They have toolbar buttons and options pages, and can be updated.
- They run in Microsoft's WebView2 engine, which supports part of what Chrome offers. Extensions that work inside pages, block content or open a small window usually work. Ones that need Chrome's side panel, sync, sign-in or full control of tabs do not, and none run in private windows.

<img src="docs/screenshots/split-view.png" width="49%" alt="Two pages side by side and a tab group" /> <img src="docs/screenshots/side-tabs-light.png" width="49%" alt="Light theme with tabs down the side and the Tabs panel" />
<img src="docs/screenshots/shields.png" width="49%" alt="Shields for one site" /> <img src="docs/screenshots/privacy.png" width="49%" alt="The privacy report" />
<img src="docs/screenshots/themes.png" width="49%" alt="Themes, in light and dark" /> <img src="docs/screenshots/gaming.png" width="49%" alt="Gaming mode with settings for each game" />
<img src="docs/screenshots/welcome.png" width="49%" alt="The first start" /> <img src="docs/screenshots/installer.png" width="49%" alt="The installer" />

## Speed

Measured on one Windows 11 PC, 0.9.0 and 0.10.0 taking turns.

| Private memory of all processes | 0.9.0 | 0.10.0 |
|---|---:|---:|
| New tab page | 268 MB | 236 MB |
| A YouTube video, after half a minute | 797 MB | 709 MB |
| 13 small websites, just used | 533 MB | 490 MB |
| The same two minutes later | 465 MB | 432 MB |

| Start | 0.9.0 | 0.10.0 |
|---|---:|---:|
| The window shows the new tab page, from the second start on | 540 ms | 60 ms |
| The interface is really there | 540 ms | 475 ms |
| The same with nothing of the engine in memory, as after turning on the PC: shown | 840 ms | 125 ms |
| The interface is really there | 840 ms | 790 ms |

| Everything else | 0.9.0 | 0.10.0 |
|---|---:|---:|
| Switching between 8 of 13 tabs, median | 7.4 ms | 7.3 ms |
| A small page in a new tab, loaded | 61 ms | 60 ms |
| Scrolling a long article, median | 200 frames/s | 200 frames/s |

What the window shows first is a picture from the last start. It takes typing and clicks from then on, and hands them on when the engine is ready. After a change of settings or window size, one start goes without it.

`./scripts/test-app.ps1 <program> -Measure` measures memory with 13 websites, tabs, pages and warm starts.

| Gaming mode | Before | During |
|---|---:|---:|
| Memory in use (working set), 5 websites open | 780 MB | 36 MB |

Nearly all of a full start, and nearly all of the memory, is Microsoft's WebView2 engine and the graphics driver; the browser's own process takes about 13 MB.

## Keyboard shortcuts

| Keys | Action |
|---|---|
| `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` | New tab / close tab / reopen closed tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Alt+Q` | Back to the tab you came from |
| `Ctrl+1` to `Ctrl+8`, `Ctrl+9` | Go to that tab, or the last one |
| `Ctrl+Shift+PageUp` / `Ctrl+Shift+PageDown` | Move the tab |
| `Alt+P` / `Ctrl+Shift+K` | Pin / duplicate the tab |
| `Ctrl+N` / `Ctrl+Shift+N` | New window / new private window |
| `Ctrl+L` or `Alt+D` | Address bar |
| `Ctrl+Shift+P` | Command palette |
| `Ctrl+Shift+A` | Search tabs, closed tabs and saved sessions |
| `Ctrl+Shift+E` / `F6` | Split view on or off / other side |
| `Ctrl+Shift+G` | Put the tab in a new group |
| `Ctrl+Shift+B` | Collapse or expand the sidebar |
| `Ctrl+D` / `Ctrl+Shift+O` | Bookmark this page / show bookmarks |
| `Ctrl+H` / `Ctrl+J` | History / downloads |
| `Ctrl+F` / `F3` / `Shift+F3` | Find in page / next / previous |
| `Alt+S` / `Alt+Shift+S` | Shields for this site / privacy report |
| `Ctrl+Shift+M` | Performance |
| `Ctrl+M` | Mute or unmute the tab |
| `Ctrl+R` or `F5` / `Ctrl+Shift+R` or `Ctrl+F5` | Reload / reload without the cache |
| `Alt+Left` / `Alt+Right` | Back / forward |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom in / out / reset |
| `Ctrl+P` / `F11` / `F12` | Print / full screen / developer tools |
| `Ctrl+Shift+Del` | Delete browsing data |
| `Ctrl+Shift+W` / `Ctrl+/` | Close the window / all shortcuts |

You can change these in Settings.

## Build

You need Rust with the MSVC toolchain (`x86_64-pc-windows-msvc`).

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
./scripts/test-app.ps1 target/release/brave-rust.exe
```

The last line uses the browser itself, out of sight and with profiles of its own: tabs, downloads, privacy, crashes, updates that fail, every page in three sizes, and hundreds of random clicks.

The GNU toolchain also works, but `WebView2Loader.dll` then has to sit beside the program.

### How it fits together

One WebView draws the whole interface, including the new tab page. Each open page is its own WebView placed above it. Menus and the palette appear over a page through holes cut in that page's window, so nothing on the page moves.

| Path | Contents |
|---|---|
| `src/app.rs` | Windows, layout and the event loop |
| `src/app/` | One file per area: tabs, tab strip, pages, gaming mode, extensions, downloads, updates, privacy, logins |
| `src/ui/` | The interface: plain HTML, CSS and JavaScript embedded in the program |
| `src/webview/` | Page WebViews and the Windows WebView2 calls |
| `src/shields/` | Filter engine, levels, links, list updates and fingerprinting protection |
| `src/advice.rs` | Suggestions for more privacy, from what websites did |
| `src/guard.rs` | What happens to each page and request before it loads |
| `src/engine_prefs.rs` | Settings that only the engine itself can apply |
| `src/memory_saver.rs` | When tabs sleep and unload |
| `src/ui/look.rs`, `src/ui/motion.rs` | The themes, and the springs that things move on |
| `src/scenery.rs`, `src/jpeg.rs` | Drawing the backgrounds |
| `src/start_picture.rs`, `src/app/first_look.rs`, `src/webview/sketch.rs` | What the window shows until the engine is ready |
| `src/webview/read_ahead.rs` | Reading the parts of the engine that a start needs |
| `src/instance.rs` | One running browser per data folder |
| `src/bookmarks.rs` | Reading the bookmarks of other browsers |
| `src/former.rs` | Joining the profiles that versions before 0.7.0 had |
| `src/setup/` | The installer: its window, installing, updating and removing |
| `src/setup/trial.rs` | Going back to the version before when a new one does not start |
| `src/webview/holder.rs` | Finding out what keeps the engine busy when a start fails |
| `src/safety.rs` | The safety copy of the user's data, and mending a damaged database |
| `src/app/recovery.rs` | What happens after a crash |
| `src/updates.rs` | Asking GitHub for new versions, checking and fetching them |
| `src/fetch.rs` | Downloads in several parts |
| `src/store.rs`, `src/extensions.rs` | The Chrome Web Store, and unpacking extensions |
| `src/icons.rs` | The icons of websites, kept for bookmarks and lists |
| `src/storage.rs`, `src/storage/reports.rs` | SQLite: bookmarks, history, settings, sessions, downloads, reports |
| `src/types.rs` | Shared types, layout sizes, messages between interface and host |
| `tests/app/` | The tests that use the browser itself |

See [CONTRIBUTING.md](CONTRIBUTING.md), [CHANGELOG.md](CHANGELOG.md) and [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE). Copyright (c) 2026 AdhaRafi and contributors.
