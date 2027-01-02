# Changelog

All notable changes to **brave-rust** are documented in this file.

## [Unreleased]

### Changed
- **Tabs, toolbar, address bar and bookmarks bar are drawn in Rust** instead of by a web page. They look and work as before, and can be used as soon as the window is there, long before the engine has started.

### Fixed
- With many tabs open, the last ones ran over the window buttons. The strip now scrolls.

## [1.0.1] - 2026-12-31

### Changed
- **The installer is new inside.** It draws its window itself instead of loading a web page, so it opens complete, about six times as fast. It now also works where WebView2 is missing, and helps to get it.

### Fixed
- The installer no longer flashes in purple before its page appears.
- The top of the installer had a darker strip.
- On a busy PC, the browser could miss that a login was sent. The question whether to save the password did not appear, or a new password was kept without its user name.

## [1.0.0] - 2026-12-31

The first stable release.

### A new look
- **Every screen drawn anew**: tabs, toolbar, menus, settings, history, downloads, passwords, privacy report, extensions, the first-start guide and the installer. The tab in use, the toolbar and the page are one surface.
- **New icons**, all in one color. Only what is selected takes the color of your theme.
- **13 themes** in light and dark. Rust, Aurora, Citron and Dusk are new, the others have new colors.
- **Four new wallpapers**: Aurora, Pines, Canyon and Bloom. That makes 12.
- **A new home page**: a large clock, a larger search box and your shortcuts in one tray, and a new arrangement called Cover.
- **New animations** for pages, menus, the clock and the numbers of a download.
- The menu starts with tiles for what you need most.

### Passwords
- **A page of their own**, with search and a view for each website.
- **New passwords**, made on this PC. The browser offers one on pages that ask for it.
- **A check-up** finds weak passwords and ones used on several websites. If you ask it to, it also checks whether one is known from a leak: the service haveibeenpwned.com gets the first five characters of a checksum, never the password.
- Edit, export, and a Windows sign-in before a password is shown.

### Shields
- Ad scripts that websites insist on are replaced by harmless stand-ins, so fewer pages break or complain.
- Filter lists can now use scripts for single websites and rules that hide things by what they say.
- Write filter rules of your own in Settings.
- More filter lists are used. They cost about 5 MB of memory and 7 millionths of a second for each request.

### Downloads
- **A lost connection no longer ends a download.** It waits and goes on by itself, as it does when a website is busy.
- Start a waiting download right away, rename a finished file, enter up to 20 addresses at once, and sort the list.
- **Check a file** against the SHA-256 checksum its website shows.

### Faster
- **Get ready when Windows starts**, in Settings, Performance: the first window then opens at once too. It is off unless you turn it on, because it holds memory from then on.
- The tab bar answers right away when you go to a tab that was unloaded. Before, it waited for the page to be made.

### Fixed
- Tabs no longer lie on each other or on the button for a new tab when there are more of them than fit.
- A link opened from another program reaches the running browser also when the PC is very busy.
- Rules for single websites are in place before a page starts, also when it comes out of the cache.
- Pages no longer pass for clicked when they were not, which could let pop-ups through.

## [0.10.1] - 2026-12-31

### Fixed
- The close button of a tab no longer jumps to the right when the pointer leaves the tab. It fades where it is.
- Closing, opening, pinning and grouping tabs: they now move side by side. Before, the last tab could be cut off on its right, and tabs could slide over each other.
- In a window that fills the screen, a tab can be clicked at the very top edge of the screen again. The same goes for its close button and the button for a new tab.
- The outline around a tab that you hold stays within the tab.
- Tabs of a group that is folded or opened glide instead of jumping.
- The new tab page glides aside for the side panel and the panel to customize it instead of jumping.
- Pages, panels and messages are no longer cut off at an edge for a moment while they appear, and no scroll bar flashes up.
- In a narrow window, the button to add a shortcut could be cut off. The lock of a locked tab lay on the end of its title.
- Installer: "Not now" lay on top of the Update button and could not be clicked, and neither could "Keep it" and "Close" on other pages.
- Installer: the logo stays in one piece and fills up while the program is installed, instead of coming apart.
- A page that took the keyboard very early could leave what you had typed in the address bar instead of its address.
- A bookmark dropped exactly in the gap between two tabs opened behind all tabs instead of there.

