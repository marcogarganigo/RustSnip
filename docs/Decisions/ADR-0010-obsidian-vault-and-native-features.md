---
type: decision
status: accepted
area: docs
decided: 2026-12-30
updated: 2026-12-30
tags:
  - decision
  - adr
---

# ADR-0010: Obsidian vault in docs/ with native core features only, plus AGENTS.md

## Context

Project knowledge was spread across `README.md`, `docs/BENCHMARK.md`, commit messages and the maintainer's head. New AI sessions lose that context, and manual lists (tasks, features, decisions) go stale quickly. The repository is public, so the setup must be safe, offline-friendly and low-maintenance.

## Decision

- Make `docs/` the Obsidian vault root; keep `docs/BENCHMARK.md` and `docs/screenshots/` where they are so README links keep working.
- Use only core Obsidian plugins: **Bases** for dynamic views (`Tasks.base`, `Bugs.base`, `Features.base`, `Decisions.base`, `Releases.base`, `Benchmarks.base`), **Templates** for note templates, **Bookmarks** and **Properties**; one small CSS snippet for the dashboard and accent colour. No community plugins (`community-plugins.json` is `[]`).
- A root `AGENTS.md` is the agent contract (Freebuff loads it as project instructions — the installed orchestrator reads `AGENTS.md`, `CLAUDE.md` and `*.knowledge.md`; Codex and other agents read `AGENTS.md`). It maps tasks to notes so agents read only what they need, and sets the update rules.
- `docs/Dashboard.md` is the entry note; dynamic views read frontmatter directly, and Roadmap sections are embedded instead of copied.

## Why

- No third-party code, no download, no security or supply-chain surface; the vault works offline and with Restricted mode untouched.
- Bases cover the task/feature/adr lists, so Dataview, Tasks, Templater and Homepage add nothing essential ([[Obsidian-Vault]]).
- Single source of truth plus frontmatter-driven views means fewer manual edits; agents update notes, the dashboard follows.
- `.gitignore` white-lists the shared `.obsidian/` files; workspace state, cache, plugins, themes, hotkeys, graph settings, `.trash/` and untitled scratch notes stay out of the public repository.

## Consequences

- `.base` files follow the Bases format of the installed Obsidian (1.16.2); an Obsidian update may need small adjustments.
- The CSS snippet and the templates are maintained in the repository.
- Agents must follow `docs/AI/Agent-Workflow.md`; `AGENTS.md` stays short to limit token use.

## Alternatives considered

- **Dataview**: powerful, but a community plugin with its own query language and maintenance; Bases covers the needs natively.
- **Tasks**: convenient checkbox queries, but tasks here are one note each with properties; Bases filters them without a plugin.
- **Templater**: JS templating; core Templates (`{{date}}`, `{{time}}`, `{{title}}`) is enough.
- **Homepage**: opens a note at startup; not needed, the Dashboard is bookmarked and opens with one click.
- **Minimal Theme**: a community theme download; the default theme plus a small snippet keeps the vault dependency-free.

## Links

- [[Vault-Guide]], [[Agent-Workflow]], [[Obsidian-Vault]], [[AI-Context-Integration]], [[Dashboard]]
