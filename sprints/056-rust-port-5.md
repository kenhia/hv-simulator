# Sprint 056 — Rust port 5: the UI on the feed, the contract from Rust

Slice 11 of program **korg:5320** (the hv-simulator re-founding), from proposal
**korg:5318**, covering work items **#5304** (the UI feed client) and **#5294**
(rendering scale). It ran on kai as karc leg `hv-simulator-1c70ef`, under
oversight. The binding input is the overseer's comment **5560** on korg:5318:

- **the cutover is not in this slice** — it is korg:5355. Nothing on port 4667,
  `just deploy` and `engine/` stay as they were;
- the slice ends with the new UI running against the Rust engine on the shadow
  (kubsdb:4668).

## Goal

1. Generate the HTTP contract from Rust, the single source, with the drift gate.
   `api.gen.ts` comes from it, HTTP forecasts carry `as_of`, and
   `Phase`/`SegmentKind`/`Frame` are defined once.
2. Replace the UI's polling and dead reckoning with a feed client. It takes the
   snapshot, then the changes, and resumes with `Last-Event-ID`. Positions are
   evaluated by hv-core compiled to wasm, and open and forecast segments are
   drawn distinctly. Add the UI meters.
3. **The rule (binding):** the browser never originates a draw or a committed
   value. The wasm only evaluates what the feed carries.
4. Make the maps hold hundreds of systems and thousands of ships. Measure at 302
   and at a few thousand.
5. Run it on the shadow, look at it, and report what korg:5355 needs.

## Decisions

- **One contract file.** `hv-engine contract` writes
  `contracts/engine-openapi.json` from the Rust types: schemars 1, OpenAPI 3.1,
  `crates/hv-engine/src/openapi.rs`.
  - It covers every HTTP route, `GET /feed` (as `text/event-stream` whose data
    is `FeedMessage`) and `GET /metrics`.
  - The old Rust-only `engine-feed.json` folded into it and is deleted.
  - Every response field is required, nullable where it can be absent: a
    `require_all` pass runs over the schemas reachable from responses only.
  - `PlanOut.filed` is described by a schema-only `FiledRouteOut`, because the
    value itself is the Python-compatible document held as JSON.
- **The enums live in hv-core.** `Phase`, `SegmentKind` and the new `FrameKind`
  (named `Frame` in the contract) derive `JsonSchema` behind a `schemars` feature
  of hv-core. The API structs use them directly, not strings.
- **`as_of` on HTTP forecasts (§10.4).** These fields carry the instant the
  forecast was made, when the route has an open queue or forecast legs, and are
  `null` otherwise:
  - `StateOut.eta_as_of`
  - `FleetEntry.eta_as_of`
  - `RouteOut.arrival_as_of`

  `JunctionQueue.as_of` is the read time.
- **Python is held to its own frozen contract, not to Rust's.**
  - `engine/openapi.json` is the last Python-generated contract.
  - `hvsim-openapi --check` (in `just contracts`) holds the Python service to it,
    the way `tests/contract.rs` held Rust in slice 10.
  - Holding Python to the Rust contract would mean editing a frozen engine
    (`as_of`, `catching_up`, `instance`) only for it to be deleted at korg:5355.
  - The overseer accepted this in the review of korg:5358.
- **The wasm is a C ABI over one `f64` buffer, with no wasm-bindgen.**
  `crates/hv-wasm`:
  - exports `hv_abi`, `hv_buffer(n)`, `hv_eval(n)` and `hv_clock_now`;
  - takes 17 inputs per segment (kind, start, query time, origin/nexus,
    direction, profile, band multiplier, nexus flag) and returns 8 outputs
    (phase, position, velocity, acceleration);
  - rebuilds an hv-core `Segment` and calls `Segment::evaluate`, so the browser
    runs the server's own maths;
  - is 49,333 bytes, with no imports. It is built with `--profile wasm`
    (opt-level s, LTO, abort, strip).

  The crate uses `unsafe_code = "deny"` with a scoped allow on the
  `#[unsafe(no_mangle)]` exports, not the workspace's `forbid`.