## [0.10.0] - 2026-12-30

### New look
- **Nine new themes**, each in light and dark: Graphite, Carbon, Midnight, Fjord, Pine, Ember, Blush, Orchid and Paper. They color the whole browser, and each brings an accent color of its own.
- **Eight new backgrounds**, drawn by the browser itself for the size of your screen: Silk, Ridges, Nebula, Dunes, Folds, Horizon, Contours and Glass. Some take on the color of your theme.
- **A simpler new tab page**: the time, the search box and your shortcuts. Everything else is there if you turn it on.
- **Animations made anew.** Tabs, menus, panels and pages move on springs, which can be interrupted at any moment and go on from where they are.
- **A simpler logo**: a white lion, without the black square behind it.

### New
- Drag a bookmark, a shortcut or an entry of a list to the tab strip to open it in a new tab, right where you let go. Drop it on a tab to open it there, or on the bookmarks bar to move it.
- Point at a sleeping tab and it starts to wake before you click. If you do not, it goes back to sleep.

### Faster and lighter
- From the second start on, the window shows how it will look right away, while the engine is still starting. You can already type and click: it reaches the browser as soon as it is ready.
- The browser remembers which parts of the engine a start needs and has Windows read them all at once. That helps most with the first start after turning on the PC.
- Websites and the new tab page take less memory. The README has the numbers.
- Memory Saver knows how much each tab holds. Heavy ones, such as video sites, give their memory back sooner, light ones later.

### Changed
- The question whether to reopen the tabs from last time is gone. If you want them, they are in the menu: Reopen tabs from last time.
- Themes and backgrounds from before move to the closest new one.

### Fixed
- In a narrow window, the chosen tab could be out of sight.
- A tab that was put to sleep twice in a row could stay awake from then on.
- Text typed in the address bar was gone after switching to another program and back.

## [0.9.0] - 2026-12-30

### New
- **Privacy report.** See which ads and trackers were stopped, day by day, on which websites, and which trackers turned up on several of them. It stays on your PC, goes when you delete the history, and can be turned off. Private windows are never in it.
- **A page for each website.** What it tried, which cookies it stored and for how long, and what it may use. Delete one cookie, or everything it stored.
- **Suggestions from what really happened**, such as Strict for a website that tries hard to follow you, or taking back the camera from one you have not opened for weeks.
- **Finer Shields for each website.** Ads, trackers, fingerprinting, the upgrade to HTTPS and scripts from other sites each have a switch of their own.
- **Gaming mode with settings for each game.** Choose how far the browser steps aside, for all games or for one, and a download limit per game. Add a program it does not notice, or say that something is not a game.
- **Performance at a glance** (`Ctrl+Shift+M`): memory, processor and the busiest tabs, with a button to put each to sleep.
- **More shortcuts**: go to the tab you came from, move, pin and duplicate tabs, find the next match, open Shields or the privacy report, and close the window. All of them can be changed in Settings.

### Better
- Bookmarks, shortcuts, history and suggestions show the icons of their websites at once and keep them. A website you never opened here is asked for its icon once, without cookies. You can turn that off.
- The tab strip answers the moment you click, before the page behind it is ready.
- Closing a tab you just opened from a page takes you back to that page.
- Tabs that were only paused for a game work again as soon as it ends.
- Tabs you just used stay awake for two minutes, so going back and forth is instant.
- Menus, tabs, lists and pages move into place, the loading bar grows, and a change of colors fades. Windows decides whether things move, unless you choose for yourself.
- What was blocked is written to the disk now and then instead of for each request.

### Fixed
- Opening the window menu with `Alt+Space` froze the browser.
- Pressing the keys of a panel once more closes it instead of opening it again.

## [0.8.0] - 2026-12-30

This version adds no collection of features. It makes what is there safer and harder to break.

### New
- The cursor is in the address bar when the browser opens and in every new tab, so you can type at once.
- A new logo: a white lion on black.

### Safer
- A window that a website opens and fills itself no longer shows the address of the site it pretends to be.
- Websites can no longer open pages of the browser, such as the settings.
- The icons of websites come through the engine and are kept on your PC. Before, the interface asked for them itself at every start.
- The interface cannot load anything from the internet any more.
- Only libraries of Windows are loaded at the start, not a file that happens to lie beside the program.
- About says when Microsoft's WebView2 engine is out of date, and how to update it.

