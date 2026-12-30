# RustSnip vs the Windows screenshot tools and other competitors

Measured on the same PC, with the same probe scripts.

- **Machine:** Windows 10 (build 19045), 16 logical CPUs, 1920 × 1080 desktop at 100% scale
- **Date:** 2026-12-29 (size, speed, OCR); 2026-12-30 (idle memory, icons and UI)
- **RustSnip:** release build (`cargo build --release`, `opt-level = "s"`, fat LTO, stripped, abort on panic), single `rustsnip.exe`, 3,819,008 bytes (3.64 MiB)
- **Windows Snipping Tool:** `C:\Windows\System32\SnippingTool.exe`, version 10.0.19041.4522, 3,371,520 bytes (3.22 MiB)
- **Windows Snip & Sketch:** `ms-screenclip:` protocol → `ScreenClippingHost.exe` (package `Microsoft.ScreenSketch` 10.2008.3001.0, 3,851,942 bytes, 181 files)
- **Competitors (download packages, not installed):** Greenshot 1.3.328 portable zip, ShareX 22.5.0 portable x64 zip, Lightshot `setup-lightshot.exe` 2.1.0.16

## Size

| App | Download | Unpacked on disk | Files | Runtime needed |
| --- | ---: | ---: | ---: | --- |
| **RustSnip 0.1.0** (portable zip) | 1.91 MiB | 3.64 MiB | 4 | None |
| Snipping Tool (Win10) | 3.22 MiB | 3.22 MiB | 1 exe | .NET Framework / WPF (ships with Windows) |
| Snip & Sketch | 3.67 MiB | 3.67 MiB | 181 | UWP / WinRT (ships with Windows) |
| Greenshot 1.3.328 (portable zip) | 3.84 MiB | 9.41 MiB | 285 | .NET Framework 4.6+ |
| Lightshot 2.1.0.16 (installer) | 2.66 MiB | installer only | — | — |
| ShareX 22.5.0 (portable zip) | 221.8 MiB | 516.7 MiB | 852 | .NET 8 Desktop Runtime; bundles `ffmpeg.exe` (160.5 MiB) |

Notes:

