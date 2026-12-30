---
type: architecture
status: current
updated: 2026-12-30
tags:
  - architecture
  - data
---

# Data and Integrations

## Configuration

`src/config.rs` stores settings as JSON with atomic writes and portable-aware paths. Defaults (config version 3):

| Area | Keys and defaults |
| --- | --- |
| Look | `theme` Dark, `show_notifications` true |
| Capture | `image_format` Png, `image_quality` 90, `auto_save` false, `auto_copy` false, `capture_delay_ms` 3000, `overlay_dim` 0.45, `overlay_magnifier` true, `overlay_hints` true |
| Annotations | `annot_color` `#FF5252`, `annot_width` 1 |
| History | `history_limit` 500 |
| Recorder | `fps` 30, `quality` 78, system audio on, microphone off, `gif_fps` 12, `gif_max_seconds` 30, countdown 0, `prefer_hardware` true |

`Config` uses `#[serde(default)]`. Older `config.json` files with `uploads`, `default_upload` or `workflows` keys still load: the removed keys are ignored ([[ADR-0012-settings-apply-at-once-and-simplify]]).

## Data paths

| Mode | Config and history | Captures (default) |
| --- | --- | --- |
| Installed (no `portable.flag`) | `%LOCALAPPDATA%\RustSnip` (`config.json`, `history.db`, `rustsnip.log`) | `%USERPROFILE%\Pictures\RustSnip` |
| Portable (`--portable` or `portable.flag` next to the exe) | `RustSnipData` next to the exe | `RustSnipData\Captures` |

The default file name pattern is `RustSnip_{yyyy}-{MM}-{dd}_{HH}-{mm}-{ss}`; folder, pattern and format are editable in Settings → Capture.

## History database

`src/db.rs` uses SQLite through bundled `rusqlite` (WAL mode).

- Table `captures(id, created_at, kind, path, width, height, bytes, thumb_png, source)` with indexes on the table.
- Thumbnails are stored in the row (`thumb_png`).
- The database opens on first use; schema and WAL are created lazily inside `connect()` ([[ADR-0005-lazy-history-database]]).
- `src/history.rs` lists, searches and filters entries and runs open/copy/save-as/reveal/OCR/delete actions. See [[History]].

## Pipeline

```mermaid
sequenceDiagram
  participant UI as UI thread (app.rs)
  participant W as Worker thread (pipeline.rs)
  participant DB as SQLite (db.rs)
  participant MF as Media Foundation / WASAPI
  UI->>W: capture finished, run steps
  W->>W: save, thumbnail (imaging.rs)
  W->>DB: insert capture row
  W-->>UI: WM_APP_* completion message
  UI->>UI: toast, history refresh
  UI->>MF: recording commands (recording.rs)
```

- `src/pipeline.rs`: saving, thumbnail generation, history insertion, OCR and QR scanning on short-lived worker threads; results return as boxed payloads through `WM_APP_*` messages.
- `src/app.rs`: post-capture task flags (`copy_image`, `save_file`, `pin`, `ocr`, `qr_scan`, `notify`) and their dispatch; there are no user-defined workflows or uploads ([[ADR-0012-settings-apply-at-once-and-simplify]]).

## Related

- [[History]], [[Platform-and-Shell]], [[ADR-0005-lazy-history-database]]
