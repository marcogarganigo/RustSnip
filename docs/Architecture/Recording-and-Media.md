---
type: architecture
status: current
updated: 2026-12-30
tags:
  - architecture
  - recording
  - media
---

# Recording and Media

## Recording

`src/recording.rs` covers MP4 and GIF recording, audio, the record targets, the on-screen outline and the floating recorder bar.

```mermaid
flowchart LR
  T[Record menu: window, full screen, region, default region] --> R[recording.rs]
  R --> CAP[Reusable region capturer - capture.rs]
  CAP --> ENC[Media Foundation SinkWriter - H.264/AAC, hardware transforms requested]
  AUD[WASAPI loopback + optional microphone, mixed] --> ENC
  ENC --> MP4[(MP4 file)]
  CAP --> GIF[Streaming GIF encoder]
  GIF --> GF[(GIF file)]
  R --> BAR[Floating recorder bar with pause and stop]
  R --> OUT[Thin record outline - kept out of the video]
```

- Window recordings follow the window while it moves; window and region recordings show a thin outline that is excluded from the video.
- Audio: system audio through WASAPI loopback, optional microphone capture and mixing.
- Targets: window (hover and click), full screen (hover and click a display), region (drag), default region (last selected area). All start from the Record dropdown in the top capture bar.
- Defaults: 30 fps, quality 78, syst audio on, mic off, GIF 12 fps, GIF max 30 s, countdown 0, hardware encoder preferred. See [[Recording]].

## OCR

`src/ocr.rs` uses the Windows `Windows.Media.Ocr` API (WinRT) offline, on a worker thread with COM/WinRT initialized once per thread ([[ADR-0007-tiled-upscaled-ocr-pipeline]]).

```mermaid
flowchart LR
  I[Capture image] --> L[Sample mean luma]
  L -->|dark| INV[Invert image, alpha as white]
  L -->|light| TILE
  INV --> TILE[Tile at most 1300 px per side, 160 px overlap]
  TILE --> UP[Upscale 2x Lanczos3, 3x on tiny captures]
  UP --> ENG[Windows.Media.Ocr]
  ENG --> ST[Word-level seam stitching, duplicates dropped]
  ST --> RO[Reading order and typographic spacing]
  RO --> TV[textview.rs result window]
```

Measured word-level F1: 92.9% light 1080p, 89.5% dark 1080p, 100% small capture, 88.9% 4K (5.14 s). Details in [[BENCHMARK]]; remaining 4K punctuation gap in [[T-002-4k-ocr-punctuation]].

## QR, image tools, video tools

- **QR** (`src/qr.rs`): scanning with `rqrr`; results open in `src/textview.rs`.
- **Image tools** (`src/image_tools.rs` + `src/imaging.rs`): open, preview, resize, rotate/flip, effects, output format and quality, copy or save as.
- **Video tools** (`src/video_tools.rs`): probe, preview, trim and convert MP4 with Media Foundation (H.264/AAC), export GIF from a time range; video thumbnails also appear in History.
- **Imaging helpers** (`src/imaging.rs`): encoding, resizing, effects, redaction filters, scrolling-capture stitching; Win32-free so the unit tests run without a screen.

## Related

- [[Recording]], [[Tools]], [[Image-and-Video-Tools]], [[History]], [[ADR-0007-tiled-upscaled-ocr-pipeline]]
