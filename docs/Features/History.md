---
type: feature
status: done
area: history
created: 2026-12-30
updated: 2026-12-30
tags:
  - feature
  - history
---

# History

Every capture is indexed in a local SQLite database and shown in the main window's History tab.

## Behaviour

- Thumbnail grid and compact list views, modelled on a file manager.
- Search by name and filter by type; newest captures come first.
- Quick actions: open, copy, save as, reveal in Explorer, run OCR or delete.
- Video captures get history thumbnails.
- History limit: `history_limit`, default 500 entries.

## Storage

- `src/db.rs` — SQLite through bundled `rusqlite`, WAL mode; table `captures(id, created_at, kind, path, width, height, bytes, thumb_png, source)` with indexes; schema is created lazily on first use ([[ADR-0005-lazy-history-database]]).
- `src/history.rs` — list, search, filter, thumbnails and clipboard/OCR/file actions.
- `src/pipeline.rs` — inserts entries after a capture and generates thumbnails.
- Database location: `%LOCALAPPDATA%\RustSnip\history.db` in installed mode, `RustSnipData\history.db` in portable mode.

## Related

- [[Data-and-Integrations]], [[Settings-and-Themes]], [[CLI-and-Automation]]
