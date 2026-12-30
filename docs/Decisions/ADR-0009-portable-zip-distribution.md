---
type: decision
status: accepted
area: release
decided: 2026-12-30
updated: 2026-12-30
tags:
  - decision
  - adr
---

# ADR-0009: Portable zip as the primary distribution

## Context

RustSnip is a small native tool; an installer, admin rights or a runtime would work against its size and simplicity goals.

## Decision

Ship a single portable zip (`RustSnip-v0.1.0-portable-win64.zip`, 1.86 MiB, 1,948,911 bytes) with `rustsnip.exe` (3.53 MiB, 3,702,176 bytes, signed, in the current v0.1.0 package), an empty `portable.flag`, `LICENSE` and `README.txt`. With `portable.flag` (or `--portable`) config, history and captures live in `RustSnipData` next to the exe; without it RustSnip uses `%LOCALAPPDATA%\RustSnip` and `%USERPROFILE%\Pictures\RustSnip`.

## Why

- No installer, no admin rights, no runtime; unzip and run.
- Portable data keeps Config, History and captures together, easy to move or remove.
- A tiny download (1.86 MiB) next to much larger competitors ([[BENCHMARK]]).

## Consequences

- Updates are manual: replace the exe (keep `RustSnipData` in portable mode). There is no auto-updater.
- Every release must refresh the zip with the same four files: `rustsnip.exe`, `portable.flag`, `LICENSE`, `README.txt`.
- Installed-mode paths remain for users who run the exe without `portable.flag`.

## Alternatives considered

- MSI/MSIX installer: rejected for now (admin or signing overhead, no fit with the portable-first goal).
- Store distribution: not planned.

## Links

- [[v0.1.0]], [[Releases.base]], [[Overview]], [[ADR-0013-code-signing-self-signed]], `README.md`
