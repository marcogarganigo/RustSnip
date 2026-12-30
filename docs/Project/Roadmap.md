---
type: roadmap
status: current
updated: 2026-12-30
tags:
  - roadmap
---

# Roadmap

This note holds direction only. Work items live in `Planning/Tasks/`, and [[Dashboard]] renders them live.

## Now

- v0.1.1 is the current portable release, built from `main` ([[v0.1.1]]): Settings apply and save at once, uploads, workflows and the QR generator removed, squared controls, Settings footer bar removed, transparent banner, signed 3.53 MiB exe, 1.86 MiB zip. Version 0.1.1 replaces v0.1.0 ([[v0.1.0]]) on the same code.
- Work queue: `Planning/Tasks.base` on [[Dashboard]].

## Next

- Close the open tasks on the [[Tasks.base|Tasks board]].
- No release task is open; version bump and the next release are undecided.

## Later

Open questions, not commitments:

- Multi-monitor overlay scope: full virtual desktop today, per-monitor option or monitor picker is undecided ([[T-003-multi-monitor-overlay-scope]]).
- OCR accuracy on punctuation- and symbol-heavy 4K text ([[T-002-4k-ocr-punctuation]]).

## Not planned

From the README and `CONTRIBUTING.md`:

- A webview, browser engine or heavy UI framework.
- Telemetry or network calls the user did not ask for.
- TLS or date crates in the binary (dates use the Win32 clock; the app makes no network calls).
- Upload destinations and workflow automation (removed in v0.1.0; [[ADR-0012-settings-apply-at-once-and-simplify]]).
- An installer or background service as a requirement; the portable zip stays the primary download.
- New crates without a clear need; Windows APIs and the existing dependencies come first.
