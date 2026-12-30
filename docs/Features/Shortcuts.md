---
type: feature
status: done
area: shell
created: 2026-12-30
updated: 2026-12-30
tags:
  - feature
  - shell
---

# Shortcuts

Global hotkeys for every mode, plus a switch that makes RustSnip the Windows screenshot tool.

## Default global hotkeys

| Action | Default hotkey |
| --- | --- |
| Region capture | `Print Screen` |
| Window capture | `Alt + Print Screen` |
| Fullscreen capture | `Ctrl + Print Screen` |
| Last region capture | `Shift + Print Screen` |
| Scrolling capture | `Ctrl + Shift + S` |
| Record video (MP4) | `Ctrl + Shift + R` |
| Record animated GIF | `Ctrl + Shift + G` |
| Color picker | `Ctrl + Shift + C` |
| OCR from region | `Ctrl + Shift + O` |
| Scan QR code from screen | `Ctrl + Shift + Q` |
| History | `Ctrl + Shift + H` |

In the overlay: `Enter` copies, `Ctrl+S` saves, `Esc` cancels. Every global hotkey is editable in Settings → Shortcuts and can be reset.

## Print Screen and Win+Shift+S

Settings → Shortcuts → **Use RustSnip for Print Screen**:

- Sets `HKCU\Control Panel\Keyboard\PrintScreenKeyForSnippingEnabled` to `0`.
- Adds RustSnip to `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
- Sets the Region hotkey to `Print Screen`.
- While RustSnip runs, a low-level keyboard hook (`WH_KEYBOARD_LL`) claims `Win+Shift+S` for Region capture; `Win+S` and other Windows shortcuts stay untouched.
- Turning the switch off restores the Windows value, removes the startup entry and lets `Win+Shift+S` reach Windows again. The saved setting is re-applied at every start.

## Where it lives

- `src/hotkeys.rs` — parsing, formatting, `RegisterHotKey` combinations and the low-level Print Screen hook.
- `src/settings.rs` — Shortcuts page.
- `src/app.rs` — registration and startup re-apply.
- `src/config.rs` — stored hotkeys.

## Related

- [[Platform-and-Shell]], [[ADR-0008-print-screen-and-win-shift-s-hook]], [[CLI-and-Automation]]
