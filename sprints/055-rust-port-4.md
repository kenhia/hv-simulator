# Sprint 055 — Rust port 4: hv-engine service and push feed

Slice 10 of program **korg:5320** (the hv-simulator re-founding), from proposal
**korg:5317**, covering work item **#5303**. It ran on kai as karc leg
`hv-simulator-8dc8fb`, under oversight. The binding inputs were:

- #5303's body (axum service, HTTP parity, trajectory snapshot + SSE feed,
  stress knobs and meters, static binary on kubsdb, E1/E4/E5/E8 from the review);
- the spec's §9.2, §10, §11, §12 and §13 "slice 10"
  (`docs/design/event-model-and-junction-queue.md`);
- the overseer's carry-forwards on korg:5317, comments 5507 and 5554.

## Goal

Put the Rust engine behind HTTP:

- serve the Phase 2 endpoints of `contracts/engine-openapi.json`, shape for shape;
- add the §10 push feed (snapshot on connect, then one message per change);
- add the §12 knobs (clock rate, phantom scale, synthetic ships) and meters;
- add the overseer's log-growth meters and §9.2 pruning;
- deploy it to kubsdb **in shadow** beside the Python service, which stays the
  live one. Nothing switches over.

Then compare the two engines and report the numbers.

## Decisions

- **The HTTP contract stays Python-generated until cutover.** Comment 5507 asks
  that the Rust service keep one source and the same drift gate. Moving the
  generator to Rust now would make the frozen Python engine stop being the
  source while it is still the live service. So `schemas.py` stays the source,
  and `crates/hv-engine/tests/contract.rs` validates **every** endpoint's live
  response against the committed contract's schemas. A drifted Rust shape fails
  the Rust gate; `the_validator_rejects_a_drifted_shape` proves the validator
  bites. The Rust-only surface (feed messages, dev requests) is generated from
  Rust into `contracts/engine-feed.json` and drift-gated in `just contracts`.
  Slice 11 moves the HTTP generator to Rust and retires Python's. That includes
  the enums of 5507: `Phase`/`SegmentKind`/`Frame` are hv-core's on the wire
  already, and the contract still names them from `hvsim.des`. **Flagged for the
  overseer.**
- **Required-and-nullable** (5507): every response field is always serialized,
  `null` when absent, as pydantic does. The contract test enforces it through
  the schemas' `required` lists.
- **§10.4.** The contract has no `QueuePosition` type. `StateOut.queue_position`
  is the live index, and a queued ship's `eta` is the forecast transit.
  `JunctionQueue.entries` is the live queue with a forecast `transit_eta` each.
  `as_of` is only on the feed's forecast segments for now: adding it over HTTP
  is a contract change, for slice 11.
