# Sprint 042 — data pipeline hardening

Slice 1 of program **korg:5320** (the hv-simulator re-founding: data at scale,
Rust engine, automation), from korg proposal **#5296**. It covers three work
items from the 2026-12-10 review: **#5286** (seven data-tool bugs), **#5285**
(validation as a hard gate) and **#5287** (restructure authoring for 20–50x).
It ran on kai as karc leg `hv-simulator-13c3f1`, overseen. The review itself is
now committed at [`docs/reviews/2026-12-10-review.md`](../docs/reviews/2026-12-10-review.md)
so later slices can read it (its header lists the parts Ken's decisions
superseded).

## Premise check

| Claim | Verdict |
|---|---|
| T1 `distance_ly` is the reference distance, not from Sol | **holds** (Erewhon 250, really ~460) |
| T2 hyper-limit fallback misses O/B/A and maps `M2V` to M0 | **holds** (latent: every current star is an exact key) |
| T3 orbit-derive overwrites every orbit | **holds** |
| T4 null `orbit_index` planets share index 1 | **holds**, latent (both such systems have one planet) |
| T5 `northwest`/`spinward` default to north | **holds**, latent (data uses hyphenated `north-west`) |
| T6 no location -> Sol; unresolved ref exits 0 | **holds** |
| T7 `hash()` seed is per-process | **holds** |
| #5285 validation only warns, schemas lag, five version copies, stubs canon=1, defaults in code | **holds**, every bullet |
| #5287 eight touch points, single ship files, two drifting UI nation tables, hand-duplicated links, two warship rules, four tool pyprojects, three scribe fetchers, stale docs | **holds**; the two warship rules happened to agree on current data |

## Decisions

- **Order.** The proposal asked for bugs, then gate, then restructure. I did
  bugs first, then the **tools consolidation** (a pure move, so every fix lands
  in its final home), then the restructure and the strict schemas together, so
  the schemas were written once, for the final layout. The restructure was
  proven safe by building the artifact before and after and diffing every table
  (below), which is a stronger check than validating the old layout first.
- **Ships per nation**, not per class (the item left this open). It matches how
  the scribes work and how transponders read (`nation.class.hull`). The file's
  `nation_id` is every record's affiliation, so classes and ships no longer
  repeat it. A ship must live in its class's nation file. #5299's per-ship
  affiliation can come back later as an optional override.
- **Codes live on their records.** Nation `code` on the nation, class `code` on
  the class, `hull_code` on the ship. `transponder-codes.json` is deleted.
- **One nation table, served.** Nations gained `short_name` and `color`. The
  engine serves `GET /nations` from the artifact; the UI's two hard-coded tables
  (which disagreed: `factions.ts` lacked 661 and 734) are gone, replaced by a
  reactive `nations.svelte.ts` loaded once. This is the natural home for
  #5299's junction control and alliances; I left them out, as asked.
- **Wormhole links from termini.** A link per non-nexus terminus, id
  `wl-<host>-<terminus slug>`. The slug comes from the terminus rather than its
  system, so the id survives a terminus's unidentified system being authored
  later. Two ids changed as a result (`wl-manticore-sigma-draconis` ->
  `wl-manticore-beowulf`, `wl-erewhon-phoenix` -> `wl-erewhon-terra-haute`); no
  code or test reads a link id. `links[]` keeps only the non-wormhole edges
  (`hyper_leg`, `transfer`).
- **Where strict stops.** `additionalProperties: false` on every object whose
  fields the compiler reads; narrative containers (`lore`, `territory`,
  `by_arc`, worked examples) stay open. A typo there cannot change the artifact.
