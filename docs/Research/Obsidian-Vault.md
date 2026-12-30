---
type: research
status: done
created: 2026-12-30
updated: 2026-12-30
tags:
  - research
  - obsidian
  - vault
---

# Obsidian vault: tooling evaluation

## Question

Which Obsidian features and plugins should run the RustSnip vault so it stays usable offline, safe for a public repository, low-maintenance and useful to both the maintainer and coding agents?

## Method

- First pass: the web documentation (`help.obsidian.md`, `docs.obsidian.md`) was unreachable, so the installed Obsidian build (1.16.2, `Obsidian.exe` with `resources/obsidian.asar`) was inspected locally: the code that parses `.base` files, the plugin list and the config formats of a freshly created vault.
- Second pass (online, 2026-12-30): compared the vault with public repositories that keep an Obsidian vault or Obsidian-style docs in Git, and with Obsidian's own agent skills and the Git plugin's guidance (see the comparison below and Sources).
- Freebuff Desktop was inspected locally for how it loads persistent instructions ([[AI-Context-Integration]]).

## Findings (installed Obsidian 1.16.2)

- `core-plugins.json` in a fresh vault is an object mapping plugin id → boolean; `bases: true` is among the core plugins.
- Bases file format: YAML with top-level `filters`, `formulas`, `summaries`, `properties`, `display`, `views`, `newItemFolder`, `newItemTemplate`. Each view has `type` (`table`, `cards`, …), `name`, optional `filters`, `order`, `sort` (`{property, direction}`), `groupBy`, `limit`, `summaries`, `columnSize`. Filters accept a string or `{and: [...]}`, `{or: [...]}`, `{not: [...]}`; file functions include `file.inFolder("…")`, `file.hasTag("…")`, `file.hasProperty(…)`.
- Vault settings are plain JSON: `app.json`, `appearance.json`, `templates.json`, `types.json`, `bookmarks.json`, `community-plugins.json`; per-user layout is `workspace.json` (plus cache).
- `types.json` accepts `text`, `multitext`, `number`, `checkbox`, `date`, `datetime`, `tags`, `aliases`.

## Comparison with public vaults (online, 2026-12-30)

| Project | What is in the repository | `.obsidian/` in Git | Notes |
| --- | --- | --- | --- |
| `obsidianmd/obsidian-help` (official help, ~2.1k stars) | Help pages in 20+ languages | Ignored entirely (`.obsidian`, `.trash`) | Has an `AGENTS.md` that lists local skills in `.claude/skills`; publishes with its own pipeline |
| `obsidian-community/obsidian-hub` (~1.0k) | The largest community vault | Ignored entirely (`.obsidian/`, `.trash/`) | Numbered folders, templates and hub/MOC notes inside the vault, contributing guide in the vault, `.gitattributes` with `*.md text eol=lf`; editor settings shared outside Git |
| `jackyzha0/quartz` (~13.8k) | Documentation built from an Obsidian-style vault in `docs/` | Ignored entirely | Commits `docs/Base.base` (a real Bases file indexing the docs) and `.gitattributes` with `* text=auto eol=lf` |
| `Vinzent03/obsidian-git` (~12.5k, the Git plugin) | Plugin docs are a vault; `docs/.gitignore` is `.obsidian` | Ignored | The plugin's *Tips and Tricks* recommends ignoring `.obsidian/`, or only `.obsidian/plugins`, or only `.obsidian/workspace.json` and `.obsidian/workspace-mobile.json`, plus `.trash/` and `.DS_Store` |
| `obsidianmd/obsidian-skills` (~60k, official) | Agent skills, not a vault | n/a | Official syntax references for Obsidian Markdown, Bases, JSON Canvas, the Obsidian CLI and Obsidian Headless |

What the comparison confirms and what it changed here:

