# Event model and the arrival-resolved junction queue

Status: **spec, for sign-off before slice 8** (program korg:5320, proposal
korg:5308, work item korg:5299). Written in Sprint 043. No code ships with it.

This document is what the Rust port builds from:

- **slice 8** (korg:5315, `hv-sim`) builds the event queue, the log and the
  route compiler's committed/forecast split (§2–§5, §8, §9);
- **slice 9** (korg:5316) builds the live junction queue on top (§6, §7);
- **slice 10** (korg:5317, `hv-engine`) builds the push feed, persistence and
  the stress knobs (§10–§12);
- **slice 11** (korg:5318) builds the UI client that reads §10's wire shapes.

Every decision below traces to one of Ken's recorded rulings. They are not
re-opened here; this document only makes them buildable:

| Ruling | Where recorded | What it fixes |
|---|---|---|
| Port to Rust; queue redesigned and built only in Rust; Sprint 039 calendar not ported | korg:5278 comment | §6 replaces `engine/src/hvsim/queue/` |
| Queue position resolved at comm-range arrival; route = committed prefix + forecast suffix | korg:5278 comment | §5, §6 |
| Send trajectories not positions; push on change; downstream of a junction drawn as forecast; SSE; JSON; whole feed | korg:5279 comment | §10 |
| Build the means to find the wall (ship-count and clock-rate knobs, engine and UI metrics) | korg:5279 comment | §12 |
| One global event queue drained to now by a background task; forecasts are cheap estimates; clock only moves forward; log + snapshots in SQLite; seeded per-ship/per-junction streams; automation = policy as data | korg:5280 comment | §2–§4, §8, §9, §11 |
| N = 2 light-seconds | korg:5299 comment 1 | §6.1 |
| Military priority/pause/clear only by the junction controller's navy or its alliance; reserved, not built until combat | korg:5299 comment 1 | §7 |
| No treecat runtime seam; reserve an `engaged` state released by an outcome event | korg:5299 comment 2 | §7.4 |

Words used precisely below: **sim time** is the `SimClock`'s time (the only
time source; `now()` is never read in domain code); **wall time** is the
host's. A **command** is an input from outside the simulation (HTTP, a
policy, later combat). An **event** is a fact the engine has applied.

---

## 1. What changes, in one paragraph

Today a ship's whole future is fixed at filing: `compile_route` emits every
segment, and the only open-ended one (`wormhole_queue`) is closed by a fold
over the whole fleet, in filing order, re-run on every query
(`queue/__init__.py`, `api/app.py` `resolved_fleet`). After this spec, a
route is compiled **once**, up to and including its first unresolved
junction; everything after that junction is a **forecast**. The engine runs
**one** persistent, time-ordered event queue, drained up to sim-now by one
background task. When a ship crosses 2 light-seconds from a junction nexus,
an event fires and the ship takes its place in that junction's live queue;
when it reaches the head and transits, the next stretch of its route becomes
committed. Every applied event is appended to a SQLite log, clients are told
about it over SSE, and nothing happens between events — motion is still
closed-form, there is still no per-tick physics.

What is **unchanged**: kinematics, ephemeris, segment math, the hyper band
model, route finding, the transponder identity. The "no physics tick" rule
holds. What the review called "not a DES" (`des/core.py` rebuilding a heap
per query) is retired by §2.

---

## 2. The event queue

### 2.1 Time and ordering

- Sim time is an **`i64` count of microseconds since 1970-01-01T00:00:00Z**
  (UTC, no leap seconds). Python's `datetime` already carries microseconds,
  so the parity harness compares exactly. Floats never order events.
- Every event carries a **sort key**, compared lexicographically:

  ```
  (t_us, kind_rank, tie_key, seq)
  ```

  - `t_us` — when the event is due.
  - `kind_rank` — the fixed rank in §2.3, so at one instant the effects
    always apply in the same order.
  - `tie_key` — a deterministic per-kind key (§2.4) for two events of the
    same kind at the same microsecond.
  - `seq` — the **global sequence number**, `u64`, assigned when the event
    is *scheduled*, strictly increasing, never reused. Last resort only: by
    construction `tie_key` already separates every pair that matters, but
    `seq` makes the order total.
- The applied log carries a second number, `log_seq` (§9), assigned when the
  event is *applied*. The two orders are different things:
  - the **sort key orders the pending heap** — it decides which due event the
    drain applies next;
  - **`log_seq` is application order**, and it is the **only order replay
    uses**.

  They usually agree but need not. A command stamped `t_us = now` is pushed
  after events at that same microsecond may already have been applied, even
  though its rank is lower; and applying an event can schedule another at its
  own `t_us` (§8: a rank-1 `route_filed` scheduled while applying a rank-6
  `route_complete`), which is applied after it. Neither is an error.
  **Determinism rests on replaying the log in `log_seq` order**, never on
  `log_seq` matching the sort key. `seq` is how a pending event is named
  before it is applied.

### 2.2 The drain

One background task owns the queue. Loop:

1. `now = clock.now()`.
2. While the head's `t_us <= now`: pop it, **re-validate** it (§2.5), apply
   it (a pure function of world state + event → new world state + the events
   it schedules + the changes it emits), append it to the log, and buffer its
   changes for the feed (§10).
3. Flush buffered changes to subscribers (one SSE message per applied event,
   coalesced only in catch-up, §9.3).
4. Sleep until the head's `t_us` converted to wall time at the current rate,
   or until woken by a command or a clock change. Cap the sleep (1 s wall) so
   a missed wake costs at most a second of latency, never correctness.

The task **never processes an event whose `t_us > now`** (ruling 5280.1: up
to now, never beyond). Queries about sim time T:

- `T <= now`: answered from committed state (the past and present are fact).
- `T > now`: answered from committed segments plus forecast segments, and the
  response says so (§5.3). The engine never simulates forward on a copy of
  the world (ruling 5280.2).

Commands are applied **through** the queue, not beside it: an HTTP command is
stamped `t_us = now` at receipt and pushed; the drain applies it in order. So
there is exactly one writer of world state, and a command and an event due at
the same microsecond have a defined order (§2.3).

### 2.3 Event kinds

The closed set. Rank is the `kind_rank` tie-break at one instant: lower
applies first, **among events pending at the same instant** (§2.1: rank
orders the heap, not the log). The principle: outside commands first, so an
order already pending at T applies before the scheduled events due at T;
then things that free capacity, then things that consume it, then
bookkeeping. A command that *arrives* at T after the drain has applied T's
events applies after them, and the log records it that way.

| Rank | Kind | Source | Built in | Effect |
|---|---|---|---|---|
| 0 | `clock_set` | command | slice 8 | Change rate (forward-only; §11). Logged so replay reproduces the wall→sim mapping. |
| 1 | `route_filed` | command / policy | slice 8 | Compile the committed prefix (§5), schedule its next decision event. |
| 1 | `route_aborted` | command | slice 8 | Truncate the route at T; ship holds where it is (§5.4). Removes any queue entry. |
| 2 | `junction_order` | command | **reserved** (§7) | `pause` / `resume` / `clear` at a junction. |
| 2 | `priority_claim` | command | **reserved** (§7) | Move a qualifying military ship to the front. |
| 2 | `engaged` / `engagement_outcome` | combat | **reserved** (§7.4) | Suspend / release a ship's route. |
| 3 | `junction_free` | scheduled | slice 9 | The interval after the last transit has elapsed; serve the head (§6.4). |
| 4 | `transit_start` | scheduled | slice 9 | Head ship transits; commits its next stretch (§5.2); schedules `junction_free`. |
| 5 | `comm_arrival` | scheduled | slice 9 | Ship crosses N of a nexus; enters the queue (§6.1). |
| 5 | `phantom_arrival` | scheduled | slice 9 | A background ship enters the queue (§6.6). |
| 6 | `route_complete` | scheduled | slice 8 | Last segment ends; the ship's policy (if any) files its next route (§8). |

