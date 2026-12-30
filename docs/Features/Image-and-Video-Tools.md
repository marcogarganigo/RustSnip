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

# Image and Video Tools

Two standalone tool windows for working on files that already exist.

## Image tools

`src/image_tools.rs` with `src/imaging.rs`: open an image, preview it, resize, rotate or flip, apply effects, choose the output format and quality, then copy to the clipboard or save as a new file. Formats supported by the `image` crate features: PNG, JPEG, GIF, WebP, BMP, TIFF, ICO.

## Video tools

`src/video_tools.rs`: probe, preview, trim and convert MP4 files with Media Foundation (H.264/AAC) and export GIFs from a selected time range. History shows video thumbnails.

## Opening them

- Settings → tools entries, the tray, or the CLI flags `--image-tools` and `--video-tools` ([[CLI-and-Automation]]).

## Where it lives

- `src/image_tools.rs`, `src/video_tools.rs` — windows and workflows.
- `src/imaging.rs` — pure image operations, unit-tested.
- `src/widgets.rs`, `src/gfx.rs` — shared controls and drawing.

## Related

- [[Recording]], [[Tools]], [[Recording-and-Media]]
