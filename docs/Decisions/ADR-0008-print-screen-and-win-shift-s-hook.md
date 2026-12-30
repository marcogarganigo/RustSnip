---
type: decision
status: accepted
area: shell
decided: 2026-12-30
updated: 2026-12-30
tags:
  - decision
  - adr
---

# ADR-0008: Print Screen and Win+Shift+S takeover through a low-level keyboard hook

## Context

Users want RustSnip to replace the Windows screenshot tool. `Win+Shift+S` is reserved by Windows and `Print Screen` is often captured by the shell, so ordinary hotkey registration cannot claim them reliably.

## Decision

- Register ordinary combinations with `RegisterHotKey`.
- Use a `WH_KEYBOARD_LL` hook in `src/hotkeys.rs` for Print Screen combinations and for `Win+Shift+S` while RustSnip runs.
- Settings → Shortcuts → **Use RustSnip for Print Screen** sets `HKCU\Control Panel\Keyboard\PrintScreenKeyForSnippingEnabled` to `0`, adds the `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` entry, sets the Region hotkey to `Print Screen`, and is re-applied at every start. Turning it off restores the Windows value, removes the startup entry and lets `Win+Shift+S` reach Windows again.

## Why

- No administrator rights or UAC prompt: only per-user registry keys and a running-process hook.
- `Win+S` and every other `Win` shortcut stay untouched.
- Fully reversible from the same switch.

## Consequences

- The keyboard hook must stay small and fast; it runs for the life of the process.
- The saved setting is re-applied at each start so registry and app state stay in sync.

## Alternatives considered

- Only `RegisterHotKey`: rejected, Windows reserves the combinations.
- A system-level keyboard filter or service: rejected, requires elevation/installation.

## Links

- `src/hotkeys.rs`, `src/settings.rs`, `src/app.rs`, [[Shortcuts]], `README.md`
