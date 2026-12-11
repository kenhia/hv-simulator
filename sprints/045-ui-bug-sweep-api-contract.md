# Sprint 045 — UI bug sweep and a single API contract

Slice 4 of program **korg:5320** (the hv-simulator re-founding), from korg
proposal **#5298**, covering work items **#5290** (one source for the API
contract) and **#5293** (the UI bug sweep), both from the 2026-12-10 review
(`docs/reviews/2026-12-10-review.md`). Ran on kai as karc leg
`hv-simulator-c4dea1`, overseen. The overseer's carry-forward (proposal comment
5501) was treated as binding: the Python engine is frozen (no behaviour
changes), the contract describes the engine as it is today (none of the
spec's §10 shapes yet), and bugs in the `live.ts` polling / dead-reckoning
code are skipped unless a small fix stops a visible fault, since slice 11
deletes that code.

## Goal

Replace the three hand-written copies of the API shape (the OpenAPI YAML, the
pydantic schemas, the UI's `api.ts`) with one source and two generated files,
with enums for the closed vocabularies, and fix the review's UI bugs.

## What shipped

### #5290 — one source for the API contract

The chain is now:

```
engine/src/hvsim/api/schemas.py  (+ the routes in app.py)
  -> hvsim-openapi                -> contracts/engine-openapi.json   (generated)
  -> openapi-typescript           -> ui/src/lib/api.gen.ts           (generated)
  -> ui/src/lib/api.ts            (type aliases + fetch helpers only)
```

- `hvsim.api.openapi` (script `hvsim-openapi`) emits the spec from
  `create_app(...).openapi()`, built with an in-memory DB and no artifact so
  the output is the same on every host. `--check` fails if the committed file
  differs. The hand-written `contracts/engine-openapi.yaml` is deleted; it
  listed a `/ships/{id}/route` that never existed and missed `/fleet`,
  `/fleet/routes` and `/wormholes`.
- `just openapi` regenerates both files. `just contracts` (part of
  `just check`, so CI runs it) fails when either one is stale, then lints the
  spec. To check that the gate really fails, I edited the JSON by hand: the
  engine check and the UI check both exited 1, and both passed again once the
  file was restored. `engine/tests/test_api.py` also checks the spec is
  current, so plain `pytest` catches drift too.
- Every endpoint now has a `response_model`. The four that returned raw dicts
  (`/systems`, `/junctions`, `/wormholes`, `/systems/{id}/bodies`) have
  explicit models, and so do `/systems/{a}/distance/{b}`, `/health` and
  `DELETE /fleet/{tp}/route`. `SystemDetail.coordinates` and `.binary` and
  `PlanOut.filed` were bare `dict`s and now have models. `/junctions` still
  returns every artifact column, but each one is now named in `JunctionOut`
  rather than spread with `{**j}`.
- Enums. `Phase`, `SegmentKind` and `Frame` are defined **once, in
  `hvsim.des`** (`SEGMENT_KINDS = get_args(SegmentKind)`). The DES types
  (`Segment.kind`, `ShipState.phase/frame`, `evaluate`) and the API schemas
  both use them, so `ty` rejects a phase or kind the contract does not know.
  `RouteStatus`, `LegMode` and `DistanceMethod` are API-level Literals. A test
  pins the API's `SegmentKind` to `SEGMENT_KINDS`.
- The response models with default values set
  `json_schema_serialization_defaults_required`. A response always carries
  every field, so the generated TS types read `x: T | null`, not
  `x?: T | null`.
- `POST /fleet/routes` now builds its stored document with
  `route.to_filed` / `repeat.to_filed` instead of a second hand-built copy of
  each schema.
- UI: `api.ts` went from 311 lines of hand-written interfaces to aliases into
  `api.gen.ts`. `phase.ts`, `ShipTimeline.svelte` and `atbody.ts` key their
  tables on the generated `Phase` / `SegmentKind`, so if the engine adds a
  phase the UI fails its type check until that phase has a style. The UI's
  `'idle'` phase was removed: the engine never emits it.

**Proof of no behaviour change.** `.scratch/snapshot.py` (not committed) runs
the app against the real artifact at a fixed clock. It hits every endpoint:
each placed system's detail, bodies and places; distances; `/plan`; filing
three one-shot routes, a forever repeating route and a finite one; and the
board, state, route and junction queues at three instants. It records 107
responses plus the stored route documents. The before and after dumps are
identical, ignoring only wall-clock `real_epoch`/`filed_at` and the row
order of the stored docs. The golden parity test passes unchanged.

One deliberate tightening: `FiledLegIn.mode` is now a `LegMode` enum, so an
unknown mode is refused by request validation (422) rather than by the route
compiler (also 422). The status is the same; the error text differs.

### #5293 — UI bug sweep

Each of the 13 reported bugs was checked against the code first.

| # | Verdict | What was done |
|---|---|---|
| 1 | confirmed (`live.ts`) | A visible fault: a ship filed after page load never appeared, and hiding the last ship re-showed the whole fleet. Small fix, as the ruling allows: a ship is tracked the first time the roster lists it, and a hidden ship stays hidden. Tests added. |
| 2 | confirmed | Locate on a hidden ship did nothing, because only shown ships have samples. It now shows the ship and fetches its state once (`LiveFleet.refreshShip`). |
| 3 | confirmed (`live.ts`) | A visible dev-mode fault: after a clock jump, ships flew off their routes for up to 5 s. One line: `resyncClock` also re-polls the ship states. |
| 4 | confirmed (`live.ts`) | **Not fixed — dies in slice 11.** Dead reckoning is not clamped to the segment end or ETA. |
| 5 | confirmed | `doFit()` ran before bodies loaded and marked the map fitted. It now does nothing until there are bodies, so the fit on load still happens. |
| 6 | confirmed | `load()` catches failures (it retries on the next poll), and a reply that lands after unmount is dropped. |
| 7 | confirmed | `selectedRoute` and the ship panel ignore a reply for a ship that is no longer selected. |
| 8 | confirmed | The shortcut guard also skips `SELECT` and contenteditable elements. |
| 9 | premise gone | The dev proxy already forwards `/plan` and `/nations`; `/bodies` and `/ships` were already gone (fixed in slice 3). |
| 10 | partly (`live.ts`) | Ships that leave the roster are no longer tracked or fetched (this fell out of the bug-1 fix). **Out-of-order responses overwriting newer samples: not fixed — dies in slice 11.** |
| 11 | drifted | `Number('')` is `0`, not `NaN`, so a cleared layover field silently set a **0 h layover**. The cycles field accepted `0`, fractions and negatives, which the engine then refused. New pure `parseHours` / `parseCycles` (tested) refuse an unusable value and put back the value that stands. |
| 12 | confirmed | The ship data panel refreshes every 5 s while it is open (skipped on a hidden tab). The parked-ships list re-reads the map's grouping on each roster poll. |
| 13 | confirmed | A queued ship reported at the star was drawn at `markers[0]`, whichever junction that was. It now goes to the one junction marker without an engine nexus, and stays at the star when there is more than one candidate rather than guessing. |

The "also" list:
- SystemMap and JunctionQueuePanel polls now skip while the tab is hidden,
  as LiveFleet's do.
- The `/fleet/ships` catalog is re-fetched whenever the Flight Planner opens.
- Dead code removed: `deleteRoute` (gone with the `api.ts` rewrite), `isLoop`
  (only its test used it), `NO_FILTER` (moved into the test that uses it), and
  the inactive `search` key binding. `factionName` was already gone.
- Constants duplicated across files: the AU, light-year and light-time
  constants in `live.ts`, `detail.ts` and `scalebar.ts` are now one
  `ui/src/lib/units.ts`. The conversions also move out of `live.ts`, which
  slice 11 deletes.

Not done: **shared map scaffolding** for GalaxyMap and SystemMap. The ruling
said to do it "where it removes a bug". The only shared-scaffolding bug was
fit-before-load (#5), and that had a direct three-line fix, so the larger
refactor is left to slice 11's rendering work.

## Where the §10 shapes will attach (for slice 10)

Per the ruling, none of `docs/design/event-model-and-junction-queue.md` §10.4
is in the contract yet. When the Rust service lands, they go in at these
points:
- `QueuePosition.transit_eta` becomes a forecast with `as_of`. Today the queue
  ETA is `JunctionQueueEntry.transit_eta` and the ship-side position is
  `StateOut.queue_position`.
- `JunctionQueue.entries` becomes the live queue: same model, new semantics.
- `GET /feed` is a new path. Its message types belong in the same single
  source, so the generator emits them and the UI types follow.

The generator changes with the port (FastAPI to `utoipa` or similar). The
committed `contracts/engine-openapi.json`, the `just openapi` / `just
contracts` drift gate, and the UI's generated `api.gen.ts` stay, which gives
the Rust service a contract to diff against. One risk for slice 10: Rust
tooling does not emit `json_schema_serialization_defaults_required`-style
"always present" fields automatically, so the `T | null` vs `T?` distinction
needs deciding there.

## Repaired in passing

- `docs/terminology.md` pointed at `contracts/engine-openapi.yaml`; it now
  names the generated JSON and how it is made. Proven by grep (no YAML
  references remain outside sprint history).
- `contracts/validate.py` pulled in `pyyaml` for a YAML spec that no longer
  exists; that dependency was dropped from the `just contracts` invocation
  (the gate proves it).
- UI test fixtures used made-up phases (`'x'`) and segment kinds that the
  generated types now reject; they use real values. `ui-check` proves it.

## Follow-ups and flags for the overseer

- The engine's DES types (`hvsim.des`) gained `Phase`/`SegmentKind`/`Frame`
  annotations. These are type-only changes, but they are inside the frozen
  engine, so I am flagging them. The snapshot and the golden test show no
  behaviour change.
- Runtime validation of responses in the UI (the `as T` casts) was not in
  #5290's "Do" list and was not done. The natural place for it is slice 11's
  feed client.

## Deployed

2026-12-11 13:25 PST. `just deploy` from merged `main` (`8ee5af7`, PR #52) to
kubsdb. The image `kubsdb.encke-wahoo.ts.net:5000/hvsim:8ee5af79d2b4` passed
`hvsim-route-check` ("active routes OK") and came up healthy on that
revision. CI passed on the PR and on the merge commit. Live checks, run from
kai against `https://kubsdb.encke-wahoo.ts.net:4667`:

- The fleet showed 17 ships before the deploy and 17 after, so every existing
  route survived. `/health` is ok, and the clock runs at rate 1.0 with dev
  controls off.
- `/ui/` returns 200 (the new bundle). The live `/openapi.json` equals the
  committed `contracts/engine-openapi.json`.
- Planner: `POST /plan` for SLNS Nevada (`1.2.3`, never filed before),
  Earth -> Mars, returned an `hvsim.filed-route/v1` document and a 3h 14m
  preview. Filing it through `POST /fleet/routes` gave `active`. The live
  fleet went to **18** ships with `1.2.3` in `transit`. That roster entry is
  what the fixed `LiveFleet` tracks on first sight, which is how a ship filed
  after page load now appears.
- Not done live: the browser half of that check (watching the open page pick
  the ship up). No browser is available to a headless leg. The tracking logic
  is covered by `live.test.ts` ("shows a ship filed after the first poll").
