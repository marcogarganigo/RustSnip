---
type: feature
status: done
area: recording
created: 2026-12-30
updated: 2026-12-30
tags:
  - feature
  - recording
---

# Recording

Screen recording to MP4 (H.264/AAC through Media Foundation, hardware encoding preferred) and animated GIF, with a Record dropdown in the top capture bar.

## Record menu

- The Record button in the top capture bar drops down a menu: **window** (hover and click), **full screen** (hover and click a display), **region** (drag) or **default region** (last selected area).
- Starting a recording from the tray or a hotkey opens the bar with this menu already down; there is no separate popup.
- Window recordings follow the window while it moves; window and region recordings show a thin outline that stays out of the video.
- A floating recorder bar offers pause and stop controls.

## Defaults

| Setting | Default |
| --- | --- |
| MP4 frame rate | 30 fps |
| MP4 quality | 78 |
| System audio (WASAPI loopback) | on |
| Microphone | off |
| GIF frame rate | 12 fps |
| GIF maximum length | 30 s |
| Countdown | 0 s |
| Prefer hardware encoder | on |

## Where it lives

- `src/recording.rs` — MP4 SinkWriter, WASAPI loopback and microphone capture/mixing, streaming GIF, record targets, outline and recorder bar.
- `src/overlay.rs` — record picker state.
- `src/app.rs` — record commands and hotkeys.
- `src/config.rs` — recorder defaults.
- `src/platform.rs` — window discovery for window targets.

## Related

- [[Recording-and-Media]], [[Image-and-Video-Tools]], [[ADR-0006-cli-before-tray-and-hotkeys]]