- **The browser selects the segment the way hv-sim does.** `fleet.ts` `select()`
  mirrors `evaluate_route`, including the open queue's `when <= now` visibility
  rule. The parity test (`fleet.test.ts`) runs 126 cases over 18 routes, captured
  from the engine (`fixtures/parity.json`), and matches phase and vectors
  bit-for-bit.
- **The browser originates nothing.**
  - The queue position is the feed's queue index.
  - Board ETAs and forecast stamps are the feed's `arrival_us` and route fields.
  - The at-body grouping is the segment's own body.
  - The timeline's statuses are the segments' `status`.
  - The junction panel shows the feed's `forecast_transit_us`.
- **Count badges, not dots, for ships at rest in a system** on the galaxy map.
  Each in-system ship used to be drawn at its system node, which was 1,000 dots
  at one point and the O(n²) declutter case from #5294.
- **`HVSIM_INSTANCE`, a deployment label.** It is returned as
  `HealthOut.instance` and shown by the UI as an amber badge, top centre. The
  shadow compose sets it to `shadow`; the live service will leave it unset. This
  answers 5560 item 7: you can tell which UI you are on at a glance.
- **Split.** The feed client and the contract move are complete here. The
  structural half of #5294 is filed as **#5357** for the second slice, which the
  overseer inserts (see Follow-ups). The performance half is done and measured.

## What shipped

### Engine (`crates/hv-engine`, `crates/hv-core`)

- `openapi.rs`: the generator and the ops table.
- `hv-engine contract [--check]` writes or verifies the contract.
- `as_of` fields; typed enums; `FrameKind`.
- `WireRoute` now carries the route-level facts a board shows, so the client
  derives none of them: `name`, origin and final system and body, `depart_us`,
  `arrival_us`, `filed_us`.
- **`POST /dev/ui-metrics`** (§12.2). It takes:
  - frame and eval samples, with at most 4,000 per post;
  - ships known and drawn;
  - feed bytes and messages.

  `/metrics` exports `hvsim_ui_frame_seconds` and `hvsim_ui_eval_seconds`
  (histograms), `hvsim_ui_ships_known` and `hvsim_ui_ships_drawn` (gauges), and
  `hvsim_ui_feed_bytes_total`, `hvsim_ui_feed_messages_total` and
  `hvsim_ui_metrics_posts_total` (counters). It is not dev-gated, because meters
  change nothing in the world.
- `HVSIM_INSTANCE`, on `/health`.
- **Feed fixes:**
  - the streams now end on shutdown;
  - a resume from ahead of the world is refused.

  Both are under Repaired in passing.

### UI (`ui/`)

- **`feed.ts`**: the feed state and `apply()`.
  - The snapshot replaces the whole state.
  - A `route_changed` whose `route_gen` is lower than the one held is dropped.
  - `queue_joined` and `queue_changed` maintain each junction's queue.

  `FeedClient` wraps `EventSource` and keeps byte and message meters.
- **`hvcore.ts`**: loads `hv_core.wasm`, encodes segments into the shared
  buffer, and evaluates every ship in one call per frame.
- **`fleet.ts`** (`FeedFleet`, which replaces `LiveFleet`):
  - the roster is rebuilt from feed state once a second, with no network;
  - `ships()` evaluates once per frame and caches the result for 4 ms;
  - the meters are posted every 10 s;
  - known and drawn ships are counted separately.
- **Timeline and board.**
  - Open (queue) segments are striped amber. Forecast segments are faded and
    hatched, with a dashed outline.
  - The tooltip and the board say "forecast as of HH:MM".
- **Junction queue panel**: reads the feed's queue for that junction, which
  carries phantoms and real ships together, and makes no request of its own. The
  4 s `/junctions/{id}/queue` poll is gone.
- **Meters overlay** (key `p`). It shows:
  - frame and eval time, p50 and p95;
  - ships known and drawn;
  - feed status, bytes, messages and rate;
  - the last snapshot's size;
  - snapshots and reconnects;
  - `log_seq`.