### Starting
- If another version is open and uses the same data, the browser says which one and offers to try again. Before, it only showed a number (0x8007139F).
- An engine left over from a run before is ended, and the browser starts.

### Your data and updates
- A new version has to show that it starts. If it fails twice, the version before comes back by itself and tells you.
- An update that does not run on your PC is not put in place at all.
- A download of an update goes on after the connection was lost.
- Once a day the browser checks its database and keeps a safety copy of bookmarks, passwords and settings. If the database is ever damaged, they come back from it. Your history is not in the copy, and deleting passwords deletes the copy too.
- If the engine or the interface crashes, your tabs come back by themselves.

### Gaming mode
- Knows the games that Windows knows, so games in a window count as well.
- Notices games that take long to start, and no longer takes a video or a presentation for a game.
- Tabs with a call stay awake. If you end gaming mode yourself, it stays off for that game.

### Websites
- Tested with 315 real websites, with and without protection. The two that it broke, gamespot.com and realtor.com, work now, and with them others that are built the same way.

### Fixed
- In small windows, settings keep their switches beside their text, and nothing sticks out of its card.
- Menus no longer open in the top left corner when their button is hidden.
- The names of sleeping tabs are easier to read.

### For developers
- `scripts/test-app.ps1` starts the real browser, out of sight, and checks it in ten areas. It runs for every change and before every release.

## [0.7.0] - 2026-12-30

### Gaming mode
- When a game fills the screen, the browser steps aside: it works on slow, efficient cores, puts background tabs to sleep, gives memory back and waits with updates. In a test with four open tabs, the memory it held in use went from 487 to 66 MB. Tabs that play sound keep playing, and all goes back to normal when the game closes.
- Start and stop it yourself in the menu or in Settings, Performance.
- Downloads that load in parts are held to 1 MB/s while you play. Choose another limit, or one that always holds.
- A memory limit: above it, the tabs you used longest ago are unloaded.
- Behind any other program the browser works quietly, unless something plays or downloads.

### Stronger Shields
- Three levels, for all sites or for one: Off, Standard and Strict. Strict also stops reports to other sites and hides more about your PC.
- The gaps that blocked ads leave in a page are closed.
- Tracking numbers are taken out of links, and pages that only count your click are skipped.
- The shield in the address bar shows who was blocked, and can block scripts or forget a site as soon as you close it.
- Optional lists hide cookie notes and social media buttons.
- The engine's own advertising features (Topics, Protected Audience and Shared Storage) are switched off.

### A new look
- A new logo.
- The installer is made anew.
- The first start asks one question at a time: colors, bookmarks, Shields and games.
- Tabs, menus, switches and pages glide into place. If Windows has its animation effects turned off, there are none here either, until you turn them on in Settings, Appearance.
- Windows open filling the screen. You can turn that off in Settings, On startup.
- With the window filling the screen, a click at the very top of the screen reaches the tab below it.

### Bookmarks from other browsers
- Bring them over from Brave, Chrome, Edge, Firefox, Opera, Vivaldi and others on the same PC, at the first start or with Import in the Bookmarks panel. Folders are kept as headings.

### One profile
- Separate profiles are gone. If you had several, their bookmarks, history, passwords and saved sessions are now together. Extensions from other profiles are here too, but switched off.
- Sign-ins of the other profiles could not be brought along, so you sign in once more on those sites. Settings, About shows the old folders and can delete them.

### Fixed
- A download no longer gets a "(1)" because of a file of the same name in a different folder.

## [0.6.0] - 2026-12-30

### A new installer
- Installing, updating and removing happen in a window that looks and works like the browser itself. Choose colors, tab position and accent on the way in; the window shows at once how it will look.
- When a version is installed already, it shows what is new and keeps all your data.

### Updates from inside the browser
- The browser asks GitHub for new versions twice a day and shows when there is one, with its notes. One click fetches it, and a restart brings your tabs back.
- Every download is compared with the checksum GitHub publishes. One that does not match is not used.
- It can update by itself, or not look at all. Both are in Settings, About and updates.

