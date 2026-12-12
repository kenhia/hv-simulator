<!-- kproject:begin — managed by kprojects; do not edit inside this block -->

## kproject conventions

This project uses the kproject minimal harness
(<https://github.com/kenhia/kprojects>). Keep context small; prefer doing
over ceremony.

### Layout

- `sprints/` — the project's evolution, one record per PR-sized unit of
  work (a "sprint")
  - `planning/` — planning docs; at minimum `roadmap.md` (the general plan)
  - `review/` — more formal reviews as the project matures
  - sprint records: `###-<short-name>.md` for small projects, or a
    `###-<short-name>/` directory of files for larger/more formal ones
  - a sprint record is one informal narrative: goal, decisions, what
    shipped, follow-ups — written during the sprint, not after
  - projects that deploy end the record with a `## Deployed` section:
    what shipped, where, when, and what was verified live — appended
    after the deploy, not predicted before it
- `docs/` — project documentation, architecture, usage
- `.scratch/` — git-ignored scratch space for user or agent ephemera;
  use it instead of /tmp
- `justfile` — dev recipes; default recipe is `@just --list`; `just check`
  runs the CI gates; `just deploy` (or variants) if the project deploys
- `.env` — git-ignored; tokens and environment vars

### Workflow

- One sprint ≈ one PR. Sprint proposals and work items are managed in
  `korg`; durable cross-project knowledge goes in `klams`.
- Mark each work item resolved as its work completes — don't batch the
  resolutions into sprint-ship. A proposal's progress should be readable
  while the sprint is running, which is the only time it is useful.
- If the korg or klams MCP tools are unavailable in your session, say so
  up front — don't silently work around missing infrastructure.
- A few projects share contract surfaces with siblings and have a
  **guiding plan** constraining how those change; most have none, and one
  grep is the whole cost of finding out. Grep the `index.md` routing
  table in `kai:~/src/tools/cross-project-planning` — a local path on
  kai, read through kaed from any other host (`root: "kai:src"`, path
  `tools/cross-project-planning/…`); don't clone a second copy. Not
  listed → nothing applies. Listed → read the mapped plan folder before
  planning sessions and before changing a contract surface it names, and
  amend the plan in the same ship when what you build diverges from it.
- TDD preferred: write the failing test first when practical.

### Tooling preferences

- Python managed by `uv`; lint/format with `ruff`; typecheck with `ty`
  (astral toolchain)
- License is MIT unless specifically directed otherwise

<!-- kproject:end -->

## Project

An "Honorverse" (David Weber) space-travel simulator. The **core value is
realism of the clock**: ships take real wall-clock hours/days/weeks to reach
their destinations, and the system reports where everything is *right now*.
It is deliberately **not** fast or flashy — do not optimize toward
arcade-speed travel or heavy graphics.

`CLAUDE.md` carries the long-form version of this section (phase-by-phase
status, every subsystem). Same facts, more detail — keep the two in step.

### Layout

Monorepo: `crates/` (the Rust engine, MIT — `hv-core` pure maths, `hv-universe`
the artifact, `hv-sim` route compiler/finder + event queue + log, `hv-engine` the
axum service + SSE feed, `hv-wasm` hv-core for the browser; the Python engine was
deleted at the Sprint 057 cutover, tag `python-engine-final`),
`tools/` (standalone Python tools, each its own pyproject), `data/` (Honorverse
dataset, JSON source of truth — **separate CC BY-SA 3.0 license**),
`contracts/` (the versioned language-agnostic seam: universe-artifact SQL DDL
+ engine OpenAPI), `ui/` (SvelteKit + Canvas-2D galaxy app), plus `deploy/`
and `grafana/`.

### Build / run / test

- **Gate: `just check` from the repo root** — `just rust` (cargo fmt, clippy,
  tests incl. the golden-state file, the wasm32 build), the tools' test suites
  + ruff, `validate-data`, `just contracts` and `just ui-check`. Extend it;
  don't replace it.
- The engine is a cargo workspace at the root (toolchain pinned in
  `rust-toolchain.toml`); the tools are Python `>=3.12` under `uv`.
- `just deploy` / `health` / `fleet` target the host in `.env`
  (`HVSIM_HOST`/`HVSIM_PORT`, default `kubsdb:4667`).

### Read first

- `sprints/planning/004-project-plan.md` — the authoritative design
- `sprints/planning/007-ui-vision.md` — the Phase 2.5 UI plan
- the highest-numbered `sprints/###-*.md` — what is in flight
- `contracts/` and `docs/terminology.md`

### Invariants (don't design against these)

- **No game loop and no background physics tick.** Filed plans compile to
  absolute-time segments; hv-sim applies sparse events from one pending queue
  and evaluates the active segment analytically. Zero drift, fully cacheable.
- **`SimClock` is the only time source** — never hardcode `now()` in domain
  code. Production runs at rate 1.0; rate/jump exist for dev and tests.
- **Physics never mixes with world-building.** `hv-core` (kinematics, Kepler,
  the segment model) stays pure — no I/O — testable without the service running.
- Universe data flows `data/` JSON → `just compile-data` (fills orbits +
  frame, then validates as a hard gate, then compiles) → `build/universe.db`,
  which the engine loads via `HVSIM_UNIVERSE_DB`. The contract version lives
  on line 1 of `contracts/universe-artifact/schema.sql`. Never hand-edit the
  artifact.
- SI units (m, s) internally; convert to km/AU and human-readable durations
  only at the API boundary.
- In comments/docstrings/strings write math with the ASCII hyphen-minus `-`,
  not U+2212 (ruff RUF001/002/003 enforce this).
