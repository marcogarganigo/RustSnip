# AGENTS.md — RustSnip

RustSnip is a fast, native screen capture suite for Windows 10/11, written in Rust (Win32, Direct2D, DirectWrite, Media Foundation, WASAPI). One ~3.5 MiB exe, no web runtime, MIT licence.

**The project memory is the Obsidian vault in `docs/`.** This file is the entry contract: read it, then only the notes the task needs. Do not read the whole vault.

## Read only what the task needs

| Task | Read first |
| --- | --- |
| Any task | `docs/Dashboard.md` (state, open tasks, recent decisions) |
| Capture, overlay, annotations | `docs/Architecture/Capture-and-Overlay.md`, `docs/Features/Capture.md`, `docs/Features/Annotations.md` |
| Rendering, widgets, themes, settings window | `docs/Architecture/Rendering.md`, `docs/Features/Settings-and-Themes.md` |
| Recording, OCR, QR, image/video tools | `docs/Architecture/Recording-and-Media.md`, `docs/Features/Recording.md`, `docs/Features/Tools.md`, `docs/Features/Image-and-Video-Tools.md` |
| Config, history, clipboard | `docs/Architecture/Data-and-Integrations.md`, `docs/Features/History.md` |
| Tray, hotkeys, startup, build, CLI | `docs/Architecture/Platform-and-Shell.md`, `docs/Features/Shortcuts.md`, `docs/Features/CLI-and-Automation.md` |
| Performance work | `docs/BENCHMARK.md`, `docs/Performance/Optimization-2026-12-30.md` |
| Changing a design | `docs/Decisions/` (ADRs; list in `Decisions.base`) |
| New session, unsure of context | `docs/AI/Project-Context.md`, then `docs/Project/Overview.md` |
| The vault itself | `docs/AI/Agent-Workflow.md`, `docs/Research/Obsidian-Vault.md` |

The code wins over any note: check `src/`, `Cargo.toml` and `git log` before relying on a note. If they disagree, fix the note in the same change.

## Hard rules

- Do not commit, push or rewrite history unless the user asks. "Commit as usual" means: update `docs/BENCHMARK.md` (only with numbers actually measured) and `README.md` if needed, commit with the Freebuff footer, push to `origin/main`.
- Never touch File Explorer (`explorer.exe`); never kill processes by name. Only exact PIDs verified by path.
- When a second monitor is on, tests and benchmarks use the primary display only: run capture/overlay probes with `RUSTSNIP_TEST_PRIMARY=1` and leave the second display free.
- No webview, browser engine, heavy framework, telemetry or unsolicited network calls. Do not add crates without a clear need: Windows APIs and the crates already in `Cargo.toml` come first.
- Never present a superseded decision as current; never record a benchmark or a number that was not actually measured.
- Do not modify `docs/BENCHMARK.md` paths, `docs/screenshots/` names or the vault config in ways that break README links.

## Build, test, verify

```powershell
cargo build --release --offline      # target\release\rustsnip.exe, about a minute
cargo test --release --offline       # 70 unit tests, about a second after the build
cargo fmt --check
cargo clippy
```

Useful test hooks already in the code: `RUSTSNIP_TEST_PRIMARY=1`, `RUSTSNIP_SNAPSHOT_DIR`, `RS_DUMP_UI`. No new hook is needed for normal unit tests; keep logic testable without a screen (`imaging.rs`, `util.rs`, `annotations.rs`, `ocr.rs`, …).

## After significant work: update the vault

Do this as part of the task, without waiting for the user to ask:

1. **Touched notes:** update the matching note in `docs/Features/` (behaviour, defaults, status) or `docs/Architecture/` (structure, flow, modules). Bump `updated:` to today.
2. **Design choice:** add `docs/Decisions/ADR-NNNN-short-title.md` from `docs/Templates/Decision.md`. If it replaces an old ADR, set the old one to `status: superseded` and link the new one.
3. **Work items:** add or update task notes in `docs/Planning/Tasks/` (`status`: `open` / `in-progress` / `done`, `priority` 1 high – 3 low) and bug notes in `docs/Bugs/` (`open` / `fixed` / `wontfix`). Set `due:` when there is a real date. Do not create tasks the user did not ask for or that the work does not imply.
4. **Real measurements only:** put method and numbers in `docs/BENCHMARK.md` (single source for numbers); add a note in `docs/Performance/` only when there is something to explain; link the ADR that motivated the change.
5. **Release:** when a version is tagged or shipped, add `docs/Releases/vX.Y.Z.md` from `docs/Templates/Release.md`, close finished tasks, update `docs/Project/Roadmap.md` (`Next`) and the "Where things stand" callout in `docs/Dashboard.md`.
6. **Keep it true and small:** remove or rewrite obsolete statements, merge duplicates, no changelog chatter. If a limitation is fixed, remove it from `docs/Project/Known-Limitations.md`.
7. **Check:** frontmatter must stay valid YAML with the properties in `docs/Vault-Guide.md`; wikilinks must resolve; `.base` files filter on properties, so never rename a filtered property without updating the `.base` file.