### Downloads
- Larger files are loaded in up to 8 parts at once when the website allows it. From a server that limits each connection, a test file arrived in 4.0 seconds instead of 10.5.
- A page of its own, with search, kinds of files, speed curves, time left, pause and resume for one or all, and downloads from an address you paste.
- A download continues after a lost connection and after the browser was closed. If the file has changed on the website meanwhile, it says so instead of mixing the two.
- Let a file open when it is done, delete it from the list, or be told on the taskbar.

### History
- A page of its own, by day or by site, with quick ranges and search by words or `site:example.com`.
- Select several entries to open or delete them together.
- Every day you visited a page is kept, not just the last one.

### Extensions
- Browse and search the Chrome Web Store inside the browser, with categories and a list to begin with. Add one after you have seen what it may do.
- Ones that need something this browser cannot do say so before you add them, as far as that can be told.

### Settings
- A new page with an overview, fewer and clearer groups, and a search that marks what it found.

### Fixed
- Back and Forward also go through settings, history, downloads and the new tab page.
- Changing what sites may do by default no longer loses your place in Settings.
- "Show in folder" works for folders with spaces and commas in their name.
- The picture shown when pointing at a tab goes away when the tab does.

## [0.5.2] - 2026-12-30

### Faster
- The window shows its real shape about 0.05 seconds after you start the browser. Before, it stayed blank until the engine was ready, about half a second.
- "Keep ready in the background" (Settings, Performance) reopens the browser in about 0.04 seconds after you close it. It is off by default, because the waiting part keeps 60 to 240 MB of memory.
- A bookmark or shortcut starts to load while you are still pressing the mouse button.
- Pages that change their title or address all the time use much less processor time.

### Less memory
- No empty web page waits in the background any more. With one tab, the browser takes about 30 MB less.
- Six tabs stay loaded instead of twelve, and unused ones are unloaded after 30 minutes instead of an hour. If you chose your own numbers, they are kept.
- When the PC itself runs short of memory, unused tabs are unloaded after two minutes.
- An unloaded tab now keeps its Back and Forward pages and its place on the page. A tab you typed something in is never unloaded, and you can name sites that should never sleep.

### Search and the new tab page
- Every search box shows the icon of your search engine: Google, Brave Search, DuckDuckGo, Bing, Ecosia or Startpage. Click it to switch.
- The search box on the new tab page suggests open tabs, bookmarks and history while you type.
- Four new scenes: Aurora, Dunes, Harbor and Mist. The background can follow the time of day.
- A greeting with your name if you like, three clock styles and three shortcut styles.

### Your own look
- Mix your own accent color. It is adjusted where text would be hard to read. Rose and Slate are new.
- Give the whole window a touch of the accent color, choose sharp, soft or round corners, and add a Home button.
- A short note when Shields has blocked 100, 1,000 and more ads and trackers. You can turn it off.

### Fixed
- Typing the address of a router or another device at home, such as `192.168.1.1`, opened `https` and failed. It opens `http` now.
- Typing the name of a site that only has `http` failed. It is now tried over `http` when nothing answers over `https`, but never when the certificate is wrong.
- With a different scene every day, the scene changed at midnight in London, not at yours.

## [0.5.1] - 2026-12-30

### Fixed
- If a bookmark, password, history or permission change cannot be written to disk, the browser now says so. Before, it failed without a word, and "Deleted history" could show when nothing was deleted.

### Under the hood
- The ad and tracker check no longer builds two descriptions per web request that nothing read.
- The memory saver is simpler, one duplicate address parser is gone, and code nothing used was removed. The compiler now points out unused code by itself.

## [0.5.0] - 2026-12-30

### Tabs
- Tab groups with names and colors. Fold them, drag them as one, or close them together.
- Split view: two pages side by side in one window. Drag a tab onto the page, or press `Ctrl+Shift+E`. The divider moves.
- A Tabs panel (`Ctrl+Shift+A`) finds open tabs, lists closed ones, closes duplicates, saves sets of tabs to open again, and shows the memory each tab uses.
- Lock a tab so it cannot be closed by accident, move it to a window of its own, or put it to sleep yourself.
- Pointing at a tab shows a small picture of the page.
- Groups, locks and split views come back with the session.

### Profiles
- Separate profiles, each with its own history, cookies, bookmarks, passwords, settings, extensions, permissions and session. Each runs as its own process on its own folder.
- A switcher in the toolbar with names, pictures and colors.

