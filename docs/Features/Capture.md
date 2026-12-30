---
type: feature
status: done
area: capture
created: 2026-12-30
updated: 2026-12-30
tags:
  - feature
  - capture
---

# Capture

Capture modes: region, window, monitor, fullscreen, freeform (lasso), multi-region, last-region repeat, scrolling and delayed capture.

## Behaviour

- **One-shot snapshots** use GDI BitBlt ([[ADR-0004-gdi-snapshot-capture]]); the fullscreen overlay shows a frozen frame and selects a region, window or monitor.
- **Scrolling capture** drives the window under the selection with mouse-wheel input, grabs frames with GDI, detects content shifts and stitches a tall image (`src/scrolling.rs`).
- **Delayed capture** waits `capture_delay_ms` (default 3000 ms) and is armed with `TIMER_CAPTURE_DELAY`.
- **Magnifier and hints** during selection are on by default (`overlay_magnifier`, `overlay_hints`).
- The overlay dims the background to `overlay_dim` (default 0.45); pixel colours can be read while selecting.

## Where it lives

- `src/capture.rs` — GDI BitBlt snapshots and the reusable region capturer used by recording and scrolling.
- `src/overlay.rs` — selection stages, window/monitor hit testing, magnifier and ruler.
- `src/scrolling.rs` — scrolling capture.
- `src/app.rs` — command dispatch and capture timers.
- `src/config.rs` — capture defaults.

## Default hotkeys

`Print Screen` region · `Alt + Print Screen` window · `Ctrl + Print Screen` fullscreen · `Shift + Print Screen` last region · `Ctrl + Shift + S` scrolling. All editable in Settings → Shortcuts; see [[Shortcuts]] and [[CLI-and-Automation]].

## Related

- [[Annotations]], [[Capture-and-Overlay]], [[ADR-0004-gdi-snapshot-capture]]
