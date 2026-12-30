---
type: task
status: done
priority: 2
area: ui
due:
created: 2026-12-30
updated: 2026-12-30
tags:
  - task
  - ui
---

# T-004: Redesign the Settings window structure

## What

Replace the sidebar Settings window with the search-first structure: top search box with a results panel, centred tabs with an Appearance page, captioned two-column pages, switches, theme preview cards and a cleaner History page. A later round removed the dropdowns and the Advanced editor and made every control apply at once ([[ADR-0012-settings-apply-at-once-and-simplify]]).

## Why

One structure that mirrors the requested reference layout, with the RustSnip palette and no new dependencies.

## Done when

- [x] Search box with `/` shortcut, cached results, keyboard navigation and scroll-to-row anchors
- [x] Six tabs (History, Capture, Video, Appearance, Shortcuts, About) including Appearance with three theme preview cards
- [x] Squared 34 × 18 switches and 4 px controls; dropdowns and the Advanced editor removed with uploads and workflows
- [x] History keeps its layout under a page title; every change applies and saves at once. A follow-up removes the footer bar (status text, Close, hairline) completely: the page reaches the bottom edge, closing uses the title-bar X or Esc, and warnings, errors and History actions show as toasts
- [x] `cargo build --release --offline`, `cargo test --release --offline` (70 passed) and snapshot check of every page

## Notes

- Decision: [[ADR-0011-settings-window-redesign]], partly superseded by [[ADR-0012-settings-apply-at-once-and-simplify]]. Behaviour: [[Settings-and-Themes]].
