# Security Policy

## Supported Versions

| Version | Supported |
| --- | :---: |
| `1.0.x` | ✅ |

## Security Architecture & Hardening Controls

`brave-rust` enforces defense-in-depth isolation between untrusted web content and the native Rust browser shell:

- **Chrome UI WebView Lockdown**: The privileged Chrome UI WebView (`chrome-ui://`) strictly restricts navigation (`with_navigation_handler`), blocks popups (`NewWindowResponse::Deny`), and verifies exact parsed origin/host (`is_chrome_ui_url`, rejecting port/userinfo/subdomain spoofing like `chrome-ui.localhost.evil.com`) before accepting any IPC command.
- **Content WebView Isolation**: External web pages run in separate Content WebViews with IPC restricted exclusively to exact internal `brave-ntp` origins; default DevTools, autofill, password autosave, and built-in error pages are disabled on the Chrome UI WebView.
- **Messages from pages**: A web page can tell the program only this, limited in size: the names of its classes and ids, to learn which of them belong to ads; where a login field is and what was typed into a login form, to offer to save it; and that a side or middle mouse button was used. Nothing saved ever goes back this way.
- **Anti-Phishing & Network Protection**: Microsoft SmartScreen protection remains enabled in WebView2, paired with native `adblock-rust` network blocking (`WebResourceRequested`), automatic HTTP → HTTPS upgrades, and Windows SChannel OS certificate validation (`RootCerts::PlatformVerifier`) for filter-list updates.
- **XSS & URL Safety in Chrome UI**: All dynamic page/bookmark/history/autocomplete data renders via `textContent` / safe DOM nodes (never raw `innerHTML`); tab favicons are restricted to validated `http(s)://` or raster `data:image/*` URIs (blocking `javascript:`, `data:text/html`, and `data:image/svg+xml`); NTP shortcuts persisted in `localStorage` are sanitized to `http(s)://` only.
- **Passwords**: Encrypted with the Windows account (DPAPI) and shown, copied, edited or exported only after a Windows sign-in. A copied password leaves the clipboard after a minute. A page gets a login only when the user picks it. The check for known leaks runs only when asked and sends the first five characters of a SHA-1 checksum to haveibeenpwned.com.
- **Scripts of filter lists**: Only a fixed set of scriptlets built into the program can run. A list chooses among them and cannot bring code of its own.
- **Start with Windows**: Off unless turned on. It writes one value under the `Run` key of the Windows account, which is removed when the setting is turned off or the program is uninstalled.
- **Updates**: The updater asks only GitHub, over `https`, accepts files only from this repository's releases, and installs one only when its SHA-256 matches the one GitHub publishes. The program is not code signed, and nothing but GitHub vouches for an update: somebody who took over the GitHub account could publish one. A new version has to prove that it starts, or the one before comes back.
- **Addresses**: A window that its opener writes into is shown as `about:blank`, and websites cannot open the browser's own pages. Long, right-to-left and look-alike addresses still show the site they belong to.
- **Engine updates**: Holes in the engine are closed by Microsoft's updates of WebView2, not by this program. Settings, About says when the engine is more than 90 days old.
- **Safety copy**: Bookmarks, settings and passwords (encrypted as in the database) are copied once a day beside the database. History is not.
- **Privacy report**: What was stopped on which website is kept in the local database for 90 days, is deleted with the history, and never leaves the PC. The privacy page lists the names of cookies but never reads out their values to the interface.
- **Private Mode Guarantees**: Private Windows (`Ctrl+Shift+N`) run with WebView2 `IsInPrivateModeEnabled` and strictly perform **zero SQLite writes**.

## Reporting a Vulnerability

If you discover a security or privacy vulnerability in **brave-rust** (for example: IPC privilege escalation from web content to Chrome UI, Private Mode disk/history leakage, XSS in Chrome UI, or unsafe COM handling), please **do not** open a public issue with exploit details.

Instead, report it privately via **GitHub Security Advisories** on [this repository](https://github.com/strykertyler0-cloud/brave-rust/security/advisories/new) with:

- A clear description of the vulnerability and potential impact.
- Minimal steps to reproduce or a proof of concept.
- Your Windows version, WebView2 Runtime version, and `brave-rust` commit/release version.

We will acknowledge receipt promptly and coordinate a fix before public disclosure.
