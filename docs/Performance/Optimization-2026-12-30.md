---
type: benchmark
status: current
updated: 2026-12-30
tags:
  - benchmark
  - performance
  - optimization
---

# Optimization round — 2026-12-30

Commit `b9fab6e` ("Cut start-up time, overlay latency and memory across the capture path"). The published numbers and the full method are in [[BENCHMARK]]; this note records what changed, the before/after values and the ideas that were rejected.

## What changed

1. **Direct2D software DC render target on a DIB** (BitBlt to the window, no D3D device) — [[ADR-0003-software-direct2d-render-target]].
2. **GDI BitBlt for one-shot snapshots** instead of DXGI Desktop Duplication — [[ADR-0004-gdi-snapshot-capture]].
3. **SQLite history database opens on first use** — [[ADR-0005-lazy-history-database]].
4. **CLI commands run before tray icon, keyboard hook and hotkeys** — [[ADR-0006-cli-before-tray-and-hotkeys]].
5. **Unused `windows` crate features removed**; idle graphics resources released and the working set trimmed when the last window closes.

## Before / after

Same PC (Windows 10 build 19045, 1920 × 1080 primary display at 100% scale), medians of 3 runs. "Before" is the benchmark taken before this round (3.67 MiB exe).

| Metric | Before | After | Change |
| --- | ---: | ---: | --- |
| Exe size | 3.67 MiB | 3.66 MiB | −0.3% |
| Tool window visible | 28.4 ms | 21.0 ms | −26% |
| Fullscreen overlay ready | 213.1 ms | 29.6 ms | −86% |
| Idle working set / private | 0.29 / 2.07 MiB | 0.28 / 1.95 MiB | lower |
| Tool window working set / private | 33.14 / 53.63 MiB | 19.02 / 17.71 MiB | −43% / −67% |
| Overlay working set / private | 60.92 / 104.67 MiB | 60.39 / 36.43 MiB | −65% private |
| After last window closes (5 s) working set / private | 1.46 / 45.90 MiB | 1.25 / 4.96 MiB | −89% private |

## Measurement notes

- **Direct2D buffer release:** Direct2D returns the 1080p software bitmap buffers a few seconds after a window is destroyed. Private bytes read about 13.7 MiB at 1.2 s after the close and 4.96 MiB once settled (~4 s); the benchmark reads the after-close row 5 s after the close.
- **Second display:** the overlay probe sets `RUSTSNIP_TEST_PRIMARY=1`, which confines full-desktop captures and the overlay to the primary display. Without it, with a 2560 × 1440 second display on (5760 × 1440 virtual desktop), the overlay is ready in 177 ms with 254 MiB working set and 156 MiB private bytes ([[T-003-multi-monitor-overlay-scope]]).
- **Cold start:** the first launch of a freshly built exe took 151.6 ms (cold file cache and security scan); warm runs measured 19.9 and 21.0 ms.
- **CPU:** 0.00% at rest in every state (tray, tool window, overlay, after close).

## Follow-up round: apply-at-once Settings and removals

Later on 2026-12-30, on top of `b9fab6e`: Settings apply and save at once (Save button removed), uploads, workflows and the QR generator window were removed with the `Win32_Networking_WinHttp` feature, and the squared 34 × 18 switches and 4 px controls came back. The final follow-up removed the Settings footer bar (status text, Close button and hairline, feedback now uses toasts) and rebuilt `assets/banner.png` with a transparent background. Measured on the final signed exe (same PC, medians of 3 runs; full method in [[BENCHMARK]]):

| Metric | `b9fab6e` build | Follow-up build |
| --- | ---: | ---: |
| Exe size | 3.66 MiB (3,837,440 bytes) | 3.53 MiB (3,702,176 bytes, signed) |
| Tool window visible | 21.0 ms (`--qr` window, 920 × 660) | 20.0 ms (`--settings` window, 1080 × 760) |
| Tool window working set / private | 19.02 / 17.71 MiB | 30.41 / 24.76 MiB |
| Fullscreen overlay ready | 29.6 ms | 25.0 ms |
| Overlay working set / private | 60.39 / 36.43 MiB | 60.25 / 36.45 MiB |
| Idle working set / private | 0.28 / 1.95 MiB | 0.29 / 1.93 MiB |
| After last window closes (5 s) working set / private | 1.25 / 4.96 MiB | 1.21 / 5.87 MiB |

The tool-window row is not directly comparable: the QR generator window is gone, so the probe now opens the larger Settings window. The smaller exe comes from the removed features, the dropped WinHttp feature and the removed footer; overlay and idle memory are unchanged within run-to-run noise.

## Rejected: `opt-level = "z"`

A smaller optimisation level saved 157 KB of executable size but raised the working set by about 6 MiB, so the size-first profile stays at `opt-level = "s"` ([[ADR-0002-size-first-profile-and-win32-apis]]).

## Related

- [[BENCHMARK]] — full results, competitors, OCR accuracy, method
- [[ADR-0003-software-direct2d-render-target]], [[ADR-0004-gdi-snapshot-capture]], [[ADR-0005-lazy-history-database]], [[ADR-0006-cli-before-tray-and-hotkeys]]
- [[Rendering]], [[Capture-and-Overlay]], [[Platform-and-Shell]]
