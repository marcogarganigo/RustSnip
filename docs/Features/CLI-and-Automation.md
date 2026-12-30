---
type: feature
status: done
area: cli
created: 2026-12-30
updated: 2026-12-30
tags:
  - feature
  - cli
---

# CLI and Automation

Command-line flags for scripts, shortcuts and automation. A second launch forwards its arguments to the running instance.

## Flags

| Flag | Action |
| --- | --- |
| `--settings`, `--history` | Open the Settings or History window |
| `--capture`, `--region`, `--window`, `--monitor`, `--fullscreen`, `--freeform`, `--multi`, `--scroll`, `--last-region`, `--delayed` | Start a capture |
| `--record-mp4`, `--record-gif` | Open the top capture bar with the Record menu down |
| `--ocr`, `--qr-scan`, `--color`, `--ruler` | Open a tool |
| `--image-tools`, `--video-tools` | Open the Image or Video tools window |
| `--open-folder` | Open the captures folder |
| `--portable` | Use portable mode |

## Behaviour

- CLI commands run before the tray icon, keyboard hook and hotkeys are set up, so tool windows open fast ([[ADR-0006-cli-before-tray-and-hotkeys]]).
- The first launch runs the command directly; later launches hand the arguments to the single running instance.

## Related

- [[Platform-and-Shell]], [[ADR-0006-cli-before-tray-and-hotkeys]]
