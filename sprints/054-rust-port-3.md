# Sprint 054 — Rust port 3: the live junction queue

Slice 9 of program **korg:5320** (the hv-simulator re-founding), from proposal
**korg:5316**, covering work item **#5302**. It ran on kai as karc leg
`hv-simulator-4601e8`, under oversight. The binding inputs were:

- #5302's body, with its scope trimmed by Ken's answers on #5299 (comment 5470:
  FIFO first; priority, pause and clear deferred until combat);
- the spec's §6 and §13 "slice 9" (`docs/design/event-model-and-junction-queue.md`);
- the overseer's carry-forward, comment 5549 on korg:5316.

## Goal

Make the wormhole junction a live, stateful queue in `hv-sim`:

- a ship takes its place when it crosses comm range, 2 light-seconds from the
  nexus (§6.1);
- the junction serves strict FIFO, one transit per `interval(M)` (§6.2–§6.4);
- each junction runs its own phantom traffic into the same queue (§6.6);
- a transit recompiles the ship's route from the far side and commits it
  through to the next junction (§5.2);
- forecasts are refreshed at the ship's own events (§5.3);
- `queued` is world state, and queue position is the live index (§6.5).

Then the §13 tests and the numbers the overseer asked for. Nothing in the
Python engine changes, and nothing deploys except the image rebuild.

## Decisions

- **Recompile, not shift.** The compiler gained `compile_route_with(route, u,
  resolve)`, which asks a resolver how each live junction's queue ends:
  - a cleared junction ends at its actual transit;
  - the first uncleared junction is left open, with a forecast transit;
  - later junctions close at their forecast.

  Every leg after a queue is compiled from the transit instant, so a wait moves
  the downstream intercepts, not just their times. The world keeps the route's
  one-shot document and its cleared transit instants, and recompiles from
  those. The committed prefix is unchanged by purity, and each transit
  recompiles once. Python shifted the later segments instead; that is
  intended difference #10.
- **Comm-range arrival in closed form** (`compile::comm_crossing`). It is solved
  on the run-out profile against `transit_model.comm_range_ls`, in three
  phases: decel, coast or accel. If the ship has no run-out (a non-host
  terminus, or a ship already at the nexus after a previous transit), the
  arrival is the queue's start. Each compiled route records its live queues
  (`CompiledRoute.queues`: segment, junction, run-out).
- **The forecast honours readiness.** This deviates from §5.3's formula. The
  spec's `busy + Σ interval` forecast two ships arriving together one interval
  early, because the head was still on its run-out. The test caught it. As
  built, each entry ahead transits at `max(free, its ready)`. Recorded in spec
  §16.3 and flagged for the overseer's ruling.
- **Junction-owned phantoms**, with M/D/1 calibration `rho = -L + sqrt(L^2 + 2L)`
  and `lambda = rho / buffer_normal_s` (§6.6). Draws come from `junction:<id>`:
  for each phantom, a lognormal mass (2 draws), then an exponential gap (1).
  Every junction's process starts when the world is created. The queues start
  empty.
