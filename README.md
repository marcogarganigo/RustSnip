<p align="center">
  <img src="assets/banner.png?v=2" alt="RustSnip" width="760">
</p>

<h3 align="center">A fast, native screen capture suite for Windows — written in Rust, with no web runtime.</h3>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-D66A35?style=flat-square" alt="License: MIT"></a>
  <a href="https://github.com/marcogarganigo/RustSnip/releases/latest"><img src="https://img.shields.io/github/v/release/marcogarganigo/RustSnip?style=flat-square&color=D66A35&cacheSeconds=300" alt="Latest release"></a>
  <a href="#getting-started"><img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D6?style=flat-square" alt="Platform: Windows 10 | 11"></a>
  <img src="https://img.shields.io/badge/rust-1.80%2B-DEA584?style=flat-square&logo=rust&logoColor=white" alt="Rust 1.80+">
  <a href="CONTRIBUTING.md"><img src="https://img.shields.io/badge/PRs-welcome-brightgreen?style=flat-square" alt="PRs welcome"></a>
</p>

RustSnip is a ShareX-style capture tool built directly on Win32, Direct2D, DirectWrite, Media Foundation and WASAPI. It captures, annotates, records, recognizes text and reads QR codes — from a single small executable.

## Download

<p align="center">
  <a href="https://github.com/marcogarganigo/RustSnip/releases/latest"><img src="https://img.shields.io/badge/Download-RustSnip%20v0.1.0%20portable%20for%20Windows-D66A35?style=for-the-badge&logo=windows&logoColor=white" alt="Download RustSnip v0.1.0 portable for Windows"></a>
</p>

<p align="center"><b>RustSnip v0.1.0 — portable for Windows 10 / 11 (64-bit)</b> · 3.53 MiB exe in a 1.9 MiB zip · no installer, no admin rights, no runtime</p>

