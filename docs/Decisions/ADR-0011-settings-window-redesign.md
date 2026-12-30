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

# ADR-0011: Settings window with search, pill tabs and captioned sections

> [!note] Partly superseded by [[ADR-0012-settings-apply-at-once-and-simplify]]: the draft/Save model, the Advanced page (uploads and workflows), the dropdown selects and the pill switch/tab shapes are no longer current. The search box, the centred layout and the captioned two-column pages remain.

## Context

The Settings window used a left sidebar and six tabs with the same page layout. The requested structure uses a top search box, a centred pill tab bar, pages with group captions on the left and controls on the right, pill switches, dropdown selects and theme preview cards. Everything stays on the existing immediate-mode Direct2D stack with no new crates.

## Decision

- Keep the default Windows frame and caption, remove the sidebar, and use a centred search box and a centred pill tab bar. Tab bar: History, Capture, Video, Appearance, Shortcuts, Advanced, About.
- Add a static `SEARCH` index (`tab`, sub-tab, group, label, keywords, action) in `src/settings.rs`. Results are recomputed only when the query changes and cached in `search_results`. A result jumps to its row by anchor key, or runs a History action.
- Pages use a shared two-column `Group` layout (132 px caption column, label column, right-aligned controls) with hairline separators and shared row metrics (`ROW_H`, `ROW_H_DESC`, `GROUP_GAP`, `HAIR_GAP`). Page heights are estimated analytically in `tab_height`, with no measurement pass.
- Add `OpenMenu` / `MenuAction` state for workflow dropdowns. One dropdown can be open; the popup is drawn in the overlay pass and its click rectangle is routed before the page, so the control below never reacts by accident. Mouse wheel or a click outside closes it; arrow keys, Enter and Esc work.
- Keep the draft/save model: controls change `draft`, Save applies, the theme card applies and saves at once, and History keeps its folder-style layout under a page title.
- Add the shared widgets `search_box`, `switch`, `switch_control`, `select` and the pill `tab` in `src/widgets.rs`; text inputs move to the 6 px radius.

## Why

- One static index and a cached result list keep the search cheap: no allocations on frames where the query did not change, and no per-frame keyword scan.
- One overlay pass routes clicks for the search panel and dropdown menus, which avoids layering a second window or a native popup.
- Analytic page heights avoid a measure pass and keep scrolling and anchor jumps predictable.

## Consequences

- `WM_APP_SET_TAB` indices follow the seven-entry `TABS` array.
- The window keeps `WS_OVERLAPPEDWINDOW` and the native caption; dark mode only sets the DWM dark title bar hint, so Windows draws the frame, shadow, snap and caption buttons.
- New settings rows must add an anchor key to the draw code and a `SEARCH` entry with the same key.
- The old `draw_switch`, `toggle` and `toggle_row` widgets stay in `widgets.rs` for compatibility; Settings uses the new pill switch.

## Alternatives considered

- **Native Win32 combo box:** inconsistent theme, separate window, more edge cases than the drawn popup.
- **Dynamic fuzzy search library:** a new crate for about 50 static rows; a lowercase keyword match is enough.
- **Second pass to measure page height:** an extra draw pass on every frame; fixed row metrics give an exact height.

## Links

- [[Settings-and-Themes]], [[Rendering]]
