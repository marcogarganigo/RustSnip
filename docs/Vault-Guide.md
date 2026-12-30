---
type: guide
status: current
updated: 2026-12-30
tags:
  - guide
  - vault
---

# Vault Guide

This folder (`docs/`) is the RustSnip Obsidian vault, the project control center and the shared memory for every AI agent. The README and `docs/BENCHMARK.md` keep working on GitHub: the vault lives around them.

## Open it

1. Obsidian → **Open folder as vault** → select the repository's `docs/` folder.
2. Trust the vault when Obsidian asks (only core plugins are enabled).
3. Open [[Dashboard]] (it is bookmarked). The custom CSS snippet `rustsnip-vault` is already enabled in the vault settings.

No community plugin is installed or needed. The vault works offline.

## Daily use

| I want to... | Do this |
| --- | --- |
| See project state | Open [[Dashboard]]: tasks, bugs, release plan, features, decisions, releases and benchmarks are live views |
| Add a task | Create a note in `Planning/Tasks/` with the command **Templates: Insert template** → `Task`; set `status` and `priority` |
| Report a bug | Same command → `Bug`, save it in `Bugs/`; set `status: open` until it is fixed |
| Document a feature change | Update the matching note in `Features/` (`status`: `planned`, `in-progress`, `done`) |
| Record a design decision | Command → `Decision`, save it in `Decisions/` as `ADR-NNNN-short-title.md` |
| Record a measurement | Update [[BENCHMARK]] (method and numbers) and add a note in `Performance/` only from a real run |
| Write a release note | Command → `Release`, save it in `Releases/`; then update [[Roadmap]] |
| Browse | Use the bookmarks (left sidebar) or the quick switcher (`Ctrl+O`) |

Typing `[[` in any note links to another note; new links are updated automatically if a note is renamed.

## How the dynamic parts work

- **Bases views** (`Tasks.base`, `Bugs.base`, `Features.base`, `Decisions.base`, `Releases.base`, `Benchmarks.base`) are native Obsidian database views. They read the YAML properties (`type`, `status`, `priority`, `area`, `due`, `date`, `decided`, `version`) of the notes in their folder. Change a property and every view on the Dashboard follows. `Tasks.base` has four views: Open, All tasks, Done and Board (a kanban grouped by `status`; drag a card to change its status). The Dashboard embeds one named view per base (`![[Tasks.base#Open]]`), so it always shows the intended table.
- **Single source of truth:** roadmap priorities, features, decisions, releases and benchmarks exist in one note each and are embedded where needed. Do not copy lists into the Dashboard by hand.
- **Templates** (`Templates/`) are plain Markdown with `{{date}}`, `{{time}}` and `{{title}}` placeholders, inserted with Obsidian's core Templates command.

## Property conventions

| Property | Type | Values |
| --- | --- | --- |
| `type` | text | `task`, `bug`, `feature`, `decision`, `benchmark`, `research`, `release`, `architecture`, `overview`, `roadmap`, `guide`, `context`, `dashboard`, `reference` |
| `status` | text | tasks `open` / `in-progress` / `done`; bugs `open` / `fixed` / `wontfix`; features `planned` / `in-progress` / `done`; decisions `proposed` / `accepted` / `superseded`; benchmarks `current` / `superseded` |
| `priority` | number | `1` high, `2` medium, `3` low |
| `area` | text | short area slug: `capture`, `annotations`, `recording`, `tools`, `history`, `shell`, `ui`, `cli`, `release`, `performance`, `docs`, `ai` |
| `created`, `updated`, `due`, `decided`, `date` | date | `YYYY-MM-DD` |
| `tags` | tags | lowercase, e.g. `task`, `bug`, `decision`, `benchmark`, `release` |

## Folder map

| Folder / note | Holds |
| --- | --- |
| [[Dashboard]] | Entry point: live views and quick links |
| `Project/` | [[Overview]], [[Roadmap]], [[Known-Limitations]] |
| `Planning/` | `Tasks.base` and task notes in `Tasks/` |
| `Features/` | Feature notes and `Features.base` |
| `Bugs/` | Bug notes and `Bugs.base` (no open bug today) |
| `Architecture/` | [[Architecture]] hub and subsystem notes |
| `Performance/` | `Benchmarks.base` and benchmark notes; the full results are in [[BENCHMARK]] |
| `Decisions/` | ADR notes and `Decisions.base` |
| `Research/` | Evaluations and findings that drive decisions |
| `Releases/` | Release notes and `Releases.base` |
| `AI/` | [[Agent-Workflow]] and [[Project-Context]] for coding agents |
| `Templates/` | Note templates (core Templates plugin) |
| `screenshots/` | Vault attachments (the README screenshots); new attachments land here |
| `BENCHMARK.md` | Published benchmark (linked from the README, keep the path) |

## What is not committed

Only the shared vault settings are published: `app.json`, `appearance.json`, `bookmarks.json`, `community-plugins.json`, `core-plugins.json`, `templates.json`, `types.json` and `snippets/`. The root `.gitignore` uses a white list in `.obsidian/`: everything else Obsidian writes stays local (`workspace*.json` with open tabs and layout, `cache/`, `plugins/`, `themes/`, `hotkeys.json`, `graph.json`). The vault trash (`docs/.trash/`) and untitled scratch files (`Senza nome*`, `Untitled*`) are ignored too. See [[Agent-Workflow]] for the rules agents follow.
