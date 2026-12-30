---
type: feature
status: done
area: ui
created: 2026-12-30
updated: 2026-12-30
tags:
  - feature
  - ui
---

# Settings and Themes

The main RustSnip window (Settings and History), the visual style and the tray shell.

## Look and feel

- RustSnip orange accent (`#EE8A52`), warm near-black dark surfaces and clean light theme.
- Mostly squared look on one radius ladder: cards 6 px, inputs and controls 4 px, chips 3 px; switches are 34 × 18 px with a 12 px knob and 4 px radius; the window keeps the default Windows frame and rounding.
- Theme cards on the Appearance page: System (follows Windows), Light, Dark; applied and saved at once. Default: Dark.
- Every window, Settings/History included, uses the default Windows frame and caption, with the dark title bar hint when the theme is dark.
- Lucide icons (v1.97.0, ISC licence) through `src/icons.rs`; flat layout and one style for settings, history, overlay toolbar, recorder bar and toasts.
- A hidden `ThemeMode::Mocha` exists in `src/theme.rs` and is not exposed in the selector.

## Settings window

- **Frame:** the default Windows caption (icon, title, minimise, maximise, close). There is no sidebar; the client area starts with the search box.
- **Search box:** centred at the top of the client area, with a `/` key chip. Typing filters the static `SEARCH` index; results show in a panel under the box with group and page labels. Up/Down select, Enter jumps (switches tab, scrolls to the row and flashes it) or runs a History action, Esc clears. `/` anywhere outside a field opens the search.
- **Tab bar:** centred strip with icon and text: History, Capture, Video, Appearance, Shortcuts, About selected with a 4 px radius.
- **Pages:** centred column (820 px) with group captions in a 132 px left column, labels and descriptions in the main column, and hairline separators between groups. Rows are 42 px, or 50 px with a description line.
- **Controls:** squared switches (34 × 18 px track, 12 px knob, 4 px radius; whole row clickable), segmented controls, sliders, 4 px text inputs and chevron rows for folders. Dropdown selects were removed with the workflow editor.
- **Appearance page:** three theme preview cards (System, Light, Dark) with a small drawn window preview; the active card has an accent border.
- **Keyboard:** Enter commits the focused field; Esc clears a search or field focus, then closes the window; Ctrl+V pastes into the focused field. A click elsewhere also commits the focused field.
- **No footer:** there is no bottom bar (no status text and no Close button); the page area runs to the bottom edge of the window and the window closes from the title-bar X or Esc. Every change applies and saves at once: switches, tabs, segments, sliders and theme cards apply in the same frame, text and number fields on Enter or when they lose focus. There is no Save button and no unsaved marker. Warnings, refused shortcuts and save errors show as toasts; History keeps its folder-style toolbar, and its actions (copy, save a copy, delete, OCR errors) confirm with toasts too.

## Pages

- **History:** page title and capture count, then search, filter segments, view toggle, refresh and Open folder, the selected-capture action bar and the thumbnail grid.
- **Capture:** format, quality, folder, file name; after-capture switches; capture delay, dimming, pixel loupe, shortcut hints.
- **Video:** MP4 frame rate, quality, countdown, audio, microphone and hardware encoder; GIF frame rate and max duration.
- **Appearance:** theme cards.
- **Shortcuts:** Print Screen takeover switch, hotkey list with capture, reset.
- **About:** logo and version, support buttons, history limit and folder rows that open the config, captures and log locations.

## Tray and notifications

- Tray icon with grouped submenus: Capture, Record, Tools. Single instance: a second launch forwards its arguments to the running process.
- Own-drawn toast notifications (bottom-right, no activation, excluded from captures and recordings); `show_notifications` default on.

## Where it lives

- `src/settings.rs` — main window, search index, pages and layout heights; applies the draft and saves at the end of any frame that changed it.
- `src/theme.rs` — colour tokens.
- `src/widgets.rs` — immediate-mode widgets (`tab`, `search_box`, `switch`, buttons, inputs); `src/gfx.rs` — drawing.
- `src/toast.rs` — toasts; `src/app.rs` — tray, single instance, dispatch.

## Related

- [[Rendering]], [[Platform-and-Shell]], [[ADR-0011-settings-window-redesign]], [[ADR-0012-settings-apply-at-once-and-simplify]]