- **Galaxy map scale.**
  - It culls off-screen nodes and ships.
  - It draws count badges for in-system ships.
  - A new `LabelGrid` (`overlays.ts`) declutters labels in priority passes: the
    selected and junction-host labels first, then the badges (always drawn), then
    the other labels, then the labels on ships in hyper.
  - Each pass is O(n) per frame; the old declutter was O(n²).
- **At-body grouping** (`atbody.ts`): one pass over the ships, keyed by the
  segment's body. It was O(ships × bodies) with a phase table.
- **The SHADOW badge** and an empty favicon.
- **The build.** `just wasm` builds `ui/static/hv_core.wasm` (gitignored), and
  `ui-dev`, `ui-build` and `ui-check` depend on it. The hv-engine Dockerfile
  gained a `wasm` stage that feeds the UI stage. `just rust` clippies hv-wasm for
  wasm32.

### Deleted

- `ui/src/lib/live.ts` (233 lines) and `live.test.ts` (127): the per-ship
  polling, the roster poll, the clock-model extrapolation and the dead reckoning.
- `contracts/engine-feed.json`, folded into `engine-openapi.json`.
- The old `contract` module in hv-engine, replaced by `openapi.rs`.
- `fetchJunctionQueue` and the `JunctionQueue` client type. The endpoint is
  still served; the UI no longer calls it.

### UI bugs that died with `live.ts`

- **Dead-reckoning drift.** Positions were straight-line extrapolations of the
  last 5 s sample. A ship accelerating, flipping or arriving between polls was
  drawn off its trajectory and snapped back at the next poll. Positions are now
  the segment's own closed form at the frame's sim time.
- **#5293 bug 3, the clock-jump fly-off.** After a scrubber jump, a sample taken
  before the jump was dead-reckoned to the new time, and every ship flew off its
  route for up to one poll. Evaluation now takes any sim time, so a jump is just
  a new `now`.
- **N requests per poll.** One `/fleet/{tp}/state` per tracked ship, every poll
  interval, which is O(ships) HTTP load. The feed pushes changes only.
- **The queue panel's 4 s poll** and its own stale-ETA window between polls.

Two periodic reads remain:

- the open ship panel's 5 s `GET /fleet/{tp}/state`, for from/to distances;
- the system map's 5 s body positions. Bodies are not on the feed.

The overseer accepted both for now, in the review of korg:5358.

## Tests

- `just check` is green: artifact, Rust (fmt, clippy native + wasm32, tests),
  pytest, ty, ruff, data, contracts, UI (svelte-check, prettier, vitest 77).
- **hv-engine `tests/contract.rs`** checks:
  - every endpoint against the Rust-generated contract;
  - every feed message against `FeedMessage`;
  - that the contract is current;
  - the health validator (`catching_up`, `backlog` and `instance` required);
  - `closing_the_feed_ends_open_streams`, which fails without the fix;
  - `a_resume_from_ahead_of_the_world_gets_a_snapshot`.
- **hv-wasm:** 4 unit tests, including a transit evaluated bit-for-bit against
  hv-core.
- **UI:** `feed.test.ts` (5), `fleet.test.ts` (9, including the 126-case wasm
  parity), and new `LabelGrid` and at-body tests.

## Feed client: disconnect and resume

Measured on kai against a local engine with 3,003 ships, in headless Chromium
(`.scratch/s056/reconnect.py`):

- **While the engine is down**, the overlay reads `feed: reconnecting`. The map
  keeps drawing every ship from the held routes (3,003 of 3,003 drawn), because
  evaluation needs no server.
- **Reconnect**: `EventSource` retries by itself and sends `Last-Event-ID`. After
  the engine restarted (restored from its shutdown snapshot, replaying 0 rows),
  the overlay read `snapshots / reconnects 1 / 1`. The client was resumed from
  the new process's ring, with no second 12 MB snapshot.