Two deliberate omissions:

- **No event per segment boundary.** A boundary that decides nothing (end of
  a run-out, start of a cruise) is already in the segments the client holds;
  firing it would cost events and push nothing. The DES "events" of Sprint 013
  are an evaluation detail of `state(T)`, not entries in this queue.
- **No separate `queue_commit` event.** The work item lists it; it is the
  *effect* of `comm_arrival` (the ship's place is fixed when it arrives), and
  it is emitted as the `queue_joined` change on the wire (§10.3). One event,
  one log row.

### 2.4 Tie keys

| Kind | `tie_key` | Why |
|---|---|---|
| commands (`clock_set`, `route_filed`, `route_aborted`, orders) | receipt order (`seq`) | Commands arrive serially; first received, first applied. |
| `comm_arrival` | `(route_filed_log_seq, transponder)` | Two real ships crossing N in the same microsecond: the earlier-**filed** route goes first. Deterministic, and it keeps the one fairness intuition Sprint 039 encoded, now only as a tie-break. Transponder breaks a tie only within a single filing (never happens today, defined anyway). |
| `phantom_arrival` vs `comm_arrival` at one instant | rank equal, so `tie_key`: phantom sorts **after** every real ship (`(u64::MAX, junction_id, n)`) | A real ship never loses its place to a draw from a random stream. |
| `junction_free`, `transit_start` | `junction_id` | One per junction at a time; the key only orders different junctions, whose effects commute anyway. |
| `route_complete` | `transponder` | Policies of two ships finishing together see each other's prior results in a fixed order. |

### 2.5 Stale events

A scheduled event can be overtaken: a route aborted before its ship reached
N, a junction cleared before `transit_start`. The queue does **not** support
removal. Instead every scheduled event carries the **generation** of the
thing it acts on (`route_gen` for ship events, `junction_gen` for junction
events), and the drain drops an event whose generation no longer matches.
Dropped events are not logged. Generations are part of world state and so of
the snapshot.

---

## 3. World state

What the drain reads and writes. Everything here is in the snapshot (§9.2);
everything not here is derived from the artifact.

- **clock**: `epoch_wall`, `epoch_sim_us`, `rate` (forward-only, `rate >= 0`).
- **per ship** (keyed by transponder):
  - `route_gen` (`u64`)
  - the filed route document (planner JSON, as today) and its `route_filed`
    `log_seq`
  - `committed`: the ordered committed segments (§5)
  - `cursor`: index of the first junction not yet cleared (where the forecast
    starts)
  - `state`: `idle | underway | queued | engaged` (`engaged` reserved)
  - `rng_draws`: draw counter of the ship's stream (§4)
  - `policy`: optional policy reference + its state blob (§8)
- **per junction** (keyed by junction id):
  - `junction_gen`
  - `queue`: ordered entries `{entrant, mass_t, arrived_us, priority}` where
    `entrant` is a transponder or `phantom:<n>`
  - `busy_until_us`: end of the interval of the last transit (§6.3), or none
  - `paused` (reserved; always false until §7 is built)
  - `rng_draws`: draw counter of the junction's stream
  - `next_phantom_us`: the pending phantom arrival
- **event queue**: the pending heap, `next_seq`, `next_log_seq`.

---

## 4. Seeded randomness

All randomness comes from **counter-based streams**, so a draw is a pure
function of `(world_seed, stream, n)` and replay never depends on how many
draws a different stream made. This is also the "portable generator" the
review asked for (§7, *One known parity break*): it must be implemented
**in Python first** (slice 3, korg:5297) so the golden values survive the
port.

```
world_seed : u64                          -- one per world; default 0x484F4E52 ("HONR")
stream     : "ship:<transponder>" | "junction:<junction_id>"
draw n     : u64 = first 8 bytes, big-endian, of SHA-256("{world_seed}|{stream}|{n}")
uniform    : f64 = (draw >> 11) * 2^-53                       -- [0, 1)
normal     : Box–Muller on uniforms n, n+1 (consumes 2)       -- cos branch only
exponential: -ln(1 - uniform)
```

As implemented (slice 3, `engine/src/hvsim/rng.py`, pinned by
`engine/tests/test_rng.py`): the Box–Muller radius is
`sqrt(-2 ln(1 - u1)) * cos(2 pi u2)` — `1 - u1` rather than `u1`, so a zero
draw cannot reach `ln(0)`, matching the exponential. A port must use the same
form. Until the junction-owned phantom process (§6.6) exists, the Python
engine still samples phantom traffic per real ship, on stream
`"junction:<junction_id>/ship:<transponder>"`; that stream name dies with the
per-ship model and is part of the queue-depth intended break.

SHA-256 is chosen over a faster mixer because both languages have it in the
standard toolset, the layover hash already uses it (`route/repeat.py`), and
the event rate (§12) makes speed irrelevant. Each stream's counter `n` is
world state; a draw increments it.

Which stream owns which draw:

- **junction stream**: phantom inter-arrival gaps and phantom masses (§6.6).
- **ship stream**: layover lengths (today's `hash(seed, cycle, stop)` for
  repeating routes becomes this ship's stream), and every policy decision
  (§8).

---

## 5. Routes: committed prefix, forecast suffix

### 5.1 The split

A filed route is a sequence of legs (`nspace` / `hyper` / `wormhole`), as
today. Compile it as today, but stop committing at the **first wormhole leg
whose junction the ship has not yet cleared**:

- **Committed** = every segment up to and including the run-out to that
  junction's nexus (`wormhole_queue`'s predecessor). These segments have
  fixed absolute times and never change unless the route is aborted.
- **The queue segment** = `wormhole_queue` at the nexus, `t_start` fixed,
  `t_end` **open** (unknown until `transit_start`).
- **Forecast** = everything after: the `wormhole_transit` and all later
  legs, compiled as if the queue wait were the forecast wait (§5.3).

A route with no wormhole leg is committed whole at filing. That is every
route that exists today except Manticore/Erewhon traffic.

### 5.2 Advancing the split

On `transit_start` at junction J for ship S:

1. Close S's `wormhole_queue` segment at `t_us`.
2. Recompile S's remaining legs from `(t_us, J's far side)`. Commit through
   the run-out to the **next** uncleared junction, exactly as §5.1; the rest
   is forecast again.
3. Schedule S's next decision event: the next `comm_arrival` (§6.1), or
   `route_complete` if no junction remains.
4. Emit `route_changed` (§10.3) with the new committed and forecast segments.

Because a ship's arrival at junction 2 is scheduled only when it clears
junction 1, the "upstream dependency" problem the review raised is solved by
time order and nothing else (ruling 5280.1).

### 5.3 The forecast rule

The forecast wait at junction J, computed **at the moment a forecast is
produced** (filing, or each §5.2 step), is the wait implied by J's queue as
it stands then (ruling 5280.2):

```
forecast_wait(J, at) = max(0, busy_until_us - at)
                     + Σ interval(mass_i) for every entry currently in J's queue
                     (+ 0 if J.paused: a paused junction forecasts as if resumed)
