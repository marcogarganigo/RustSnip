---
type: architecture
status: current
updated: 2026-12-30
tags:
  - architecture
---

# Architecture

RustSnip is one Rust binary. There is no web runtime: every window is drawn with Direct2D and DirectWrite through a small in-house canvas and an immediate-mode widget layer. Win32 supplies windows, tray, hotkeys, capture, dialogs and shell integration.

## Principles

- Native and small ([[ADR-0001-native-win32-single-exe]], [[ADR-0002-size-first-profile-and-win32-apis]]).
- Software Direct2D rendering, no GPU device ([[ADR-0003-software-direct2d-render-target]]).
- One-shot captures with GDI BitBlt ([[ADR-0004-gdi-snapshot-capture]]).
- Lazy database, fast CLI path ([[ADR-0005-lazy-history-database]], [[ADR-0006-cli-before-tray-and-hotkeys]]).
- Worker threads do slow work and report back to the UI thread with window messages.

## System map

```mermaid
flowchart LR
  subgraph Entry
    MAIN[main.rs] --> CFG[config.rs]
    MAIN --> APP[app.rs]
  end

  subgraph Shell["Shell and dispatch"]
    TRAY[Tray icon and menus]
    HK[hotkeys.rs]
    DISP[Command and completion dispatch]
  end
  APP --> TRAY
  APP --> HK
  APP --> DISP

  subgraph Windows["Own-drawn windows"]
    OV[overlay.rs]
    SET[settings.rs + history.rs]
    TOOLS[pin / textview / image_tools / video_tools / recorder bar]
  end
  DISP --> OV
  DISP --> SET
  DISP --> TOOLS

  subgraph Services
    CAP[capture.rs + scrolling.rs]
    REC[recording.rs]
    OCR[ocr.rs + qr.rs]
    PIPE[pipeline.rs]
    DB[(db.rs SQLite)]
    IMG[imaging.rs]
    CLIP[clipboard.rs]
  end
  OV --> CAP
  OV --> IMG
  DISP --> CAP
  DISP --> REC
  DISP --> OCR
  DISP --> PIPE
  PIPE --> DB
  PIPE --> IMG
  PIPE --> CLIP

  subgraph Foundation
    PLAT[platform.rs]
    GFX[gfx.rs + widgets.rs + icons.rs + theme.rs]
  end
  Windows --> GFX
  Shell --> PLAT
  Services --> PLAT
```

## Module map

| Module | Role |
| --- | --- |
| `src/main.rs` | Entry point; declares the modules |
| `src/app.rs` | Application lifetime, tray, global hotkeys, command and completion dispatch |
| `src/config.rs` | Configuration model, portable-aware paths, atomic JSON persistence |
| `src/overlay.rs` | Fullscreen overlay: selection, annotation editor, action bar, color picker magnifier, ruler, record picker |
| `src/annotations.rs` | Annotation model shared by overlay preview and offscreen compositor |
| `src/capture.rs` | GDI BitBlt snapshots and reusable region capturer |
| `src/scrolling.rs` | Scrolling capture: wheel input, GDI frames, shift detection, stitch |
| `src/recording.rs` | MP4 (Media Foundation H.264/AAC), WASAPI audio, GIF recording, record targets, outline, recorder bar |
| `src/pipeline.rs` | Post-capture pipeline: save, thumbnail, history, OCR, QR on worker threads |
| `src/db.rs` | SQLite history schema and queries (rusqlite bundled, WAL, lazy schema) |
| `src/history.rs` | History store and actions: list, search, filters, thumbnails, clipboard/OCR/file actions |
| `src/settings.rs` | Main window: History tab plus Capture, Video, Appearance, Shortcuts, About pages; applies changes at once; default Windows frame |
| `src/gfx.rs` | Direct2D + DirectWrite canvas over a software DC render target on a DIB |
| `src/widgets.rs` | Immediate-mode widgets shared by Settings, History, text tools and dialogs |
| `src/icons.rs`, `src/icons_lucide.rs` | Lucide icon paths (v1.97.0) drawn through the canvas |
| `src/theme.rs` | Colour tokens (dark, light, hidden Mocha), orange accent |
| `src/toast.rs` | Own-drawn toast notifications, excluded from captures |
| `src/platform.rs` | Win32 helpers: DPI, monitors, window discovery, file dialogs, shell, cursors, icons |
| `src/hotkeys.rs` | Hotkey parsing/formatting, RegisterHotKey, low-level Print Screen and Win+Shift+S hook |
| `src/clipboard.rs` | Clipboard: PNG + DIB/DIBV5 images, Unicode text, HDROP files |
| `src/imaging.rs` | Win32-free image operations: encode, resize, effects, redaction, stitching |
| `src/image_tools.rs` | Image tools window |
| `src/video_tools.rs` | Video tools: probe, preview, trim, convert, GIF export |
| `src/ocr.rs` | Offline OCR with Windows.Media.Ocr; upscale, tile, stitch |
| `src/textview.rs` | Shared result viewer for OCR text and scanned QR content |
| `src/qr.rs` | QR scanning with rqrr |
| `src/pin.rs` | Pinned topmost screenshots |
| `src/util.rs` | Shared value types and Win32-free helpers |

