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

# ADR-0006: Handle CLI commands before tray, hook and hotkeys

## Context

Tool windows started from the CLI (`rustsnip.exe --qr`, `--settings`, …) waited for the tray icon, the keyboard hook and hotkey registration before showing a window. The benchmark probe starts a fresh process for tool windows, so that cost was visible in the first-window time.

## Decision

Parse and run the CLI command before the tray icon, keyboard hook and hotkeys are set up. A second launch still forwards its arguments to the running instance.

## Why

- A tool window (Settings) is visible in 20.0 ms from a fresh process (21.0 ms for the QR generator window on the `b9fab6e` build; the QR generator was removed in v0.1.0, [[BENCHMARK]]).
- Scripts and shortcuts get a fast path with no tray setup when the process is not already running.

## Consequences

- The startup order in `app.rs` matters: CLI handling must stay before tray and hotkey registration.
- Commands that need the tray (for example capture in an already running instance) are still forwarded to the running process.

## Alternatives considered

- Start tray and hotkeys first, then dispatch: rejected, that is what caused the delay.

## Links

- `src/main.rs`, `src/app.rs`, [[Platform-and-Shell]], [[CLI-and-Automation]], [[BENCHMARK]]
