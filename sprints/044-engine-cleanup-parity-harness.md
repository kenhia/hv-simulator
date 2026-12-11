# Sprint 044 — engine cleanup and parity harness (pre-port)

Slice 3 of program **korg:5320** (the hv-simulator re-founding), from korg
proposal **#5297**, covering work items **#5281**, **#5282**, **#5283**,
**#5284** and **#5289**, all from the 2026-12-10 review
(`docs/reviews/2026-12-10-review.md`). Ran on kai as karc leg
`hv-simulator-e9e1ac`, overseen. The overseer's carry-forward (comment 5496)
was treated as binding.

## Goal

Shrink the Python engine and pin its behaviour before the Rust port: delete
the Sol-only Phase 1 stack, make Sol an ordinary artifact system, fix the
review's engine bugs, put a type checker and CI on the gate, fix the deploy
path, and build the golden-state dump the port will be checked against.

## Order

#5284 → #5282 → #5281 → #5283 → #5289, as the proposal notes ask: the gate
first so everything lands under `ty`, and the golden dump before the Phase 1
deletion so the deletion is checked against it.

## What shipped

### #5282 — portable generator and golden dump

- `hvsim.rng` implements spec §4 exactly: draw `n` is the first 8 bytes,
  big-endian, of `SHA-256("{world_seed}|{stream}|{n}")`; uniform, Box–Muller
  normal (cos branch, two draws) and exponential as specified; default world
  seed `0x484F4E52`. Vectors are pinned in `tests/test_rng.py` (the first was
  cross-checked with `sha256sum`).
- Phantom traffic now draws from it (stream
  `junction:<id>/ship:<transponder>`) instead of Python's `random`, so seeded
  queue depths changed once. The spec's §4 records both the `1 - u1` form and
  the interim stream name.
- `hvsim.golden` (`just golden`, script `golden-dump`) writes
  `engine/tests/golden/parity.json`. It covers 9 routes (in-system, multi-stop,
  non-Sol, hyper, wormhole canonical and host-originating, two repeating), 4
  planner cases, ephemeris for four systems at three instants, and a
  two-ship fleet. Every time is **i64 µs since the Unix epoch**. Each case is
  tagged `exact` or `intended_break`: queue depth (§6.6) and filing-order
  fairness (§6.2) are intended breaks. `tests/test_golden.py` rebuilds the dump
  and compares it: ints and strings exactly, floats within 1e-9 relative.

### #5281 — Phase 1 deleted, Sol in the artifact

- **Checked before deleting** `/ships`, `/bodies` and the legacy map at `/`.
  All checks ran from kai.
  - Fleet-wide kaed search plus a local grep: no references in kdeskdash.
  - The Grafana Ship Status dashboard
    (`kubsdb:datastore grafana/dashboards/ship-status.json`) reads only the
    `hvsim_ship*` metric names. Those names are kept.
  - kwebi's `apps.ts` links "hv-sim Sol" to `:4667/`. `/` now redirects to
    `/ui/`, so the link still lands somewhere sensible.
  - k-homelab `facts/backup-coverage.md` records the Phase 1 tables as empty in
    production.
- Removed: `/ships*`, `/bodies*`, the static Sol map, `flightplan/plan.py`,
  `ephemeris/elements.py` and `bodies.py`, `api/serialize.py`,
  `deploy/seed.sh` and the `just seed` recipe. Also removed: the Phase 1
  schemas, the ORM rows and the Phase 1 tests.
- Sol is `data/systems/sol-system.json`:
  - the eight planets with JPL elements and per-century rates (a new
    `rates_per_century` orbit field);
  - Titan as a moon of Saturn;
  - `titan-station` riding Titan.
- The artifact's `bodies` table gained six `*_cy` columns, so the contract went
  **v0.6.0 → v0.7.0**. The engine's Sol branches are gone. `_kepler_offset_m`
  takes a JPL-rate path when the columns are set.
- The golden dump came back unchanged apart from the contract string:
  - 1019 of 1051 floats are bit-identical;
  - the other 32 (Titan, now on the generic moon path) are within 2e-15
    relative.
- `where-is` reads only the artifact. `GET /` redirects to `/ui/`.

### #5283 — engine bugs

- **E1**: `/fleet/{tp}/route` reads the fleet-wide resolve, the same one
  `/state` uses, and takes `at`.
- **E3**: an uncompilable route (`CycleWalkTooLong`, `ValueError`, `KeyError`)
  no longer takes down the whole fleet. That ship's endpoints return a 422 with
  the reason, and the rest of the board keeps working.
- **E4**: `/metrics` is built from the galaxy fleet. The phase set includes
  `hyper_cruise`, `queued` and `wormhole_transit`. Real speed is the apparent
  speed divided by the band multiplier.
- **E5** (minimal, per the overseer): a partial unique index allows one active
  route per transponder. Filing supersedes, flushes, then inserts, and returns
  409 on a race. `init_db` repairs a database the old race left with
  duplicates.