The dashboard is dynamic: `Tasks.base`, `Bugs.base`, `Features.base`, `Decisions.base`, `Releases.base` and `Benchmarks.base` read frontmatter directly, and `docs/Dashboard.md` embeds them. Never copy those lists into notes by hand.

## Where each fact lives (single source of truth)

| Fact | Lives in |
| --- | --- |
| Open tasks, bugs, priorities | `docs/Planning/Tasks/`, `docs/Bugs/` + their `.base` views |
| User-facing behaviour | `README.md`; detail in `docs/Features/` |
| Architecture and data flow | `docs/Architecture/` |
| Why a choice was made | `docs/Decisions/ADR-*` |
| Measured numbers and method | `docs/BENCHMARK.md`; notes in `docs/Performance/` |
| Release history | `docs/Releases/` |
| Known limits | `docs/Project/Known-Limitations.md` |
| Direction and non-goals | `docs/Project/Roadmap.md` |
| Agent rules | `AGENTS.md`, `docs/AI/Agent-Workflow.md` |
| Vault conventions and config | `docs/Vault-Guide.md`, `docs/Research/Obsidian-Vault.md` |

## Repository map

- `src/` — 29 Rust files, one binary: `app.rs` (lifetime, tray, hotkeys, dispatch), `overlay.rs` (selection and annotation editor), `settings.rs` (main window, applies changes at once), `recording.rs`, `ocr.rs`, `gfx.rs`/`widgets.rs`/`theme.rs`/`icons.rs` (Direct2D UI), `capture.rs`, `db.rs`/`history.rs`, `pipeline.rs`, `platform.rs`, `hotkeys.rs`, `config.rs`, plus tools (`pin.rs`, `qr.rs`, `textview.rs`, `image_tools.rs`, `video_tools.rs`, `scrolling.rs`, `toast.rs`, `clipboard.rs`, `imaging.rs`, `annotations.rs`, `util.rs`).
- `docs/` — the Obsidian vault (start at `docs/Dashboard.md`). `docs/BENCHMARK.md` and `docs/screenshots/` are linked from the README; do not move them.
- `Cargo.toml` — release profile is size-first (`opt-level = "s"`, fat LTO, one codegen unit, stripped, `panic = "abort"`); do not change it without a measurement and an ADR.
- `build.rs` — Windows resources (`winres`).
- Vault rules: only core Obsidian plugins (`community-plugins.json` is `[]`), never bypass Obsidian's Restricted mode. The root `.gitignore` publishes only the shared `.obsidian/` files (`app.json`, `appearance.json`, `bookmarks.json`, `community-plugins.json`, `core-plugins.json`, `templates.json`, `types.json`, `snippets/`); workspace state, cache, plugins, themes, hotkeys, graph settings, `.trash/` and untitled scratch notes stay local. If a new shared settings file is needed, add it to the `.gitignore` white list.

## Obsidian syntax and helpers

- Base files follow the official `obsidian-bases` syntax (Obsidian's `obsidianmd/obsidian-skills`): filters with `and`/`or`/`not`, view types `table`, `cards`, `list`, `kanban`; `note.` prefix required in the top-level `properties:` section; sort directions `ASC`/`DESC`. Embed a base with its view name: `![[Tasks.base#Open]]`.
- Obsidian 1.16.2 is installed here. Its CLI (`Obsidian.com` in the install folder, see <https://help.obsidian.md/cli>) is not on PATH. If the `obsidian` CLI is enabled and Obsidian is running, prefer `obsidian search`, `obsidian read`, `obsidian property:set`, `obsidian rename`/`move` so Obsidian keeps links updated; otherwise edit the files directly.
