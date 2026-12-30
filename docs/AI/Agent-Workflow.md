---
type: guide
status: current
updated: 2026-12-30
tags:
  - ai
  - workflow
---

# Agent Workflow

Permanent rules for every AI agent (Freebuff, Codex or any other) that works on RustSnip. The short version lives in the root `AGENTS.md`, which Freebuff and Codex load automatically; this note is the full procedure.

## 1. Before you work

1. Read `AGENTS.md` (auto-loaded) and `docs/Dashboard.md`.
2. Use the reading map in `AGENTS.md` and open **only** the notes for the task: the matching `Features/` note, the matching `Architecture/` note, the ADRs that touch the area. Do not read the whole vault.
3. New session with no context? Read [[Project-Context]].
4. Verify against the code (`src/`, `Cargo.toml`, `git log`). When a note and the code disagree, the code is right: fix the note in the same change.

## 2. Hard rules

- No commit, push or history rewrite unless the user asks. "Commit as usual" means: update `docs/BENCHMARK.md` (real numbers only) and `README.md` if needed, commit with the Freebuff footer, push to `origin/main`.
- Never touch File Explorer (`explorer.exe`); never kill processes by name — only exact PIDs verified by path.
- With a second monitor on, capture and overlay tests use the primary display only (`RUSTSNIP_TEST_PRIMARY=1`); leave the second display free.
- No webview, browser engine, heavy framework, telemetry or network calls the user did not ask for; no new crate without a clear need.
- Never document a superseded choice as current. Never write a benchmark or number that was not actually measured.

## 3. After significant work: update the vault

Do it as part of the task; the user must not have to ask.

| Change | Update |
| --- | --- |
| Feature or behaviour change | The matching `Features/*.md`: behaviour, defaults, `status`, `updated`, source files |
| Structure, flow, new module | The matching `Architecture/*.md` (and its Mermaid diagram if the flow changed) |
| Design choice made or replaced | New `Decisions/ADR-NNNN-short-title.md` from `Templates/Decision.md`; supersede the old ADR (`status: superseded` + link) |
| Work item | Task note in `Planning/Tasks/T-NNN-short-title.md` (`open` / `in-progress` / `done`, `priority` 1–3, `due` if real) |
| Bug found or fixed | Bug note in `Bugs/B-NNN-short-title.md` from `Templates/Bug.md` (`open` / `fixed` / `wontfix`) |
| Real measurement | `docs/BENCHMARK.md` (method + numbers), `Performance/` note only if there is something to explain, link the ADR |
| Release | `Releases/vX.Y.Z.md` from `Templates/Release.md`, close finished tasks, update `Roadmap` (`Next`) and the Dashboard "Where things stand" callout |
| Limitation fixed or found | `Project/Known-Limitations.md` |
| Direction changed | `Project/Roadmap.md` (`Now` / `Next` / `Later` / `Not planned`) |

Housekeeping in the same pass:

- Bump `updated: YYYY-MM-DD` in every note you touched.
- Remove or rewrite obsolete statements; merge duplicates; delete notes that no longer apply (for example a task that was dropped).
- Do not create notes for work that did not happen or that the user did not ask for.

## 4. Conventions

- **Frontmatter** (valid YAML, typed in `.obsidian/types.json`): `type`, `status`, `priority` (number, 1 high – 3 low), `area`, `created`, `updated`, `due`, `decided`, `date`, `version`, `tags`. Values are listed in [[Vault-Guide#Property conventions]].
- **Names:** tasks `T-NNN-short-title.md`, bugs `B-NNN-short-title.md`, decisions `ADR-NNNN-short-title.md`, releases `vX.Y.Z.md`, benchmark notes `Optimization-YYYY-MM-DD.md`, others by topic.
- **Links:** Obsidian wikilinks (`[[Note]]`, `[[Note|label]]`, `[[Note#Heading]]`); keep the folder in the path only to disambiguate. README links stay relative Markdown paths (`docs/BENCHMARK.md`, `docs/screenshots/…`): do not move those files.
- **Bases:** `.base` views filter on properties (`type`, `status`, `area`, `date`, `decided`, `version`) and folders. Renaming a filtered property or changing the `type` of a note hides it from the views: update the `.base` file in the same change.
- **Dynamic first:** the Dashboard embeds Bases views and the `Roadmap#Next` section. Never copy task, bug, feature, release or decision lists into notes by hand.

## 5. Single source of truth

| Fact | Lives in |
| --- | --- |
| Open work and priorities | `Planning/Tasks/` + `Tasks.base` |
| Open bugs | `Bugs/` + `Bugs.base` |
| Feature behaviour | `README.md` (user-facing) and `Features/` (detail) |
| Architecture, data flow, threads | `Architecture/` |
| Reasons behind choices | `Decisions/ADR-*` |
| Measured numbers and method | `BENCHMARK.md` (+ `Performance/` notes) |
| Release history | `Releases/` + `Releases.base` |
| Known limits | `Project/Known-Limitations.md` |
| Roadmap narrative | `Project/Roadmap.md` (embedded in the Dashboard) |
| Vault conventions | `Vault-Guide.md`, this note, `Research/Obsidian-Vault.md` |

## 6. Obsidian helpers (optional)

- **Syntax reference:** Obsidian's official agent skills (`obsidianmd/obsidian-skills`: `obsidian-bases`, `obsidian-markdown`, `json-canvas`) are the reference for `.base` and Markdown edits. Bases rules that matter here: filters with `and`/`or`/`not`; view types `table`, `cards`, `list`, `kanban`; the `note.` prefix is required in the top-level `properties:` section; sort directions are uppercase `ASC`/`DESC`; embed a view with `![[Tasks.base#Open]]`. Quote filter strings that contain YAML special characters.
- **Obsidian CLI:** Obsidian 1.16.2 ships `Obsidian.com` in its install folder (<https://help.obsidian.md/cli>), not on PATH here by default. If the CLI is enabled and Obsidian is running, prefer `obsidian read`, `obsidian search`, `obsidian create template=...`, `obsidian property:set`, `obsidian rename`/`move` (it updates links); read the output, because the CLI can exit 0 on errors.
- **Without the CLI:** edit the files directly, keep YAML valid and re-check links. To apply a template by hand, copy the `Templates/` note and replace `{{date}}`, `{{time}}` and `{{title}}` the way the core Templates plugin does.
- Never install community plugins into the vault and never add agent skills inside `docs/` without asking; agent skills belong to the agent's own environment.

## 7. Before you finish

- Frontmatter is valid YAML; `type`/`status` match the tables above; `updated` is today.
- Every wikilink resolves; every embedded `.base` exists; no manual list duplicates a Base view.
- Numbers in notes match `BENCHMARK.md`; no claim without a source in code, a measurement or `git log`.
- `git status` shows no vault workspace files (`docs/.obsidian/workspace*.json`, cache, `.trash/`).
- Run the smallest relevant check (`cargo test --release --offline` for logic changes, a build for compile changes); report what was checked and what was not.