1. Download **`RustSnip-v0.1.0-portable-win64.zip`** from the [latest release](https://github.com/marcogarganigo/RustSnip/releases/latest).
2. Unzip the folder anywhere and run **`rustsnip.exe`**.

The zip ships with an empty `portable.flag`, so RustSnip runs in portable mode at once: config, history and captures stay in a `RustSnipData` folder next to the exe. RustSnip starts in the system tray and registers its global hotkeys — press `Ctrl + Shift + H` to open History.

`rustsnip.exe` carries an Authenticode signature (`CN=Marco Garganigo`, self-signed). This PC trusts the certificate, so Windows reports a valid signature; on other PCs Windows shows an unknown publisher until the certificate is trusted or the exe is signed with a CA-issued code-signing certificate. Microsoft Defender SmartScreen can still show "Windows protected your PC" for the downloaded zip or exe, because a self-signed certificate has no reputation: choose **Run anyway** once, or sign with a CA-issued OV/EV code-signing certificate to remove that prompt on every PC.

## Why RustSnip

- **Native, not wrapped.** The whole interface is drawn with Direct2D and DirectWrite. There is no Electron, no WebView and no browser engine in the process.
- **One small executable.** No installer, no runtime, no background services. Build it, run it, pin it to the taskbar.
- **Copy-first by default.** In the capture overlay, `Enter` copies the snip to the clipboard, `Ctrl+S` saves it to a file and `Esc` cancels. Saving is opt-in.
- **Private by design.** No telemetry and no network traffic. OCR runs offline with the OCR engine built into Windows.
- **Keyboard driven.** Global hotkeys for every capture mode, recording, OCR, QR scanning, the color picker and the history window.

## Screenshots

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/history.png" alt="RustSnip History window with a thumbnail grid of captures" width="440"><br><sub><b>History</b> — grid and list views, search, filters and quick actions</sub></td>
    <td align="center"><img src="docs/screenshots/annotate.png" alt="RustSnip region capture overlay with annotation tools" width="440"><br><sub><b>Capture and annotate</b> — select a region, mark it up, then copy or save</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/fullscreen.png" alt="RustSnip fullscreen capture with the toolbar docked at the top of the screen" width="440"><br><sub><b>Fullscreen capture</b> — the toolbar stays at the top, above every window</sub></td>
    <td align="center"><img src="docs/screenshots/shortcuts.png" alt="RustSnip Shortcuts settings page with the Print Screen switch" width="440"><br><sub><b>Shortcuts</b> — make RustSnip the Print Screen and Win+Shift+S tool and edit every hotkey</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/settings.png" alt="RustSnip Capture settings page" width="440"><br><sub><b>Capture settings</b> — format, folder, file name and overlay options</sub></td>
    <td align="center"><img src="docs/screenshots/image-tools.png" alt="RustSnip Image tools window" width="440"><br><sub><b>Image tools</b> — resize, rotate, flip, effects and format export</sub></td>
  </tr>
</table>

## Features

### Capture
- Region, window, monitor and fullscreen capture
- Freeform (lasso) and multi-region capture
- Capture the last region again with one hotkey
- Scrolling capture that stitches long pages and lists
- Delayed capture for menus and hover states
- Optional magnifier and pixel color readout while selecting

### Annotate before you share
- Rectangle, ellipse, arrow, pen and highlighter
- Text labels and numbered step markers
- Blur, pixelate and solid redact for sensitive details
- Undo and redo, adjustable color and stroke width
- Copy-first flow: `Enter` copies, `Ctrl+S` saves, `Esc` cancels

### Tools
- **Pin to screen** — keep screenshots on top of other windows; drag to move, wheel to zoom
- **OCR** — extract text from a screen region with the offline Windows OCR engine; large captures are tiled and upscaled, dark themes are inverted first, so text stays accurate on 4K screens and tight UI text
- **QR codes** — scan a QR code from the screen
- **Color picker** and **screen ruler**
- **Image tools** — open, resize, rotate, flip, apply effects, pick the output format and quality, then copy or save as
- **Video tools** — preview, trim and convert MP4 files (H.264/AAC) and export GIFs from a time range

### Recording
- Record menu in the top capture bar: the Record button drops down a menu to record a **window** (hover and click), the **full screen** (hover and click a display), a **region** (drag) or the **default region** (last selected area). Starting a recording from the tray or a hotkey opens the bar with this menu already down; no separate popup
- Record a window, a full monitor or a screen region to MP4 (H.264/AAC through Media Foundation, hardware encoding preferred)
- Window recordings follow the window while it moves; window and region recordings show a thin outline around the area while recording. The outline stays out of the video
- System audio through WASAPI loopback, with optional microphone capture and mixing
- GIF recording of a window, monitor or region
- Floating recorder bar with pause and stop controls

### History
- Every capture is indexed in a local SQLite database
- Thumbnail grid and compact list views, modeled on a file manager
- Search by name and filter by type; newest captures come first
- Open, copy, save as, reveal in Explorer, run OCR or delete straight from History

### Look and feel
- RustSnip orange accent, warm near-black surfaces and a mostly squared look on one radius ladder: cards 6 px, inputs and controls 4 px, chips 3 px; squared 34 × 18 switches (the window keeps the default Windows frame and rounding)
- Theme cards in Settings → Appearance: System (follows Windows), Light, Dark — applied at once
- Default Windows frame and caption on every window, with a dark title bar in the dark theme; flat layout and Lucide icons throughout
- One style for every window: settings, history, overlay toolbar, recorder bar and toasts
- System tray icon with grouped submenus (Capture, Record, Tools); the app runs with a single instance

### Simple settings
Settings has six pages, with a search box and centred tabs at the top:

| Page | What it holds |
| --- | --- |
| **History** | Captures in a file-manager grid or list, with filters and quick actions |
| **Capture** | Image format, save folder, file name, save/copy behaviour, notifications and overlay options |
| **Video** | MP4 frame rate, quality, countdown, audio, hardware encoder, GIF limits |
| **Appearance** | Theme cards: System, Light, Dark |
| **Shortcuts** | The Print Screen switch, the hotkey list and reset |
| **About** | Version, support link, history limit and data folders |

Every change applies and saves at once; there is no footer and no Save button. Text and number fields apply when you press Enter or click elsewhere. Warnings, errors and history actions show as toasts.

### Make RustSnip the Windows screenshot tool
**Settings → Shortcuts → Use RustSnip for Print Screen** switches the Print Screen key and `Win + Shift + S` from the Windows tool to RustSnip:

- It sets `HKCU\Control Panel\Keyboard\PrintScreenKeyForSnippingEnabled` to `0`, so Windows no longer opens its own screenshot tool on Print Screen.
- It adds RustSnip to `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, so the hotkeys work right after sign-in.
- It sets the Region capture hotkey to `Print Screen`.
- While RustSnip runs, its keyboard hook takes over `Win + Shift + S` and starts a Region capture. Windows reserves that combination, so a low-level keyboard hook is the only way to claim it: the shortcut works while RustSnip is running (the startup entry keeps it running after sign-in). `Win + S` and every other `Win` shortcut stay untouched.

Turning the switch off restores the Windows value (`1`), removes the startup entry and lets `Win + Shift + S` reach Windows again. The saved setting is re-applied at every start, so the two stay in sync.

## Hotkeys

These are the default global hotkeys. Every one of them can be changed in **Settings → Shortcuts**.

| Action | Default hotkey |
| --- | --- |
| Region capture | `Print Screen` |
| Window capture | `Alt + Print Screen` |
| Fullscreen capture | `Ctrl + Print Screen` |
| Last region capture | `Shift + Print Screen` |
| Scrolling capture | `Ctrl + Shift + S` |
| Record video (MP4) | `Ctrl + Shift + R` |
| Record animated GIF | `Ctrl + Shift + G` |
| Color picker | `Ctrl + Shift + C` |
| OCR from region | `Ctrl + Shift + O` |
| Scan QR code from screen | `Ctrl + Shift + Q` |
| History | `Ctrl + Shift + H` |

In the capture overlay: `Enter` copies, `Ctrl+S` saves, `Esc` cancels.

## Getting started

### Requirements

- Windows 10 (version 1809 or newer) or Windows 11
- [Rust](https://rustup.rs) 1.80 or newer with the MSVC toolchain
- Visual Studio Build Tools with the "Desktop development with C++" workload (for the linker and Windows SDK)

### Build from source

```powershell
git clone https://github.com/marcogarganigo/RustSnip.git
cd RustSnip
cargo build --release
```

The executable is written to `target\release\rustsnip.exe`. To use a ready-made build instead, download the portable zip from the [latest release](https://github.com/marcogarganigo/RustSnip/releases/latest).

### Run

Double-click `rustsnip.exe`. RustSnip starts in the system tray and registers its global hotkeys. Click the tray icon for the menu, or press `Ctrl + Shift + H` to open History.

### Portable mode

Pass `--portable` (or create an empty file named `portable.flag` next to the executable) to keep everything in a `RustSnipData` folder beside the exe:

```powershell
rustsnip.exe --portable
```

The zip on the [releases page](https://github.com/marcogarganigo/RustSnip/releases/latest) already contains `portable.flag`, so it runs in portable mode out of the box.

### Where data is stored

| Mode | Config and history | Captures (default) |
| --- | --- | --- |
| Installed | `%LOCALAPPDATA%\RustSnip` (`config.json`, `history.db`, `rustsnip.log`) | `%USERPROFILE%\Pictures\RustSnip` |
| Portable | `RustSnipData` next to the exe | `RustSnipData\Captures` |

You can change the save folder, the file name pattern (`RustSnip_{yyyy}-{MM}-{dd}_{HH}-{mm}-{ss}` by default) and the image format in **Settings → Capture**.

### Command-line flags

A second launch forwards its arguments to the running instance. Useful flags:

| Flag | Action |
| --- | --- |
| `--settings`, `--history` | Open the Settings or History window |
| `--capture` / `--region`, `--window`, `--monitor`, `--fullscreen`, `--freeform`, `--multi`, `--scroll`, `--last-region`, `--delayed` | Start a capture |
| `--record-mp4`, `--record-gif` | Open the top capture bar with the Record menu down, for an MP4 or GIF recording |
| `--ocr`, `--qr-scan`, `--color`, `--ruler` | Open a tool |
| `--image-tools`, `--video-tools` | Open the Image or Video tools window |
| `--open-folder` | Open the captures folder |
| `--portable` | Use portable mode |

## Benchmark

How RustSnip compares with the Windows screenshot tools (full method and feature table in [docs/BENCHMARK.md](docs/BENCHMARK.md)):

| Metric | RustSnip | Snipping Tool | Snip & Sketch |
| --- | ---: | ---: | ---: |
| Size | 3.53 MiB, one exe | 3.22 MiB (uses .NET/WPF) | 3.67 MiB (MSIX) |
| First visible window | 20.0 ms (Settings window) | 108 ms (toolbar) | 434 ms (editor) |
| Fullscreen overlay ready | 25.0 ms | 400 ms | 253 ms (host process)* |
| Working set, idle | 0.29 MiB (tray) | 19.1 MiB (toolbar) | starts on demand |
| Working set, main window | 30.41 MiB (Settings window) | 19.1 MiB (toolbar) | 73.5 MiB (editor) |
| Working set, overlay open (1920 × 1080) | 60.25 MiB | 19.1 MiB | 75.3 MiB (host process) |
| Working set, after closing the last window | 1.21 MiB (tray) | 0 MiB (exits in 249 ms) | 0 MiB (exits in 94–331 ms) |
| Private bytes, idle | 1.93 MiB (tray) | 3.93 MiB (toolbar) | starts on demand |
| Private bytes, main window | 24.76 MiB (Settings window) | 3.93 MiB (toolbar) | 66.4 MiB (editor) |
| Private bytes, overlay open (1920 × 1080) | 36.45 MiB | 3.95 MiB | 85.9 MiB (host process) |
| Idle CPU | 0.00% | 0.00% | 0.00% |
| Video, GIF, OCR, QR | Yes | No | No |

\* `ScreenClippingHost.exe` has no standard top-level overlay window; the value is the time to its overlay host process. Medians of 3 runs on the same PC; ranges, method and exit times in [docs/BENCHMARK.md](docs/BENCHMARK.md).

## Support RustSnip

RustSnip is free and open source. If it saves you time, you can buy me a coffee:

<p align="center">
  <a href='https://ko-fi.com/N4N11JMHWH' target='_blank'><img height='36' style='border:0px;height:36px;' src='https://storage.ko-fi.com/cdn/kofi1.png?v=6' border='0' alt='Buy Me a Coffee at ko-fi.com' /></a>
</p>

Ko-fi: [ko-fi.com/N4N11JMHWH](https://ko-fi.com/N4N11JMHWH)

## Contributing

Bug reports, ideas and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first — it explains how to build, test and submit changes.

## Credits

- Icons: [Lucide](https://lucide.dev) (ISC License)
- Built with the Rust crates listed in [Cargo.toml](Cargo.toml): `windows`, `image`, `rusqlite`, `serde` and `rqrr`. Dates use the Win32 clock, so there is no TLS or date crate in the binary

## License

RustSnip is released under the [MIT License](LICENSE). © 2026 Marco Garganigo