- **E6**: compiled routes carry `warnings`, for a body that cannot be placed
  (flown to the star centre) or a missing hyper limit.
- **E7**: the PD calendar is anchored to a fixed `PD_ANCHOR` (2026-01-01 UTC =
  1890 PD), not to process start.
- **E9** (minimal): documented rather than changed. Arrived one-shot routes stay
  `active` by design (`db.py`), and the unused `complete` status is dropped. The
  event model replaces this path (spec §9.1).
- E2 was not in scope.

### #5284 — gate

`just check` now runs:

1. the artifact compile;
2. engine pytest;
3. `ty check src`;
4. ruff (check and format) over the engine, `tools/*.py` and `tools/scribe`;
5. hvsim-data pytest, `ty` and ruff;
6. nav-planner pytest and ruff;
7. the data validate, orbit and frame checks;
8. contracts;
9. the UI check.

`.github/workflows/check.yml` runs `just check` on pushes to main and on PRs.
`just deploy` runs a dirty-tree preflight, then the check.

### #5289 — deploy path

- **Missing artifact**: startup raises `FileNotFoundError` when
  `HVSIM_UNIVERSE_DB` is set but the file is missing.
- **Build context**: `docker-compose.yml` builds from the repo root.
- **Healthcheck and wait**: the healthcheck uses `start_interval`, and both the
  deploy and `remote-up.sh` use `compose up --wait` (no more `sleep 3`).
- **Route-check gate**: before swapping the container, `remote-up.sh` runs
  `hvsim-route-check` inside the new image against the live routes DB. The swap
  is refused if any active route fails to compile.
- **LAN bind**: comes from `HVSIM_LAN_IP`, which the justfile passes through.
- **Rollback**: takes `compose.yaml` and `remote-up.sh` from the tag's own
  commit.
- **Recipe defaults**: `seed-routes` and `shakedown` default to `base_url`.

The live routes DB was checked from kai: a sqlite backup copied off kubsdb had
17 active routes. All 17 compile against v0.7.0 with no warnings, and there are
no duplicate active rows.

## Repaired in passing

- **Route graph hub.** `route/graph.py` added hyper edges to unplaced stub
  systems (`distance_ly` None was treated as 0 ly), so Hennesy became a
  teleport hub. The planner then produced routes the compiler rejected. Edges
  now need a placed system; `test_golden` covers it.
- **`ty` findings in the tools.** The `hvsim-data` compile/orbits None-narrowing
  and the `queue/cli.py` and `route/cli.py` narrowing, all fixed to get the new
  `ty` gate green.
- **Ruff over the tools.** `tools/shakedown.py`, `seed-routes.py`, `scribe/` and
  the nav-planner tests were formatted and fixed to get the widened ruff gate
  green.
- **Stale references.** Removed the dead `/bodies` and `/ships` dev proxies in
  `ui/vite.config.ts`, the Phase 1 section of `deploy/fleet.sh`, and the README
  curl walkthrough (now on `/fleet/routes`).

## Follow-ups and flags for the overseer

- `contracts/` OpenAPI still lists `/ships`, `/bodies` and
  `/bodies/{id}/state`. It is the design-first target for the port, so it was
  left alone; whether to drop them there is a contract decision.
- kwebi's "hv-sim Sol" entry is now redundant with the UI entry.
- `PD_ANCHOR` keeps 1890 PD. The treecat notes say ~1905 PD, and that is Ken's
  call.
- Not deployed in this sprint. The old Phase 1 tables stay, empty, in the
  deployed DB.
- The CI workflow has not run yet; it first runs on the PR.

## Deployed

2026-12-11, about 13:08 PST, to kubsdb with `just deploy`, run from kai.

- **First attempt (9ddf1ff, PR #50) refused at the new route-check gate.** The
  gate ran a bare `hvsim-route-check`, but the image's venv console scripts are
  not on PATH; CMD reaches them through `uv run`. The old container kept
  serving, which is the gate failing in the safe direction. **PR #51
  (70f8a29)** runs the gate through `uv run -q --no-dev`, with a test pinning
  it. Before merging, I checked the fix against the pushed image and a copy of
  the live DB.
- **Second attempt (70f8a29) shipped.** The gate printed `active routes OK`.
  `compose up --wait` reported the container healthy, and `remote-up.sh`
  confirmed the running image is `hvsim:70f8a29c78d7`, revision `70f8a29c…`.
- **Verified live:**
  - The fleet still has 17 ships, the same as before the deploy.
  - `/` returns a 307 redirect to `/ui/`, and `/ui/` returns 200.
  - `/ships` and `/bodies` return 404.
  - `/metrics` shows `hvsim_ships{phase=…}` across the galaxy phases (2
    transit, 1 layover, 14 arrived) and `hvsim_bodies_total 63`.
  - `/systems/sol` is served from the v0.7.0 artifact: G2 primary, 21.12 lmin
    hyper limit, and nine bodies including `sol:titan`.
- **CI:** `.github/workflows/check.yml` passed on its first run (PR #50, 55 s)
  and again on PR #51.