```

with `interval(M) = max(tau(M), buffer_normal_s)` (§6.3). No phantom
arrivals are projected; the queue "as it stands" is what it is. Junctions
beyond the first uncleared one use the same rule against their current
queues. The engine does **not** recompute forecasts when another ship's
event changes a queue it will reach later; a forecast is refreshed only at
the owning ship's own events (filing, `comm_arrival`, `transit_start`). This
keeps pushes proportional to a ship's own events. Each forecast carries
`as_of_us` so a client knows how old it is.

A query or a client evaluating a time inside the queue segment
(`t > queue.t_start`, `t_end` open) treats the ship as **holding at the
nexus** until `queue.t_start + forecast_wait`.

### 5.4 Abort and hold

`route_aborted` at T: truncate committed segments at T. If the ship is in
motion, it holds the **position it reaches** under a closed-form stop
(today: the position at T, velocity zeroed — the same simplification the
engine already makes for an at-origin guard; a realistic decel-to-stop is a
later segment kind, not this spec). Remove it from any queue. State becomes
`idle`. Re-routing a moving ship stays deferred, as it is today.

---

## 6. The junction queue

Replaces `engine/src/hvsim/queue/` (Sprint 019/039). The reservation
calendar, first-fit booking and filing-order fold are **not ported**
(ruling 5278.4). There is one queue per junction — the constraint is the
nexus destabilising, which every terminus shares — as today.

### 6.1 Comm-range arrival

N = **2 light-seconds** = 599 584 916 m (ruling, korg:5299). Stored as a new
column `transit_model.comm_range_ls REAL NOT NULL` (contract minor bump in
slice 8), so it is data, not a constant; per-junction override is not
needed and not specified.

The arrival time is **closed-form from the committed trajectory**. The nexus
is a fixed point in the host system's heliocentric frame (Sprint 037), and
the run-out to it is a straight-line accel/[coast]/decel profile ending at
rest at the nexus, so distance to the nexus is monotone decreasing and:

- if N ≤ decel distance `d_dec = v_peak² / (2a)`:
  `t_cross = t_end - sqrt(2N / a)`
- else if the profile has a coast phase and N ≤ `d_dec + d_coast`:
  `t_cross = t_coast_end - (N - d_dec) / v_peak`
- else (N inside the accel phase, or the run-out starts within N):
  `t_cross` from the accel-phase quadratic, or `t_start` of the run-out if it
  starts inside N.

A ship that **starts** within N — it arrived at this nexus by a previous
transit through the same junction and continues straight through (Sprint 037
skips the run-out) — arrives at the `transit_start` time that put it there.

Non-host termini: a ship transiting *from* a terminus enters the same queue;
its arrival point is the terminus entry point, which is not yet modelled
(korg #77, deferred). Until it is, its `comm_arrival` is the end of its
approach segment, and it holds where it does today (system centre). This is
a known approximation, carried over, not introduced here.

### 6.2 Order

Strict arrival order: `comm_arrival` appends to the tail. The sort key (§2.1,
§2.4) fixes simultaneous arrivals. Priority (§7.2) is the only thing that
reorders, and it is reserved.

Consequence to state plainly: Sprint 039's guarantee — *a route filed later
can never push an earlier filer's slot or ETA* — **does not survive**. A ship
filed later that physically arrives first is served first. That is the
redesign (ruling 5278.4); filing order survives only as the tie-break.

### 6.3 Service interval

Unchanged physics, from the artifact's `transit_model`:

```
tau(M)      = coeff_a * sqrt(M) + coeff_b * M^2      (M in tons)
interval(M) = max(tau(M), buffer_normal_s)           (normal: 300 s)
```

`M` is the ship's effective mass (`Universe.effective_ship`), or
`DEFAULT_SHIP_MASS_T = 3.0e6` where a hull has none, exactly as today.
`buffer_emergency_s` is selected only by a reserved emergency posture (§7.3).

### 6.4 Serving the head

The junction serves when both hold: it is **free** (`busy_until_us` passed)
and the head is **ready**. A real ship is ready when it is physically at the
nexus (its run-out has ended, `head_ready_us` = the run-out's `t_end`). A
**phantom is ready on arrival** — it has no run-out, so its `head_ready_us` is
its `phantom_arrival` time.
Strict FIFO: if the head is free-but-not-ready, the junction waits for it;
nothing overtakes. The gap is short — a ship at 250 g covers the last 2
light-seconds in about 12 minutes — and overtaking would make the order
depend on deceleration profiles rather than arrival, which is the opposite of
the ruling.

The consequence, intended under strict FIFO (§14.1): a real ship that reaches
the head **before** it reaches the nexus holds the junction **idle** for the
rest of its approach, and any phantom arriving meanwhile waits behind it.
Phantom throughput is therefore slightly lower on a junction with real
traffic than §6.6's M/D/1 figure, by at most one approach (~12 min) per real
ship that finds the queue nearly empty. That is accepted: the alternative is
overtaking.

Mechanically, after any queue change (arrival, transit, order) the junction
computes `serve_at = max(busy_until_us, head_ready_us)` and, if it has no
pending `transit_start` for that head and generation, schedules one at
`serve_at`. `transit_start` pops the head, sets `busy_until_us = t +
interval(M)`, schedules `junction_free` at that time, and (for a real ship)
runs §5.2. `junction_free` just re-runs the serve check. Phantom heads
transit the same way, with no route to advance.

The ship's own `wormhole_transit` segment is, as today, instantaneous
translation plus `buffer_normal_s` clearing the far terminus.

### 6.5 Holding while queued

Every queued real ship holds **at rest at the nexus point** in the host
frame (as Sprint 037 does). Closed-form between events: position constant,
velocity zero. Co-located ships are the UI's problem to fan out (it already
does this for ships at rest at a planet, Sprint 032). No holding pattern is
modelled; it would add segments and events and buy nothing the clock cares
about.

Position in the queue at time t is no longer computed from a list of future
transit-open instants (`des/model.py` `queue_position`); it is the entry's
index in the live queue, and it changes only at events. The `/fleet` and
`/junctions/{id}/queue` answers read it directly.

### 6.6 Phantom traffic

Today each real ship draws its *own* Poisson(phantom) ahead of itself on
arrival, so two ships at one junction see unrelated backgrounds and a junction
with no real ship has no queue. Replace that with **junction-owned background
ships that enter the same queue** (work item: *how seeded background ships
enter the same queue*):

- Each junction with `traffic_intensity = L > 0` runs a Poisson arrival
  process on its own stream. `L` keeps its meaning — the mean queue depth a
  ship expects to find — via the M/D/1 relation with service time
  `s = buffer_normal_s` (why the buffer is exact enough is below):

  ```
  L = rho^2 / (2 (1 - rho))   =>   rho = -L + sqrt(L^2 + 2L)
  lambda = rho / s            (phantom arrivals per second)
  ```

  (L = 3 → rho ≈ 0.873 → one phantom per ~5.7 minutes at 300 s service;
  rho < 1 always, so the queue is stable.)

  **Why `s = buffer_normal_s` and not the mean of `interval(M)`.** The
  service actually applied is `interval(M) = max(tau(M), buffer_normal_s)`
  over the phantom mass draw. With the artifact's values (contract v0.6.0, unchanged in v0.7.0:
  `coeff_a = 0.01684`, `coeff_b = 6.9e-13`, `buffer_normal_s = 300`), `tau`
  reaches the buffer only at **M ≈ 1.82e7 t**. The phantom mass is lognormal
  with median 3.0e6 t and sigma 0.6, so that is z ≈ 3.0: **P(tau > buffer)
  ≈ 0.13 %**. Over the distribution: median `tau` ≈ 35 s, 99th percentile ≈
  160 s, and **E[interval(M)] = 300.16 s** against 300 s. At L = 3 that
  moves utilisation from 0.8730 to 0.8734, and the M/G/1 mean depth (using
  the second moment of `interval`) is **3.016** against a target of 3 —
  half a percent. So `s = buffer_normal_s` is used as is. If `coeff_a`,
  `coeff_b`, the buffer or the phantom mass parameters change, redo this
  check; if E[interval(M)] moves more than ~1 % above the buffer, switch `s`
  to that mean (one quadrature at load, no other change).
- `phantom_arrival` at t draws a mass (lognormal, median 3.0e6 t, sigma 0.6
  — today's parameters, drawn from the junction stream), appends a
  `phantom:<n>` entry, and schedules the next arrival at
  `t + exponential / lambda`.
- Phantom entries are served by §6.4 like anyone else and interleave with
  real ships in arrival order (real first on an exact tie, §2.4).

**Fidelity.** Phantom traffic is the one place two fidelity levels are safe
(ruling 5278: the seeded generator yields the same ships either way). The
spec builds only the full one — phantom arrivals are ordinary events. It
reserves the cheap one as a later perf lever: a junction with no real ship
queued or inbound may skip phantom events and, when a real ship next reaches
N, fast-forward its stream (draws are counter-based, §4) to reconstruct the
queue it would have had. Not built until §12 shows phantom events are the
wall.

Today's per-ship draw and this process give different depths; the parity
harness (slice 3) must treat junction queue depth as an intended break, not a
regression.

---

## 7. Reserved: military control, emergency posture, engagement

Ruling (korg:5299): designed now, **not built until combat exists**. Nothing
issues these events before then; the API returns `501` for them.

### 7.1 Authority

A ship S may issue a junction order or priority claim at junction J iff:

- S is a **military** hull — the warship rule the compiler already applies
  (`tools/hvsim-data/hvsim_data/compile.py` `is_warship`, unified in Sprint
  042) — and
- S's affiliation nation is J's **controller**, or is in the same
  **alliance** as J's controller.

Data this needs, added to the artifact when §7 is built (contract minor
bump then, not now):

- `wormhole_junctions.controller_nation_id` — defaults at compile time to
  the host system's `star_nation_id`; overridable in data where canon says
  otherwise.
- `alliances(id, name, canon)` + `alliance_members(alliance_id, nation_id,
  from_pd, to_pd)` — membership is era-bounded (the Manticoran Alliance
  changes over the books).
- Ship affiliation already exists (`ship_classes.affiliation_nation_id`).

### 7.2 Priority claim

`priority_claim(S, J)`: S must already be queued at J. S moves to the front,
**behind any earlier priority claimants** (FIFO among the military). It does
not interrupt a transit in progress or the interval after it. Every ship it
passes has its forecast refreshed and gets a `queue_changed` push.

### 7.3 Junction orders

- `pause(J)`: `paused = true`. No `transit_start` is scheduled while paused;
  arrivals still join. Forecasts at a paused junction are computed as if it
  resumed now (§5.3) and the wire marks the junction paused.
- `resume(J)`: `paused = false`; re-run §6.4.
- `clear(J)`: every non-qualifying entry is removed; each such real ship gets
  `route_aborted` semantics (§5.4) at the nexus — holding there, `idle`, for
  its owner or policy to re-file. Phantom entries are dropped. `junction_gen`
  increments, voiding scheduled junction events.
- `posture(J, normal | emergency)`: selects `buffer_normal_s` or
  `buffer_emergency_s` for subsequent intervals. Reserved with the rest.

### 7.4 Engagement

No runtime seam to treecat (korg:5299 comment 2). Reserved for in-sim
combat, and the same mechanism a later treecat integration would use:

- `engaged(S, at)`: S's route is suspended — committed segments truncated at
  `at`, S holds at its position, `state = engaged`, removed from any queue
  (it loses its place; re-joining is a new arrival).
- `engagement_outcome(S, at, outcome)` where outcome is `resume` (recompile
  the remaining legs from the hold point), `diverted(route)` (file the given
  route), or `destroyed` (ship leaves the world). Stamped with the sim time
  the result arrives.

---

## 8. Policies (seam only)

Ruling 5280.5: automation is a policy attached to a ship, written as data.
This spec fixes only the seam slice 12 (korg:5319) plugs into:

- `route_complete(S)` looks up S's `policy`. None → `idle`. Otherwise the
  policy is a pure function `(policy_state, world view, ship stream) →
  (route document | none, new policy_state)`; a returned route is applied as
  a `route_filed` at the same `t_us`. It is scheduled, not applied inline:
  rank 1 sorts it ahead of whatever is *still pending* at that instant, but
  it is applied after the `route_complete` that produced it and after
  anything already applied at that `t_us` — `log_seq` records that order,
  and replay follows `log_seq` (§2.1).
- Today's **repeating routes** become the first policy: on completion at the
  origin, file the next cycle; layovers draw from the ship stream. This
  removes the cycle walk (`route/repeat.py`) and its boundary jump
  (review §3.4, E2) once ported. The `hvsim.repeating-route/v1` document
  stays the policy's data.

---

## 9. Persistence

SQLite, in the engine's existing database file (WAL mode). The artifact
stays a separate read-only file.

### 9.1 Schema

```sql
-- One row per applied event, append-only. The log is the source of truth.
CREATE TABLE event_log (
    log_seq     INTEGER PRIMARY KEY,          -- application order (§2.1)
    seq         INTEGER NOT NULL UNIQUE,      -- scheduling id
    t_us        INTEGER NOT NULL,             -- sim time, µs since Unix epoch
    kind        TEXT    NOT NULL,             -- §2.3
    ship        TEXT,                         -- transponder, if any
    junction    TEXT,                         -- junction id, if any
    payload     TEXT    NOT NULL,             -- JSON: the event's inputs + its result
    wall_applied TEXT   NOT NULL              -- ISO-8601 wall time, diagnostics only
);
CREATE INDEX idx_event_log_t     ON event_log(t_us);
CREATE INDEX idx_event_log_ship  ON event_log(ship, log_seq);

