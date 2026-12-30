---
type: decision
status: accepted
area: ui
decided: 2026-12-30
updated: 2026-12-30
tags:
  - decision
  - adr
---

# ADR-0001: Native Win32 and Direct2D in a single executable

Recorded 2026-12-30; the choice predates the first release and is stated in `README.md` and `CONTRIBUTING.md`.

## Context

RustSnip is a Windows screenshot tool that must start instantly and stay small. Wrapping a browser engine or a heavy UI framework would add a runtime, a large download and slow first paint.

## Decision

Build the whole interface on Win32 with Direct2D and DirectWrite, drawn by an in-house canvas (`src/gfx.rs`) and widget layer (`src/widgets.rs`), shipped as one Rust executable. No webview, no browser engine, no HTML/JS layer.

## Why

- First visible tool window (Settings) in 24.6 ms and fullscreen overlay ready in 25.4 ms on the reference machine ([[BENCHMARK]]).
- One executable around 3.5 MiB with no runtime dependency.
- Full control over drawing, hit testing, DPI and window behaviour.

## Consequences

- RustSnip maintains its own canvas, widgets, layout, icons and dialogs.
- Contributors follow native Win32 calls, `gfx.rs`/`widgets.rs` drawing and Lucide icons (`CONTRIBUTING.md`).
- UI features that are cheap on the web cost manual work here.

## Alternatives considered

- Webview/Tauri/Electron shell: rejected, runtime size and startup cost against the project's size and speed goals.
- WPF/WinUI: rejected for the same reasons and for the extra framework dependency.

## Links

- [[Architecture]], [[Rendering]], `src/gfx.rs`, `src/widgets.rs`, `README.md`, `CONTRIBUTING.md`