## Startup flow

1. `main.rs` starts the app and hands over to `app::run`.
2. A CLI command is handled **before** the tray icon, keyboard hook and hotkeys are registered ([[ADR-0006-cli-before-tray-and-hotkeys]]). A second launch forwards its arguments to the running instance instead.
3. `config.rs` loads `config.json` (defaults when missing); portable mode is chosen with `--portable` or `portable.flag`.
4. The tray icon, global hotkeys and the low-level hook are registered; the Print Screen takeover setting is re-applied at every start.
5. The SQLite history database is **not** opened at start: `db::connect` creates schema and WAL on first use ([[ADR-0005-lazy-history-database]]).
6. Direct2D/DirectWrite factories and surfaces are created when a window first draws ([[Rendering]]).
7. When the last RustSnip window is destroyed, `on_ui_window_destroyed` calls `release_idle_gfx` and trims the working set; the process stays in the tray.

## Threading and messages

- One UI thread owns every window and runs the message loop. Input events are queued by each window's `WndProc` and consumed during paint by `widgets.rs`.
- Commands use fixed window-message ids: `CMD_REGION = 101` and the following ids up to `122`. `TIMER_CAPTURE_DELAY` drives delayed capture.
- Slow work runs on short-lived worker threads (`pipeline.rs`, OCR, recording capture/audio/encoding). Completion posts `WM_APP_*` messages with boxed payloads back to the host window; `app.rs` dispatches them.
- OCR initializes COM/WinRT once per worker thread.

## Subsystem notes

- [[Rendering]] — canvas, Direct2D software target, widgets, icons, themes, idle release.
- [[Capture-and-Overlay]] — capture sources, overlay states, annotations, pipeline, clipboard, scrolling.
- [[Recording-and-Media]] — MP4/GIF recording, OCR pipeline, QR, image and video tools.
- [[Data-and-Integrations]] — config, SQLite history and data paths.
- [[Platform-and-Shell]] — Win32 helpers, hotkeys and hook, tray, build and distribution.

## Tests and probes

`cargo test` runs 70 unit tests that need no screen: annotations 10, capture 2, clipboard 2, config 6, db 4, gfx 1, history 2, hotkeys 5, icons 1, imaging 7, ocr 8, overlay 2, platform 3, qr 1, recording 4, theme 2, util 9, widgets 1.

Environment hooks used by probes: `RUSTSNIP_TEST_PRIMARY=1` (confine full-desktop captures and the overlay to the primary display), `RUSTSNIP_SNAPSHOT_DIR` (UI snapshot output), `RS_DUMP_UI` (dump the UI tree). Benchmark method: [[BENCHMARK]].
