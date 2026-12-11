# Sprint 052 — Rust port 2: hv-sim (route compiler, route finder, event queue and log)

Slice 8 of program **korg:5320** (the hv-simulator re-founding), from proposal
**korg:5315**, covering work item **#5301**. It ran on kai as karc leg
`hv-simulator-4496e5`, under oversight. The binding inputs were #5301's body,
the spec's §13 "slice 8" (`docs/design/event-model-and-junction-queue.md`),
and the overseer's carry-forward (comment 5537 on korg:5315, with 5529 on
korg:5307).

## Goal

Build **hv-sim**, the third crate of the Rust engine:

- port route compilation and route finding, with **every** `exact` golden route
  and planner case passing in full;
- build the global event queue (§2 ordering), the four slice-8 events
  (`route_filed`, `route_aborted`, `route_complete`, `clock_set`), the §5
  committed-prefix / forecast-suffix split with no junction active, the SQLite
  log + snapshot + `engine_meta` (§9), and restart replay in `log_seq` order;
- make repeating routes the first policy (§8);
- land `transit_model.comm_range_ls` (§6.1) as a contract minor bump.

The Python engine stays frozen and deployed. The one permitted touch of
`engine/` was the contract version string.

## Decisions

- **One sprint, not two.** #5301 allowed a split into (a) compile + find and (b)
  queue + persistence. Both halves fit; the split would only have pushed the
  golden route test (which needs the event-driven repeating policy) into (b).
- **Sparse route graph** (fix-not-port). Python relaxed a hyper edge from every
  node to every placed system. hv-sim offers hyper edges only into wormhole
  endpoints and the destination. With the triangle inequality and a strictly
  positive per-leg overhead, two hyper legs through a system always cost more
  than one that skips it, so the optimum is unchanged — exact, not heuristic. A
  search touches ~30 nodes and needs no cache.
- **Missing data is an error** (fix-not-port). An unplaceable body or a star
  without a hyper limit refuses the route at receipt, naming the gap; Python
  flew to the star centre or ran a zero-length run-out.
