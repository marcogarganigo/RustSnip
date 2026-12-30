---
type: decision
status: accepted
area: history
decided: 2026-12-30
updated: 2026-12-30
tags:
  - decision
  - adr
---

# ADR-0005: Open the SQLite history database on first use

## Context

`db::connect` ran schema creation and WAL setup at every start, even when the user only opened a tool window or the tray process never touched History.

## Decision

Do not open the history database during startup. `db::connect` opens it on first use (History window or the post-capture pipeline) and creates the schema lazily.

## Why

- Less work on the start-up path; the idle tray process never touches SQLite.
- Startup time and idle memory are headline metrics ([[BENCHMARK]]).

## Consequences

- The first History use or first capture pays the database open and schema setup.
- Schema statements live inside `connect()` in `src/db.rs`.

## Alternatives considered

- Eager open in `app::run`: rejected for start-up cost.

## Links

- `src/db.rs`, `src/history.rs`, `src/pipeline.rs`, [[Data-and-Integrations]], [[History]]
