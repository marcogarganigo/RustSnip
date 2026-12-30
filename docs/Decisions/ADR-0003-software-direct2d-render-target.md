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

# ADR-0003: Software Direct2D render target on a DIB

## Context

Direct2D rendered through a D3D11/DXGI hardware device. Every window loaded the GPU driver into the process, which cost Working Set, private bytes and overlay latency, and memory stayed high after windows closed (about 39 MiB private after Settings and about 60 MiB after an overlay in the 2026-12-29 build).

## Decision

`src/gfx.rs` renders each window with a Direct2D **software DC render target** on a GDI-compatible DIB, then `BitBlt`s the result to the window. No D3D device is created. When the last window is destroyed, factories, text-layout caches and the capture frame are released and the working set is trimmed.

## Why

- Removes the GPU driver from the process (measured in [[Optimization-2026-12-30]]):
  - Overlay ready: 213.1 ms → 25.4 ms.
  - Tool window working set / private: 33.14 / 53.63 MiB → 19.02 / 17.71 MiB (QR generator window on the `b9fab6e` build; the follow-up measures the Settings window, [[BENCHMARK]]).
  - Overlay private bytes: 104.67 MiB → 36.60 MiB.
  - Private bytes after closing the last window: 45.90 MiB → 5.39 MiB.
- Still uses Direct2D and DirectWrite for anti-aliased geometry and text quality; CPU is idle at rest (0.00%).

## Consequences

- Rendering is rasterized on the CPU (acceptable for RustSnip's window sizes).
- Direct2D returns software bitmap buffers a few seconds after a window closes: private bytes settle at 5.39 MiB 5 s after the close on the current build (4.96 MiB on `b9fab6e`, with 13.7 MiB still held at 1.2 s).
- Idle release must be called when the last window is destroyed (`on_ui_window_destroyed`).

## Alternatives considered

- Keep the D3D11 hardware device: rejected for memory and startup cost.
- Pure GDI drawing: rejected for text and anti-aliasing quality.
- Keep the hardware device alive across windows: rejected, it keeps the driver load.

## Links

- `src/gfx.rs`, `src/app.rs`, [[Rendering]], [[BENCHMARK]], [[Optimization-2026-12-30]]