- **Server-side resume**, checked with curl:
  - `Last-Event-ID: head-3` replays exactly the three missed events and sends no
    snapshot;
  - an id older than the ring gets a snapshot;
  - an id ahead of the world gets a snapshot (new in this sprint).
- **On the client**, a fresh snapshot replaces the whole state, and a
  `route_changed` older than the held `route_gen` is ignored. So a replay that
  overlaps a snapshot cannot roll a ship back.

## Scale: frame time and UI meters

Headless Chromium on kai, 1600×1000, local release engine, dev clock. "Frame" is
the draw cost the UI measures. "Eval" is the wasm evaluation of every ship.

| Ships | View | fps | frame p50 / p95 | eval p50 / p95 | known / drawn | feed snapshot |
|---|---|---|---|---|---|---|
| 303 | galaxy | 60 | 1.3–1.4 / 1.5–1.7 ms | 0.3–0.4 / 0.4–0.6 ms | 303 / 303 | 1.21 MB |
| 303 | system (Manticore) | 60 | 0.6 / 0.7–0.8 ms | — | 303 / 16 | |
| 3,003 | galaxy | 60 | 4.5–4.7 / 4.7–5.0 ms | 2.4–2.5 / 2.6–2.7 ms | 3,003 / 3,003 | 12.07 MB |
| 3,003 | system (Manticore) | 60 | 3.1 / 3.3 ms | 2.5 / 2.7–2.8 ms | 3,003 / 149 | |

- `requestAnimationFrame` held 60 fps everywhere, p95 16.7 ms, with no long
  frames. At 3,003 ships the draw costs about 30 % of a 16.7 ms frame.
- The 3,003 ships are the shadow's own 303 plus 2,700 from
  `POST /dev/synthetic` (seed 5600, 0 rejected).
