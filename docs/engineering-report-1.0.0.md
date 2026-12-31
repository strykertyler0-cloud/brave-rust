# Engineering report: Brave Rust 1.0.0

31 December 2026. This compares 1.0.0 with 0.10.1, the version before it.

## In short

- Every screen of the browser was redesigned, and Shields, passwords and downloads each gained real functions.
- **A normal start takes as long as before.** What is left of it is almost only Microsoft's engine starting. With the new setting "Get ready when Windows starts", a window is there about @READY@ ms after opening it. That costs about 143 MB of memory while it waits, so it is off by default.
- **Memory is about the same as before.** Most of it belongs to the engine and the websites.
- Going to a tab that was unloaded to save memory shows in the tab bar in @SLOWNEW@ ms instead of @SLOWOLD@ ms.
- The program is larger: @SIZENEW@ MB instead of @SIZEOLD@ MB.

## How it is built

The application is Rust. `tao` makes the windows, `wry` and `webview2-com` drive Microsoft's WebView2 engine, `adblock` matches filter rules and SQLite stores the data. The interface is plain HTML, CSS and JavaScript inside the program, without a framework. It runs in a view of its own, apart from websites.

| Part | Where | What changed in 1.0.0 |
|---|---|---|
| Look | `src/ui/look.rs`, `src/ui/*.css` | 13 themes, one icon set in one color, tab, toolbar and page as one surface |
| Wallpapers | `src/scenery.rs` | Four new scenes, drawn by the program for the size of the screen |
| Motion | `src/ui/motion.rs`, `src/ui/js/motion.js` | New springs, pages dealt out from top to bottom, digits that move only when they change |
| Shields | `src/shields/`, `src/webview/site_scripts.rs` | Stand-ins for ad scripts, scriptlets and rules by content for single sites, own rules |
| Passwords | `src/passwords/`, `src/app/logins.rs` | Own page, new passwords, check-up, export, logins in two steps and in shadow roots |
| Downloads | `src/fetch.rs`, `src/app/downloads.rs` | Waits out a lost connection, start now, rename, SHA-256, several addresses |
| Start | `src/app/standby.rs`, `src/setup/mod.rs` | An asleep, hidden window from sign-in on, if wanted |
| Tabs | `src/app/tabs.rs` | The tab bar answers before the engine has made the page |

User data is kept. The database is brought to its new form at the first start, after the daily safety copy, and saved themes and settings carry over.

## Benchmarks

Measured with `scripts/test-app.ps1 <program> -Measure`, which anyone can repeat. Both versions ran in turn, twice each, on the same PC with nothing else going on: AMD Ryzen 7 5700, GeForce RTX 3050, 16 GB, Windows 11 (build 26300). Websites came from the same PC, so the network has no part in it. The table has the mean of the two runs, and both runs in brackets. Lower is better.

@TABLE@

What to make of it:

- Differences of a few percent between two runs of the same version are normal. Only the tab bar and the size of the program differ by more than that.
- "Slowest tenth" is mostly tabs that had been unloaded. The engine still takes about 42 ms to make their page. The tab bar just does not wait for it any more.

**Get ready when Windows starts**, five starts: a window with a new tab after @READYALL@ ms, and 142 to 144 MB held while waiting. A second program asked the interface over and over whether it was visible, so the figures are slightly too high rather than too low.

**Shields.** With EasyList and EasyPrivacy, reading the compiled lists takes 1.8 ms at the start, they hold 7.4 MB of memory, and a request takes 4.9 µs on average. With uBlock Origin's lists as well, it is 2.7 ms, 12.1 MB and 7.2 µs. A page with 400 pictures took 617 to 636 ms with Shields and about 590 ms without.

### What was tried and left out

Several switches of the engine that are said to save memory made no measurable difference, so none is used. The memory of the new tab page (202 MB) is made up of graphics 87 to 101 MB, engine 35, the interface 31, network and storage 19, and Brave Rust itself 14.

## Tests

| | Result |
|---|---|
| Unit tests | @UNIT@ passed. Two more only draw pictures or measure and are run by hand |
| Tests in the real browser | @AREAS@ areas with @CHECKS@ checks, all passed on the release build |
| Layout | Every page and pop-up in three window sizes, dark and light: no cut text, nothing on top of something else, contrast of at least 4.5 to 1, every button has a name |
| Random clicks | 600 clicks faster than anybody could, without an error |
| By eye | Every screen in dark and light, tabs on top and at the side, sharp and round corners |
| Installer | Its window is tested by rehearsing. Really installing, updating and removing is tested on GitHub's computers with each release |

Not tested by a machine, because a person has to be there: the Windows sign-in before a password is shown or exported.

## Known limitations

- **Start and memory** depend mostly on WebView2. A start without the new setting cannot get much faster than it is.
- **Extensions**: ones that need the side panel, sync or full control of tabs do not work, and none run in private windows.
- **Shields**: rules that change the address of a request, the security policy of a page or its raw HTML are skipped, because the engine offers no way to do that. Scripts for single websites do not reach frames without an address of their own. Video ads that come from the same server as the video can still show.
- **Fingerprinting protection** makes you harder to recognize, not anonymous.
- **Downloads** go on by themselves after a lost connection when they load in parts: files of 4 MB and more that are not programs, from servers that allow it. All others are loaded by the engine.
- **Passwords** are encrypted with the Windows account. A program that runs under that account could ask Windows to decrypt them, as with other browsers.
- **Not code signed**: Windows may warn at the first start of the installer.
- **Windows only**, 64-bit.
