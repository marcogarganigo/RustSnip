---
type: decision
status: accepted
area: tools
decided: 2026-12-29
updated: 2026-12-30
tags:
  - decision
  - adr
---

# ADR-0007: Tiled, upscaled OCR pipeline with seam stitching

## Context

OCR accuracy was low: word-level F1 54.3% on a dark 1080p page, 85.0% on a light 1080p page, 85.7% on a small 400 × 110 capture and 83.3% on a 3840 × 2160 page. Large captures were shrunk to the engine limit and dark UIs were read poorly.

## Decision

In `src/ocr.rs`, before and after calling the offline `Windows.Media.Ocr` engine:

- Upscale 2× with Lanczos3 (3× on tiny captures).
- Tile large captures at most 1300 px per side with 160 px overlap, each tile upscaled inside the engine limit.
- Merge lines that touch a tile edge at word level; complete words beat clipped ones and duplicates are dropped.
- Invert dark images (sampled mean luma, alpha treated as white) before recognition.
- Rebuild reading order from visual positions and join lines with typographic spacing.

## Why

Measured word-level F1 after the change: 92.9% light 1080p, 89.5% dark 1080p, 100% small, 88.9% 4K (+8 to +35 points). Character similarity on 1080p rose from 37.2% to 60.1% (dark) and 92.6% to 99.2% (light).

## Consequences

- The 4K fixture takes 5.14 s through the full pipeline; 1080p fixtures about 1.1–1.2 s.
- The 4K fixture still loses points on the deliberately hard punctuation-symbol row ([[T-002-4k-ocr-punctuation]]).
- OCR stays fully offline and needs no extra crate.

## Alternatives considered

- Send the full image to the engine and shrink 4K captures: rejected, that was the old low-accuracy path.
- Bundle a third-party OCR engine: rejected, size and licence cost; the Windows engine is built in.

## Links

- `src/ocr.rs`, [[Tools]], [[Recording-and-Media]], [[BENCHMARK]]