- **The wall Ken wanted to reach deliberately (#5294 comment 5465) is the
  snapshot, not the frame.** It grows linearly, at about 4 KB per ship: 12 MB at
  3,000 ships, sent on every connect that cannot resume. That is the measurement
  for the deferred region-scoped feed.
- The fleet board renders every row: 3,003 buttons at 3,003 ships. The frame
  rate is unaffected, but scrolling and search reflow are the next DOM cost.
  This is #5357.

**Bundle:** `ui/build/_app` is 168 KB of JS and CSS, or 58 KB of JS gzipped. The
largest chunk is 79 KB. **wasm:** 49,333 bytes, or 19.9 KB gzipped.

## What I saw (screenshots)

Taken headless against the local engine first; the shadow set is under
Deployed. Files are in `.scratch/s056/` (gitignored).

- **Galaxy map at 303 ships.**
  - All 171 systems are drawn, with the wormhole links.
  - Count badges sit to the left of the system nodes.
  - The Silesian cluster's labels no longer print over each other: the grid
    drops the lower-priority ones until you zoom in.
  - The canon re-fit's shape (sprint 053) reads as a spread galaxy, not a
    column.
- **System view (Manticore).**
  - The star, the planets and the hyper-limit ring are drawn.
  - The junction marker sits 7 light-hours out, at the bottom of the view, so a
    fit makes the inner system small at the left. That is accurate, but it looks
    odd.
  - The timeline under the selected ship shows its committed legs solid and the
    forecast legs hatched.
- **At 3,003 ships, the system view's in-flight transponder labels overprint**
  near the busy planets. The galaxy grid declutter is not yet applied in-system.
  This is in #5357.
- The Locate button's glyph renders as tofu in headless Chromium, which lacks
  the font. It is fine in a desktop browser.

## For korg:5355 (cutover)

- **The UI needs the Rust engine.** It needs `GET /feed`,
  `/hv_core.wasm` beside the SPA, and `POST /dev/ui-metrics`. Python serves none
  of these.
  - **`just deploy` (the Python image) is gated until cutover.** It would still
    build: the Python Dockerfile runs `npm run build`, which does not need the
    wasm at build time. But the UI it ships could not load ships. So
    `python-deploy-guard`, the first dependency of `deploy`, refuses before
    anything is built. `just rollback <tag>` likewise refuses a tag whose commit
    carries `crates/hv-wasm`, i.e. Sprint 056 or later. Pre-056 tags still roll
    back. `HVSIM_ALLOW_PYTHON_DEPLOY=1` overrides both, for a deliberate deploy.
  - **The cutover repoints `just deploy` at the hv-engine image (and its wasm
    stage) and deletes `python-deploy-guard` and the rollback check in the same
    change.** After that, `rollback` must also pick the right image name
    (`hv-engine`, not `hvsim`).
- **Fields the UI reads that only Rust serves:**
  - `HealthOut.instance`;
  - the `WireRoute` board fields;
  - `eta_as_of` and `arrival_as_of`.

  The UI reads nothing that only Python serves.
- **Endpoints the UI still calls over HTTP**, all served by Rust and validated by
  `tests/contract.rs`:
  - `/systems`, `/wormholes`, `/junctions`, `/nations`, `/fleet/ships`;
  - `/systems/{id}`, `/systems/{id}/bodies`, `/systems/{id}/places`;
  - `/clock` once at start, and `PUT /clock` in dev;
  - `/fleet/{tp}/state` (the ship panel), `/plan`, `POST /fleet/routes`;
  - `/health`.
- **Telling the two UIs apart.** The shadow shows an amber **SHADOW** badge, top
  centre, from `HVSIM_INSTANCE=shadow`. The live UI on 4667 shows none: it is
  the Python-served old build. After cutover the live service runs without
  `HVSIM_INSTANCE`, so it shows no badge.
- **`engine/openapi.json` and `hvsim-openapi --check`** go with `engine/` at
  cutover. Remove the `cd engine && uv run hvsim-openapi --check` line from
  `just contracts` at the same time.
- **Prometheus.** The `hvsim_ui_*` meters appear once a browser posts. No
  dashboard reads them yet.

## Repaired in passing

- **A connected browser held a SIGTERM'd engine open.** axum's graceful shutdown
  waits for open connections, and `/feed` streams never end. A stopping engine
  kept serving its subscribers, and the final snapshot was not taken until the
  browser left. In Docker that means SIGKILL after the 30 s grace, with no
  shutdown snapshot: the "clean swap replays nothing" property sprint 055 relied
  on.
  - The fix: `FeedHub::close()` (a `watch` flag) is called on the shutdown
    signal, and every stream ends on it.
  - Proved by `closing_the_feed_ends_open_streams`, which fails without the
    fix, and live: the engine now exits in 0.2 s with a browser connected,
    "snapshot taken".
- **A resume from ahead of the world got an empty replay.** A client whose
  `Last-Event-ID` is past the world's head (the database was reset under it)
  was "resumed" with nothing and kept stale ships. `FeedHub::since` now takes
  the world's head and returns `None` past it, which means a fresh snapshot.
  Proved by `a_resume_from_ahead_of_the_world_gets_a_snapshot`.
- **`just deploy` would have broken the live service.** This was found by the
  overseer's review of the wrap-up (korg:5358). On this tree, `just deploy`
  builds the Python image with the feed UI, and nothing stopped it. Once merged,
  main would have carried that trap to 4667. It now refuses before building:

  ```
  $ just deploy
  !! refusing to deploy the Python image to kubsdb:4667.
     This tree's UI needs the Rust engine's /feed and hv_core.wasm, which Python does not
     serve; the live service would show no ships. The cutover is korg:5355.
     Shadow (Rust, :4668): just deploy-shadow
     Roll back the live service:     just rollback <pre-056 tag>   (just image-tags)
     Deliberate override:            HVSIM_ALLOW_PYTHON_DEPLOY=1 just deploy
  error: Recipe `python-deploy-guard` failed with exit code 1
  ```

  `just rollback 0d55596d38a2` (a 056 build) refuses the same way. A 055 commit
  (`e587649`) passes the check. `deploy-shadow` is unaffected.
- **The favicon 404.** Every page load logged a console error for
  `/favicon.ico`. It is fixed with an empty icon link in `app.html`, and the
  headless console is clean.

## Follow-ups

- **#5357: the structural half of #5294.** The overseer ruled that it gets its
  own slice after the cutover, placed by the overseer, and stays open until
  then. It covers:
  - a dirty-flag rAF;
  - FleetBoard virtualisation;
  - a planner combobox;
  - a shared canvas-map base;
  - the `+page` state store;
  - the zoom-to-enter rule and the galaxy camera surviving a system visit;
  - the unit constants;
  - in-system label declutter at thousands of ships.
- **The snapshot size** (about 4 KB per ship, 12 MB at 3,000) is the measured
  input to the deferred region-scoped feed (#5294 comment 5465). It is not filed:
  Ken said he would decide when to hit that wall, and this is the number.

## Deployed (shadow)

At 2026-12-11 19:06 PST, deployed to the **shadow on kubsdb:4668** by
`just deploy-shadow`, from commit `0d55596` on this branch, before the ship. The
live Python service on 4667 was not touched.

**What ran:**

- The recipe re-ran `just check`.
- It pushed `hv-engine:0d55596d38a2` to the registry.
- The deploy gate passed: `route-check: active routes OK (18 against contract
  0.10.0; snapshot at log_seq 1011 + 150 rows after)`.
- Compose recreated the container, which reported healthy.

**Verified live:**

- **Restart.** The container restored from its snapshot at log_seq 1161 and
  replayed 0 rows. The old container shut down cleanly.
- **`/health`** returns `{"status":"ok","catching_up":false,"backlog":0,"instance":"shadow"}`.
- **`/ui/hv_core.wasm`** is served with 49,333 bytes.
- **The LAN address** http://192.168.1.60:4668/ui/ answers 200 from kai.
- **Headless Chromium on kai**, against that LAN address, with no console errors:
  - **Galaxy view.**
    - It ran at 60 fps, with frame 0.8 / 1.0 ms and eval 0.1 ms, drawing 18 of
      18 ships.
    - The feed snapshot was 52 kB, and the client connected with no
      reconnects.
    - The SHADOW badge shows at top centre.
    - All 171 systems are drawn with the wormhole links. Count badges sit at
      Manticore (4), Basilisk (3), Sol (3), All-The-Vibes (3), Sigma Draconis (2)
      and the Silesian cluster (2).
    - In the dense clusters (the Manticore/Silesia region and the west), the
      grid drops some labels until you zoom in. The dots stay.
  - **System view (Sol)**, opened by selecting Emerald Dawn (1.1.1), which is in
    layover at Earth on cycle 166.
    - Its two-leg timeline shows under the board row.
    - The ship panel fills in its fields.
    - The fit takes in Uranus and Neptune, so the inner system sits small at
      bottom left.
  - **Fleet board.** It lists all 18 ships with phase glyphs, and ↻ cycle badges
    on the repeating ones.
- The shadow runs without the dev clock, so `/dev/synthetic` is gated off there.
  The scale numbers above come from the local engine.

## Deployed (merged main)

At 2026-12-11 20:07 PST, `just deploy-shadow` deployed the squash-merged `main` to the shadow on kubsdb:4668. The merge was PR #63, merge commit `408252d`, and its CI run on `main` passed. Per the overseer's clearance (korg:5318 comment 5563), `just deploy` was not run. The guard refuses it in any case. The Python service on 4667 is unchanged.

- **Image:** `hv-engine:408252d04d2f`. The running container's revision label matches the merge commit.
- **Gate:** `route-check: active routes OK (18 against contract 0.10.0; snapshot at log_seq 1436 + 5 rows after)`.
- **Restart:** the new container restored from its snapshot at log_seq 1441 and replayed 0 rows. A feed subscriber was connected at the time. This confirms live that the old container's SIGTERM ended its feed streams and took its final snapshot.
- **`just shadow-health`:** returned `instance: "shadow"`, drain lag 0, 18 ships, 1 feed subscriber.
- **Wasm:** `http://192.168.1.60:4668/ui/hv_core.wasm` serves 200, 49,333 bytes.
