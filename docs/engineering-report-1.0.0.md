# Engineering report: Brave Rust 1.0.0

31 December 2026. This compares 1.0.0 with 0.10.1, the version before it.

## In short

- Every screen of the browser was redesigned, and Shields, passwords and downloads each gained real functions.
- **A normal start takes as long as before.** What is left of it is almost only Microsoft's engine starting. With the new setting "Get ready when Windows starts", a window is there 55 to 90 ms after opening it. That costs about 143 MB of memory while it waits, so it is off by default.
- **Memory is about the same as before.** Most of it belongs to the engine and the websites.
- Going to a tab that was unloaded to save memory shows in the tab bar in 19 ms instead of 53 ms.
- The program is larger: 8.6 MB instead of 8.4 MB.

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

User data is kept. This was tried with a data folder that 0.10.1 had filled and 1.0.0 then opened: open tabs, a tab group, bookmarks, history, downloads, theme, tab layout, website logins and a saved password, which was still filled in. The database gets two new columns at the first start. Afterwards 0.10.1 could still open the same folder, so going back is possible.

## Benchmarks

Measured with `scripts/test-app.ps1 <program> -Measure`, which anyone can repeat. Both versions ran in turn, twice each, on the same PC with no other heavy work: AMD Ryzen 7 5700, GeForce RTX 3050, 16 GB, Windows 11 (build 26300). Websites came from the same PC, so the network has no part in it. The table has the mean of the two runs, and both runs in brackets. Lower is better.

| | 0.10.1 | 1.0.0 | Change |
|---|---|---|---|
| Start until the interface is ready | 364 ms (362 and 367) | 361 ms (363 and 360) | -1 % |
| Start until it is drawn | 436 ms (436 and 436) | 436 ms (440 and 432) | +0 % |
| A website in a new tab | 60.4 ms (60.7 and 60.0) | 61.4 ms (61.5 and 61.2) | +2 % |
| Switching tabs | 7.35 ms (7.40 and 7.30) | 7.40 ms (7.50 and 7.30) | +1 % |
| Switching tabs, slowest tenth | 53.0 ms (53.3 and 52.7) | 19.4 ms (19.4 and 19.4) | -63 % |
| Work of the interface for each switch | 0.58 ms (0.59 and 0.58) | 0.59 ms (0.60 and 0.58) | +1 % |
| Memory with 13 tabs | 504 MB (495 and 512) | 514 MB (512 and 515) | +2 % |
| Memory with 13 tabs, a while later | 446 MB (441 and 451) | 448 MB (450 and 445) | +0 % |
| Processor time in 30 s of rest | 78 ms (109 and 47) | 102 ms (62 and 141) | +30 % |
| Drawing 300 bookmarks | 0.34 ms (0.34 and 0.34) | 0.34 ms (0.34 and 0.33) | -1 % |
| Processes | 15 (15 and 15) | 15 (15 and 15) | +0 % |
| Size of the program | 8.4 MB (8.4 and 8.4) | 8.6 MB (8.6 and 8.6) | +2 % |


What to make of it:

- Differences of a few percent between two runs of the same version are normal. Only the slowest tab switches differ by more than that. The processor time at rest swings a lot from run to run, so the 30 % say nothing. It is about a tenth of a second in half a minute.
- "Slowest tenth" is mostly tabs that had been unloaded. The engine still takes about 42 ms to make their page. The tab bar just does not wait for it any more.

**Get ready when Windows starts**, five starts: a window with a new tab after 90, 55, 54, 62 and 55 ms, and 142 to 144 MB held while waiting. A second program asked the interface over and over whether it was visible, so the figures are slightly too high rather than too low.

**Shields.** 0.10.1 used EasyList and EasyPrivacy: reading the compiled lists took 1.8 ms at the start, they held 7.4 MB of memory, and a request took 4.9 µs on average. 1.0.0 uses uBlock Origin's lists as well, which makes it 2.7 ms, 12.1 MB and 7.2 µs. That is the price of better blocking. A page with 400 files took 617 to 636 ms with Shields and about 590 ms without.

### What measuring found

The first comparison showed 1.0.0 using about 27 MB more than 0.10.1 after a while. About half of it was a color gradient behind the window, for which the engine kept a picture as large as the window. Two flat colors look the same and saved 13 to 15 MB. The added filter rules take about 5 MB. The table above was measured after that. Shadows, masks and round corners cost nothing that could be measured. The wallpaper of the new tab page costs about 8 MB of graphics memory.

### What was tried and left out

Several switches of the engine that are said to save memory made no measurable difference, so none is used. The memory of the new tab page (202 MB) is made up of graphics 87 to 101 MB, engine 35, the interface 31, network and storage 19, and Brave Rust itself 14.

## Tests

| | Result |
|---|---|
| Unit tests | 197 passed. Two more only draw pictures or measure and are run by hand |
| Tests in the real browser | 23 areas with 431 checks, all passed on the release build |
| Layout | Every page and pop-up in three window sizes, dark and light: no cut text, nothing on top of something else, contrast of at least 4.5 to 1, every button has a name |
| Random clicks | 600 clicks faster than anybody could, without an error |
| By eye | Every screen in dark and light, tabs on top and at the side, sharp and round corners |
| Installer | Its window is tested by rehearsing. Really installing, updating and removing is tested on GitHub's computers with each release |

Not tested by a machine, because a person has to be there: the Windows sign-in before a password is shown or exported. "Get ready when Windows starts" was tested by starting the program the way Windows would, not by signing in to Windows again.

## Known limitations

- **Start and memory** depend mostly on WebView2. A start without the new setting cannot get much faster than it is.
- **Extensions**: ones that need the side panel, sync or full control of tabs do not work, and none run in private windows.
- **Shields**: rules that change the address of a request, the security policy of a page or its raw HTML are skipped, because the engine offers no way to do that. Scripts for single websites do not reach frames without an address of their own. Video ads that come from the same server as the video can still show.
- **Fingerprinting protection** makes you harder to recognize, not anonymous.
- **Downloads** go on by themselves after a lost connection when they load in parts: files of 4 MB and more that are not programs, from servers that allow it. All others are loaded by the engine.
- **Passwords** are encrypted with the Windows account. A program that runs under that account could ask Windows to decrypt them, as with other browsers.
- **Not code signed**: Windows may warn at the first start of the installer.
- **Windows only**, 64-bit.
