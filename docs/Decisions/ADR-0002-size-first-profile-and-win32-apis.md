---
type: decision
status: accepted
area: release
decided: 2026-12-29
updated: 2026-12-30
tags:
  - decision
  - adr
---

# ADR-0002: Size-first release profile and Windows APIs instead of extra crates

## Context

The binary had grown to 6.61 MiB with 150 crates in the dependency tree, including a TLS stack for uploads and a date crate.

## Decision

- Release profile: `opt-level = "s"`, `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"`.
- Replace `ureq` (rustls/ring) with WinHTTP at the time; replace `chrono` with `GetLocalTime`.
- Keep only the `windows` crate features that are used.

> [!note] WinHTTP was used only for uploads. Uploads were removed in v0.1.0 ([[ADR-0012-settings-apply-at-once-and-simplify]]) and the `Win32_Networking_WinHttp` feature is no longer enabled; dates still use `GetLocalTime`.

## Why

- Executable 6.61 MiB → 3.64 MiB (−45%) in the 2026-12-29 round; dependency tree 150 → 82 crates. After the 2026-12-30 follow-up the exe is 3.53 MiB with 80 crates in the tree ([[BENCHMARK]]).
- No TLS or date crate in the binary.
- Startup, overlay and OCR timings measured the same as the `-O3` build.

## Consequences

- The app makes no network calls; the WinHTTP feature was dropped with uploads ([[ADR-0012-settings-apply-at-once-and-simplify]]).
- New dependencies need a clear justification; Windows APIs and existing crates come first.
- The release profile is part of the product and must not change without a measurement and an ADR. `opt-level = "z"` was tested and rejected ([[Optimization-2026-12-30]]).

## Alternatives considered

- `opt-level = "z"`: saved 157 KB but added about 6 MiB of working set; rejected.
- Keeping `ureq`: rejected, larger binary and a TLS stack inside the exe.

## Links

- `Cargo.toml`, [[BENCHMARK]], [[ADR-0012-settings-apply-at-once-and-simplify]]
