---
type: benchmark
status: current
updated: 2026-12-30
tags:
  - benchmark
  - performance
---

# RustSnip vs the Windows screenshot tools and other competitors

Measured on the same PC, with the same probe scripts.

- **Machine:** Windows 10 (build 19045), 16 logical CPUs, 1920 × 1080 primary display at 100% scale, plus a 2560 × 1440 second display switched on after the measurements (RustSnip's overlay probes run on the primary display only, see the method below)
- **Date:** 2026-12-30 (size, speed, memory, idle CPU, exit behaviour); 2026-12-29 (OCR accuracy)
- **RustSnip:** release build (`cargo build --release`, `opt-level = "s"`, fat LTO, stripped, abort on panic), single `rustsnip.exe`, 3,702,176 bytes (3.53 MiB), Authenticode-signed (self-signed code-signing certificate, `CN=Marco Garganigo`)
- **Windows Snipping Tool:** `C:\Windows\System32\SnippingTool.exe`, version 10.0.19041.4522, 3,371,520 bytes (3.22 MiB)
- **Windows Snip & Sketch:** `ms-screenclip:` / `ms-screensketch:` protocol → `ScreenClippingHost.exe` (package `Microsoft.ScreenSketch` 10.2008.3001.0, 3,851,942 bytes, 181 files)
- **Competitors (download packages, not installed):** Greenshot 1.3.328 portable zip, ShareX 22.5.0 portable x64 zip, Lightshot `setup-lightshot.exe` 2.1.0.16

## Size

| App | Download | Unpacked on disk | Files | Runtime needed |
| --- | ---: | ---: | ---: | --- |
| **RustSnip** (portable build) | 1.86 MiB (v0.1.1 zip) | 3.53 MiB (3.53 MiB in the published zip) | 4 | None |
| Snipping Tool (Win10) | 3.22 MiB | 3.22 MiB | 1 exe | .NET Framework / WPF (ships with Windows) |
| Snip & Sketch | 3.67 MiB | 3.67 MiB | 181 | UWP / WinRT (ships with Windows) |
| Greenshot 1.3.328 (portable zip) | 3.84 MiB | 9.41 MiB | 285 | .NET Framework 4.6+ |
| Lightshot 2.1.0.16 (installer) | 2.66 MiB | installer only | — | — |
| ShareX 22.5.0 (portable zip) | 221.8 MiB | 516.7 MiB | 852 | .NET 8 Desktop Runtime; bundles `ffmpeg.exe` (160.5 MiB) |

Notes:

- RustSnip went from **6.61 MiB to 3.53 MiB (−47%)** since the 2026-12-29 round. Two direct dependencies (`ureq` with rustls/ring, and `chrono`) were replaced by the Windows APIs built into the OS (WinHTTP and `GetLocalTime`), and the dependency tree dropped from **150 crates** to 81, then 80 after the QR generator crate `qrcode` was removed. The release profile is size-first (`opt-level = "s"`): startup, overlay and OCR timings are the same as the `-O3` build. The 2026-12-30 rounds added the Lucide grid, refresh and log icons, the idle-memory release, the custom capture cursor, Win+Shift+S takeover, window capture of RustSnip's own windows, video history thumbnails, the Record menu in the top capture bar (window / full screen / region / default region, with the click-through record outline and window follow) and the performance work: Direct2D renders to a software DC target on a DIB (no GPU driver load), one-shot snapshots use GDI BitBlt instead of DXGI desktop duplication, the SQLite history database opens on first use, CLI commands run before the tray icon, hook and hotkeys, and unused `windows` crate features were removed. The last 2026-12-30 round removed the Save button (Settings apply and save at once), uploads, workflows and the QR generator window, restored the squared 34 × 18 switches and 4 px controls, dropped the last unused `windows` crate features and signed the exe. The last follow-up removed the Settings footer bar (status text, Close button and hairline, so the page reaches the bottom edge and feedback uses toasts) and rebuilt `assets/banner.png` as a 1280 × 400 RGBA image with a transparent background and the logo and text centred as one group. The build is 3,702,176 bytes (**3.53 MiB**, signed, 2,560 bytes smaller than before the footer removal). Version 0.1.1 ships this build; the only source change after the 0.1.0 refresh is the version string in `Cargo.toml`.
- The RustSnip download from the [releases page](https://github.com/marcogarganigo/RustSnip/releases/latest) is the v0.1.1 zip (1.86 MiB, 1,948,870 bytes, SHA-256 `c8117bdea2a0956f80f075bc42fd97d578af6c8d391768508df0e5ccaa585b6a`) holding `rustsnip.exe` (3.53 MiB, 3,702,176 bytes, signed, SHA-256 `4b3a37c1261153a9d2b78cd7d092c9b28806c5b57194d6154925c01f041f772e`), `portable.flag`, `LICENSE` and `README.txt`. Excluding the installer, RustSnip is the smallest package that runs on its own: 2.7× smaller than Greenshot unpacked (9.41 MiB) and 146× smaller than ShareX unpacked (516.7 MiB).
- Snipping Tool is 0.46 MiB smaller, but it is one part of a much larger shared stack (.NET Framework, WPF, XAML) that ships with Windows. Lightshot is an installer and was not installed on the test machine.
- ShareX is tiny only as an exe (`ShareX.exe` is 131,840 bytes); the portable package it needs is 516.7 MiB once unpacked, 160.5 MiB of that being the bundled ffmpeg.

## Speed and memory

Probe method: the script starts the app, waits for its first visible top-level window, reads working set and private bytes after 3 s, then samples CPU for 3 s. Every cell is the median of 3 runs (range in brackets), measured on 2026-12-30 on the machine listed above. RustSnip's tool-window time starts a fresh process (`rustsnip.exe --settings`, the Settings window of the measured build, 1080 × 760) and ends when its first window is visible; RustSnip's overlay time starts when the capture command (`CMD_REGION`) reaches the tray process and ends when the overlay window is visible; the Windows tools are not resident, so their numbers include process start. The RustSnip rows were re-measured on the signed build after the last round: Settings applies and saves at once, uploads, workflows and the QR generator window are gone, unused `WinHttp` features are dropped, Direct2D renders to a software DC render target on a DIB that is BitBlt'ed to the window (no D3D device, no GPU driver), one-shot snapshots use GDI BitBlt instead of DXGI desktop duplication, the SQLite history database opens on first use, the CLI command runs before the tray icon, keyboard hook and hotkeys, and the idle page set is trimmed at start-up. They were measured again on the final signed build after the footer removal and the transparent banner; the probe brings the opened window to the foreground and reads memory 3 s after the window is visible, so an occluded or not-yet-painted window does not count. The after-close row is read 5 s after the last window closes: Direct2D returns its software bitmap buffers a few seconds after the window is destroyed. The overlay probe sets `RUSTSNIP_TEST_PRIMARY=1`, which confines full-desktop captures and the overlay to the primary 1920 × 1080 display, so automated runs never cover a second monitor; without it RustSnip spans the whole virtual desktop (with the 2560 × 1440 second display on: 5760 × 1440, 177 ms ready, 254 MiB working set, 156 MiB private).

| Scenario | First visible window / ready | Working set | Private bytes | Idle CPU |
| --- | ---: | ---: | ---: | ---: |
| **RustSnip**, idle in the tray | — (no window) | 0.29 MiB (0.28–0.30) | 1.93 MiB (1.93–1.93) | 0.00% |
| **RustSnip**, tool window open (Settings window, 1080 × 760) | 20.0 ms (16–30)† | 30.41 MiB (30.37–31.04) | 24.76 MiB (24.53–26.60) | 0.00% |
| **RustSnip**, fullscreen overlay, 1920 × 1080 live capture | 25.0 ms (25–28) | 60.25 MiB (60.13–60.38) | 36.45 MiB (36.29–36.86) | 0.00% |
| **RustSnip**, after closing the last window (tray only, 5 s after close) | — | 1.21 MiB (1.20–1.21) | 5.87 MiB (5.08–6.26) | 0.00% |
| **Snipping Tool**, toolbar window (455 × 124) | 108.2 ms (106.0–118.6) | 19.08 MiB (19.07–19.09) | 3.93 MiB (3.92–3.95) | 0.00% |
| **Snipping Tool**, fullscreen overlay (`SnippingTool.exe /clip`) | 400.0 ms (399.6–410.5) | 19.10 MiB (19.07–19.15) | 3.95 MiB (3.89–4.00) | 0.00% |
| **Snip & Sketch**, overlay host (`ms-screenclip:`) | 253.4 ms (250.9–467.6)* | 75.32 MiB (75.24–75.45) | 85.92 MiB (84.92–86.12) | 0.00% |
| **Snip & Sketch**, editor window (`ms-screensketch:`, 1216 × 941) | 433.6 ms (422.1–437.9) | 73.54 MiB (73.48–73.57) | 66.39 MiB (65.11–66.49) | 0.00% |

† The first launch of the freshly built, newly signed exe took 209 ms (cold file cache and security scan); the three warm runs measured 16, 20 and 30 ms.

\* `ScreenClippingHost.exe` does not expose a standard visible top-level window. The value is the time from protocol activation to the overlay host process; the overlay window itself is not visible to the probe. The Snip & Sketch editor row uses the separate `ms-screensketch:` protocol: its process starts in about 332 ms and its first visible window (1216 × 941) appears in 433.6 ms.

Exit behaviour (same runs):

| Tool | After closing the last window | Exit time |
| --- | --- | ---: |
| RustSnip | returns to the tray: 1.21 MiB working set, 5.87 MiB private | stays running |
| Snipping Tool | process exits, memory released | ~249 ms after the toolbar closes; ~37 ms after `Esc` closes the `/clip` overlay |
| Snip & Sketch | process exits, memory released | ~94 ms after the editor closes; ~331 ms after `Esc` closes the overlay |

Notes:

- A RustSnip tool window is visible in **20.0 ms**, 5.4× faster than the Snipping Tool toolbar (**108.2 ms**) and 21.7× faster than the Snip & Sketch editor (**433.6 ms**). The fullscreen overlay with a live 1920 × 1080 capture is ready in **25.0 ms**, against **400.0 ms** for the Snipping Tool `/clip` overlay and **253.4 ms** for the Snip & Sketch overlay host process.
- The Windows tools are not resident, so their numbers include process start. RustSnip keeps a tray process alive (0.29 MiB working set, 1.93 MiB private); its overlay time excludes process start and is measured from the in-process capture command to the visible overlay.
- **Overlay memory:** RustSnip uses **60.25 MiB** working set (**36.45 MiB** private) for the live 1080p overlay. Snip & Sketch's overlay host uses **75.32 MiB** working set (**85.92 MiB** private). The classic Snipping Tool stays at **19.10 MiB** working set and **3.95 MiB** private for its fullscreen overlay; it is lighter than RustSnip because it has no recorder, OCR, annotation layer or history database in the same process.
- **Idle memory:** in the tray, RustSnip keeps **0.29 MiB** resident with **1.93 MiB** private. When the last RustSnip window closes, the Direct2D/DirectWrite factories, text-layout caches and the capture frame are dropped and the working set is trimmed: the working set falls back to **1.21 MiB** (1.20–1.21). Private bytes settle at **5.87 MiB** (5.08–6.26) 5 s after the close; Direct2D returns the 1080p software bitmap buffers on its own schedule, a few seconds after the window is destroyed (on the earlier build: about 13.7 MiB at 1.2 s and 4.96 MiB once settled). The 2026-12-29 build stayed at 39 MiB private after Settings and about 60 MiB after an overlay, mostly in the D3D11/DXGI driver.
- RustSnip's working set is larger than its private bytes because the shared, memory-mapped Direct2D, DirectWrite and Win32 DLLs count in the working set but not in private bytes. The private bytes are mostly the 1080p capture (frame, DIB and Direct2D bitmap, about 25 MiB). Both columns are shown for that reason.
- **CPU at rest:** 0.00% for RustSnip in every state (tray, open tool window, open overlay, after close) and for both Windows tools.
- **Exit behaviour:** Snipping Tool exits about 249 ms after its toolbar closes and about 37 ms after `Esc` closes the `/clip` overlay; Snip & Sketch exits about 94 ms after the editor closes and about 331 ms after `Esc` closes the overlay. Both free their process memory completely. RustSnip stays in the tray at 1.21 MiB working set, so the next capture does not start a new process.
- The Snipping Tool rows use `SnippingTool.exe` (toolbar) and `SnippingTool.exe /clip` (fullscreen overlay). The Snip & Sketch rows use the `ms-screenclip:` overlay host and the `ms-screensketch:` editor. Greenshot, ShareX and Lightshot were not installed, so they have no speed or memory rows.

## OCR accuracy

Synthetic test screenshots rendered with PIL (UI-like layouts, 11–26 px Segoe UI text): a light 1920 × 1080 page, a dark-theme 1920 × 1080 page, a tiny 400 × 110 capture and a 3840 × 2160 4K page with text across quadrant seams. Metric: word-level F1 (order-aware matched words, lowercased alphanumerics). Time is the full RustSnip pipeline (tiling, resize, Windows OCR engine, stitching) on the release build.

| Fixture | Words | Old word F1 | New word F1 | New time |
| --- | ---: | ---: | ---: | ---: |
| Light 1920 × 1080 | 146 | 85.0% | **92.9%** | 1.14 s |
| Dark theme 1920 × 1080 | 218 | 54.3% | **89.5%** | 1.19 s |
| Small 400 × 110 | 16 | 85.7% | **100%** | 0.05 s |
| Light 3840 × 2160 | 170 | 83.3% | **88.9%** | 5.14 s |

On the two 1080p fixtures, character similarity of the ordered text also rose from 37.2% to 60.1% (dark) and from 92.6% to 99.2% (light).

What changed in `src/ocr.rs`:

- **Upscale before recognition:** 2× with Lanczos3 (3× on tiny captures). The Windows OCR engine reads small glyphs much better; this alone fixed most dropped words.
- **Tiling for large captures:** the engine is called on tiles of at most 1300 px per side with 160 px overlap, each upscaled inside the engine's own size limit, instead of shrinking a 4K screenshot down to the engine limit.
- **Seam stitching:** lines that touch a tile edge are merged from both tiles at word level, complete words beat clipped ones and duplicates are dropped, so nothing is lost or doubled at a seam.
- **Dark-theme inversion:** when the sampled mean luma is low, the image is inverted (alpha treated as white) before recognition, which recovers text on dark UIs.
- **Reading order and spacing:** rows are rebuilt from visual positions (top to bottom, left to right) and joined with typographic spacing (no space before `,.;:!?)]}%…`, none after `([{“‘`, none between CJK characters).

The 4K fixture still loses points on the punctuation-symbol row (carets, underscores, braces, quotes and similar), which the fixture makes deliberately hard.

## Functionality

| Feature | RustSnip | Snipping Tool (Win10) | Snip & Sketch | Greenshot | ShareX |
| --- | --- | --- | --- | --- | --- |
| Region, window, monitor, fullscreen | Yes | Yes | Yes | Yes | Yes |
| Freeform (lasso) capture | Yes | Yes | Yes | Yes | Yes |
| Multi-region capture | Yes | No | No | No | No |
| Scrolling capture (stitch a long page) | Yes | No | No | No | Yes (paid or via external tools) |
| Last-region repeat | Yes | No | No | Yes | Yes |
| Delayed capture | Yes | Yes | Yes | Yes | Yes |
| Annotate: pen, marker, shapes, arrows, text, steps | Yes | Pen, marker only | Pen, pencil, marker | Yes | Yes |
| Blur, pixelate, solid redact | Yes | No | No | Yes | Yes |
| Undo / redo, color and stroke width | Yes | Undo only | Undo, pen settings | Yes | Yes |
| Copy first, save on demand (`Enter` / `Ctrl+S`) | Yes | Save dialog | Save / copy | Yes | Yes |
| History: SQLite index, grid and list, search, filters | Yes | No | Recent snips gallery | No | Task-based history (no SQLite gallery) |
| MP4 recording with system audio, mic, hardware encoder | Yes | No | No | No | Yes |
| Record menu in the top bar: window, full screen, region or default region | Yes | No | No | No | Yes |
| On-screen record outline, window follow while recording | Yes | No | No | No | No |
| GIF recording | Yes | No | No | No | Yes |
| OCR (offline Windows engine) | Yes | No | Win11 only | No | Yes |
| QR scan | Yes | No | No | No | Yes |
| Color picker and screen ruler | Yes | No | No | No | Color picker only |
| Image tools and video tools | Yes | No | No | Basic editor | Yes |
| Pin to screen | Yes | No | No | No | Yes |
| Upload destinations (folder, Imgur, HTTP) | No | No | No | Imgur, folder | 80+ destinations |
| Workflows with own hotkeys | No | No | No | No | Yes (hotkey tasks) |
| Toolbar position in fullscreen | Top of the screen, topmost | Top toolbar | Top toolbar | Bottom toolbar | Any |
| Take over the Print Screen key | Settings → Shortcuts | Own app mode | Own app mode | No | Yes |
| Global hotkeys for every mode, editable | Yes | No | No | Yes | Yes |
| UI framework | Direct2D / DirectWrite (native) | WPF (.NET) | UWP / WinRT | WinForms (.NET) | WinForms (.NET) |
| Themes | Auto, Light, Dark | System only | System only | Light + dark skin | Light + dark |

Competitor rows come from their documentation and default feature sets; only sizes and the Windows tool timings were measured on this machine.

## Verdict

- **Size:** RustSnip is **3.53 MiB in one exe** (3.53 MiB in the published v0.1.1 zip, 1.86 MiB), down from 6.61 MiB (−47%) and 80 crates in the tree. It is smaller than Greenshot (9.41 MiB unpacked) and ShareX (516.7 MiB unpacked), and close to the Snipping Tool (3.22 MiB) and Snip & Sketch (3.67 MiB), which both rely on shared Windows frameworks. Lightshot's 2.66 MiB is an installer only.
- **Startup:** a RustSnip tool window (Settings) is visible in **20.0 ms** against **108.2 ms** for the Snipping Tool toolbar and **433.6 ms** for the Snip & Sketch editor. The fullscreen overlay with a live capture is ready in **25.0 ms**, against **400.0 ms** for the Snipping Tool `/clip` overlay and **253.4 ms** for the Snip & Sketch overlay host process.
- **Memory:** idle RustSnip keeps **0.29 MiB** resident (**1.93 MiB** private), far less than the Snipping Tool toolbar (**19.08 MiB** working set, **3.93 MiB** private), and returns to **1.21 MiB** after the last window closes. With a 1080p capture overlay open it uses **60.25 MiB** working set (**36.45 MiB** private), less than the Snip & Sketch overlay host (**75.32 MiB** working set, **85.92 MiB** private); the Snipping Tool is lighter still at **19.10 MiB**, with no recorder, OCR or history in the same process. After closing, both Windows tools exit and release everything; RustSnip stays in the tray for the next capture.
- **CPU at rest:** **0.00%** in every RustSnip state and in both Windows tools.
- **OCR:** word accuracy improved on every fixture: +8 to +35 points, from 54–86% to 89–100%, including a 4K screenshot processed in tiles.
- **Features:** Windows ships a snipping tool; RustSnip covers capture, annotation, recording, OCR, QR and history in one executable of the same size class.
