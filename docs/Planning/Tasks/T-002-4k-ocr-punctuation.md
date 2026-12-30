---
type: task
status: open
priority: 3
area: tools
due:
created: 2026-12-30
updated: 2026-12-30
tags:
  - task
  - tools
  - ocr
---

# T-002: Reduce OCR errors on punctuation and symbols in 4K pages

## What

Improve how `src/ocr.rs` handles punctuation- and symbol-heavy text (carets, underscores, braces, quotes and similar), mostly on 3840 × 2160 captures.

## Why

The 4K fixture scores 88.9% word-level F1 (up from 83.3%) and still loses points on the dashed punctuation-symbol row, which the fixture makes deliberately hard ([[BENCHMARK]]).

## Done when

- [ ] A change is measured with the same fixtures and method as `BENCHMARK.md` (word-level F1, new time) and the real numbers are recorded
- [ ] 1080p fixtures, the dark-theme inversion and the small-capture case do not regress
- [ ] OCR stays offline with the Windows OCR engine and adds no crate

## Notes

- Pipeline background: [[ADR-0007-tiled-upscaled-ocr-pipeline]], [[Recording-and-Media]].