- **The warship rule** (navy AND hull classification, the compiler's) is
  compiled into `ship_classes.warship`; the ship catalog's `military` reads it.
- **Contract v0.6.0**, additive: `nations.short_name`, `nations.color`,
  `ship_classes.warship`. Its one home is line 1 of `schema.sql`; the compiler
  reads it, the engine pins `CONTRACT_VERSION` to it (test) and refuses a
  mismatched artifact at startup. **Slice 3 and the Rust loader (#5292) read
  this contract.**
- **Engine edits kept small** (the Python engine freezes after slice 3): the
  startup check, `military` from `warship`, `GET /nations`, nothing else.

## What shipped

### #5286 — the seven bugs (commit 3f2cb80)

- **T1** `star_systems.distance_ly` = |coordinates| (distance from Sol).
- **T2** `hyper_limit_for` reads the subclass off a full type (`M2V` -> M2),
  interpolates O/B/A toward the next anchor per Weber's own note, and raises,
  naming the star, on anything it cannot resolve.
- **T3** orbit-derive is **fill-only** (a `determined` orbit is never touched)
  with `--check`. Its canon anchors moved from `_ANCHORS` in code to
  `orbit_anchor` on the body in data. Re-deriving every orbit from scratch
  reproduces the stored ones exactly.
- **T4** a planet without `orbit_index` takes the next free index, in file order.
- **T5** intercardinal words (`Galactic Northwest`) parse; an unknown word is an
  error.
- **T6** no location, no distance, a bad direction or an unresolved reference
  fails the frame tool (exit 1, every system named). `frame --check` added.
  Current coordinates are reproduced exactly.
- **T7** `seed-routes.py` seeds from sha256.

### #5285 — the hard gate (commit 28d49c5)

`hvsim-data validate` (in `just check`) and `hvsim-data compile` fail on any
error, naming file and id: strict schemas for all five kinds (nation and ship
registry are new; `hyperspace.schema.json` no longer describes the removed
`apparent_velocity_c`), file layout (id vs filename, kind vs directory),
uniqueness (ids at every level, nation codes, class codes per nation, hull codes
per class), references (parent star, `rides_on`, `after_body`, nations, class,
junction host, spectral type -> hyper limit) and attribution. Compile writes to
a temp file and renames, so a failed build leaves nothing behind; FK breaks are
named row by row before COMMIT. Stub systems are `canon = 0`; nations are never
stubbed. The fabricated defaults moved into data (`hyperspace.json`
`class_defaults`, `wormhole-network.json` `defaults`).

### #5287 — authoring restructure (commits afc9e28, 28d49c5, and the docs commit)

- `tools/hvsim-data`: one package, one lockfile, `hvsim-data validate | orbits |
  frame | compile | summary` (was four pyprojects + two scripts).
- `just compile-data` runs the orbit fill and the frame first, so adding a
  system is one command; `just check` runs both in `--check` mode.
- Touch points for a new system: its system file, its nation file (new nation
  only), `ATTRIBUTION.md`, the changelog. The UI maps, the codes registry, the
  link duplication and the anchor code edit are gone.
- `tools/scribe/`: the one `fetch_wikitext.py` and `list_category.py` (there
  were three and two drifting copies under the skills).
- Skills rewritten for the new layout: the ship scribe now covers class codes
  and `hull_code`; `expand-galaxy`, the system scribe, the wormhole scribe and
  `atv-add-ship` point at the per-nation files and `just validate-data`.
- Stale docs fixed: `tools/README.md`, `data/README.md` (layout, transponder
  codes, status), `data/planning/` marked historical, the contract README, the
  copilot instructions, `README.md`, `docs/terminology.md`, `CLAUDE.md`.

### Proof the restructure moved nothing

The artifact was built before the restructure (after the bug fixes) and after,
and diffed table by table. The only differences: `schema_meta` 0.5.0 -> 0.6.0,
the three new columns, five stub systems `canon` 1 -> 0, the two derived link
ids, and New Berlin's Alpha Station now riding Potsdam (below). Every
transponder, orbit, coordinate and class stat is identical.

## Repaired in passing

- **New Berlin's Alpha Station rode nothing.** Its record said `rides_on_body`;
  the compiler reads `rides_on`, so it compiled with no parent body. Renamed to
  `rides_on`. Proven by the strict schema (which now rejects the old key, test
  `test_misspelled_key_fails`) and the artifact diff.
- **The UI dev proxy** (`ui/vite.config.ts`) did not forward `/plan`, so the
  Flight Planner failed under `just ui-dev`; added it alongside the new
  `/nations`. The gate does not exercise the dev proxy; it is a list entry.

## Gate

`just check`: engine pytest 188 + ruff + format; hvsim-data pytest 39 + ruff +
format; nav-planner 6; `data OK`, `orbits OK`, `frame OK`; UI svelte-check,
prettier, vitest 67. `just contracts` OK. `just compile-data` clean.

## Follow-ups

None filed. Two adjacent items already exist and are in slice 3 (korg:5297):
**#5284** (type checker, lint the tools, CI) — this sprint already added ruff
for `tools/hvsim-data` to `just check`, so its "lint the tools" part is
narrower now; and **#5289** (deploy path, incl. failing on a missing
artifact — this sprint made a *mismatched* artifact fail, not a missing one).
Placement was deliberately untouched (slice 5, korg:5313): every stored
coordinate is reproduced exactly.

## Deployed

2026-12-11 12:31 PST. `just deploy` from merged `main` (`9a7c08b`) pushed `hvsim:9a7c08bd5b1b` to the homelab registry, and kubsdb pulled and recreated the container. `deploy/remote-up.sh` asserted the running image and revision label `9a7c08bd…`; health ok, clock rate 1.0, dev controls off.

Verified live on `kubsdb:4667`:

- `GET /nations` returned 11 nations with code, short name and colour. Before the deploy it returned 404.
- Erewhon `distance_ly` is 460.456. This is the T1 fix: it is now measured from Sol.
- `GET /fleet` returned 17 ships both before and after the deploy, so the DB-held routes survived the new artifact.
- `/ui` returned 200.
