---
type: research
status: done
created: 2026-12-30
updated: 2026-12-30
tags:
  - research
  - ai
  - agents
---

# Persistent AI context: how agents find the vault

## Question

Which persistent-instruction mechanism does Freebuff actually load, what works for Codex and other coding agents, and how do we make the vault the shared project memory without loading everything every session?

## Findings

- **Freebuff Desktop** (installed build) ships its orchestrator in `resources/orchestrator/orchestrator.js`. It defines `KNOWLEDGE_FILE_NAMES = ["AGENTS.md", "CLAUDE.md"]` and recognizes `*.knowledge.md` files as knowledge files. Root `AGENTS.md`/`CLAUDE.md` are injected into the session prompt under the "Project instructions" header, so instructions there apply for the whole session without naming a file.
- **Codex and other coding agents** use `AGENTS.md` at the repository root by convention, so one root `AGENTS.md` serves Freebuff, Codex and compatible agents. `CLAUDE.md` was not created to avoid duplicate rules.
- Freebuff's `/init` text still mentions `knowledge.md`, but the loader path that runs in the installed build uses `AGENTS.md`, `CLAUDE.md` and `*.knowledge.md`; the root `AGENTS.md` was chosen as the single entry file.
- **`AGENTS.md` is an open format** (<https://agents.md/>, "used by over 60k open-source projects") adopted by Codex, Jules, Cursor, Copilot, Gemini CLI, Amp, Windsurf and others. Obsidian's own help repository (`obsidianmd/obsidian-help`) keeps an `AGENTS.md` that indexes local agent skills under `.claude/skills`.
- **Official Obsidian agent skills** (`obsidianmd/obsidian-skills`, ~60k stars) cover Obsidian Flavored Markdown, Bases, JSON Canvas, the Obsidian CLI and Obsidian Headless. They follow the Agent Skills specification and install into the agent's environment (Claude/Codex plugin marketplaces, or `npx skills add`). They are a syntax reference for anyone editing this vault; nothing needs to be installed inside `docs/`.
- **Obsidian CLI:** Obsidian 1.16.2 ships a CLI (`Obsidian.com` in its install folder, docs at <https://help.obsidian.md/cli>) that talks to a running Obsidian instance: read, search, create (also from a template), append, `property:set`, `rename`/`move` with link updates, tasks, and developer commands. On this machine it is not on PATH; it is an optional helper.
- Freebuff Desktop and Obsidian were verified locally on 2026-12-30; online Freebuff documentation was not available (web search tool unreachable), so the Freebuff facts come from the installed app only.

## Decision

- **Root `AGENTS.md`** is the short contract every agent loads: hard rules, build/test commands, a task → notes reading map, the rule that the vault must be updated after significant work, and a single-source-of-truth table. It stays well under 200 lines to protect the token budget.
- **`docs/` is the memory.** `docs/Dashboard.md` is the first note to read (live Bases views), `docs/AI/Project-Context.md` is the compact state of the project, and `docs/AI/Agent-Workflow.md` holds the detailed update rules (frontmatter conventions, note naming, what to update after which change).
- **No duplicated instructions:** `AGENTS.md` holds rules and the reading map; `Agent-Workflow.md` holds procedures; `Vault-Guide.md` holds human usage; notes hold facts.
- **No manual reminders:** the update workflow is part of `AGENTS.md` (loaded every session), and the Dashboard is frontmatter-driven, so agents update one note and every view follows.
- **Optional helpers:** the official skills' syntax is the reference for `.base` and Markdown edits; if the `obsidian` CLI is enabled, agents may use it (prefer `rename`/`move` so links stay updated), otherwise they edit files directly as before. Both are noted in `AGENTS.md` and [[Agent-Workflow]].

## Token strategy

1. Read `AGENTS.md` (auto-loaded) and `docs/Dashboard.md`.
2. Open only the notes listed for the task type in the map, plus the matching ADRs when a design choice is involved.
3. Never bulk-read the vault, `BENCHMARK.md` history or old ADRs unless the task touches them.
4. Search with `code_search`/`glob` in the repository for code facts; the code wins over notes.

## How the maintenance works in practice

| Agent action | Vault update |
| --- | --- |
| New feature or behaviour change | Edit the `Features/` note (status, behaviour, defaults, source files) |
| Structural change | Edit the `Architecture/` note and its diagram |
| Design decision | New `Decisions/ADR-NNNN-*.md` from the Decision template; supersede the old ADR if needed |
| Work started or finished | Task note in `Planning/Tasks/` (`status`, `updated`) or bug note in `Bugs/` |
| Real measurement run | Update `BENCHMARK.md`; add a `Performance/` note only if there is something to explain |
| Release | `Releases/vX.Y.Z.md`, close tasks, update `Roadmap` and the Dashboard callout |

## Sources

- Installed Freebuff Desktop: `resources/orchestrator/orchestrator.js` (`KNOWLEDGE_FILE_NAMES`, `isKnowledgeFile`, `PROJECT_INSTRUCTIONS_HEADER`, `KNOWLEDGE_FILES_CONTENTS` placeholder), inspected 2026-12-30.
- <https://agents.md/> — AGENTS.md format and supported agents.
- <https://github.com/obsidianmd/obsidian-skills> — official Obsidian agent skills (`obsidian-cli`, `obsidian-headless`, `obsidian-markdown`, `obsidian-bases`), checked 2026-12-30.
- <https://github.com/obsidianmd/obsidian-help> — `AGENTS.md` and `.claude/skills` in the official help repository.
- <https://help.obsidian.md/cli> — Obsidian CLI documentation (referenced by the official `obsidian-cli` skill).