- **Repeating routes are a policy**, not a cycle walk: `route_complete` at the
  origin asks the policy, which files the next cycle as a `route_filed` at the
  same instant (scheduled, applied after the completion — the log records it).
  The layover keeps Python's `sha256("{seed}|{cycle}|{stop}")` value instead of
  drawing from the ship stream, which keeps every Python cycle boundary on
  junction-free routes. That departs from the spec's wording, so it was flagged
  on the proposal for a ruling (comment 5539) and is recorded in the spec's new
  §15 and in `docs/design/rust-port-intended-differences.md` (#6).
- **Commands are applied before `submit` returns**: validated, stamped `now`,
  pushed, drained. An acknowledged command is always in the log.
- **Replay identity of `seq`.** A command takes its `seq` at receipt but can be
  applied after events that schedule later seqs, so replay sets the next `seq`
  from the first child the log recorded, then compares the whole re-derived
  payload with the logged one.
- **Abort holds** (§5.4): the committed route is cut at T; a ship at rest at a
  body holds at (and moves with) the body; otherwise it holds at its position at
  T. It reports phase `arrived` — the contract's `Phase` has no hold state.
- **hv-core gained an optional `serde` feature** (off by default) so segments and
  the clock can be snapshotted; it still builds for wasm32 with it on, and
  `just rust` now checks that.
- **`comm_range_ls` is `REAL NOT NULL`, no default**, so the artifact always
  carries an authored value. Three test fixtures that insert `transit_model` rows
  by hand (two in `engine/tests`, one in `tools/nav-planner`) gained the column.
  That touches `engine/` beyond the version string; it is test data only.

## What shipped

**Contract v0.10.0.** `transit_model.comm_range_ls` (light-seconds, 2.0 per
korg:5299) in `contracts/universe-artifact/schema.sql`, authored in
`data/wormholes/wormhole-network.json` (with a `comm_range_note`), required by
`data/schema/wormhole.schema.json`, written by `hvsim-data compile`, read by
hv-universe (`TransitModel.comm_range_ls`). Version string in the schema's line
1, the Python engine and hv-universe. `just golden` was rerun for the contract
bump: the only change in `parity.json` is its `contract` string.

hv-universe also gained `Link.transit` (the finder's `"instant"` filter).

**hv-sim** (`crates/hv-sim`):

| module | what it holds |
|---|---|
| `compile` | `Route`, `RouteLeg`, `Mode`, `ShipSpec`, `compile_route` (n-space intercepts, hyper run-out / cruise / approach, nexus run-out + open queue + translation, layovers), `CompileError` |
| `find` | `RouteGraph` (sparse), `speed_class`, `plan_route`, `plan_route_multi` |
| `doc` | the two filed schemas, parsed as leniently as Python |
| `repeat` | `layover_for`, `cycle_route`, `has_next` — the policy's pieces |
| `event` | `EventKind` (all 12, ranks per §2.3; reserved kinds named, never scheduled), `TieKey`, `SortKey`, `EventBody`, `Source` |
| `world` | `World` (§3: clock, ships, reserved junction map, pending queue as an ordered map, `next_seq`, `next_log_seq`), `apply`, stale-event checks (§2.5), `ActiveRoute` (committed / open / forecast), `evaluate_route` (Python `Simulation.state` semantics, plus forecast) |
| `store` | SQLite `event_log` / `snapshot` / `engine_meta` exactly as §9.1, WAL |
| `sim` | `Sim`: `submit`, `drain_until`, snapshots every 10 000 events or 1 h wall (kept to 3), `open` = snapshot + verified replay |
| `runner` | the background drain thread: sleep to the head's wall time at the current rate, capped at 1 s, woken by commands |
| `bin/backlog` | `hv-sim-backlog`: a synthetic repeating-route backlog, resumable from its database — the throughput meter and the kill test's subject |

## Parity

`crates/hv-sim/tests/golden.rs` reads the same `parity.json` and artifact. The
golden file was not regenerated to pass anything.

| golden section | how | result |
|---|---|---|
| plans (4) | the finder's filed document vs Python's, field for field | **all 4 identical** (legs, origin, depart). All four cross a junction, so `arrival_us` is an intended break: reported |
| exact routes (7) | filed as a command on a `Sim`, drained event by event to each sample; every segment of every cycle and every state sample compared | **63 segments, 85 state samples, 595 floats, all bit-exact**; times to the µs. Includes the hyper run-out/approach geometry (slice 7's 2 deferred samples) and cycles 1–4 of both repeating routes |
| intended-break routes (2) | the committed prefix (segments before the queue, and the queue's start) asserted; the rest reported | prefix identical; Python arrival − Rust provisional arrival = the phantom wait exactly |
| fleet (1) | reported | the filing-order calendar is not ported (spec §6.2) |

Python's arrival minus Rust's provisional arrival, per junction case: 1800 s,
2100 s (routes); 1800 s, 4500 s, 3900 s, 5100 s (plans) — multiples of the 300 s
buffer, i.e. only the queue wait differs.

**Intended differences so far** (`docs/design/rust-port-intended-differences.md`):
#1–#2 queue depth and fairness (slice 9); #3 the moon-ordering fix and #4 the
unrounded distance (slice 7); and from this slice #5 missing data refuses the
route, #6 repeating routes as a policy, #7 the arrived position of a route that
ends without a body, #8 abort holds rather than deletes, #9 a junction route
stops at its open queue until slice 9.

## Tests

- `tests/events.rs` (9): a bridge leg runs out to the bridge's nexus and stops at its queue like a junction; same-instant completions order by transponder and
  `log_seq` disagrees with `seq`; a finite repeating policy files exactly its
  cycles and stops; abort holds and its completion is dropped unlogged; a
  wormhole route commits up to the queue, waits `queued` at the nexus, and
  forecasts beyond now; the clock refuses negative rates and backward jumps and
  a jump drains the skipped interval; reserved kinds return `NotBuilt`; bad
  routes are rejected and not logged; **the log is identical whether drained in
  one call or hourly**, and across runs.
- `tests/restart.rs` (6): an in-process crash mid-backlog restarts (snapshot +
  replay) to the identical log; a tampered payload stops replay with the first
  mismatch; a snapshot from another contract is refused; snapshots are kept to
  three; **`hv-sim-backlog` killed with SIGKILL mid-backlog and rerun on the
  same file finishes with a log identical to an uninterrupted run**; the
  background drain applies events as a 100 000× clock reaches them, never
  beyond now.

## Throughput on kai

Release build, 32 cores (one used), `hv-sim-backlog`: 302 ships on repeating
routes (n-space Earth↔Mars, n-space Sphinx↔Gryphon, hyper Manticore↔Grayson),
ten years of sim time, 1 654 770 events.

| sink | events/s |
|---|---|
| none (drain + compile only) | **188 000** |
| SQLite file, WAL, snapshot every 10 000 | **96 000** (166 snapshots) |
| restart replay of 171 k logged events, verified | ~117 000 |

The log costs about half; the rest is compiling each cycle (intercept solves
against live ephemeris). The database grew ~570 bytes per event (940 MB for the
ten-year run) — log pruning stays the later problem §9.2 saved on purpose. The
spec's design load is ~1 event/s at rate 1 for 10 000 ships, ~100/s at rate
100: the wall is three orders of magnitude away on one core.

## Left for slice 9 (korg:5316)

- The live junction queue: `comm_arrival` (closed-form crossing of
  `comm_range_ls`, now in the artifact), `transit_start`, `junction_free`,
  junction-owned phantom traffic, §5.2's advancing split and §5.3's forecast
  wait (the `JunctionState` map and the ranks/tie keys are reserved here).
- `queued` as world state (set by `comm_arrival`), `queue_position` on states.
- Then: the determinism, same-microsecond and phantom-depth tests of §13.

## Repaired in passing

Nothing outside the covered item needed repair.

## Follow-ups

None filed. The open question is the layover source (comment 5539), recorded
above.

## Deployed

2026-12-11 ~15:56 PST, by `just deploy` (no `.sprint-deploy`; run under the overseer's clearance on korg:5315, comment 5542). The recipe re-ran `just check`, built and pushed `kubsdb.encke-wahoo.ts.net:5000/hvsim:cedc6e971d7e`, then pulled it on kubsdb. The `hvsim-route-check` gate passed ("active routes OK") and the container was recreated, came up healthy, and reports revision `cedc6e971d7e82b0d5c883e23f5825699b62f9b9`.

What shipped to production is only the contract bump: the Python engine with the rebuilt v0.10.0 artifact. The Rust crates are not deployed.

Verified live on kubsdb:4667:
- inside the container, `hvsim.universe.CONTRACT_VERSION` is `0.10.0`, and `/app/universe.db` has `transit_model.comm_range_ls = 2.0`;
- `/health` returns ok and the clock runs at rate 1.0 with dev controls off;
- `/fleet` has 18 entries, the same as before the deploy;
- `/ui/` returns 200 and `/systems` returns 177.

PR #59 CI took 2m15s.
