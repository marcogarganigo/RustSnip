---
type: overview
status: current
updated: 2026-12-30
tags:
  - overview
  - project
---

# RustSnip — Overview

RustSnip is a ShareX-style screen capture suite for Windows 10 and 11, written in Rust on Win32, Direct2D, DirectWrite, Media Foundation and WASAPI. It captures, annotates, records, recognizes text and reads QR codes, from one small executable.

- Repository: <https://github.com/marcogarganigo/RustSnip>
- Licence: MIT (see `LICENSE`)
- Version in `Cargo.toml`: `0.1.0`
- Latest published release: [[v0.1.0]] (portable zip, 1.86 MiB, signed exe)

## Vision and philosophy

The README and `CONTRIBUTING.md` define the project's stance:

- **Native, not wrapped.** The whole interface is drawn with Direct2D and DirectWrite. No Electron, no WebView, no browser engine in the process ([[ADR-0001-native-win32-single-exe]]).
- **One small executable.** No installer, no runtime, no background services. Size-first release profile: 3.53 MiB (signed), 80 crates in the dependency tree ([[ADR-0002-size-first-profile-and-win32-apis]]).
- **Copy-first by default.** `Enter` copies, `Ctrl+S` saves, `Esc` cancels; saving is opt-in.
- **Private by design.** No telemetry and no network traffic. OCR runs offline with the Windows OCR engine.
- **Keyboard driven.** A global hotkey for every capture mode, recording, OCR, QR scanning, the color picker and History; every hotkey is editable.

## What exists today

All features below are implemented and documented in `README.md`:

| Area | Notes |
| --- | --- |
| Capture (region, window, monitor, fullscreen, freeform, multi-region, scrolling, delayed, last region) | [[Capture]] |
| Annotations (shapes, text, steps, blur, pixelate, redact, undo/redo) | [[Annotations]] |
| Recording (MP4 with system audio and mic, GIF, Record menu, record outline) | [[Recording]] |
| Tools (pin, OCR, QR, color picker, ruler) | [[Tools]] |
| Image tools and video tools | [[Image-and-Video-Tools]] |
| History (SQLite index, grid and list, search, filters) | [[History]] |
| Hotkeys, Print Screen / Win+Shift+S takeover | [[Shortcuts]] |
| Settings, themes, tray, notifications | [[Settings-and-Themes]] |
| CLI flags and automation | [[CLI-and-Automation]] |

There are no open bug reports in the repository today; known weak spots are listed in [[Known-Limitations]].

## Distribution

| Mode | Config and history | Captures (default) |
| --- | --- | --- |
| Installed (no `portable.flag`) | `%LOCALAPPDATA%\RustSnip` (`config.json`, `history.db`, `rustsnip.log`) | `%USERPROFILE%\Pictures\RustSnip` |
| Portable (`--portable` or `portable.flag` next to the exe) | `RustSnipData` next to the exe | `RustSnipData\Captures` |

- The release zip (`RustSnip-v0.1.0-portable-win64.zip`, 1.86 MiB, 1,948,911 bytes, SHA-256 `b71f0d39be68befabfdcac7f3313b62b30eec599f30c21da67e1b849a91359a1`) holds `rustsnip.exe` (3.53 MiB, 3,702,176 bytes, signed, SHA-256 `412d5e8fd8aa46184dd2bb213752876ce2b1fc3ce3d8d39819386ba107a38652`), an empty `portable.flag`, `LICENSE` and `README.txt`. See [[ADR-0009-portable-zip-distribution]], [[ADR-0013-code-signing-self-signed]] and [[v0.1.0]].
- `main` is the released v0.1.0 source; the signed exe is 3.53 MiB. See [[Roadmap]].
- Startup behaviour, idle release and shortcuts: [[Platform-and-Shell]].

## Open source

- `CONTRIBUTING.md`: native Win32 calls, Direct2D/DirectWrite through `gfx.rs` and `widgets.rs`, Lucide icons from `icons.rs`; no web runtime, no telemetry; tests for testable logic; update `README.md` for user-facing changes.
- Dependencies are deliberately small: `windows`, `image`, `rusqlite`, `serde`, `serde_json`, `rqrr` (dates use the Win32 clock). See `Cargo.toml`.
- Support link: Ko-fi (`ko-fi.com/N4N11JMHWH`), from the README.

## Map of this vault

- How it is organised and used: [[Vault-Guide]]
- How it fits together: [[Architecture]]
- Measured performance: [[BENCHMARK]] and [[Optimization-2026-12-30]]
- Why things are the way they are: `Decisions/` (start from [[Decisions.base]])
- What comes next: [[Roadmap]] · `Planning/Tasks.base` · [[Known-Limitations]]
- For AI agents: [[Agent-Workflow]], [[Project-Context]]