### Extensions
- Install from a Chrome Web Store address, a `.crx` or `.zip` file, or a folder. You see what an extension may do before it is added.
- Toolbar buttons with their pop-ups, options pages, updates, on and off, and removal.
- They run in Microsoft's WebView2 engine, which supports part of what Chrome does. Extensions that need Chrome's side panel, sync, sign-in or full tab control do not work.

### Downloads
- A queue, pause and resume, speed and time left, a search box and kinds of files.
- A download picks up again after a lost connection, and a failed or interrupted one can be tried again, also after a restart. An incomplete file is never shown as finished.
- It asks before saving a file you already have, can sort files into folders by kind, and warns before closing would stop a download.

### New tab page
- Widgets: weather, notes, to-do list, countdown, bookmarks, recent and often visited pages. Choose which ones show, and in what order.
- Your own shortcuts that you can drag, more backgrounds, a different one every day if you like, and quick settings beside the page.
- Weather is off until you add a place. It comes from Open-Meteo, which then receives that place.

### Privacy and security
- Permission questions belong to the browser now, with every answer listed in Settings and in the Shields menu.
- HTTPS-only browsing, with a warning you can pass. Without it, a site that has no secure version now opens over `http` instead of failing.
- Third-party cookies are blocked, sites are asked not to sell your data (Global Privacy Control), and video calls do not reveal your local address.
- Encrypted DNS through Cloudflare, Quad9, AdGuard or your own server.
- Delete one site's data, or chosen data every time you close the browser.
- Fingerprinting protection was reviewed. It no longer changes the processor, memory and graphics card readings: a page could compare them with what a background worker reports, which made you easier to single out, not harder. Canvas and audio noise is harder to detect and to average out. It does not make you anonymous.

### Settings
- Fifteen sections with search. New: startup pages, search words such as `yt cats`, tab sleep times, site permissions, profiles, and shortcuts that you can record yourself.

### Installer
- `BraveRust-Setup-0.5.0.exe` installs for your Windows account without administrator rights. It adds the Start menu entry, offers Brave Rust as a default browser, updates an existing copy even while it runs, and can be removed in Windows Settings.
- Installed copies can show Windows notifications for finished downloads.

### Fixed
- Dragging a tab stopped after it had passed one neighbor.

## [0.4.0] - 2026-12-30

### Added
- Password manager. Import the file that Brave, Chrome, Edge or Firefox exports, fill logins from the field or the toolbar, and save new ones as you sign in. Passwords are encrypted with your Windows account.
- Settings open in a full page with sections and search, at `brave://settings`. `brave://extensions` and `brave://passwords` lead there too.
- Fingerprinting protection. Canvas, WebGL, audio, processor and memory readings differ slightly for every site and every session. It follows Shields, and has its own switch in Settings.
- Bookmarks bar on every page. You can turn it off in Settings.
- New tab page with landscape backgrounds, a clock and Shields totals.

### Changed
- A look closer to Brave: tabs across the top, a darker strip above the toolbar, and a new indigo accent. These replace your current choices once; you can change them back in Settings.
- New icon: a crab with its claws up.
- Background tabs stay loaded for longer (up to twelve, for an hour), so going back to one rarely reloads it.

### Faster
- Links that open in a new tab show about 40 ms sooner, because one empty page is kept ready. It costs about 40 MB.
- The page cache can grow to 512 MB instead of 128 MB, so more of a site is still there when you return.

### Fixed
- Extension switches always looked off and could not be turned on.
- Pages without a background of their own were black on dark in the dark theme.

## [0.3.0] - 2026-12-29

### Redesigned
- A new interface throughout: toolbar, tabs, panels, menus, settings, new tab page and icon.
- Tabs sit in a side list that collapses to icons, or across the top if you prefer.
- Light, dark and system themes with five accent colours. Private windows have their own colours.
- Menus, suggestions, find and Shields open over the page without moving it.

### Added
- Command palette (`Ctrl+Shift+P`) for open tabs, commands, bookmarks and history.
- Reopen closed tabs (`Ctrl+Shift+T`), and reopen the tabs from last time on request or at every start.
- Drag to reorder tabs, plus a tab menu to pin, mute, duplicate, copy the address, or close other tabs.
- Middle-click or `Ctrl`-click opens links in a background tab.
- Address bar suggests open tabs and completes site names.
- Find in page shows the number of matches.
- New tab page lists the pages you visit often.
- Remove single history entries. Custom search addresses.
- Shortcuts for bookmarks, history, muting, the sidebar, and jumping to a tab by number.

