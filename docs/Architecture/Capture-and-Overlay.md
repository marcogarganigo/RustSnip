---
type: architecture
status: current
updated: 2026-12-30
tags:
  - architecture
  - capture
---

# Capture and Overlay

## Capture sources

- **`src/capture.rs`** — one-shot snapshots with GDI `BitBlt` ([[ADR-0004-gdi-snapshot-capture]]) and a reusable region capturer used by recording and scrolling capture.
- **`src/scrolling.rs`** — scrolling capture: sends mouse-wheel input to the window under the selection, grabs frames with GDI, detects content shifts and stitches a tall image (stitching helpers in `src/imaging.rs`).
- **`src/platform.rs`** — enumerates monitors and top-level windows for window and monitor capture.
- **`src/pipeline.rs`** — takes the captured frame and runs the post-capture steps.

## Overlay states

`src/overlay.rs` implements the fullscreen overlay as conceptual stages (`Stage`: `Selecting`, `Selected`, `Utility`), a tool mode (`ToolMode`) and a record picker (`RecordPick`). The diagram shows the flow; exact transitions live in `overlay.rs`.

```mermaid
stateDiagram-v2
  [*] --> Selecting: capture command, hotkey, tray or CLI
  Selecting --> Selected: region, window, monitor, freeform or multi-region chosen
  Selected --> Selecting: clear selection
  Selecting --> Utility: color picker or screen ruler
  Selected --> Utility: color picker or screen ruler
  Utility --> Selecting: leave tool
  Selecting --> [*]: Esc
  Selected --> [*]: Enter copies, Ctrl+S saves, Esc cancels
```

What the overlay contains:

- Frozen frame of the desktop (or live capture for fullscreen capture) with dimming (`overlay_dim`, default 0.45).
- Region, window, monitor, fullscreen, freeform and multi-region selection, with magnifier and hints on by default.
- Inline annotation editor with a contextual action bar (tools, colour, stroke width, undo/redo, copy, save, pin, OCR, QR, record).
- Record picker: window, full screen, region or default region, started from the Record dropdown in the top bar.
- Color picker magnifier and screen ruler.

## Annotations

`src/annotations.rs` holds the annotation model. Coordinates are physical pixels relative to the capture rectangle, shared by the overlay preview and the offscreen compositor. Kinds: rectangle, ellipse, arrow, pen, highlighter, text, numbered step marker, blur, pixelate, solid redact. Defaults: colour `#FF5252`, width 1. Blur, pixelate and redact filters are applied in `src/imaging.rs`. See [[Annotations]].

## Post-capture pipeline

```mermaid
flowchart LR
  F[Captured frame] --> P[pipeline.rs]
  P --> S[Save to disk - config folder and name pattern]
  P --> T[Thumbnail generation - imaging.rs]
  T --> DB[(history.db - db.rs)]
  S --> DB
  P --> O[OCR - ocr.rs]
  P --> Q[QR scan - qr.rs]
  P --> C[Clipboard - clipboard.rs]
  P --> PIN[Pin to screen - pin.rs]
  P --> N[Toast notification]
```

- Slow steps run on short-lived worker threads and report back with `WM_APP_*` messages; `app.rs` dispatches the results ([[Data-and-Integrations]]).
- `src/clipboard.rs` writes PNG and DIB/DIBV5 images, Unicode text and `HDROP` file lists.
- Uploads and user-defined workflows are not part of the pipeline ([[ADR-0012-settings-apply-at-once-and-simplify]]).

## Related

- [[Capture]], [[Annotations]], [[Rendering]], [[ADR-0004-gdi-snapshot-capture]]
