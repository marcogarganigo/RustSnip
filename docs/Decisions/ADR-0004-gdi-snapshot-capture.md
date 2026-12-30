---
type: decision
status: accepted
area: capture
decided: 2026-12-30
updated: 2026-12-30
tags:
  - decision
  - adr
---

# ADR-0004: GDI BitBlt one-shot captures instead of DXGI Desktop Duplication

## Context

One-shot captures and the fullscreen overlay used DXGI Desktop Duplication through a D3D11 device. That required a GPU device for a single static frame and cost startup time and memory.

## Decision

Use GDI `BitBlt` for one-shot snapshots and a reusable region capturer for recording and scrolling capture (`src/capture.rs`). Remove the DXGI duplication path; DXGI is no longer listed as a technology of the app in `README.md`.

## Why

- A GDI snapshot costs a fraction of a DXGI duplication cycle in time and memory, and needs no GPU device.
- Combined with the software Direct2D target ([[ADR-0003-software-direct2d-render-target]]), the whole capture path runs without loading the GPU driver.
- Recording keeps its reusable capturer in `src/capture.rs`.

## Consequences

- No D3D11/DXGI code remains in the capture path or the README technology list.
- Overlay and snapshot cost measured after the change: overlay ready 25.0 ms, 60.25 MiB working set at 1920 × 1080 ([[BENCHMARK]]); without `RUSTSNIP_TEST_PRIMARY=1` the overlay spans the virtual desktop.

## Alternatives considered

- Keep DXGI Desktop Duplication: rejected for one-shot frames (device setup and memory outweighed its speed for continuous capture, which RustSnip does not need for snapshots).

## Links

- `src/capture.rs`, `src/overlay.rs`, `src/scrolling.rs`, [[Capture-and-Overlay]], [[BENCHMARK]], [[Optimization-2026-12-30]]
