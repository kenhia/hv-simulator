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
| 1 | Junction queue depth | per-ship phantom draw | junction-owned arrival process (spec §6.6) | slice 9 | spec 043; golden marks it `intended-break` |
| 2 | Junction fairness | filing-order reservation calendar | comm-range arrival order (spec §6.2) | slice 9 | spec 043; golden marks it `intended-break` |
| 3 | A moon whose artifact row precedes its parent's | skipped (row-order loop in `body_positions`) | placed (parent-chain walk in hv-universe) | slice 7 (sprint 051) | overseer, korg:5307 comment 5536 — correctness fix; no such moon in the artifact as of contract 0.9.0 |
| 4 | `inter_system_distance` (frame method) | rounded to 3 dp inside the universe layer | unrounded in hv-universe; rounding belongs at the API boundary | slice 7 (sprint 051) | overseer, korg:5307 comment 5536 — carried to korg:5317, which must round at the boundary so the wire value matches |
| 5 | Missing data in a filed route | warns and papers over it: an unplaceable body is flown to the star centre, a star with no hyper limit gets a zero-length run-out | refuses the route (`CompileError::Unplaceable` / `NoHyperLimit`), naming what is missing; a command is rejected at receipt | slice 8 (sprint 052) | korg #5301 details, "fix while porting: silent zero fallbacks — make them errors". No golden case had a warning |
| 6 | Repeating routes | a cycle walk on every query (`route/repeat.py`), each junction-crossing cycle's boundary resolved in isolation | the first policy (spec §8): on `route_complete` at the origin the policy files the next cycle at that instant. Layovers keep Python's `sha256("{seed}\|{cycle}\|{stop}")` value, so **junction-free repeating routes match Python on every cycle** (golden: all four sampled cycles of both repeating cases, bit-exact). Diverges only for a repeating route through a junction (its queue wait is live — #1/#2) and in dropping Python's `MAX_CYCLE_WALK` guard | slice 8 (sprint 052) | spec §8; layover source flagged for a ruling on korg:5315 (comment 5539) |
| 7 | Arrived position when the last leg names no body (a route ending at a hyper limit or a terminus) | the last leg *with* a body, resolved in the final system (often an earlier system's body, so the zero fallback) | where the last segment leaves the ship, at rest | slice 8 (sprint 052) | correctness fix; no golden case ends without a body |
| 8 | Aborting a route | `DELETE /fleet/{tp}/route` removes the route; the ship has no location | `route_aborted` truncates the committed route at T and the ship holds there (at a body if it was at rest at one, else at its position at T), reported `arrived`, `idle` (spec §5.4) | slice 8 (sprint 052) | spec §5.4 |
| 9 | A route through a junction, before slice 9 | the queue is resolved at query time by the fleet fold | the route is committed up to the open queue segment; the ship waits there (`queued`, no ETA); later legs are a forecast at zero wait. Python's arrival minus Rust's provisional one is exactly the phantom wait in every golden case (1800 s, 2100 s, 4500 s, 3900 s, 5100 s) | slice 8 (sprint 052) | spec §5.1; covered by #1/#2 once slice 9 lands |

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
