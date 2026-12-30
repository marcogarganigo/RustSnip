---
type: architecture
status: current
updated: 2026-12-30
tags:
  - architecture
  - platform
  - build
---

# Platform and Shell

## Win32 helpers (`src/platform.rs`)

DPI awareness and scaling, monitor enumeration, top-level window discovery (for window capture and recording), native file dialogs, shell integration (reveal in Explorer, open folder), cursors, and generated application icons.

## Hotkeys and the low-level hook (`src/hotkeys.rs`)

- Ordinary combinations use `RegisterHotKey`.
- Print Screen combinations and the `Win+Shift+S` takeover use a `WH_KEYBOARD_LL` hook, because Windows 10/11 often reserves those keys ([[ADR-0008-print-screen-and-win-shift-s-hook]]).
- Hotkey parsing, formatting and reset live here; defaults are listed in [[Shortcuts]].
- "Use RustSnip for Print Screen" (Settings → Shortcuts) sets `HKCU\Control Panel\Keyboard\PrintScreenKeyForSnippingEnabled` to `0`, adds the `HKCU\...\CurrentVersion\Run` entry, sets the Region hotkey to `Print Screen` and is re-applied at every start. Turning it off restores Windows.

## Application shell (`src/app.rs`)

- Lifetime, single instance (a second launch forwards its arguments to the running process), tray icon with grouped submenus (Capture, Record, Tools).
- Command ids `CMD_REGION = 101` … `122`, delayed-capture timer `TIMER_CAPTURE_DELAY`.
- Dispatches `WM_APP_*` completion messages from worker threads.
- `on_ui_window_destroyed`: when the last window closes, releases idle graphics resources and trims the working set ([[Rendering]]).

## Startup order

```mermaid
flowchart TD
  A[main.rs] --> B[Single-instance check and argument forwarding]
  B --> C[CLI command handled first - ADR-0006]
  C --> D[Load config.json - config.rs]
  D --> E[Register tray icon, hotkeys, keyboard hook]
  E --> F[Re-apply Print Screen setting]
  F --> G[Message loop - windows created on demand]
  G --> H[First use: open history.db - ADR-0005]
  G --> I[First paint: Direct2D factories and surface - ADR-0003]
  G --> J[Last window destroyed: release idle gfx, trim working set]
```

## Build and distribution

- `Cargo.toml`: release profile `opt-level = "s"`, `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"` ([[ADR-0002-size-first-profile-and-win32-apis]]); dev profile `opt-level = 1`. `build.rs` embeds Windows resources with `winres`.
- Dependencies: `windows` (selected Win32/WinRT features), `image`, `serde`, `serde_json`, `rusqlite` (bundled), `rqrr`; build dependency `winres`. 80 crates in the dependency tree (81 packages in `Cargo.lock` including `rustsnip`).
- Requirements: Windows 10 (1809+) or 11, Rust 1.80+ with the MSVC toolchain and Visual Studio Build Tools ("Desktop development with C++").
- Commands: `cargo build --release`, `cargo test` (70 tests), `cargo clippy`, `cargo fmt --check`; offline variants `--offline` work on this machine.
- Distribution: portable zip with `rustsnip.exe`, empty `portable.flag`, `LICENSE`, `README.txt` ([[ADR-0009-portable-zip-distribution]], [[v0.1.1]]). The released exe is Authenticode-signed with a local self-signed certificate, trusted on this PC ([[ADR-0013-code-signing-self-signed]]). Microsoft Defender SmartScreen can still show "Windows protected your PC" for the downloaded zip or exe because a self-signed certificate has no reputation; removing that prompt on every PC needs a CA-issued OV/EV code-signing certificate.

## Related

- [[Shortcuts]], [[CLI-and-Automation]], [[Settings-and-Themes]], [[Architecture]]
