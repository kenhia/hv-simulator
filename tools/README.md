# tools/

Standalone tools. They build the universe artifact the engine consumes and help
author the dataset; they are **not** part of the engine.

- [`hvsim-data/`](hvsim-data) — one package, one CLI, for everything that reads
  `data/`:
  - `hvsim-data validate` — strict schemas, references, uniqueness, attribution
    (the hard gate; `just validate-data`, in `just check`)
  - `hvsim-data author SPEC` — write system and nation files from an authoring spec,
    for bulk loads (Sprint 049; the spec is kept in `data/authoring/`)
  - `hvsim-data orbits` — fill fabricated planet orbits, fill-only (`just derive-orbits`)
  - `hvsim-data frame` — place systems in the Sol-origin galactic frame (`just frame`)
  - `hvsim-data compile` — validate, then compile into the read-only SQLite
    [`contracts/universe-artifact`](../contracts/universe-artifact) (`just compile-data`)
  - `hvsim-data summary` — markdown snapshot of a compiled artifact (`just galaxy-summary`)

  `orbits` and `frame` take `--check` (write nothing, exit 1 if anything is
  missing or stale); `just check` runs both.
- [`nav-planner/`](nav-planner) — `nav-plan` (`just plan`): asks a running engine
  for a route (`POST /plan`) and prints it or writes the filed-route JSON. The
  finder itself is hv-sim's.
- [`scribe/`](scribe) — `fetch_wikitext.py` and `list_category.py`, the
  stdlib-only Honorverse Wiki helpers every `honorverse-*-scribe` skill uses.
- `seed-routes.py`, `shakedown.py` — HTTP clients for a running service
  (`just seed-routes`, `just shakedown`).

The dataset's **scribe skills** (`honorverse-{system,ship,wormhole}-scribe`) live
in the repo's `.claude/skills/` and write the JSON source of truth under `data/`.
