---
type: feature
status: done
area: annotations
created: 2026-12-30
updated: 2026-12-30
tags:
  - feature
  - annotations
---

# Annotations

Inline annotation editor shown in the overlay after selecting a region: rectangle, ellipse, arrow, pen and highlighter; text labels and numbered step markers; blur, pixelate and solid redact; undo and redo.

## Behaviour

- Colour and stroke width are adjustable; defaults are `annot_color` `#FF5252` and `annot_width` 1.
- Copy-first flow: `Enter` copies the snip, `Ctrl+S` saves it, `Esc` cancels.
- Coordinates are physical pixels relative to the capture rectangle, shared by the overlay preview and the offscreen compositor.
- Redaction and pixelate filters live in `src/imaging.rs` so they can be unit-tested without a screen.

## Where it lives

- `src/annotations.rs` — annotation model.
- `src/overlay.rs` — inline editor and contextual action bar.
- `src/imaging.rs` — blur, pixelate, redaction filters and compositing.
- `src/widgets.rs` — tool buttons and controls.

## Related

- [[Capture]], [[Capture-and-Overlay]]