### Faster
- First paint about 45% sooner (861 ms to 461 ms on the test PC): filter lists now load in the background, and no page request goes out until they are ready.
- About 125 MB less private memory with one new tab open.
- Interface updates are sent in batches instead of one by one.

### Fixed
- Private windows opened blank with current WebView2 versions.
- WebView2's own PDF and clipboard components no longer appear as extensions.

### Changed
- The lion artwork is replaced by an original mark. The glass effects and the old wallpapers are gone; saved choices move to the closest new one.
- The program file is about a third larger, because the filter engine is compiled for speed.

## [0.2.0] - 2026-12-18

### Added
- **Authentic Brave Desktop Refresh + Liquid Glass UI**: 21st.dev-style glassmorphism, floating Brave Refresh pill tabs, and a toggleable `42px` Brave Sidebar Rail.
- **Google-default search** with an interactive Google / Brave / DuckDuckGo switcher in the Omnibox and New Tab Page.
- **Custom & preset wallpapers** with a dimmer and Liquid / Subtle / Solid glass styles.
- **Real WebView2 MV3 extension support** plus 4 built-in power-up extensions.
- **Downloads Manager** and **Find-in-Page** (`Ctrl+F`).
- **Working page zoom**: WebView2 `SetZoomFactor`, `Ctrl+Scroll` sync, Omnibox zoom pill, and Reset bar.
- **Real website favicons** in tabs; Task Manager icon and `VersionInfo` metadata.
- **Fluid motion**: smooth exit animations for the side panel, zoom/find bars, and autocomplete; tab-close collapse; NTP fade on navigation; and a 2px Brave-orange loading bar (compositor-only, zero idle cost).

### Changed
- Idle CPU optimized to `<0.1%` (no polling timers; CSS-driven transitions).
- Security hardening: SmartScreen-friendly metadata, Chrome UI origin checks, and stricter IPC validation.
- Unit tests grew to `49/49`.

## [0.1.0] - 2026-12-17

### Added
- **Multi-Window Windows Browser Shell (`tao` + `wry` + WebView2)**: Frameless Brave Dark & Private Purple windows with Windows 11 DWM rounded corners, dark hairline borders, deterministic `WS_CLIPSIBLINGS` z-order, and docked `320px` side panels (Shields, Bookmarks, History, Settings).
- **Native Brave Shields (`adblock-rust 0.13`)**: Real-time WebView2 `WebResourceRequested` COM blocking, `RuleTypes::NetworkOnly` filter engine, offline bundled starter rules, 24h async EasyList + EasyPrivacy updater over Windows SChannel (`adblock.dat` binary cache), per-domain toggles, and automatic HTTP → HTTPS upgrades.
- **Zero-WebView Integrated New Tab Page**: Rendered directly inside Chrome UI (`#ntp-view`) with 0 extra WebView2 controllers/processes for New Tabs.
- **Hybrid Memory Saver & Win32 Eco Telemetry**: `60s` idle `ICoreWebView2_3::TrySuspend`, `5m` idle or `>4` live content tab LRU full unload (protecting active, audio-playing, pinned, and internal tabs), live process-tree RAM/process meter, one-click **Free RAM Now** (`K32EmptyWorkingSet`), and automatic Windows EcoQoS (`ProcessPowerThrottling`).
- **Local SQLite Persistence (`WAL`)**: Bookmarks, history, frequency/recency-ranked omnibox autocomplete, per-site Shields exceptions, stats, and settings with `prepare_cached` queries, `--portable` (`./data`) and `%LOCALAPPDATA%\brave-rust` modes, and strictly zero SQLite writes in Private Windows (`Ctrl+Shift+N`).
- **Authentic Brave Lion Identity**: Symmetric cubic-Bezier SVG (`99.58%` IoU) across UI plus zero-dependency 4×4 supersampled `64/48/32/16px` `.ico` embedded in `brave-rust.exe` via `build.rs`.
- **CI/CD & Documentation**: GitHub Actions Windows CI (`cargo test`, `cargo clippy`, `cargo build --release`), tag-triggered Windows x64 Release workflow with `.zip` + `.sha256`, and verified live screenshots & RAM benchmarks.