- **Distances round at the boundary** (#4, 5554): `GET
  /systems/{a}/distance/{b}` rounds the frame distance half-even to 3 dp, as
  Python's universe layer did. hv-universe stays unrounded.
- **Phantom scale is a logged command** (`phantom_scale_set`). It withdraws each
  junction's pending arrival and redraws the next gap from the junction's own
  stream, so replay reproduces it. Synthetic ships are `9999.<k>.<n>` and fly an
  artifact ship's effective stats (`hv_sim::synthetic`).
- **Pruning default: 7 sim days** (`HVSIM_LOG_RETAIN_DAYS`, `off` = keep all).
  Restart needs only the newest snapshot and the rows after it, and 3 snapshots
  are kept, so pruning never costs a restart. It gives up the log as history:
  replay or audit of anything older than a week, and any future "rewind" UI past
  that window. At the shadow's measured growth (below) a week is a few MB.
- **The browser never originates a draw** (5554): the feed carries committed
  segments and forecasts with their parameters. A client evaluates them and
  computes nothing that must match.
- **Shadow layout.** It runs as its own compose project, `~/hv-engine` on
  kubsdb. It serves port 4668 on loopback + LAN, as the user `1000:1000`. The
  DB is bind-mounted at `~/hv-engine/data/hv-engine.db` so its growth is
  visible. `deploy/shadow/remote-up.sh` runs `hv-engine route-check` before the
  swap. Python's compose file and gate are not touched. No `tailscale serve`
  entry was added for 4668, because that is host config.

## What shipped

- **`crates/hv-engine`** — the axum service, built as one static musl binary.
  - **Routes:** every contract route, plus `GET /feed`, `/metrics`, and
    `/dev/phantom-scale` and `/dev/synthetic` (POST/DELETE), both dev-gated.
    The SPA is served at `/ui`, and the §7 order endpoints answer 501.
  - **Subcommands:** `serve`, `route-check` (the deploy gate), `healthcheck`
    (for a `scratch` image with no curl), and `contract [--check]`.
  - **Review fixes:**
    - **E1:** `/fleet` is the live world, not a per-request isolated resolve.
    - **E5:** filings are serialized through the event queue.
    - **E8:** a missing artifact stops the process.
    - **E4:** `/metrics` reads live state.
- **hv-sim**:
  - the `PhantomScaleSet` command;
  - `synthetic` ships;
  - an apply **observer** (the feed's source) and per-kind apply histograms;
  - snapshot timing and size;
  - `Store::prune` + `LogStats`;
  - `Sim::latest_snapshot_world` (no replay, for the gate);
  - `ShipRecord.filed_us` (the board's `filed_at`).
- **hv-universe**: binary periastron/apastron and `Link.discovered_pd`, for
  `BinaryOut` and `WormholeLinkOut` parity.
- **Deploy**:
  - `crates/hv-engine/Dockerfile`: node UI stage, then a rust musl build, then
    `scratch`. The image is 12.9 MB.
  - `crates/hv-engine/Dockerfile.dockerignore`;
  - `deploy/shadow/{compose.yaml,remote-up.sh}`;
  - `just build-shadow`, `just deploy-shadow` (gated like `deploy`), and
    `just shadow-health`.
  - `just contracts` checks the feed contract, and `just openapi` regenerates it.
- **Docs**: spec §17 (as built in slice 10) and intended differences #13–#17.

### Environment (`hv-engine serve`)

| Variable | Meaning | Default |
|---|---|---|
| `HVSIM_UNIVERSE_DB` | the artifact; missing = refuse to start | — |
| `HVSIM_ENGINE_DB` | event log + snapshots | `hv-engine.db` |
| `HVSIM_BIND` | listen address | `0.0.0.0:8000` |
| `HVSIM_DEV_CLOCK` | enable `PUT /clock` and `/dev/*` | off |
| `HVSIM_UI_DIST` | built SPA to serve at `/ui` | none |
| `HVSIM_LOG_RETAIN_DAYS` | log retention, sim days (`off` = keep all) | `7` |
| `HVSIM_SNAPSHOT_EVERY` | snapshot every N applied events (also hourly) | `10000` |
| `HVSIM_WORLD_SEED` / `HVSIM_PHANTOM_SCALE` | a new world's seed / phantom scale | `HONR` / `1` |

## Tests

- `crates/hv-engine/tests/contract.rs`:
  - every endpoint matches the contract, validated against
    `contracts/engine-openapi.json`;
  - the dev knobs are gated and work;
  - the feed snapshots, then pushes changes;
  - the validator rejects a drifted shape;
  - the feed contract is current.
- `crates/hv-engine/tests/route_check.rs`: the gate sees a route filed after the
  newest snapshot, and fails a filing the artifact cannot fly. Both run through
  the real binary.
- `crates/hv-sim/tests/knobs.rs`:
  - phantom scale replays, and scale 0 stops arrivals;
  - at scale 4, arrivals rise by the calibrated rates' ratio, within 10 %;
  - pruning keeps the window and restartability;
  - synthetic ships fly as their template;
  - the observer sees every event in order.
- `store::tests::prune_cuts_before_the_first_row_in_the_window`.
- `just check` is green.

## Shadow comparison

Python's 18 live routes, exported read-only from its DB, were filed into the
Rust engine twice. The first run was a fresh local engine. The second was the
deployed shadow, with no dev mode, where all 18 were accepted (201). Both were
then compared with the live Python at the same instant
(`.scratch/eng/shadow_compare.py`).

- **The 10 junction-free routes match exactly.** That covers every segment's
  start and end, the positions and the phases. It includes the two repeating
  couriers, at cycles 166 and 160.
- **The 8 junction routes** have the same segment kinds, and differ from the
  queue on, as intended differences #1, #2 and #9 predict. These routes were filed
  in June or in 1890, so in Python they crossed long ago. In Rust they are
  received now and join the live queue now. They are served FIFO one buffer
  apart, so they all transit this evening. That is a property of a backdated
  filing meeting a live queue, not a port bug (#13).

Junction waits, as per-junction means:

- **Rust:** 16 563 crossings over the retained 7.6 sim-days of a local
  180-day run, all phantom.
- **Python:** 4 000 sampled arrivals per junction through its own
  `phantom_masses` + `interval`.

| Junction | L | Python mean wait | Rust mean wait | Rust M/D/1 `Wq` |
|---|---|---|---|---|
| congo-bridge | 0.5 | 155 s | 230 s | 243 s |
| felix-junction | 0.5 | 150 s | 281 s | 243 s |
| asgard-junction | 1 | 301 s | 396 s | 410 s |
| erewhon-junction | 1 | 302 s | 405 s | 410 s |
| idaho-bridge | 1 | 308 s | 495 s | 410 s |
| mannerheim-warner-bridge | 1 | 298 s | 462 s | 410 s |
| roulette-limbo-bridge | 1 | 304 s | 371 s | 410 s |
| visigoth-junction | 2 | 600 s | 826 s | 724 s |
| yildun-junction | 3 | 894 s | 848 s | 1031 s |
| manticore-junction | 6 | 1785 s | 1712 s | 1939 s |

Python is `L x 300 s` as documented. Rust tracks its M/D/1 figure. The spread
across same-L junctions is the queue's autocorrelation over a 7.6-day window:
the 10-sim-year depth test in Sprint 054 is the tight measurement.

## Feed at 302 ships

Measured on a local engine with 302 synthetic ships (`POST /dev/synthetic
{count: 302}`) and one subscriber, at rate 1 for 5 minutes:

- **Snapshot on connect:** 1.13 MB (302 routes with every segment's motion
  parameters).
- **Per-change messages:** 25 in 300 s, or 0.08 msg/s. They were 17
  `queue_joined` (avg 140 B) and 8 `queue_changed` (avg 112 B), plus keep-alives.
  That is 11 B/s, about 1 MB a day per subscriber. No route changed in the window,
  because the synthetic routes are hours to weeks long. Phantom traffic is almost
  all of the push volume.

## Shadow meters, after an hour

The shadow world has run since 2026-12-11 17:19 PST. Three redeploys in that
time (the fixes below) each restarted from the SIGTERM snapshot, with the clock
continuous. It flies Python's 18 routes plus every junction's phantoms. The
final reading was at 18:22 PST. Samples are in `.scratch/eng/shadow-samples.txt`;
slopes are over the last revision's 34.6 minutes.

| Meter | Value |
|---|---|
| events applied | 0.08–0.12 /s (`hvsim_events_applied_per_second`); ~6 500 per sim-day, all but a handful phantom traffic |
| event-log content growth | **2.58 MB per sim-day** (396 B per row, indexes included), ~0.94 GB per sim-year, in line with 5552's ~1.07 GB |
| `hvsim_event_log_rows` | 988 (about 700 of them the filings and the repeating couriers' past cycles) |
| `hvsim_event_log_bytes` (disk, WAL included) | 3.5 MB; the DB is `/home/ken/hv-engine/data/hv-engine.db` (+ `-wal`), `du` 3.4 MB |
| `hvsim_event_log_bytes_per_sim_day` | 13.9 MB: this is still the mean over a 1-hour log that the start-up filings dominate. It falls towards 2.6 MB as the window fills |
| `hvsim_drain_lag_seconds` | 0 throughout |
| `hvsim_event_queue_depth` | 27 pending |
| feed (one subscriber, 18 ships) | 0.09 msg/s, 30 B/s; snapshot 50 KB. Over 9 min: 20 `queue_joined`, 15 `queue_changed`, 12 `junction_state`, 2 `route_changed` (2.9 KB each) |
| pruning | 0 rows yet (nothing is older than 7 sim days). The local 180-day run pruned 1.12 M rows and kept 7.6 days |

**Is the cheap phantom mode (§6.6) needed?** Not built, as directed. With the
7-day default, the disk is bounded at about 18 MB of log, plus up to ~4 MB of
WAL and three snapshots, **whatever the clock rate**: retention is counted in
sim days. Rate 100 changes how fast the window turns over, not its size.
Without pruning (`HVSIM_LOG_RETAIN_DAYS=off`) it is ~0.94 GB per sim-year.
That is the figure to decide on if someone wants the full history kept.

## Memory and CPU, Rust against Python

On kubsdb, from cgroup `memory.stat`/`cpu.stat` and `docker stats`:

- **Memory:** Rust ~3.2 MiB resident (anon 2.1 MB); Python 88.5 MiB.
- **CPU, the hour's idle load** (Prometheus scrapes, my feed subscription, the
  phantom traffic): Python 0.51 % of a core, Rust 0.13 %.
- **Same 300 reads from kai** (6 endpoints × 50, sequential): Python spent about
  2.6 s of CPU, Rust about 0.23 s. That includes its background drain.
- **Median latency:**

| Endpoint | Python | Rust |
|---|---|---|
| `/fleet` | 12.8 ms | 1.0 ms |
| `/fleet/ships` | 11.5 ms | 1.9 ms |
| `/fleet/{tp}/state` | 4.0 ms | 0.7 ms |
| `/fleet/{tp}/route` | 2.6 ms | 0.7 ms |
| `/junctions/{id}/queue` | 2.1 ms | 0.7 ms |
| `/metrics` | 18.5 ms | 1.6 ms |

## What slice 11 (korg:5318) needs

- **The contract generator moves to Rust** and becomes the single source for
  `engine-openapi.json`. Fold `engine-feed.json` in, or keep it beside, and put
  `as_of` on the HTTP forecasts (§10.4). `api.gen.ts` then comes from it.
- **A UI feed client:**
  - consume `GET /feed` (snapshot, then changes, resuming with
    `Last-Event-ID`);
  - evaluate segments with hv-core in wasm;
  - draw `open` and `forecast` distinctly;
  - drop the polling.
- **Cutover.** Point `just deploy` at the hv-engine image, with port 4667 and
  Prometheus's `hvsim:8000` scrape target. Move the live routes across: re-file
  Python's docs. Backdated junction routes then queue at receipt (#13), so
  consider re-planning them instead.
- **The artifact-change restart.** A deploy whose artifact differs relies on
  the SIGTERM snapshot, so that no rows need replaying (see Follow-ups).
- **The UI meters** (§12.2): frame time, and `POST /dev/ui-metrics`.
- **Then:** delete `engine/`, its gate legs, and the Python deploy path.

## Repaired in passing

- **The log is not time-ordered, and the §9.2 cut assumed it was.** A repeating
  route filed with a past start logs its past cycles after the command row. The
  first prune rule (`MAX(log_seq) WHERE t_us < cut`) could delete in-window
  rows, and the span meter read negative on the shadow. The cut now stops before
  the first row in the window, and the span is measured to `MAX(t_us)`. Proven
  by `prune_cuts_before_the_first_row_in_the_window`, and the shadow meter is
  now positive.
- **The bytes-per-sim-day meter measured the WAL.** It read 156 MB per
  sim-day after 27 minutes, because it divided file + WAL by the span. It now
  divides the content (`LogStats.used_bytes`). `hvsim_event_log_bytes` keeps the
  on-disk figure.
- **The shadow's deploy gate passed with nothing checked.** On the second deploy
  route-check printed "OK (0 …)" while 18 routes were filed, because the newest
  snapshot predated them. It now overlays the route commands logged after the
  snapshot. Proven by `tests/route_check.rs` (which failed before the fix), and
  the third deploy's gate checked all 18.

## Follow-ups

None filed. For the overseer, on korg:5317:

- **The contract source** (Decisions, first bullet): Python stays the generator
  until slice 11.
- **Restart after an artifact change.** `Sim::open` replays the rows after the
  newest snapshot and verifies them (§9.3.2). If the artifact changed under
  them, verification can fail and the engine refuses to start, even though
  route-check passed.
  - Today a clean swap avoids this: compose's SIGTERM, with 30 s grace, writes a
    final snapshot, so nothing needs replay.
  - A crash followed by an artifact deploy would hit it.
  - The choice is between replay-without-verify after an artifact change, and
    snapshotting under the new artifact as a migration. That belongs with slice
    11's cutover.

## Deployed (shadow)

Deployed to kubsdb:4668 by `just deploy-shadow`, from this branch, before the
ship. 5554 asks for an hour of shadow meters in the wrap-up, which needs the
shadow up first. The recipe re-ran `just check`. It pushed
`kubsdb.encke-wahoo.ts.net:5000/hv-engine:<sha>`, and `hv-engine route-check` on
the host passed before each swap.

| Time (PST) | Revision | Gate |
|---|---|---|
| 17:19 | `1b1ffb3` | first deploy, no DB |
| 17:22 | `c91ea22` | the gate that checked nothing |
| 17:24 | `f5654d5` | "18 routes, snapshot at log_seq 691 + 13 rows after" |
| 17:48 | `dc31770` | "18 routes, snapshot 704 + 127 rows after" |

Verified live, all probed from kai:

- `/health` ok, `catching_up` false;
- rate 1.0, with `PUT /clock` returning 403;
- `/ui/` 200;
- 18 ships, the same as Python's;
- every Python and Grafana metric name present;
- the image's revision label matches.

Python on 4667 is untouched (revision `c035565`, deployed by sprint 054 at 16:47).

## Deployed (merged main)

On 2026-12-11 at 18:31 PST, `just deploy-shadow` deployed from merged `main` (`e6e286a`, PR #62, CI green), under the overseer's clearance on korg:5317 (comment 5558). There is no `.sprint-deploy`. The recipe re-ran `just check`, then pushed `kubsdb.encke-wahoo.ts.net:5000/hv-engine:e6e286a8709b`. On kubsdb, `hv-engine route-check` passed ("18 against contract 0.10.0; snapshot at log_seq 831 + 180 rows after"). The shadow came up healthy on revision `e6e286a8709bb7c38d62edb0ba1fa44ef5b55d8c`. The world carried on from its snapshot: same clock epoch, 18 ships.

Verified live on kubsdb:4668, probed from kai:
- `/health` ok, not catching up;
- clock rate 1.0, and `PUT /clock` returns 403;
- `/ui/`, `/fleet` and `/junctions/manticore-junction/queue` return 200;
- `GET /feed` opens with a snapshot;
- `/fleet` has 18 ships.

Python on 4667 was not touched. It still runs revision `c035565` and answers `/health` ok. Nothing switched over.
