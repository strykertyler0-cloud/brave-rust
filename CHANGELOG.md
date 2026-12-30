# Changelog

All notable changes to **brave-rust** are documented in this file.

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
