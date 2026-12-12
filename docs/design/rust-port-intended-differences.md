# Rust port — intended differences from the Python engine

The Rust engine (`crates/`) is held to the Python engine by the golden-state
dump (`engine/tests/golden/parity.json`) and, from slice 10, by a shadow run
beside the deployed Python service. This file is the list of places where the
two are **meant** to differ. The shadow comparison reads it: a difference listed
here is reported, not failed. A difference that is not listed is a port bug
until shown otherwise.

Add an entry in the same change that introduces the difference, with the slice
that made it and the ruling that accepted it.

| # | Where | Python | Rust | Since | Ruling |
|---|---|---|---|---|---|
| 1 | Junction queue depth | each arriving ship draws its own Poisson(`L`) phantoms ahead of it, on stream `junction:<id>/ship:<tp>`, so the mean wait is about `L x 300 s`. A junction with no real ship has no queue | each junction runs one Poisson arrival process on `junction:<id>`, calibrated by M/D/1 so the **time-averaged depth is `L`** (measured over 10 sim-years: within 2.6 % at every junction, within 1.2 % for `L <= 3`). The mean wait of a phantom-only queue is `Wq = L * s / rho`: 410 s at L = 1, 1031 s at L = 3, 1939 s at L = 6 (`s` = 300 s). A real ship joins at comm range, about 7–12 min before it reaches the nexus. The queue ahead drains during that approach, so its wait *from the nexus* is shorter by up to the approach time | slice 9 (sprint 054) | spec §6.6; golden `intended-break` |
| 2 | Junction fairness | filing-order reservation calendar (Sprint 039): a later filing never moves an earlier filer's slot | strict FIFO by comm-range arrival (spec §6.2). Filing order is only the tie-break for crossings in the same microsecond, earlier filing first (pinned by `simultaneous_comm_arrivals_order_by_filing`). A later filer that arrives first is served first | slice 9 (sprint 054) | spec §6.2; golden `intended-break` |
| 3 | A moon whose artifact row precedes its parent's | skipped (row-order loop in `body_positions`) | placed (parent-chain walk in hv-universe) | slice 7 (sprint 051) | overseer, korg:5307 comment 5536 — correctness fix; no such moon in the artifact as of contract 0.9.0 |
| 4 | `inter_system_distance` (frame method) | rounded to 3 dp inside the universe layer | unrounded in hv-universe; rounding belongs at the API boundary | slice 7 (sprint 051) | overseer, korg:5307 comment 5536 — carried to korg:5317, which must round at the boundary so the wire value matches |
| 5 | Missing data in a filed route | warns and papers over it: an unplaceable body is flown to the star centre, a star with no hyper limit gets a zero-length run-out | refuses the route (`CompileError::Unplaceable` / `NoHyperLimit`), naming what is missing; a command is rejected at receipt | slice 8 (sprint 052) | korg #5301 details, "fix while porting: silent zero fallbacks — make them errors". No golden case had a warning |
| 6 | Repeating routes | a cycle walk on every query (`route/repeat.py`), each junction-crossing cycle's boundary resolved in isolation | the first policy (spec §8): on `route_complete` at the origin the policy files the next cycle at that instant. Layovers keep Python's `sha256("{seed}\|{cycle}\|{stop}")` value, so **junction-free repeating routes match Python on every cycle** (golden: all four sampled cycles of both repeating cases, bit-exact). Diverges only for a repeating route through a junction (its queue wait is live — #1/#2) and in dropping Python's `MAX_CYCLE_WALK` guard | slice 8 (sprint 052) | spec §8; layover source flagged for a ruling on korg:5315 (comment 5539) |
| 7 | Arrived position when the last leg names no body (a route ending at a hyper limit or a terminus) | the last leg *with* a body, resolved in the final system (often an earlier system's body, so the zero fallback) | where the last segment leaves the ship, at rest | slice 8 (sprint 052) | correctness fix; no golden case ends without a body |
| 8 | Aborting a route | `DELETE /fleet/{tp}/route` removes the route; the ship has no location | `route_aborted` truncates the committed route at T and the ship holds there (at a body if it was at rest at one, else at its position at T), reported `arrived`, `idle` (spec §5.4) | slice 8 (sprint 052) | spec §5.4 |
| 9 | A route through a junction | the queue is resolved at query time by the fleet fold; every segment after it is fixed | the route is committed up to the first uncleared junction's open queue and the rest is a **forecast**. The ship joins the live queue at comm range (§6.1) and transits when served. Its route is then recommitted to the next junction (§5.2). A query beyond now inside the open queue holds the ship at the nexus until the forecast transit. Slice 8 left the ship waiting in the queue forever; slice 9 closed that | slice 8 (sprint 052); live since slice 9 (sprint 054) | spec §5.1–§5.3 |
| 10 | Legs after a junction wait | every later segment **shifted** by the wait (`route/plan.py` `_shift`), so intercepts keep their geometry at the wrong instant | **recompiled** from the transit instant: each later intercept is solved against where its target actually is then, so geometry and duration both change | slice 9 (sprint 054) | spec §5.2 ("recompile S's remaining legs") |
| 11 | A junction with `traffic_intensity` null | no queue: transits are instant | a queue with no phantoms. Real ships still serve one `interval(M)` apart. No such junction exists in the artifact (0.10.0) | slice 9 (sprint 054) | spec §6 (one queue per junction) |
| 12 | `queue_position` and the transit ETA | computed per query from resolved transit instants (`queue_ahead`); the ETA is a fixed time | the live queue's index, which changes only at events (§6.5). The transit time is a **forecast** with an `as_of`, refreshed only at the ship's own events (filing, comm arrival, transit) | slice 9 (sprint 054) | spec §5.3, §6.5, §10.4 |
| 13 | A route filed **after** its junction arrival (a backdated `depart_at`, e.g. the live fleet's 1890 and June filings) | the fleet fold resolves the queue at the past arrival, so the ship crossed long ago | the filing is a command applied at receipt; the live queue cannot be joined in the past (§16.7), so the ship queues **now** and the backdated ships are served FIFO one interval apart. Junction-free backdated routes are unaffected (exact in the shadow run) | slice 10 (sprint 055) | spec §2 (commands apply at receipt), §16.7 |
| 14 | `POST /fleet/routes` response for a repeating filing | the route compiled for cycle 1 | the world's current route: for a backdated repeating route, the cycle the policy has reached (e.g. 166) | slice 10 (sprint 055) | follows #6 |
| 15 | `FleetEntry.filed_at` | a naive timestamp (no `Z`), the only one in the API | `Z`-suffixed like every other time | slice 10 (sprint 055) | correctness fix |
| 16 | `?at=` on `GET /fleet/{tp}/route` and `GET /junctions/{id}/queue` | re-resolves the route/queue as of `at` | the route is the current one and the queue is the live one; `at` only labels the queue's `when`. Past state is the event log's, future state the forecast's | slice 10 (sprint 055) | spec §10.4 |
| 17 | `GET /health` | `{status}` | `{status, catching_up, backlog}` (spec §9.3.4); the contract's `HealthOut` allows extra fields | slice 10 (sprint 055) | spec §9.3.4 |
| 18 | The contract itself | `engine/openapi.json` (frozen; `hvsim-openapi --check`) | `contracts/engine-openapi.json`, generated from Rust. Adds `eta_as_of` / `arrival_as_of` / `JunctionQueue.as_of` (forecast instants, §10.4), `HealthOut.instance` (`HVSIM_INSTANCE`), `POST /dev/ui-metrics`, `GET /feed`; `HealthOut` now requires `catching_up`, `backlog` and `instance`; `Phase`/`SegmentKind`/`Frame` are hv-core enums | slice 11 (sprint 056) | overseer, korg:5318 comment 5560 item 1 |

## For slice 10's shadow comparison: junction routes

Routes without a live junction must still match exactly (#1–#12 do not touch
them). For a route through a junction, expect a difference, and report it
rather than fail on it:

- **Where it starts.** The committed prefix (run-out to the nexus, queue start)
  is identical. Everything from the queue on differs.
- **How big.** Per ship the difference is a draw from two different random
  processes, so one route proves nothing. Compare **means over many crossings
  per junction**. Python's mean wait is about `L x 300 s`. Rust's mean wait
  from the nexus is roughly `L * 300 / rho` minus the time the queue drains
  while the ship approaches from comm range, floored at zero:

  | L | Python ≈ | Rust phantom-only Wq | rho |
  |---|---|---|---|
  | 0.5 | 150 s | 243 s | 0.618 |
  | 1 | 300 s | 410 s | 0.732 |
  | 2 | 600 s | 724 s | 0.828 |
  | 3 | 900 s | 1031 s | 0.873 |
  | 6 | 1800 s | 1939 s | 0.928 |

  Rust's per-ship waits are far more spread out (the M/D/1 waiting-time tail),
  so single routes differ by tens of minutes either way. Golden, one route
  each, phantoms on: `wormhole-host-originating-manticore-basilisk` (L = 6)
  waited 1647 s in Rust against Python's 2100 s, arriving 453 s earlier.
  `wormhole-canonical-sol-beowulf-manticore-grayson` waited 61 s against
  1800 s, arriving 1739 s earlier.
- **Downstream.** After the wait, Rust recompiles the later legs (#10), so
  their durations differ slightly from Python's shifted ones. The difference
  is not just the wait.
- **Fairness cases** (`fleet-fairness-*`). Order differs by design (#2).
  Compare only that every ship eventually transits.

## Not differences

- **Route finding** (slice 8). The finder searches a sparse graph — hyper edges
  only into wormhole endpoints and the destination — where Python searched the
  complete graph. By the triangle inequality and the positive per-leg overhead
  the optimum is the same path; all four golden plans match leg for leg.

- **Float results.** On kai every golden float is bit-exact. The parity test
  allows relative 1e-12 only for a host whose libm differs in the last bit.
- **wasm32 (the UI).** hv-core's trig and `ln` come from Rust's own libm there,
  so the browser may differ from the server in the last bit. The rule, from the
  same ruling (carried to korg:5318): **the client never originates a draw or a
  committed value**; anything that must match the server exactly is sent by the
  server.
