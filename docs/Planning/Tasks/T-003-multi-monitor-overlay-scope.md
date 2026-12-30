---
type: task
status: open
priority: 3
area: capture
due:
created: 2026-12-30
updated: 2026-12-30
tags:
  - task
  - capture
---

# T-003: Decide the overlay scope on multi-monitor setups

## What

Decide whether the fullscreen overlay should keep covering the whole virtual desktop or offer a per-monitor scope or monitor picker, then record the decision as an ADR.

## Why

Without `RUSTSNIP_TEST_PRIMARY=1` the overlay spans every display. With a 2560 × 1440 second display on (5760 × 1440 virtual desktop) the benchmark probe measured 177 ms to ready, 254 MiB working set and 156 MiB private bytes, against 25.0 ms and 60.25 / 36.45 MiB on a single 1920 × 1080 display ([[BENCHMARK]]).

## Done when

- [ ] Options and costs are written down (keep full desktop, per-monitor scope, monitor picker)
- [ ] The chosen option is recorded as an ADR in `Decisions/`; if code changes follow, they are measured with the primary-display rule (`RUSTSNIP_TEST_PRIMARY=1`) and the numbers go into `BENCHMARK.md`
- [ ] [[Known-Limitations]] is updated

## Notes

- Related: [[Capture]], [[Capture-and-Overlay]], [[ADR-0004-gdi-snapshot-capture]].
