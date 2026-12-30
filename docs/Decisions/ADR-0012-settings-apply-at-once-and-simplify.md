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

# ADR-0012: Settings apply at once, squared controls, uploads and workflows removed

## Context

[[ADR-0011-settings-window-redesign]] gave Settings a search box, pill tabs, pill switches, dropdown selects, an Advanced page (uploads and workflows) and a draft/Save model with an "Unsaved" marker. The requested follow-up: remove the save step so settings apply at once, remove uploads and workflows, and bring back the slightly more squared switch and controls while keeping the whole layout centred.

## Decision

- **Apply at once:** controls change `draft` and set `dirty`; `apply_now()` writes `config.json`, updates the shared config and reapplies theme and hotkeys when they changed at the end of the same frame. Switches, tabs, segments, sliders and theme cards apply immediately; text and number fields commit on Enter, Tab or a click elsewhere; closing the window commits and applies a focused field first. The Save button, the "Unsaved" marker and the `orig` snapshot are gone.
- **Footer removed (follow-up):** the bottom bar (status text, Close button and its hairline) is gone. The page area runs to the bottom edge of the window and the window closes from the title-bar X or Esc. Errors, warnings, refused shortcuts and History actions (copy, save a copy, OCR, delete) show as toast notifications; the `status` and `error` fields that only fed the footer are removed.
- **Squared controls:** switches are 34 × 18 px with a 12 px knob and 4 px radius (shared `draw_switch`, used by Settings and `switch_control`); tab bar, search box, text inputs and segments use the 4 px radius (`R_MD`); cards stay at 6 px (`R_LG`), chips at 3 px (`R_SM`). The layout stays centred: search box and tab bar centred at the top, page column 820 px centred.
- **Uploads and workflows removed:** `src/upload.rs`, upload and workflow fields in `Config`, `Tasks` and `Paths`, workflow hotkeys and commands, `--workflow`, auto-run and the Advanced page (`draw_advanced`, `draw_uploads`, `draw_workflows`), the `OpenMenu` / `MenuAction` dropdown state and the `select` widget are deleted. `Config` keeps `#[serde(default)]`, so old `config.json` files with `uploads`, `default_upload` or `workflows` keys still load.
- **QR generator removed** (earlier in the same release cycle): the separate QR generator window and the `qrcode` crate are gone; QR scanning stays.
- The tab bar drops from seven to six tabs: History, Capture, Video, Appearance, Shortcuts, About.
- Remove the now unused `Win32_Networking_WinHttp` feature from `Cargo.toml`.

## Why

- One fewer step to change a setting; errors surface as toasts instead of a footer status line, and invalid or clamped numbers still settle in `sanitize()`.
- Removing the upload stack, the workflow editor and the QR generator window removes code, configuration surface and a dependency, and shrinks the exe from 3.66 MiB to 3.53 MiB ([[BENCHMARK]]).
- Squared switches and 4 px controls match the earlier RustSnip look the user preferred and keep one radius ladder.

## Consequences

- `WM_APP_SET_TAB` indices follow the six-entry `TABS` array.
- Every settings change writes `config.json` immediately; controls that need a text commit must go through `commit_focus()`.
- Text and number fields keep focus while typing; a click outside commits them before the clicked control reacts.
- No upload or network code remains; the app makes no network calls.
- Old configs load with the removed keys ignored; new configs no longer write them.

## Alternatives considered

- **Keep Save as an option:** rejected; the requested behaviour is apply at once.
- **Debounce writes while typing:** rejected for text fields (commit on Enter or focus loss avoids writing on every keystroke); switches and sliders write once per click or drag end.
- **Keep uploads behind a hidden flag:** rejected; the maintainer asked to remove them and unused code still costs size.

## Links

- [[Settings-and-Themes]], [[Data-and-Integrations]], [[Rendering]], [[ADR-0011-settings-window-redesign]], [[BENCHMARK]]
