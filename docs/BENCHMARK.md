# RustSnip vs the Windows screenshot tool

Measured on the same PC, in the same session, with the same probe script.

- **Machine:** Windows 10 (build 19045), 16 logical CPUs, 1920 × 1080 desktop
- **Date:** 2026-12-29
- **RustSnip:** release build (`cargo build --release`), single `rustsnip.exe`, 6,926,848 bytes (6.61 MiB)
- **Windows Snipping Tool:** `C:\Windows\System32\SnippingTool.exe`, version 10.0.19041.4522, 3,371,520 bytes (3.22 MiB)
- **Windows Snip & Sketch:** `ms-screenclip:` protocol → `ScreenClippingHost.exe` (package `Microsoft.ScreenSketch` 10.2008.3001.0, 3,851,942 bytes, 181 files)

## Size on disk

| App | Size | Notes |
| --- | ---: | --- |
| RustSnip | 6.61 MiB | One file. No installer, no runtime, no shared framework needed. |
| Snipping Tool | 3.22 MiB | The exe is small because it uses the .NET Framework and WPF that ship with Windows. |
| Snip & Sketch | 3.67 MiB | MSIX package (181 files) on top of the UWP/WinRT stack. |

RustSnip is about twice the size of the Snipping Tool exe, and it carries every feature itself: annotations, recording, OCR, QR, uploads, history and a SQLite database.

## Speed and memory

The probe script starts the app, waits for its first visible top-level window, reads the process memory after 2.5–3.5 s, then samples CPU for 3 s.

| Scenario | First visible window | Working set | Private bytes | Idle CPU |
| --- | ---: | ---: | ---: | ---: |
| **RustSnip**, in the tray (idle) | — (no window) | 10.6 MiB | 2.1 MiB | 0.00% |
| **RustSnip**, tool window open (QR generator, 920 × 660) | 36.1 ms | 41.6 MiB | 53.4 MiB | 0.00% |
| **RustSnip**, fullscreen overlay on 1920 × 1080 (real capture) | 245.6 ms | 69.9 MiB | 106.6 MiB | 0.00% |
| **Snipping Tool**, toolbar window (455 × 124) | 195.6 ms | 27.3 MiB | 4.1 MiB | 0.00% |
| **Snip & Sketch** overlay host (`ms-screenclip:`) | not detected by the probe* | 75.0 MiB | 75.7 MiB | n/a |

\* `ScreenClippingHost.exe` does not expose a standard visible top-level window, so the probe could not time the overlay.

Notes:

- RustSnip starts in the tray with **10.6 MiB** working set and a flat **0.00%** CPU.
- The fullscreen overlay is the heavy state: a 1920 × 1080 frame buffer plus Direct2D surfaces. It is built in **245.6 ms** from process start to the visible overlay, including the screen capture.
- RustSnip's private bytes are higher than its working set in window states because Direct2D and D3D9 commit memory that Windows can page out. The Windows apps lean on shared, memory-mapped framework DLLs, which count in the working set but not in private bytes. Both columns are shown for that reason.
- The Snipping Tool row measures the toolbar window only; the capture, markup and saving UI of the classic tool lives in that same small process.
- The main process keeps running in the tray, so later captures do not start a new process. The Windows measurements include process start.

## Functionality

| Feature | RustSnip | Snipping Tool (Win10) | Snip & Sketch |
| --- | --- | --- | --- |
| Region, window, monitor, fullscreen | Yes | Yes | Yes |
| Freeform (lasso) capture | Yes | Yes | Yes |
| Multi-region capture | Yes | No | No |
| Scrolling capture (stitch a long page) | Yes | No | No |
| Last-region repeat | Yes | No | No |
| Delayed capture | Yes | Yes | Yes |
| Annotate: pen, marker, shapes, arrows, text, steps | Yes | Pen, marker only | Pen, pencil, marker |
| Blur, pixelate, solid redact | Yes | No | No |
| Undo / redo, color and stroke width | Yes | Undo only | Undo, pen settings |
| Copy first, save on demand (`Enter` / `Ctrl+S`) | Yes | Save dialog | Save / copy |
| History: SQLite index, grid and list, search, filters | Yes | No | Recent snips gallery |
| MP4 recording with system audio, mic, hardware encoder | Yes | No | No |
| GIF recording | Yes | No | No |
| OCR (offline Windows engine) | Yes | No | Win11 only |
| QR scan and QR generator | Yes | No | No |
| Color picker and screen ruler | Yes | No | No |
| Image tools and video tools | Yes | No | No |
| Pin to screen | Yes | No | No |
| Upload destinations (folder, Imgur, HTTP) | Yes | No | No |
| Workflows with own hotkeys | Yes | No | No |
| Toolbar position in fullscreen | Top of the screen, topmost | Top toolbar | Top toolbar |
| Take over the Print Screen key | Settings → Shortcuts | Own app mode | Own app mode |
| Global hotkeys for every mode, editable | Yes | No | No |
| UI framework | Direct2D / DirectWrite (native) | WPF (.NET) | UWP / WinRT |
| Themes | Auto, Light, Dark | System only | System only |

## Verdict

- **Size:** RustSnip is 6.60 MiB against 3.22 MiB (Snipping Tool) and 3.67 MiB (Snip & Sketch), and needs no framework.
- **Startup:** a RustSnip window is visible in **36 ms**, against **196 ms** for the Snipping Tool toolbar. The fullscreen overlay with a live capture is ready in **246 ms**.
- **Memory:** idle RustSnip uses **10.6 MiB**; with a capture overlay open it uses **69.9 MiB**, about the same as the Snip & Sketch overlay host (**75.0 MiB**) and more than the classic Snipping Tool toolbar (**27.3 MiB**).
- **CPU at rest:** **0.00%** in every RustSnip state.
- **Features:** Windows ships a snipping tool; RustSnip covers capture, annotation, recording, OCR, QR, uploads, history and automation in one executable.
