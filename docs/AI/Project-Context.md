---
type: context
status: current
updated: 2026-12-30
tags:
  - ai
  - context
---

# Project Context

Compact brief for a new AI session. Details live in the linked notes; read only what the task needs.

## Identity

- **RustSnip** — a fast, native screen capture suite for Windows 10/11, written in Rust. Capture, annotate, record MP4/GIF, OCR, QR, color picker, ruler, image and video tools, SQLite history. One ~3.5 MiB exe, no web runtime, MIT licence.
- Repository: `marcogarganigo/RustSnip` (public). Crate version in `Cargo.toml`: `0.1.1`. Latest published release: [[v0.1.1]].

## Stack and shape

- Rust 2021, MSVC toolchain, `windows` crate (Win32 + WinRT), `image`, `rusqlite` (bundled), `serde`/`serde_json`, `rqrr`; `winres` at build time. Dates via the Win32 clock; no network calls. 80 crates in the dependency tree.
- One binary in `src/` (29 files). UI: own immediate-mode canvas on Direct2D/DirectWrite (`gfx.rs`, `widgets.rs`, `icons.rs`, `theme.rs`), software DC render target on a DIB, no GPU device.
- Release profile: size first (`opt-level = "s"`, fat LTO, one codegen unit, stripped, `panic = "abort"`).
- 70 unit tests that need no screen.

## Hard constraints

- No webview/browser engine/heavy framework; no telemetry; no network calls the user did not ask for; no new crate without a clear need.
- Only per-user registry keys and a running-process keyboard hook (Print Screen / Win+Shift+S takeover), no admin rights, no services.
- Plain output: no hand-written HTML; Windows API calls stay inside the existing modules.
- Process safety: never touch `explorer.exe`; never kill by name; primary monitor only when a second display is on (`RUSTSNIP_TEST_PRIMARY=1`).
- No commit or push without the user's go-ahead.

## Commands

```powershell
cargo build --release --offline   # target\release\rustsnip.exe (~1 min)
cargo test --release --offline    # 70 unit tests (~1 s after build)
cargo fmt --check
cargo clippy
```

## Current state (2026-12-30)

- v0.1.1 is the current portable release ([[v0.1.1]]): same code as the final v0.1.0 refresh, with version 0.1.1 in `Cargo.toml` and the exe. Settings apply and save at once, uploads/workflows/QR generator removed, squared controls, Settings footer bar removed, `assets/banner.png` rebuilt as a transparent 1280 × 400 RGBA image with the group centred, signed exe.
- Current benchmark ([[BENCHMARK]]): exe 3.53 MiB (signed); zip 1.86 MiB; Settings window 20.0 ms; fullscreen overlay 25.0 ms; idle 0.29 MiB WS / 1.93 MiB private; Settings window 30.41 / 24.76 MiB; overlay 60.25 / 36.45 MiB; after close 1.21 / 5.87 MiB; CPU 0.00%; OCR word F1 88.9–100%; 4K OCR 5.14 s.
- Open tasks: [[T-002-4k-ocr-punctuation]], [[T-003-multi-monitor-overlay-scope]]. Open bugs: none.

## Map

- Live status: [[Dashboard]] · direction: [[Roadmap]] · limits: [[Known-Limitations]]
- Architecture: [[Architecture]] (then [[Rendering]], [[Capture-and-Overlay]], [[Recording-and-Media]], [[Data-and-Integrations]], [[Platform-and-Shell]])
- Decisions: ADR-0001 native stack, ADR-0002 size-first profile, ADR-0003 software Direct2D target, ADR-0004 GDI capture, ADR-0005 lazy database, ADR-0006 CLI first, ADR-0007 OCR pipeline, ADR-0008 Print Screen hook, ADR-0009 portable zip, ADR-0010 this vault, ADR-0011 Settings redesign, ADR-0012 apply-at-once and simplification, ADR-0013 code signing ([[Decisions.base]])
- Vault mechanics: [[Vault-Guide]], [[Agent-Workflow]], [[Obsidian-Vault]], [[AI-Context-Integration]]
