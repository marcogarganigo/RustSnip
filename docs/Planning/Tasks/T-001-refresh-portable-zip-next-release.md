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

# T-001: Refresh the portable zip for the v0.1.0 release

## What

Prepare and publish the refreshed v0.1.0 release from current `main` (after `b9fab6e`):

- Rebuild the release exe (`cargo build --release --offline`), sign it ([[ADR-0013-code-signing-self-signed]]) and refresh `RustSnip-v0.1.0-portable-win64.zip` with `rustsnip.exe`, empty `portable.flag`, `LICENSE` and `README.txt`.
- Update the version references in `README.md` (sizes) and the numbers in `BENCHMARK.md`.
- Replace the earlier v0.1.0 release (from `2d7f87c`) so the refreshed package takes its place; keep the version `0.1.0`.

## Why

- The published v0.1.0 zip held a 3.64 MiB exe from `2d7f87c`; `main` carried unreleased work: native-frame rework, Record menu and picker, Win+Shift+S takeover, custom capture cursor, video thumbnails, idle-memory release, the 2026-12-30 performance round, apply-at-once Settings, squared controls, and the removal of uploads, workflows and the QR generator.
- The new package is 1.86 MiB with a signed 3.53 MiB exe (3,702,176 bytes, [[BENCHMARK]]).

## Done when

- [x] The zip on the release page contains the new signed exe, `portable.flag`, `LICENSE` and `README.txt`
- [x] `README.md` and `docs/BENCHMARK.md` sizes and links match the published build
- [x] A note exists in `Releases/` and `Roadmap` (`Next`) is updated
- [x] This task is `status: done`

## Notes

- The release keeps the tag `v0.1.0`, moved to the new commit; the old release and asset are deleted first.
- A second refresh on 2026-12-30 replaced the asset again after the Settings footer removal and the transparent banner: zip 1,948,911 bytes (1.86 MiB), SHA-256 `b71f0d39be68befabfdcac7f3313b62b30eec599f30c21da67e1b849a91359a1`, exe 3,702,176 bytes, SHA-256 `412d5e8fd8aa46184dd2bb213752876ce2b1fc3ce3d8d39819386ba107a38652`.
- Superseded by [[v0.1.1]]: the version moved to 0.1.1 on the same code, with new hashes (zip `RustSnip-v0.1.1-portable-win64.zip`, 1,948,870 bytes, SHA-256 `c8117bdea2a0956f80f075bc42fd97d578af6c8d391768508df0e5ccaa585b6a`; exe SHA-256 `4b3a37c1261153a9d2b78cd7d092c9b28806c5b57194d6154925c01f041f772e`).
