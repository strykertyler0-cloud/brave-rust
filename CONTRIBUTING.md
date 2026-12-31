# Contributing to brave-rust

Thank you for your interest in contributing to **brave-rust**! Our goal is to keep the browser fast, minimal, privacy-respecting, and lightweight on RAM and binary size.

## Development Setup

1. Install the [Rust toolchain](https://rustup.rs/) (`x86_64-pc-windows-msvc`).
2. Ensure **Microsoft Edge WebView2 Runtime** is installed (pre-installed on Windows 11).
3. Clone and verify your environment:
   ```powershell
   git clone https://github.com/strykertyler0-cloud/brave-rust.git
   cd brave-rust
   cargo test
   cargo clippy --all-targets -- -D warnings
   ```

## Guidelines

- **Stay lean & zero-bloat**: Avoid adding heavy dependencies or non-browsing features (no telemetry, crypto, ads, or heavy JS frameworks in Chrome UI).
- **Respect platform boundaries**: Keep Windows-specific Win32/WebView2 COM code inside `src/webview/windows.rs` (`#[cfg(target_os = "windows")]`) so future macOS/Linux backends remain clean.
- **Protect Private Mode**: Never introduce SQLite or disk writes when `is_private == true`.
- **Keep CI green**: Before opening a PR, verify:
  - `cargo test` passes with 0 failures.
  - `cargo clippy --all-targets -- -D warnings` passes with 0 warnings.
  - `cargo build --release` builds cleanly.
  - `./scripts/test-app.ps1 target/release/brave-rust.exe` passes. It uses the browser itself, out of sight; add a case in `tests/app/cases` for what you fix.
  - Pure JS edits in `src/ui/` pass `node --check`.

## Submitting a Pull Request

1. Fork the repo and create a focused feature branch (`git checkout -b feat/my-change`).
2. Write clear unit tests for new logic (`config`, `storage`, `shields`, `memory_saver`, `ui`).
3. Open a Pull Request describing the motivation, changes, and verification steps.

## How it fits together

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