- **Bases:** the official `obsidian-bases` skill defines the same schema used in this vault: `and`/`or`/`not` filters, view types `table`, `cards`, `list`, `kanban`, `note.` prefix required in the top-level `properties:` section, uppercase `ASC`/`DESC` sorts, and embeds with an explicit view (`![[Base.base#View]]`). Adopted: the Dashboard now embeds named views (`![[Tasks.base#Open]]`) and `Tasks.base` has a `Board` kanban view grouped by `status` (the installed 1.16.2 build includes the kanban renderer).
- **Git:** the large public vaults ignore `.obsidian/` entirely; the Git plugin leaves the choice and requires per-user state to stay out. RustSnip keeps a stricter white list: shared settings (templates folder, property types, bookmarks, appearance, core plugins, snippet) are published, everything else is ignored. This is a deliberate step beyond the common practice, because the vault is project documentation that must work for collaborators who clone the repo.
- **Line endings:** Quartz and the Obsidian Hub both use `.gitattributes` to keep LF in Markdown. Adopted: a minimal `.gitattributes` (`*.md`, `*.base`, `*.canvas` and `docs/.obsidian/**` as LF; PNG/ICO as binary).
- **Agents:** `AGENTS.md` is the open format used by 60k+ projects, and the official Obsidian help repo uses one too. Obsidian also publishes official agent skills and a CLI (1.16.2 ships `Obsidian.com`); both are documented as optional helpers in `AGENTS.md` and [[Agent-Workflow]].
- **No change needed:** semantic folders with a Dashboard hub and a Vault-Guide fit a single-project vault; the Hub's numbered folders suit a multi-thousand-note wiki. No community plugin is needed (the Hub and Help rely on their own publishing pipelines, Quartz on a static site generator).

## Options considered

| Option | Kind | Decision | Reason |
| --- | --- | --- | --- |
| **Bases** | Core | **Adopted** | Native database views driven by note properties; covers task, bug, feature, decision, release and benchmark lists; no plugin code |
| **Templates** | Core | **Adopted** | `{{date}}`, `{{time}}`, `{{title}}` cover all note templates |
| **Bookmarks**, **Properties** | Core | **Adopted** | Fast navigation and typed properties |
| **Dataview** | Community | Not installed | Overlaps with Bases; adds third-party code and a query language to maintain |
| **Tasks** | Community | Not installed | Task notes with properties already filter in Bases; no checkbox query needed |
| **Templater** | Community | Not installed | JS templating is unnecessary for the seven simple templates |
| **Homepage** | Community | Not installed | The Dashboard is bookmarked and opens with one click; no startup automation needed |
| **Minimal Theme** | Community theme | Not installed | Cosmetic; the default theme plus a small CSS snippet (`rustsnip-vault.css`) gives the accent and dashboard layout without a download dependency |

## Outcome

- Vault root is `docs/`, so `docs/BENCHMARK.md` and `docs/screenshots/` keep their README paths.
- `.obsidian/` holds shared settings, the snippet and an empty `community-plugins.json`; community plugins are neither installed nor enabled, and Restricted mode is not bypassed.
- The root `.gitignore` uses a white list for `.obsidian/`: only the shared settings (`app.json`, `appearance.json`, `bookmarks.json`, `community-plugins.json`, `core-plugins.json`, `templates.json`, `types.json`, `snippets/`) are published. Everything else Obsidian writes (`workspace*.json`, `cache/`, `plugins/`, `themes/`, `hotkeys.json`, `graph.json`), the vault trash (`.trash/`) and untitled scratch notes (`Senza nome*`, `Untitled*`) stay local. Checked against the real vault after Obsidian 1.16.2 opened it.
- Decision record: [[ADR-0010-obsidian-vault-and-native-features]]. Conventions: [[Vault-Guide]].

## Sources

- Installed Obsidian 1.16.2 (`resources/obsidian.asar`: `app.js`, `app.css`, `package.json`) and a fresh vault config, inspected 2026-12-30.
- Official Obsidian agent skills: <https://github.com/obsidianmd/obsidian-skills> (`obsidian-bases/SKILL.md`, `obsidian-markdown/SKILL.md`, `EMBEDS.md`, `PROPERTIES.md`, `obsidian-cli/SKILL.md`, `obsidian-headless/SKILL.md`), checked 2026-12-30.
- `AGENTS.md` format: <https://agents.md/> ("used by over 60k open-source projects").
- Official help repository: <https://github.com/obsidianmd/obsidian-help> (`.gitignore`, `AGENTS.md`).
- Obsidian Hub: <https://github.com/obsidian-community/obsidian-hub> (`.gitignore`, `.gitattributes`, `README.md`, `Obsidian Settings for Contributors.md`).
- Quartz: <https://github.com/jackyzha0/quartz> (`docs/Base.base`, `.gitignore`, `.gitattributes`, branch `v5`).
- Obsidian Git plugin: <https://github.com/Vinzent03/obsidian-git> (`docs/Tips-and-Tricks.md`, `docs/.gitignore`).