-- Periodic full snapshots of §3 world state, including the pending heap.
CREATE TABLE snapshot (
    log_seq     INTEGER PRIMARY KEY,          -- state AFTER applying this log_seq
    t_us        INTEGER NOT NULL,
    format      INTEGER NOT NULL,             -- snapshot format version
    artifact_version TEXT NOT NULL,           -- schema_meta.version it was taken against
    world_seed  INTEGER NOT NULL,
    state       BLOB    NOT NULL,             -- JSON, zstd-compressed
    wall_taken  TEXT    NOT NULL
);

CREATE TABLE engine_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- keys: world_seed, created_wall, last_wall_seen
```

The existing `RouteRow` table is superseded by the log (a `route_filed`
payload carries the filed document) and the snapshot; it is not ported.

`payload` carries enough to **re-apply** the event without the artifact
changing under it: for `route_filed`, the document; for `comm_arrival`, the
mass used; for `phantom_arrival`, the drawn mass and the draw index; for
`transit_start`, the interval used.

### 9.2 Snapshots

Taken by the drain task between events, every **10 000 applied events or 1
hour of wall time**, whichever first, and on clean shutdown. Keep the latest
3. A snapshot is written in one transaction with the log rows it covers, so
a snapshot never refers to a `log_seq` that is not on disk.

The log is never truncated by this spec. At the §12 design load (~1 event/s)
it grows ~30 M rows a year — tens of GB; pruning below the oldest retained
snapshot is a later perf problem, saved on purpose.

### 9.3 Restart and backlog catch-up

1. Load the newest snapshot whose `artifact_version` matches the loaded
   artifact. If none matches, refuse to start (a contract change needs a
   migration, decided then).
2. Replay log rows with `log_seq >` the snapshot's, applying each payload.
   Replay is verification too: re-derived results must equal the logged
   result, else stop with the first mismatch (determinism broke).
3. The clock resumes from `last_wall_seen` mapping: sim-now jumps to what the
   clock says now. The drain then works through every event due in the gap
   (ruling 5280.3: after downtime the engine works through the backlog).
4. During catch-up the feed accepts connections but sends **one snapshot
   when caught up**, not one message per backlog event; `GET /health` reports
   `catching_up: true` with the backlog depth.

A week down at 10 000 ships (~600 k events) replays in well under a minute
at the expected per-event cost; §12's metrics measure that, not this
document.

---

## 10. The wire

Ruling 5279: trajectories not positions, push on change, SSE, JSON, whole
feed. Commands stay ordinary HTTP. Times on the wire are ISO-8601 strings
(as the API uses today) **and** `*_us` integers where a client does
arithmetic — the integer is authoritative.

### 10.1 Segment

Every segment the engine sends, committed or forecast, has one shape:

```json
{
  "seq": 3,
  "kind": "hyper_cruise",
  "status": "committed",
  "t_start": "2026-12-11T20:00:00Z", "t_start_us": 1797019200000000,
  "t_end":   "2026-12-13T04:12:00Z", "t_end_us":   1797135120000000,
  "frame": "galactic",
  "system": null,
  "motion": { "...": "kind-specific closed-form parameters (slice 8 fixes the field list per kind)" }
}
```

- `status` is **`committed`**, **`open`** (the queue segment: `t_end` is
  `null`, the ship holds at the nexus until a `transit_start` push) or
  **`forecast`**.
- A **forecast** segment additionally carries:

  ```json
  "forecast": {
    "as_of": "2026-12-11T20:31:00Z", "as_of_us": 1797021060000000,
    "basis_junction": "manticore-junction",
    "assumed_wait_s": 1740
  }
  ```

  `basis_junction` is the first uncleared junction whose assumed wait shifted
  this segment; `assumed_wait_s` is the §5.3 value used for it.
- A route payload is `{ "transponder", "route_gen", "segments": [...] }`,
  segments in order: committed, then at most one open, then forecast.
  Clients draw forecast segments distinctly (ruling 5279) — the style is
  slice 11's.

### 10.2 Snapshot on connect

`GET /feed` (SSE). First message `event: snapshot`:

```json
{
  "log_seq": 812345,
  "clock": { "epoch_wall": "...", "epoch_sim_us": 0, "rate": 1.0 },
  "universe_version": "0.7.0",
  "ships": [ { "transponder": "...", "state": "queued", "route_gen": 4, "segments": [...] } ],
  "junctions": [ { "id": "...", "paused": false, "busy_until_us": null,
                   "queue": [ { "entrant": "1.12.3", "position": 1, "arrived_us": 0 } ] } ]
}
```

Static universe data (orbital elements, systems) is fetched once over the
existing HTTP endpoints, not repeated per connect.

### 10.3 Changes

Each subsequent message is one applied event, `id: <log_seq>` (so a client
can reconnect with `Last-Event-ID` and receive the missed changes if they are
still within the retained window, else a fresh snapshot):

| SSE `event:` | Sent on | Data |
|---|---|---|
| `clock` | `clock_set` | new clock |
| `route_changed` | `route_filed`, `transit_start`, `route_complete` (+ policy filing), `route_aborted` | full route payload (§10.1) |
| `queue_joined` | `comm_arrival`, `phantom_arrival` | `{junction, entrant, position, forecast_transit_us}` |
| `queue_changed` | `transit_start`, reserved orders | `{junction, queue: [...]}` — the whole queue, it is short |
| `junction_state` | `junction_free`, reserved orders | `{junction, busy_until_us, paused}` |

One message per event, never per ship per tick. The feed is the whole world
at first (ruling 5279); region scoping is the deferred first lever.

### 10.4 HTTP

Existing read endpoints keep their shapes where they can and change where the
model did: `QueuePosition.transit_eta` becomes a forecast with `as_of`
(it is no longer a resolved time); `JunctionQueue.entries` become the live
queue (`position` from §6.5). Slice 4 (korg:5298) owns the single API
contract; this spec feeds it these deltas. New command endpoints for §7 are
reserved and return 501.

---

## 11. Clock

Forward only (ruling 5280.3). `PUT /clock` (dev-gated, as today) may set
`rate >= 0` and may **jump forward**; a jump is just a rate change in
disguise — the drain processes everything in the skipped interval before it
answers anything at the new now. A request to move backwards is refused.
Rewind is a UI replay over `event_log`, later, if wanted. `rate = 0`
(frozen, Sprint 025) stays valid.

---

## 12. Finding the wall on purpose

Ken's stated goal (korg:5279): push the sim until the UI is sluggish or the
host is spending too many cycles, then enjoy fixing it. So the engine builds
**knobs** and **meters**, not optimisations.

### 12.1 Knobs

| Knob | Where | Effect |
|---|---|---|
| Clock rate | `PUT /clock` (dev) | Multiplies event rate; the main lever. |
| Synthetic ship count | `POST /dev/synthetic {count, seed, mix}` (dev-gated) | Files `count` generated ships on repeating-route policies between built systems, transponders in a reserved synthetic nation code, drawn from a dedicated `synthetic:<seed>` stream so a load test is reproducible. `DELETE /dev/synthetic` removes them (aborts + drops). |
| Phantom intensity scale | `POST /dev/phantom-scale {factor}` (dev) | Multiplies every junction's `L` without touching the artifact. |
| Feed scope | none yet | The deferred region filter (korg:5279); listed so the meter that would trigger it exists. |

Design load to keep in mind, not to optimise for: 10 000 ships × ~10
events/day ≈ 1 event/s at rate 1 (korg:5278 comment); at rate 100 that is
~100/s.

### 12.2 Meters

Prometheus, on the existing `/metrics` (Grafana dashboards follow):

- `hvsim_events_applied_total{kind}` — counter.
- `hvsim_event_apply_seconds{kind}` — histogram, per-event apply cost.
- `hvsim_drain_lag_seconds` — gauge: sim-now minus the `t_us` of the oldest
  due-but-unapplied event, in sim seconds; **the** wall indicator. Zero means
  keeping up; growing means the host cannot keep up at this rate.
- `hvsim_event_queue_depth` — gauge, pending events.
- `hvsim_feed_subscribers`, `hvsim_feed_messages_total`,
  `hvsim_feed_bytes_total` — feed load.
- `hvsim_snapshot_seconds`, `hvsim_snapshot_bytes` — persistence cost.
- `hvsim_junction_queue_depth{junction}` and `hvsim_junction_wait_seconds`
  — kept from Sprint 020, now read from live state.
- UI side (slice 11): frame time and per-frame ship-evaluation time, shown in
  a dev overlay and posted to `POST /dev/ui-metrics` so the engine exports
  them as `hvsim_ui_frame_seconds` alongside its own.

---

## 13. What each slice must prove

- **slice 3** (Python, korg:5297): §4's generator implemented in Python; the
  parity harness marks junction queue depth (§6.6) and filing-order
  fairness (§6.2) as intended breaks.
- **slice 8**: event queue with §2 ordering; `route_filed`/`route_aborted`/
  `route_complete`/`clock_set`; §5 split with no junctions active (every
  route is committed whole except wormhole legs, which stop at the queue);
  log + snapshot + restart replay (in `log_seq` order, §2.1), with a test
  that kills and restarts mid-backlog and gets an identical log. The
  `transit_model.comm_range_ls` column (§6.1) is a contract minor bump made
  **in the same slice** in the Python compiler (`tools/hvsim-data`) and its
  strict schemas, so the artifact carries N before slice 9 reads it.
- **slice 9**: §6 in full; a determinism test (same commands → byte-identical
  `event_log` payloads across two runs); a test that two ships crossing N in
  the same microsecond order by filing; a phantom-depth test that the mean
  queue depth over a long run is within tolerance of `L`, run on a junction
  with **no real ships** (real ships idle the junction during their approach,
  §6.4, which the M/D/1 figure does not model).
- **slice 10**: §10 feed + §12 knobs/meters; the shadow run compares the Rust
  engine's committed segments with the Python engine's for routes without
  wormhole legs (identical) and reports, not fails, the queue differences.
- **slice 11**: draws `open` and `forecast` segments distinctly.

---

## 14. Choices made in this spec that Ken did not rule on

None of these needed a ruling to write the spec; each is reversible before
slice 9 and is listed so the overseer can object:

1. **Strict FIFO at the head** (§6.4): a ready ship never overtakes an
   arrived-but-not-at-nexus head.
2. **Queued ships hold at rest at the nexus** (§6.5) — no holding pattern.
3. **Phantom traffic becomes a junction-owned arrival process** (§6.6), with
   `traffic_intensity` keeping its "mean depth" meaning via M/D/1.
4. **Forecasts refresh only at the owning ship's own events** (§5.3), not
   when another ship changes a queue it will reach.
5. **Filing order is the tie-break** for simultaneous arrivals (§2.4).
6. **N lives in `transit_model.comm_range_ls`** (§6.1), global, no
   per-junction override.
7. **Junction controller defaults to the host system's nation** (§7.1),
   reserved with the rest of §7.
8. **Counter-based SHA-256 streams** (§4) as the portable generator.

---

## 15. As built in slice 8 (Sprint 052, `crates/hv-sim`)

Where the build had to choose something this spec left open, or chose
differently. Each is reversible; the overseer's rulings are on korg:5315.

1. **Commands are applied before `submit` returns** (§2.2). A command is
   validated at receipt (a route must compile; the clock only moves forward; a
   reserved kind is refused, the API's 501), stamped `t = now`, pushed, and the
   drain runs to now in the same call. An acknowledged command is therefore
   always in the log; a crash can lose only commands never acknowledged.
2. **Payload shape** (§9.1): `{"input": <event>, "result": <what it did>,
   "children": [{"seq", "t_us", "kind"}]}`. `children` are the events applying
   it scheduled. Replay sets the next scheduling `seq` to the first logged
   child's before re-applying, because a command takes its `seq` at receipt and
   may be applied after events that scheduled later seqs; replay then compares
   the **whole** re-derived payload with the logged one and stops at the first
   difference.
3. **Snapshot format 1** (§9.2) is the serde JSON of the world (clock, ships,
   junctions, the pending queue, both counters), zstd level 3. A new store gets
   a snapshot at `log_seq` 0, so a restart always has a base.
4. **Repeating-route layovers** (§4, §8) keep the Python value,
   `sha256("{seed}|{cycle}|{stop}")` — itself a counter-based draw keyed by the
   filed seed — rather than the ship stream, so junction-free repeating routes
   keep every Python cycle boundary. The ship stream stays reserved for policy
   decisions. Flagged for a ruling (korg:5315 comment 5539).
5. **A held ship** (§5.4) reports phase `arrived` at its hold point (the
   contract's `Phase` has no hold state). Aborted at rest at a body, it holds at
   the body and moves with it.
6. **No junction is active** (§13): a route through a junction is committed up
   to and including its open `wormhole_queue` segment; nothing schedules a
   `comm_arrival` yet, so the ship waits there. The forecast suffix is compiled
   at zero wait (`forecast_wait` of an empty queue).
7. **`transit_model.comm_range_ls`** (§6.1) landed as contract **v0.10.0**, in
   `data/wormholes/wormhole-network.json` (2.0, with its note), the strict
   schema, the compiler, the Python engine's version string and hv-universe.
8. **`motion` per segment kind** (§10.1) is the serialised `SegmentData`
   (vectors are `[x, y, z]` metres in the segment's frame, times are `i64` µs):

   | kind | fields |
   |---|---|
   | `transit` | `system`, `trajectory {origin, direction, profile {distance, accel, v_max, v_peak, t_accel, t_coast}}` (heliocentric) |
   | `layover` | `system`, `body` |
   | `hyper_cruise` | `from_system`, `to_system`, `trajectory` (galactic, apparent units), `band {band_order, name, velocity_multiplier}` |
   | `wormhole_queue` | `from_system`, `to_system`, `junction`, `nexus` (or null: the star centre), `queue_ahead` (null until slice 9) |
   | `wormhole_transit` | `from_system`, `to_system` |

   The position at elapsed `t` of a trajectory is `origin + direction *
   d(t)`, with `d` the flip-and-burn profile; slice 10 may rename fields on the
   wire but not drop any.

---

## 16. As built in slice 9 (Sprint 054, `crates/hv-sim/src/junction.rs`)

§6 is built in full; §7 stays reserved (its kinds are refused, the API's 501).
Where the build chose something this spec left open, or chose differently.
Each is reversible; the overseer's rulings are on korg:5316.

1. **§15.6 is retired.** A ship that reaches a junction no longer waits there
   forever. Filing (and each transit) schedules its `comm_arrival` (§6.1); the
   queue serves it; `transit_start` recompiles what follows (§5.2).
2. **Recompile, not shift** (§5.2). The route is recompiled from its filed
   one-shot document with the cleared junctions' actual transit instants and
   forecasts for the rest (`compile_route_with`, a resolver per live queue). So a
   wait moves the downstream *intercepts* (the planet has moved on), not just
   their times. The committed prefix is unchanged by purity. Python shifted every
   later segment by the wait (`route/plan.py` `_shift`).
3. **The forecast honours readiness** (§5.3). The spec writes `max(0,
   busy_until - at) + Σ interval(M_i)`. As built, each entry ahead transits at
   `max(junction free, its ready_us)` and then holds the junction for its
   interval, and the ship transits at the next free instant or its own ready
   time, whichever is later. A real ship ahead that is still on its run-out
   holds the junction idle (§6.4). Without this, two ships arriving together
   forecast the second one interval early. That was measured, and
   `simultaneous_comm_arrivals_order_by_filing` pins it. "Entries ahead" means
   every entry for a ship not yet in the queue, and only those ahead of it for
   a queued ship. `as_of` is the event that produced the forecast.
4. **Live junctions only.** A queue exists for a link whose junction the
   artifact knows. A link with no junction (`sol`–`sigma-draconis`,
   `terra-haute`–`hennesy`) is crossed at zero wait without stopping, as Python
   does. A junction with `traffic_intensity` null still queues real ships, with
   no phantoms. Python made such a junction instant, but none exists in the
   artifact (0.10.0).
5. **Phantoms start with the world.** `Sim::new` gives every junction its state
   and schedules each process's first arrival one exponential gap after sim-now.
   Those pending arrivals are in snapshot 0, not the log. Queues start empty:
   the depth test skips a 10-day warm-up. `WorldConfig.phantom_scale`
   (snapshotted, default 1) multiplies every `L`. It is §12.1's knob, set at
   creation; slice 10 makes it a logged command. Draw order per phantom on the
   `junction:<id>` stream: mass (normal, 2 draws), then the next gap
   (exponential, 1 draw). The first gap is draw 0.
6. **One pending `transit_start` per junction.** `JunctionState.pending_transit`
   holds its `seq`. If the head leaves (abort, re-file), the field clears and
   the next head is scheduled. The superseded event is stale (§2.5) and is
   dropped unlogged. `junction_free` re-runs the serve check, which is
   idempotent because the head's transit is scheduled when it becomes the head.
   It costs one event per transit, which the feed's `junction_state` (§10.3)
   wants anyway.
7. **Never in the past.** A `comm_arrival` or `transit_start` that the closed
   form would place before the applying event's own instant (a route filed in
   the past) is clamped to that instant, so the log's `t_us` never runs
   backwards inside one cause.
8. **Re-filing a queued ship** gives up its place first (`route_filed` result
   `left_queue`), then forecasts against the queue without its old entry. Abort
   does the same (§5.4).
9. **Payloads** (§9.1 `result`): `comm_arrival` → `{position, mass_t, ready_us,
   forecast_transit_us}`; `phantom_arrival` → `{position, mass_t, draw,
   next_us}`; `transit_start` → `{entrant, mass_t, interval_s, busy_until_us,
   waited_s}` plus, for a real ship, `{next_junction, committed_end_us}`;
   `junction_free` → `{busy_until_us, queue}`. The log's `junction` column is
   filled for the four junction kinds.
10. **Stub termini.** A junction whose far end is a stub (Warner, Zunker,
    SGC-902-36-G, Epsilon Virginis, Dickerson, Mascot) queues and transits like
    any other. The ship arrives at the stub's centre (the origin of a frame
    with no position) and holds there. That is the slice-8 rule for a route
    ending at a terminus. A route cannot be filed *from* a stub, because the
    compiler refuses an unplaceable origin.
11. **Non-host terminus side** (§6.1, korg #77 deferred): `comm_arrival` =
    `ready` = the queue's start, and the ship holds at the system centre.

## 17. As built in slice 10 (Sprint 055, `crates/hv-engine`)

§10 and §12 are built; the engine is an HTTP service (`hv-engine`, axum) and
runs in **shadow** beside the Python service until slice 11. Where the build
chose something this spec left open, or chose differently. The overseer's
rulings are on korg:5317 (comments 5507, 5554).

1. **The HTTP contract stays Python's until cutover.** `contracts/engine-openapi.json`
   is still generated from `engine/src/hvsim/api/schemas.py`, the single source.
   The Rust structs (`hv-engine/src/api.rs`) mirror it field for field, and
   `tests/contract.rs` validates **every** endpoint's live response against the
   committed contract's JSON Schemas, so a drifted shape fails the Rust gate.
   The Rust-only surface (§10.2–10.3 messages, the §12.1 dev requests) is
   generated from Rust (`schemars`) into `contracts/engine-feed.json` by
   `hv-engine contract`, and drift-gated in `just contracts`. At slice 11 the
   HTTP generator moved to Rust and both files became one (§18.1);
   `engine-feed.json` no longer exists.
2. **§10.4.** The contract has no `QueuePosition` type: `StateOut.queue_position`
   is an integer, now the live queue's index (§6.5), and a queued ship's `eta`
   (and its route's open segment end) is the forecast transit. Every
   `JunctionQueue.entries` row is the live queue with a forecast `transit_eta`.
   The HTTP shapes have no `as_of` yet; it lives on the feed's forecast
   segments (§10.1). Adding it over HTTP is a contract change for slice 11,
   where the generator moves. `GET /junctions/{id}/queue?at=` only labels
   `when`; the queue is the live one.
3. **The feed** (`GET /feed`, SSE). One message per applied event, with the SSE
   `id:` (the event's `log_seq`) on the **last** message of an event's group, so
   a resume never splits one. `Last-Event-ID` resumes from a ring of the last
   10 000 messages; older, or a client that lagged the broadcast channel, gets
   the stream closed and reconnects to a fresh snapshot. Mapping:
   `clock_set` → `clock`; `phantom_scale_set` → `phantom_scale`; `route_filed`,
   `route_aborted`, `route_complete` → `route_changed`; `comm_arrival` →
   `queue_joined` + `route_changed`; `phantom_arrival` → `queue_joined`;
   `transit_start` → `queue_changed` (+ `route_changed` for a real ship);
   `junction_free` → `junction_state`. Snapshot ships carry
   `state` (idle/underway/queued/engaged/held), 1-based `cycle`, and segments
   with `status` and `forecast {as_of, basis_junction, assumed_wait_s}`.
4. **Catch-up** (§9.3.4). When the drain is more than 5 wall seconds behind,
   per-event messages are suppressed and one snapshot is broadcast once it has
   caught up (`hvsim_feed_messages_produced_total` counts what would have been
   sent). `GET /health` carries `catching_up` and `backlog`.
5. **Phantom scale is a logged command** (`phantom_scale_set`, rank 0 with the
   other commands). It withdraws each junction's pending arrival and redraws the
   next gap from the junction's stream at the new λ, so it replays. Because the
   M/D/1 calibration saturates, ×4 does not mean four times the arrivals; the
   test compares against the calibrated rates.
6. **Synthetic ships** are `9999.<k>.<n>`: nation 9999 is reserved, `k` is the
   index of an artifact ship whose effective stats the synthetic hull flies, `n`
   a hull number. They file round-trip repeating routes (forever) between
   planets of placed systems, from the `synthetic:<seed>` stream.
   `DELETE /dev/synthetic` aborts them.
7. **Meters.** Everything in §12.2 except the UI's (slice 11), plus the
   overseer's log-growth meters: `hvsim_event_log_bytes` (file + WAL),
   `_free_bytes`, `_rows`, `_sim_days`, `_bytes_per_sim_day`,
   `hvsim_events_applied_per_second`, `hvsim_event_log_pruned_rows_total`, and
   `hvsim_world_ships`. Python's metric names are kept, so the Grafana dashboards
   read either engine.
8. **§9.2 pruning is built**, against the "never truncated" above (overseer,
   comment 5554). At each snapshot the log's **prefix** is deleted up to
   the older of (a) the oldest retained snapshot and (b) the first row inside the
   retention window. `HVSIM_LOG_RETAIN_DAYS` is in sim days. The default is
   **7**; `off` keeps everything. Pruning gives up replay of history older than
   the window, and any later "rewind" UI (§11) beyond it. Restart never needs
   it: it reads the newest snapshot and the rows after it.
9. **Apply order is not time order.** §16.7 holds within one cause, but a
   repeating route filed with a past start has the policy log every past cycle's
   boundary at its own past `t_us`, after the command row that filed it. So
   the prune cut is "before the first row in the window", never "the last row
   before it", and the span meter measures to `MAX(t_us)`.
10. **The deploy gate** (`hv-engine route-check`, the twin of
    `hvsim-route-check`, #5289) loads the new artifact. It reads the newest
    snapshot's routes, and overlays the route commands logged after it.
    Then it recompiles every filed route (arrived ones too, as Python's gate
    does). It does **not** replay the log. A replay against a changed artifact
    can fail verification (§9.3.2) even when every route still compiles. Its
    output names the snapshot and the rows read.
11. **Missing artifact is fatal.** `HVSIM_UNIVERSE_DB` unset or unreadable stops
    the process (review E8).

## 18. As built in slice 11 (Sprint 056, the UI feed client)

Read with `sprints/056-rust-port-5.md`. Where it differs from earlier text, this
section wins.

1. **One contract, generated from Rust.** `contracts/engine-openapi.json` is
   written by `hv-engine contract` (`crates/hv-engine/src/openapi.rs`, schemars
   1, OpenAPI 3.1) and covers every HTTP route, `GET /feed` (as
   `text/event-stream` whose data is `FeedMessage`) and `GET /metrics`. The feed
   messages and the dev requests live in the same file; `engine-feed.json` is
   gone. `Phase`, `SegmentKind` and `Frame` are hv-core enums
   (`crates/hv-core/src/segment.rs`, `schemars` feature) and appear once. Every
   response field is required, nullable where it can be absent.
   `ui/src/lib/api.gen.ts` is generated from it (`openapi-typescript
   --default-non-nullable false`). `just contracts` drift-gates both.
2. **`as_of` on HTTP forecasts (§10.4).** `StateOut.eta_as_of`,
   `FleetEntry.eta_as_of` and `RouteOut.arrival_as_of` carry the instant a
   forecast was made when the route has an open queue or forecast legs, `null`
   otherwise; `JunctionQueue.as_of` is the queue's read time.
3. **Python is held to its own frozen contract.** The Python engine still runs
   on 4667 until cutover (korg:5355); it is checked against `engine/openapi.json`,
   the last Python-generated contract, by `hvsim-openapi --check`. Holding it to
   the Rust contract would mean editing a frozen engine due for deletion.
4. **The browser evaluates, never originates.** The UI's state is what `/feed`
   said: the clock, every ship's route as segments, every junction's queue. Ship
   positions are `Segment::evaluate` from hv-core compiled to wasm
   (`crates/hv-wasm`, a C ABI over one `f64` buffer, no wasm-bindgen; ABI 1,
   17 inputs and 8 outputs per segment). Segment selection mirrors hv-sim's
   `evaluate_route`, including the open queue's `when <= now` visibility rule.
   A UI test checks the wasm against 126 engine-evaluated cases bit for bit.
5. **Reconnect.** The browser's `EventSource` reconnects by itself and sends
   `Last-Event-ID`; the server replays from its ring or sends a fresh snapshot,
   which replaces the client's state wholesale. A `route_changed` with a lower
   `route_gen` than the one held is dropped.
6. **UI meters (§12.2).** `POST /dev/ui-metrics` takes frame and eval samples,
   ships known and drawn, and feed bytes and messages; `/metrics` exports them as
   `hvsim_ui_*`. It is not dev-gated: meters are read-only to the engine.
7. **`HVSIM_INSTANCE`.** A deployment label, reported as `HealthOut.instance`
   and shown by the UI as a badge. The shadow sets `shadow`.

## 19. Restart after an artifact change (slice 11.5, Sprint 057, the cutover)

Read with `sprints/057-cutover.md`. This amends §9.3 step 2.

**The case.** A deploy swaps the universe artifact (new systems, a re-placed
galaxy, moved orbits) without a contract bump. A clean swap is safe: SIGTERM
writes a final snapshot, nothing replays, and the world carries on with its
compiled routes (the deploy gate, `hv-engine route-check`, has already compiled
every active route against the new artifact). But after a **crash**, the log
rows after the newest snapshot were derived under the *old* artifact, and §9.3's
verified replay re-derives them under the *new* one: a route filed in the tail
compiles differently, the replay "diverges", and the engine would refuse to
start — on exactly the deploy that was meant to fix something.

**The choice: snapshot-as-migration, with the tail's commands re-applied.**
(The alternative, replay-without-verify, was rejected: a scheduled event in the
old tail need not exist in the re-derived queue at all — a moved planet moves
every arrival — so replaying old rows unverified would apply events the new
artifact never schedules.)

1. The store records the artifact it is written under: `engine_meta`
   `artifact_digest`, the SHA-256 of the artifact file (`Universe::digest`),
   written by `Sim::new` and by every successful `Sim::open`.
2. `Sim::open` first replays the tail **verified**, as before. A tail the new
   artifact re-derives identically (most data changes touch nothing in flight)
   restarts exactly as it always did.
3. If verification fails **and** the recorded digest differs from the loaded
   artifact's (or none is recorded: a store from before this section), the tail
   is **migrated**: the newest snapshot is restored, every **command** in the
   tail (`route_filed` from outside, `route_aborted`, `clock_set`,
   `phantom_scale_set`) is re-scheduled at its logged sim time, and the world is
   drained to the tail's last instant under the new artifact. Everything the
   commands cause is re-derived; nothing an outside caller said is lost.
4. The re-derivation is built in memory, then written in **one transaction**:
   the old tail rows are deleted, the re-derived rows appended with `log_seq`
   continuing from the snapshot, a snapshot taken after them. A crash during
   the migration leaves the old tail untouched for the next attempt.
5. If verification fails under the **same** artifact, it is still a
   determinism break and the start is refused, leaving the log alone.

What the migration gives up: the old tail's derived history (arrivals, queue
crossings, phantom draws between the snapshot and the crash), which described a
world whose artifact no longer exists. The startup log says how many rows were
replaced and how many commands re-applied. Tests:
`a_crash_tail_under_a_changed_artifact_is_migrated` and
`a_mismatch_under_the_same_artifact_is_not_migrated`
(`crates/hv-sim/tests/restart.rs`).

A **contract** change is still refused at step 1 of §9.3 (no snapshot taken
against this contract); that remains a migration decided when it happens.
