# Sprint 043 — wormhole queue and event model spec

Slice 2 of program **korg:5320** (the hv-simulator re-founding), from korg
proposal **#5308**, covering work item **#5299**. Design only — no code. Ran on
kai as karc leg `hv-simulator-62d3df`, overseen.

Output: [`docs/design/event-model-and-junction-queue.md`](../docs/design/event-model-and-junction-queue.md).

## Premise check

| Claim | Verdict |
|---|---|
| #5299: the Sprint 039 reservation calendar lives in `engine/src/hvsim/queue/__init__.py` and `des/model.py` and is to be replaced, not ported | **holds** (calendar at `queue/__init__.py`; `queue_position` drifted to `des/model.py:120-127`) |
| #5299's three open points for Ken | **gone as open points** — all three settled in #5299's comments (N = 2 ls; military control reserved; no treecat seam). Not re-raised. |

## Inputs

Ken's rulings on #5278 (port; queue resolved at arrival; committed prefix +
forecast suffix), #5279 (trajectories over SSE, push on change, build the
knobs to find the wall), #5280 (one global queue drained to now, cheap
forecasts, forward-only clock, log + snapshots, seeded streams, policy as
data) and the two comments on #5299. The current code read for grounding:
`queue/`, `des/`, `route/plan.py`, `contracts/universe-artifact/schema.sql`
(junctions, `transit_model`), the OpenAPI queue schemas, and the review
(`docs/reviews/2026-12-10-review.md` §3.5, §7–§9).

## Decisions taken in the spec

The spec's §14 lists the eight choices Ken did not rule on, so the overseer
can object before slice 9. The ones with visible consequences:

- **Filing-order fairness (Sprint 039, #67) does not survive** — arrival
  order rules, filing order is only the tie-break. This is the redesign Ken
  asked for, stated plainly so nobody mistakes it for a regression.
- **Phantom traffic becomes junction-owned** (a Poisson arrival process whose
  rate is solved from `traffic_intensity` via M/D/1), instead of each real
  ship sampling its own background. Queue depth is an intended parity break.
- **Forecasts refresh only at the owning ship's own events**, keeping pushes
  proportional to events.
- **The portable RNG** is a counter-based SHA-256 stream, to be implemented in
  Python in slice 3 so golden values survive the port.
- No event per segment boundary and no separate `queue_commit` event: the
  queue only carries decision points.

No new point needs Ken.

## What shipped

- `docs/design/event-model-and-junction-queue.md` — event ordering and kinds,
  world state, seeded streams, committed/forecast routes, the junction queue
  (comm-range arrival closed form, FIFO serve, phantom process), reserved
  military/engagement events, the policy seam, the SQLite log + snapshot
  schema and restart catch-up, the SSE wire shapes (committed / open /
  forecast segments), the forward-only clock, the stress knobs and metrics,
  and per-slice acceptance.
