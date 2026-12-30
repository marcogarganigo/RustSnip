---
type: task
status: done
priority: 1
area: release
due:
created: 2026-12-30
updated: 2026-12-30
tags:
  - task
  - release
---

# T-001: Publish the v0.1.0 portable zip

## What

Prepare and publish the v0.1.0 portable release from `main`:

- Build the release exe (`cargo build --release --offline`), sign it ([[ADR-0013-code-signing-self-signed]]) and build `RustSnip-v0.1.0-portable-win64.zip` with `rustsnip.exe`, empty `portable.flag`, `LICENSE` and `README.txt`.
- Update the version references in `README.md` (sizes) and the numbers in `BENCHMARK.md`.
- Publish the release with the tag `v0.1.0`.

## Why

- First public release: native-frame rework, Record menu and picker, Win+Shift+S takeover, custom capture cursor, video thumbnails, idle-memory release, the 2026-12-30 performance round, apply-at-once Settings, squared controls, no Settings footer, transparent README banner, and no uploads, workflows or QR generator.
- The package is 1.86 MiB with a signed 3.53 MiB exe ([[BENCHMARK]]).

## Done when

- [x] The zip on the release page contains the signed exe, `portable.flag`, `LICENSE` and `README.txt`
- [x] `README.md` and `docs/BENCHMARK.md` sizes and links match the published build
- [x] A note exists in `Releases/` and `Roadmap` (`Next`) is updated
- [x] This task is `status: done`

## Notes

- Zip 1,948,911 bytes (1.86 MiB), SHA-256 `b71f0d39be68befabfdcac7f3313b62b30eec599f30c21da67e1b849a91359a1`; exe 3,702,176 bytes, SHA-256 `412d5e8fd8aa46184dd2bb213752876ce2b1fc3ce3d8d39819386ba107a38652`.