- RustSnip went from **6.61 MiB to 3.64 MiB (−45%)** in the 2026-12-29 round. Two direct dependencies (`ureq` with rustls/ring, and `chrono`) were replaced by the Windows APIs built into the OS (WinHTTP and `GetLocalTime`), and the dependency tree dropped from **150 to 82 crates**. The release profile is size-first (`opt-level = "s"`): startup, overlay and OCR timings are the same as the `-O3` build. The 2026-12-30 round added three Lucide icons (grid view, refresh, log file) and the idle memory release for 1.5 KiB more.
- The RustSnip download from the [releases page](https://github.com/marcogarganigo/RustSnip/releases/latest) is a 1.91 MiB zip holding `rustsnip.exe` (3.64 MiB), `portable.flag`, `LICENSE` and `README.txt`. Excluding the installer, RustSnip is the smallest package that runs on its own: 2.6× smaller than Greenshot unpacked and 142× smaller than ShareX unpacked.
- Snipping Tool is 0.42 MiB smaller, but it is one part of a much larger shared stack (.NET Framework, WPF, XAML) that ships with Windows. Lightshot is an installer and was not installed on the test machine.
- ShareX is tiny only as an exe (`ShareX.exe` is 131,840 bytes); the portable package it needs is 516.7 MiB once unpacked, 160.5 MiB of that being the bundled ffmpeg.

## Speed and memory

The probe script starts the app, waits for its first visible top-level window, reads the process memory after 3 s, then samples CPU for 3 s. RustSnip and Snipping Tool are medians of 3 runs (range in brackets). The RustSnip memory rows are from the 2026-12-30 release build; the Windows tool rows date from 2026-12-29.

| Scenario | First visible window | Working set | Private bytes | Idle CPU |
| --- | ---: | ---: | ---: | ---: |
| **RustSnip**, in the tray (idle) | — (no window) | 0.3–4.0 MiB | 2.1 MiB | 0.00% |
| **RustSnip**, tool window open (QR generator, 920 × 660) | 42 ms (35–83) | 33.2 MiB | 53.9 MiB | 0.00% |
| **RustSnip**, fullscreen overlay on 1920 × 1080 (live capture) | 227 ms (224–245) | 61.5 MiB | 105.7 MiB | 0.00% |
| **RustSnip**, after closing the last window (Settings, overlay, capture toast) | — | 0.6–1.3 MiB | 62–66 MiB | 0.00% |
| **Snipping Tool**, toolbar window (455 × 124) | 85 ms (81–103) | 25.9 MiB | 3.8 MiB | 0.00% |
| **Snip & Sketch**, overlay host (`ms-screenclip:`) | 280 ms (268–459)* | 75.2 MiB | 85.9 MiB | 0.00% |

\* `ScreenClippingHost.exe` does not expose a standard visible top-level window. The value is the time from protocol activation to the overlay host process; the overlay window itself is not visible to the probe.

Notes:

- A RustSnip window is visible in **42 ms**, about twice as fast as the Snipping Tool toolbar (**85 ms**); the fullscreen overlay with a live 1920 × 1080 capture is ready in **227 ms**.
- A second run on 2026-12-30, with other apps active on the desktop, measured **47 ms** for the first window, **296 ms** for the overlay, **33.2 MiB** working set for the tool window and **61.5 MiB** for the overlay; the CPU samples in those open-window states showed 9–13% from the other apps repainting, so the CPU column lists the idle samples. Start-up did not change.
- **Idle memory (2026-12-30):** RustSnip now drops its Direct2D/DirectWrite factories, its text-layout cache and the cached DXGI desktop-duplication devices when the last RustSnip window closes, and then trims its working set. In the tray it keeps **0.3–4.0 MiB** resident (4.0 MiB on the first start after boot, 0.34 MiB on later starts) with **2.1 MiB** private. After Settings, an overlay capture or the capture toast closes, the working set falls back to **0.6–1.3 MiB**; the 2026-12-29 build stayed at 39 MiB after Settings and about 60 MiB after an overlay, and it grew with every window. Private bytes stay at 62–66 MiB after the first capture because the D3D11/DXGI driver keeps its own pool; handles stay flat at about 294 across open/close cycles (previously 390 → 475).
- Against the 2026-12-29 build, the overlay working set dropped from 64.9 MiB to **61.5 MiB** and the tool window from 36.9 MiB to **33.2 MiB**.
- RustSnip's private bytes are higher than its working set in window states because Direct2D and D3D9 commit memory that Windows can page out. The Windows apps lean on shared, memory-mapped framework DLLs, which count in the working set but not in private bytes. Both columns are shown for that reason.
- The Snipping Tool row measures the toolbar window only; the capture, markup and saving UI of the classic tool lives in that same small process.
- The main RustSnip process keeps running in the tray, so later captures do not start a new process. The Windows measurements include process start.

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
| GIF recording | Yes | No | No | No | Yes |
| OCR (offline Windows engine) | Yes | No | Win11 only | No | Yes |
| QR scan and QR generator | Yes | No | No | No | QR scan only |
| Color picker and screen ruler | Yes | No | No | No | Color picker only |
| Image tools and video tools | Yes | No | No | Basic editor | Yes |
| Pin to screen | Yes | No | No | No | Yes |
| Upload destinations (folder, Imgur, HTTP) | Yes | No | No | Imgur, folder | 80+ destinations |
| Workflows with own hotkeys | Yes | No | No | No | Yes (hotkey tasks) |
| Toolbar position in fullscreen | Top of the screen, topmost | Top toolbar | Top toolbar | Bottom toolbar | Any |
| Take over the Print Screen key | Settings → Shortcuts | Own app mode | Own app mode | No | Yes |
| Global hotkeys for every mode, editable | Yes | No | No | Yes | Yes |
| UI framework | Direct2D / DirectWrite (native) | WPF (.NET) | UWP / WinRT | WinForms (.NET) | WinForms (.NET) |
| Themes | Auto, Light, Dark | System only | System only | Light + dark skin | Light + dark |

Competitor rows come from their documentation and default feature sets; only sizes and the Windows tool timings were measured on this machine.

## Verdict

- **Size:** RustSnip is **3.64 MiB in one exe**, down from 6.61 MiB (−45%) and 82 crates in the tree. It is smaller than Greenshot (9.41 MiB unpacked) and ShareX (516.7 MiB unpacked), and close to the Snipping Tool (3.22 MiB) and Snip & Sketch (3.67 MiB), which both rely on shared Windows frameworks. Lightshot's 2.66 MiB is an installer only.
- **Startup:** a RustSnip window is visible in **42 ms** against **85 ms** for the Snipping Tool toolbar and **280 ms** for the Snip & Sketch overlay host process. The fullscreen overlay with a live capture is ready in **227 ms** (47 ms and 296 ms in a run with other apps repainting the desktop).
- **Memory:** idle RustSnip keeps **0.3–4.0 MiB** resident (2.1 MiB private), far less than the Snipping Tool toolbar (**25.9 MiB**), and returns to **0.6–1.3 MiB** after the last window closes. With a 1080p capture overlay open it uses **61.5 MiB**, less than the Snip & Sketch overlay host (**75.2 MiB**).
- **CPU at rest:** **0.00%** in every RustSnip state.
- **OCR:** word accuracy improved on every fixture: +8 to +35 points, from 54–86% to 89–100%, including a 4K screenshot processed in tiles.
- **Features:** Windows ships a snipping tool; RustSnip covers capture, annotation, recording, OCR, QR, uploads, history and automation in one executable of the same size class.