- **`WorldConfig { world_seed, phantom_scale }`.** `Sim::new` takes a plain seed
  (phantoms at the artifact's intensities) or a config. `WorldConfig::quiet`
  turns phantoms off, for tests about real ships. This is §12.1's
  phantom-scale knob, fixed at creation; slice 10 makes it a command.
- **One pending `transit_start` per junction**, named by its `seq`. If the head
  leaves (abort or re-file), the next head is served and the superseded event
  drops as stale (§2.5). `junction_free` re-runs the serve check, which is
  idempotent; it is the spec's backstop and the feed's `junction_state` hook.
- **Live junctions only.** A link with no junction (`sol`–`sigma-draconis`,
  `terra-haute`–`hennesy`) is crossed at zero wait, as in Python. In slice 8 it
  left the ship waiting forever in an open queue.
- **Stub termini** queue and transit like any other. The ship holds at the
  stub's centre. A route cannot start at a stub, because its origin is
  unplaceable.
- **The route document is kept only for junction routes.** Serialising it for
  every filing cost the real-ship drain 12 % (164k vs 186k events/s). Keeping it
  only where a transit will recompile restored slice 8's rate exactly.
- **Not built** (Ken's ruling, #5302 comment 5470): `priority_claim`,
  `junction_order` (pause, resume, clear, posture) and `engaged`. Their ranks,
  tie keys and state fields (`priority`, `paused`, `junction_gen`) exist; the
  kinds are refused as before. So #5302's tests for a priority jump and for
  pause-then-clear are deferred with them.

## What shipped

`crates/hv-sim`:

| where | what |
|---|---|
| `src/junction.rs` (new) | `JunctionState` (queue, `busy_until_us`, `pending_transit`, `rng_draws`, `phantoms`, `transits`), `QueueEntry`, `Entrant` (ship or `phantom:<n>`), `Service` (`tau`, `interval`, `phantom_rate`, comm range in m), `forecast_transit`, the phantom draws |
| `src/compile.rs` | `compile_route_with` + `QueueAt` / `QueueEnd` / `QueueMark`; `CompiledRoute.queues`, `open_queue()`; `comm_crossing`. `compile_route` is the zero-wait preview it always was |
| `src/event.rs` | `CommArrival`, `PhantomArrival`, `TransitStart`, `JunctionFree` bodies with the §2.4 tie keys; `EventBody::junction()` (the log's `junction` column, now filled) |
| `src/world.rs` | the four handlers, `serve`, `leave_queues`, `refresh_route`, `schedule_next`, `build_route`; `ActiveRoute.{doc, transits, forecasts}`; `QueueForecast`; `WorldConfig`; `World::start_junctions`, `queue_position`; stale checks for the junction kinds |
| `src/sim.rs` | `Sim::new` takes `impl Into<WorldConfig>` and starts the junctions; `queue_position`, `junction`, `take_memory_log`; `Stats.by_kind` |
| `src/bin/backlog.rs` | `--phantom-scale`, `--junction-every K` (Sphinx ↔ Basilisk through the Manticore Junction, both ways); prints events by kind and transits per junction |

Docs:

- spec **§16 "As built in slice 9"** (11 points);
- `docs/design/rust-port-intended-differences.md`: #1, #2 and #9 rewritten for
  what Rust now does; new #10 (recompile, not shift), #11 (null-intensity
  junction), #12 (position and ETA as live and forecast); and a **section for
  slice 10's shadow comparison** with the expected wait per `L`.

## Tests (§13)

`crates/hv-sim/tests/junction.rs` (9 tests), against the real artifact:

| test | result |
|---|---|
| determinism: the same commands, run twice with phantoms on and two real ships through Manticore | **20 023 log rows, byte-identical** (seq, t_us, kind, ship, junction, payload) |
| two identical hulls crossing N in the same microsecond, filed A2 then A1 (A1 < A2 by transponder) | same `t_us`; A2 applied first, position 1; A1 position 2, forecast exactly one interval later, and served exactly then |
| phantom depth vs `L`, no real ships, all 10 junctions (6 distinct `L`), 400 days in the gate | every junction within 4 batch-means standard errors; `L ≤ 3` within 5.2 % |
| restart mid-queue: crash one µs after the first comm arrival, a real ship queued; reopen, replay, continue | log identical to the uninterrupted run (20 025 rows; 152 replayed) |
| chained junctions: Manticore Junction → Hennesy → unanchored link → Terra Haute → Erewhon Junction, quiet and busy | second arrival = first transit in both runs; phantom traffic delayed the second arrival by 3 707 s |
| abort at the head | next ship served at its own ready time; the superseded transit dropped unlogged; the aborted ship holds at rest |
| re-filed while queued | gives up its place; the other ship becomes head; one transit each |
| stub terminus (Mannerheim–Warner bridge) | queues, transits, completes, holds at Warner's centre |
| a queued ship | holds at the nexus with no ETA; beyond now the forecast answers; the forecast is refreshed at comm arrival |

Phantom depth over **10 sim-years** (release, `HVSIM_DEPTH_DAYS=3650`, 40 batches):

| junction | L | measured | se | off by |
|---|---|---|---|---|
| congo-bridge | 0.5 | 0.505 | 0.004 | +0.9 % |
| felix-junction | 0.5 | 0.502 | 0.004 | +0.4 % |
| asgard-junction | 1 | 1.006 | 0.008 | +0.6 % |
| erewhon-junction | 1 | 1.004 | 0.008 | +0.4 % |
| idaho-bridge | 1 | 0.999 | 0.009 | −0.1 % |
| mannerheim-warner-bridge | 1 | 0.998 | 0.007 | −0.2 % |
| roulette-limbo-bridge | 1 | 1.006 | 0.008 | +0.6 % |
| visigoth-junction | 2 | 2.025 | 0.028 | +1.2 % |
| yildun-junction | 3 | 2.963 | 0.038 | −1.2 % |
| manticore-junction | 6 | 6.155 | 0.167 | +2.6 % |

The slight upward lean is the one §6.6 predicted, from `E[interval(M)] = 300.16 s`
against the 300 s buffer.

The existing tests were adjusted:

- `tests/events.rs` runs quiet, so its exact log assertions stay about real
  ships. Its wormhole test now flies the trip through the queue to completion.
- `tests/restart.rs`'s shuttle crash test runs quiet, which took it from 23 s
  to 2 s. The kill-9 test's binary now flies every fourth ship through the
  junction.
- `tests/golden.rs` flies the two intended-break routes through the live queue
  and **reports** the result against Python. Their committed prefixes are still
  asserted. All 7 exact routes and 4 plans still pass in full.

## Throughput on kai

Release build, one core, `hv-sim-backlog`:

| workload | sink | events | events/s |
|---|---|---|---|
| 302 ships, no junction, no phantoms, 10 years (slice 8's run) | none | 1 654 770 | **186 000** (slice 8: 188 000) |
| same | SQLite | 1 654 770 | **94 700** (slice 8: 96 000) |
| 302 ships, every 10th through Manticore, all junctions' phantoms on, 1 year | none | 2 554 288 | **636 000** |
| same | SQLite | 2 554 288 | **225 000** (256 snapshots) |
| phantoms only, no ships, 1 year | none | 2 374 023 | 824 000 |

**Where the wall is.** Phantom traffic is 93 % of events once it is on.

- At `L = 3` (Yildun) one junction applies about 91 000 phantoms a year, each
  three events (arrival, transit, free). That is **~274 000 events a year:
  ~750 a day, ~31 an hour, 0.0087/s at rate 1** (0.87/s at rate 100).
- All ten junctions together: 2.37 M events a year, 0.075/s at rate 1.
- CPU is nowhere near the limit. The SQLite drain does 225 000 events/s, a
  million times faster than rate 1.
- **The disk is the limit first.** The log is about 418 bytes per event, so
  phantom traffic alone grows the database by **~1.07 GB per sim-year**: about
  1 GB a year at rate 1, and about 100 GB per wall-year at rate 100.

There are two levers. Either can wait for slice 10's meters to show it is
needed:

- the cheap phantom fidelity mode §6.6 reserves (skip phantom events at a
  junction with no real ship inbound, then fast-forward its counter-based
  stream);
- log pruning below the oldest snapshot, which §9.2 saved for later.

## Left for slice 10 (korg:5317)

- The §10 wire shapes from world state:
  - `route_changed` carries `ActiveRoute.{compiled, committed, open, forecasts}`;
  - `queue_joined` and `queue_changed` come from the junction kinds' payloads;
  - `junction_state` comes from `junction_free`.

  The forecast's `basis_junction` and `assumed_wait_s` are
  `QueueForecast.{junction, wait_s()}`.
- The §12 knobs: make `phantom_scale` a logged command; add synthetic ships.
  The §12 meters: `Stats.by_kind` is the counter source, and
  `hvsim_junction_queue_depth` comes from `Sim::junction`.
- The HTTP read paths that change (§10.4): `queue_position` from
  `Sim::queue_position`, and the transit ETA as a forecast with `as_of`.
- The shadow comparison: read the new section of
  `rust-port-intended-differences.md`. Compare junction waits as per-junction
  means over many crossings, not route by route.

## Repaired in passing

- Slice 8 left a route over a link with **no junction** (Beowulf's, and Terra
  Haute–Hennesy's) waiting forever in an open queue segment. It is now crossed
  at zero wait, as in Python. Proven by the chained-junction test.

## Follow-ups

None filed. Two things are for the overseer to rule on, on korg:5316:

- the readiness-aware forecast (§16.3);
- the log-growth figure above, and whether either lever belongs in slice 10.

## Deployed

2026-12-11 ~16:47 PST, by `just deploy`, under the overseer's clearance on korg:5316 (comment 5553); there is no `.sprint-deploy`. The recipe re-ran `just check`, then built and pushed `kubsdb.encke-wahoo.ts.net:5000/hvsim:c035565ec3a4`. On kubsdb the `hvsim-route-check` gate passed ("active routes OK"). The container was recreated, came up healthy, and runs revision `c035565ec3a428df7818c72b6b078b168d474cc6`.

What reached production is only a rebuild of the Python engine image, unchanged in behaviour. The Rust crates, including this sprint's live junction queue, are not deployed; slice 10 brings them up in shadow.

Verified live on kubsdb:4667, against the pre-deploy readings:
- `/health` returns ok;
- the clock runs at rate 1.0 with dev controls off;
- `/fleet` has 18 ships, as before;
- `/ui/` returns 200;
- `/systems` returns 177.

PR #61 CI took 2m0s.
