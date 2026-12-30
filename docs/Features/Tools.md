---
type: feature
status: done
area: tools
created: 2026-12-30
updated: 2026-12-30
tags:
  - feature
  - tools
---

# Tools

Built-in utilities: pin to screen, OCR, QR codes, color picker and screen ruler.

## What each tool does

- **Pin to screen** (`src/pin.rs`): borderless topmost image window; drag to move, wheel to zoom, `Ctrl+C` copies, `Ctrl+S` saves, `Esc` or double-click closes, right-click opens a native menu (Copy, Save as, OCR, Close).
- **OCR** (`src/ocr.rs`, `src/textview.rs`): offline text recognition through the Windows `Windows.Media.Ocr` engine; large captures are tiled, upscaled, dark themes inverted first and lines stitched ([[ADR-0007-tiled-upscaled-ocr-pipeline]]). Results open in the shared text viewer.
- **QR codes** (`src/qr.rs`): scan a QR code from the screen (rqrr); scanned content opens in the text viewer.
- **Color picker** (`src/overlay.rs`): pick a pixel colour from the screen; `Ctrl + Shift + C` by default.
- **Screen ruler** (`src/overlay.rs`): measure pixels on screen.

## Accuracy

Measured word-level F1 after the OCR rework: 92.9% light 1080p, 89.5% dark 1080p, 100% small capture, 88.9% 4K. Details in [[BENCHMARK]].

## Related

- [[Recording-and-Media]], [[Image-and-Video-Tools]], [[ADR-0007-tiled-upscaled-ocr-pipeline]]
