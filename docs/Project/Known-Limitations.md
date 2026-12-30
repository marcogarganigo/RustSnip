---
type: reference
status: current
updated: 2026-12-30
tags:
  - limitations
---

# Known Limitations

Current weak spots and trade-offs, taken from measurements and documentation. None of these is an open bug report: they are accepted limits or open questions (see [[Roadmap]]).

## Current limitations

- **4K OCR punctuation:** the 4K fixture still loses points on the deliberately hard punctuation-symbol row (carets, underscores, braces, quotes and similar). Tracked in [[T-002-4k-ocr-punctuation]].
- **OCR speed:** the 4K fixture (3840 × 2160) takes 5.14 s through the full pipeline (tiling, upscale, Windows OCR, stitching); 1080p fixtures take about 1.1–1.2 s. See [[BENCHMARK]].
- **Multi-monitor overlay:** without `RUSTSNIP_TEST_PRIMARY=1` the overlay spans the whole virtual desktop. With the 2560 × 1440 second display on (5760 × 1440) it needs 177 ms to be ready and 254 MiB working set / 156 MiB private bytes, against 25.0 ms and 60.25 / 36.45 MiB on a single 1920 × 1080 display. Open question: [[T-003-multi-monitor-overlay-scope]].
- **Overlay memory vs the Snipping Tool:** 60.25 MiB working set / 36.45 MiB private for the live 1080p overlay, against 19.10 / 3.95 MiB for the Snipping Tool, which has no recorder, OCR, annotation layer or history database in the same process.
- **Memory after closing the last window:** RustSnip stays in the tray (1.21 MiB working set). Private bytes settle at 5.87 MiB 5 s after the close, because Direct2D returns its software bitmap buffers on its own schedule (on the earlier build: about 13.7 MiB at 1.2 s and 4.96 MiB once settled).
- **Platform and benchmark coverage:** Windows 10/11 x64 only; performance figures were measured on one Windows 10 machine (build 19045, 16 logical CPUs, 1920 × 1080 primary display at 100% scale).
- **Code signing:** the released exe is signed with a local self-signed certificate (`CN=Marco Garganigo`). This PC trusts it, so Windows reports a valid signature; other PCs show an unknown publisher until the certificate is trusted or the exe is signed with a CA-issued code-signing certificate. Microsoft Defender SmartScreen still shows "Windows protected your PC" for the downloaded zip or exe, on this PC too, because a self-signed certificate has no reputation: choose "Run anyway" once or unblock the file; only a CA-issued OV/EV certificate removes that prompt on every PC ([[ADR-0013-code-signing-self-signed]]).
- **No installer or auto-update:** distribution is a portable zip; updating means replacing the files (keep `RustSnipData` in portable mode).

## Related

- [[BENCHMARK]] — full numbers and method
- [[Optimization-2026-12-30]] — what changed in the last performance round
- [[Roadmap]] — where open questions are tracked
