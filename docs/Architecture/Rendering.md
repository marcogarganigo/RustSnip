---
type: architecture
status: current
updated: 2026-12-30
tags:
  - architecture
  - rendering
---

# Rendering

All RustSnip windows are drawn by one immediate-mode stack: `gfx.rs` (canvas and Direct2D/DirectWrite), `widgets.rs` (controls), `icons.rs` (Lucide paths), `theme.rs` (colour tokens).

## Pipeline

```mermaid
flowchart LR
  UI[widgets.rs immediate-mode controls] --> C[gfx.rs Canvas]
  TH[theme.rs colour tokens] --> C
  IC[icons.rs Lucide geometry] --> C
  C --> RT[Direct2D software DC render target on a DIB]
  DW[DirectWrite text layout] --> RT
  RT -->|BitBlt| WIN[HWND client area]
```

- **Render target:** a Direct2D DC render target bound to a software (GDI-compatible) bitmap, blitted to the window with `BitBlt`. There is no D3D device and no GPU driver load ([[ADR-0003-software-direct2d-render-target]]).
- **Text:** DirectWrite; text-layout caches and factories are dropped when the last window closes.
- **Drawing primitives:** filled/stroked paths, rectangles and rounded rectangles, images/bitmaps, clipping, and `Canvas::icon_path` for icons.
- **Widgets:** immediate-mode controls (buttons, inputs, lists, tabs, search box, switches, dialogs) with a small radius scale (cards 6 px, inputs and controls 4 px, chips 3 px; switches 34 × 18 px track with a 12 px knob, 4 px radius). Input events are queued by each `WndProc` and consumed during paint; overlay layers (search results, tooltip) receive clicks before the page below. Settings structure: [[ADR-0011-settings-window-redesign]], [[ADR-0012-settings-apply-at-once-and-simplify]].
- **Icons:** Lucide v1.97.0 (ISC licence); SVG geometry converted once into absolute `M/L/C/Z` path commands on the 24×24 grid in `icons_lucide.rs`.
- **Theme:** RustSnip orange accent, warm near-black dark surfaces, clean light theme; Auto/Light/Dark selectable, Dark by default. `ThemeMode::Mocha` exists in `theme.rs` but is not exposed. See [[Settings-and-Themes]].

## Where the code lives

| File | Responsibility |
| --- | --- |
| `src/gfx.rs` | Canvas, Direct2D/DirectWrite wrappers, software DC target on a DIB, BitBlt present, idle release |
| `src/widgets.rs` | Shared immediate-mode widgets and layout helpers |
| `src/icons.rs`, `src/icons_lucide.rs` | Lucide icon geometry and drawing |
| `src/theme.rs` | Colour tokens and theme selection |
| `src/settings.rs`, `src/overlay.rs`, `src/textview.rs`, `src/image_tools.rs`, `src/video_tools.rs`, `src/pin.rs`, `src/toast.rs` | Windows and surfaces built on the stack |

## Idle release

When the last UI window closes, `on_ui_window_destroyed` drops the Direct2D/DirectWrite factories, text-layout caches and the capture frame, then trims the working set. The working set falls back to 1.27 MiB; private bytes settle at 5.39 MiB 5 s after the close, because Direct2D returns its software bitmap buffers on its own schedule (on the earlier build: about 13.7 MiB at 1.2 s and 4.96 MiB once settled). Measured numbers: [[BENCHMARK]], [[Optimization-2026-12-30]].

## Related

- [[Architecture]], [[Settings-and-Themes]], [[ADR-0003-software-direct2d-render-target]], [[ADR-0001-native-win32-single-exe]]
