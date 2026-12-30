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
- The new package is 1.92 MiB with a signed 3.53 MiB exe ([[BENCHMARK]]).

## Done when

- [x] The zip on the release page contains the new signed exe, `portable.flag`, `LICENSE` and `README.txt`
- [x] `README.md` and `docs/BENCHMARK.md` sizes and links match the published build
- [x] A note exists in `Releases/` and `Roadmap` (`Next`) is updated
- [x] This task is `status: done`

## Notes

- The release keeps the tag `v0.1.0`, moved to the new commit; the old release and asset are deleted first.
