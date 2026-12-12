# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

<!-- kproject:begin — managed by kprojects; do not edit inside this block -->

## kproject conventions

This project uses the kproject minimal harness
(<https://github.com/kenhia/kprojects>). Keep context small; prefer doing
over ceremony.

### Layout

- `sprints/` — the project's evolution, one record per PR-sized unit of
  work (a "sprint")
  - `planning/` — planning docs; at minimum `roadmap.md` (the general plan)
  - `review/` — more formal reviews as the project matures
  - sprint records: `###-<short-name>.md` for small projects, or a
    `###-<short-name>/` directory of files for larger/more formal ones
  - a sprint record is one informal narrative: goal, decisions, what
    shipped, follow-ups — written during the sprint, not after
  - projects that deploy end the record with a `## Deployed` section:
    what shipped, where, when, and what was verified live — appended
    after the deploy, not predicted before it
- `docs/` — project documentation, architecture, usage
- `.scratch/` — git-ignored scratch space for user or agent ephemera;
  use it instead of /tmp
- `justfile` — dev recipes; default recipe is `@just --list`; `just check`
  runs the CI gates; `just deploy` (or variants) if the project deploys
- `.env` — git-ignored; tokens and environment vars

### Workflow

- One sprint ≈ one PR. Sprint proposals and work items are managed in
  `korg`; durable cross-project knowledge goes in `klams`.
- Mark each work item resolved as its work completes — don't batch the
  resolutions into sprint-ship. A proposal's progress should be readable
  while the sprint is running, which is the only time it is useful.
- If the korg or klams MCP tools are unavailable in your session, say so
  up front — don't silently work around missing infrastructure.
- A few projects share contract surfaces with siblings and have a
  **guiding plan** constraining how those change; most have none, and one
  grep is the whole cost of finding out. Grep the `index.md` routing
  table in `kai:~/src/tools/cross-project-planning` — a local path on
  kai, read through kaed from any other host (`root: "kai:src"`, path
  `tools/cross-project-planning/…`); don't clone a second copy. Not
  listed → nothing applies. Listed → read the mapped plan folder before
  planning sessions and before changing a contract surface it names, and
  amend the plan in the same ship when what you build diverges from it.
- TDD preferred: write the failing test first when practical.

### Tooling preferences

- Python managed by `uv`; lint/format with `ruff`; typecheck with `ty`
  (astral toolchain)
- License is MIT unless specifically directed otherwise

<!-- kproject:end -->

## Project

### Project status

Early development, executed sprint by sprint. Done so far: project skeleton
(Sprint 001); `ephemeris` (Sprint 002 — analytic positions + `where-is` CLI,
extended in Sprint 004 with moons/stations and a recursive body resolver);
`kinematics` (Sprint 003 — `Vec3`, the brachistochrone/coast solver, moving-
target intercept); and `flightplan` (Sprint 004 — `compile_plan` turns a filed
plan into absolute-time segments, `state_at` queries them analytically); and
`api` (Sprint 005 — FastAPI + SQLite + Docker: file a ship & plan over HTTP,
query state in real time). **Phase 1 is complete** — the canonical use case
(Earth → Titan Station → Earth) runs end-to-end as a service. **Phase 1.5
(Operate & Observe) is in progress**: deployed to `kubsdb` via the `justfile`
(M6); a Prometheus `/metrics` endpoint + Grafana "Ship Status" dashboard (M8).
Remaining: M7 live shakedown and M9 (`kdeskdash` handoff). **Phase 2 (galaxy) is
underway**: 2.0 froze the monorepo + boundary contracts; 2a (Sprints 010–011) added
the `universe-compiler` + `orbit-derive` + `coordinate-frame` tools and made the
engine load the compiled SQLite **universe artifact** — placing bodies (binary-aware)
in any system, the wormhole route graph + hyperspace model, and a Sol-origin galactic
frame. 2a.1 (Sprint 012) proved the pipeline on real expansion (Beowulf, Trevor's
Star, the Solarian Nevada class), stood up `docs/galaxy-changelog.md`, and codified
the `expand-galaxy` orchestrator skill. **Phase 2b is complete** (Sprints 013–016):
the engine was re-founded on a lazy discrete-event core (DES, Phase 1 parity), then
gained inter-system travel (hyper + wormhole), the canon hyperspace band model, and
the `tools/nav-planner` route-finder — a ship can now be auto-routed and flown
across the galaxy with realistic multi-day clocks (`just plan`). **Phase 2b.1
(operate the galaxy) is complete** (Sprints 017–018): canonical transponder ship
identity, and the `/fleet` HTTP API to file/fly/board planned routes — **deployed
to `kubsdb`** and validated with a live 5-ship shakedown. **Phase 2c is underway**:
Sprint 019 landed the engine's **first stateful resolver** — wormhole transit
**queues**. A ship reaching a junction joins a queue (an open-ended
`wormhole_queue` segment the fleet resolver fixes at arrival) and reports `queued`
with a counting-down position + ETA (`just queue-demo`); depth comes from a
seeded per-junction phantom-traffic knob (`traffic_intensity`, contract v0.4.0)
plus deterministic real-ship interleaving. Sprint 020 brought the queue to the
**deployed** service: it resolves the whole active fleet together (real-ship
interleaving on the board), surfaces `queue_position` on `/fleet`, implements the
contracted `GET /junctions/{id}/queue` (the "you are #3" board — real ships +
phantom, `just queue-board`), and emits per-junction queue-depth/wait metrics for
Prometheus/Grafana. Design is in `sprints/planning/006`. **Phase 2.5 (first-class UI) is
underway** (`sprints/planning/007`): a SvelteKit (Svelte 5) + Canvas-2D map app in `ui/`.
Sprint 021 landed the foundation + **galaxy graph** — placed systems as nodes in
the galactic frame, wormhole links as edges, pan/zoom, click → Side Data Panel,
At-a-glance + legend. Sprint 022 added the **LOD spine**: double-click / `Enter` /
zoom-in drills from the galaxy graph into a **per-system heliocentric top-down**
(star, planets/moons at live positions, hyper-limit ring, ride-on stations);
`Esc`/zoom-out leaves; a growing breadcrumb (`Galaxy → Sol → Sol / Earth`), zone
mode (`z`), fit (`f`), and a reserved `keymap`. Engine gained `GET /systems/{id}`
(hyper limit + stars + binary), `GET /systems/{id}/places`, and a Sol-bodies
delegate (Sol's JPL planets via `/systems/sol/bodies`). Sprint 023 made it **live**:
a sim-clock model + dead-reckoning render loop (rAF) animates ships on both scenes
(galactic motes in hyper, in-system dots with heading vectors), a **Fleet Board**
rail (collapsible, search, click-to-fly) shows the roster with a **Ship Timeline**,
and **Locate-a-ship** (search + per-ship show/hide) drives which ships render.
Engine gained `GET /fleet/{transponder}/route` (the timeline's segments); `/clock`
+ `/fleet/{tp}/state` (position + velocity vector) feed the live view. The engine
serves the built SPA same-origin at **`/ui`** (`HVSIM_UI_DIST`; multi-stage Docker
bundles it); `/` redirects there (the legacy Sol map was removed in Sprint 044). `just ui-dev` / `ui-build` /
`ui-check` (folded into `just check`). Sprint 024 added **junction queue panels**:
a nexus marker in the host system opens a live board (consuming 020's
`/junctions/{id}/queue`) — ordered real + phantom entries counting down
`transit in MM:SS` off the shared sim clock, `Esc` backing out progressively. That
closes the Phase-2c loop visually (resolver 019 → endpoint/metrics 020 → board 024).
Sprint 025 polished + **completed the Observer**: a dev-gated **time scrubber**
(play/pause via `rate 0`, rate presets, step, jump — `Space`/`,`/`.`), **faction
colours** (by transponder nation code), **layer toggles** (`l`), a **help overlay**
(`?`, rendering the keymap). Engine: `ClockUpdate.rate` now allows `0` (frozen).
**Phase 2.5 Observer is complete**; the **Controller** landed in Sprints 026–027
(`POST /plan` + the Flight Planner UI — file/route ships from the map). Sprint 028
(**map fidelity**) made the maps *look right*: binary stars now render at their
barycenter offsets (engine exposes per-star positions on `GET /systems/{id}`,
planets grouped/coloured by `parent_star_id`), and a deterministic ±22.5°
**bearing-arc** jitter in the frame tool spreads the galaxy so it's no longer a
vertical X=0 column (artifact regenerated; canon distances preserved) — resolving
KWIs #69/#68. Sprint 029 (**map polish**) added an adaptive **scale bar**
(ly↔AU↔light-min↔light-sec↔km, `scalebar.ts`), wormhole-**terminus markers** in
non-host systems (⇄ → the host junction's queue panel, from `to_terminus_name`),
**queued ships drawn at the nexus** instead of the star, and **clickable labels**
(hit-testing the text, not just the dot; shared `overlays.ts`) — resolving KWIs
#71/#74/#75/#70. The post-027 arc is **demo-first** (027 closed the Controller's
core). Sprint 030 (**living galaxy**) expanded the dataset via `expand-galaxy`:
**Haven** (Republic of Haven capital), **Gregor** (binary, a Manticore-Junction
terminus), **Erewhon** (host of the second junction), and the **Andermani Empire**
cluster (**New Berlin** + **Durandel**, placed galactic-west/left of Manticore to
balance the map per a reference fan map) — 16 systems / 11 built — plus real
**nation** records (Haven, Grayson, Beowulf, Solarian League, Erewhon, Andermani
Empire, no longer stubs, #66) and more People's Navy hulls (36 ships). The frame tool's
bearing-arc gained a **3° floor + per-system `bearing_offset_deg`** (random-at-
incorporation, frozen) so new systems land naturally; `expand-galaxy`/the
system-scribe now document the model (#79). Sprint 031 (**demo polish**) reformatted
the Fleet Board to a leading **phase glyph + full ship name**, made **ship detail**
rich (phase/ETA/destination/distance + real & **apparent velocity with the hyper
band** — engine now exposes `band` on `StateOut`, part of #72), and added a
LOD-aware **Locate ship** button (`camera.centerOn`; interstellar ships engage a
**galaxy follow-lock** — `z`/`Esc`, zoom-in stops drilling into systems — so you can
watch a ship fly interstellar; the galaxy scale bar steps to light-hours/min when
deep). Sprint 032 (**demo polish II**) added a Fleet Board **filter** (hide-arrived +
per-nation checkboxes by name) and **at-planet ship labels** (a leader off the
planet label lists the transponder codes of ships parked there, instead of
overlapping dots). Sprint 033 added a **non-canon Easter egg** — the **All-The-Vibes**
tribute system (~250 ly NE of Sol; G2 star Vibe; worlds named after LLMs — Phi, GPT,
Claude, Gemini, Llama; nation code 42; the experimental 927 G / Theta-band
**StarterKit** personal transport: ATV Phoenix / TokenMasterX / PaperBoard) for the
ATV AI-enthusiast community demo (Sprint 034 added the `atv-add-ship` skill + intake
flow). Sprint 036 (**dashboard pass**, korg #177) finished the visible-UI backlog:
Fleet Board **sort** (#81), a **multi-leg stacked Ship Timeline** (#73), ship-detail
**acceleration** (`StateOut.acceleration`, g + km/s²) + from/to-body **distances**
(#72), and an **openable per-planet ships-at-rest panel** (#78). Sprint 037
(**wormhole run-to-nexus**, korg #186 / #76) fixed the "teleport to the queue"
bug: a junction now carries an **in-system nexus location** (`nexus_dist_lmin` +
fabricated `nexus_bearing_deg`, contract **v0.5.0**; Manticore's is canon at 7
light-hours), the engine flies a host-originating wormhole leg **out to the nexus
(~a day) before it queues** (`Universe.junction_nexus_position`; `compile_route`
inserts the run-out, skipping it for a straight-through transit already at the
nexus), the `wormhole_queue` now **reports the nexus position** so a queued ship
rests there, and `GET /junctions` exposes `nexus_position` so the UI marker + the
ship agree. Per-terminus entry points on the non-host side stay deferred (#77).
Sprint 039 (**nav & routing**, korg #185) landed the three route/queue-mechanics
items. **Repeating routes** (#59, executing the standing design in
`sprints/035-repeating-routes.md`): a ship can be filed on an itinerary it *lives
on* — `hvsim.route.repeat` holds a round-trip template (legs, per-stop layover
**ranges**, seed, optional `every-N` rules, forever or N cycles), layovers are
derived from `hash(seed, cycle, stop)` rather than stored, and `route_at` walks
memoized cycle boundaries to compile **only** the cycle covering the queried
instant — still lazy, analytic and tick-free. The filed doc is a new schema
(**`hvsim.repeating-route/v1`**) in the same `RouteRow` (no DB change);
`compiled_at`/`fly_filed` dispatch either schema, so every read path resolves the
active cycle and `cycle`/`cycles` surface on `StateOut`/`RouteOut`/the board (a
**↻ cycle N** badge + a Flight Planner **repeat** toggle). `just seed-routes`
files repeating couriers so the map bustles unattended. **Queue fairness** (#67):
a junction is now a **reservation calendar** (first-fit booking that never moves)
and the fleet resolver folds in **filing order**, so a route filed later can never
push an earlier filer's slot or ETA — while an early arrival still uses an idle
nexus; positions are repaired from the finished calendar so `#N` matches the
board. **Route graph** (#64): `hvsim.route.graph` precomputes the static topology
once per artifact and caches a Dijkstra table per ship **speed class**
(`k = T_year / (band mult x cruise c)` s/ly); the finder costs only that scalar
plus the dynamic last mile. Grafana dashboards are a deferred parallel track. A
UI/lore glossary lives in `docs/terminology.md`. Sprint 040 (**backlog-drain
sweep**, korg #2222) touched three unrelated corners: **deploy now goes through
the homelab docker registry** (`just deploy` tags + pushes
`<registry>/hvsim:<short-sha>` and `:latest`, the host pulls and
`deploy/remote-up.sh` asserts the running container's image ref + revision label;
`just rollback <tag>` / `just image-tags`; `HVSIM_REGISTRY` in `.env`) instead of
`docker save | ssh docker load` (#58/#1018); the **`/fleet` resolve is memoized**
on the active route-set, cutting `GET /fleet` 56.9->11.4 ms and `/fleet/ships`
47.6->1.9 ms on the 40-ship fleet — bounded by the active repeating **cycle
window** (`ActiveRoute.valid_from`/`valid_until`, `repeat.cycle_window`) so it can
never serve a stale cycle, and still a memo of a pure function rather than a tick
(#476); and the **UI poll pauses on a hidden tab** (`LiveFleet.setHidden`,
`visibilitychange`), which is what the 2026-07-18 kubsdb CPU spike was (#477). Sprint 041
(**linked nations**, korg #4472 / #66) authored the last three nation stubs —
**Masada**, the **Silesian Confederacy**, the **Star Empire of Manticore** — so
no nation is a compiler stub; `just validate-data` now fails a built system whose
`star_nation_id` has no `nations/` record, and the system scribe authors a new
system's nation in the same pass. Sprint 042 (**data pipeline hardening**, korg
#5296, program #5320 slice 1) made validation a **hard gate**: `hvsim-data
validate` (in `just check`) and `compile` fail on any schema, reference or
uniqueness error, naming file and id; every data kind has a **strict** schema
(unknown keys fail). The data tools are one package, `tools/hvsim-data`
(validate/orbits/frame/compile/summary). Ships live per nation in
`data/ships/<nation-id>.json` with class `code`/`hull_code` on the records;
nation `code`/`short_name`/`color` on the nation (served by `GET /nations`, so the
UI has no nation tables); wormhole links derive from termini; orbit-derive is
fill-only with canon `orbit_anchor`s in data; contract **v0.6.0** (version's one
home is `schema.sql` line 1, the engine refuses a mismatch). Seven tool bugs fixed
(T1-T7), incl. `distance_ly` now from Sol. The 2026-12-10 review that drives
program #5320 is in `docs/reviews/`. Sprint 043 (korg #5308, slice 2) wrote the **event model + arrival-resolved
junction queue spec** the Rust port builds from:
`docs/design/event-model-and-junction-queue.md` (design only, no code).
Sprint 044 (korg #5297, slice 3) cleaned the engine up before the port.
**Phase 1 is deleted**: `/ships`, `/bodies` and the legacy Sol map at `/` are gone
(`/` redirects to `/ui/`), and `/metrics` is built from the galaxy fleet.
**Sol is an ordinary artifact system** (`data/systems/sol-system.json`, with JPL
per-century rates on its orbits; contract **v0.7.0**). The phantom-traffic RNG is
the portable spec-§4 generator (`hvsim.rng`). `just golden` regenerates the
**golden-state parity dump** (then `engine/tests/golden/parity.json`, times in i64 µs,
queue depth and filing-order fairness marked as intended breaks), which the test
suite checks. The gate gained `ty`, ruff over every tool, and GitHub CI. Deploy
gates on `hvsim-route-check` (every active route must compile against the new
artifact) and `compose up --wait`. Sprint 045 (korg #5298, slice 4) made the API
shape **single-source**: `engine/src/hvsim/api/schemas.py` -> `hvsim-openapi` ->
`contracts/engine-openapi.json` -> openapi-typescript -> `ui/src/lib/api.gen.ts`,
both generated (`just openapi`) and drift-gated in `just contracts`; never
hand-edit either. `Phase`/`SegmentKind`/`Frame` are defined once in `hvsim.des`
and are enums in the contract. It also swept the review's UI bugs. Sprint 046 (korg #5313,
slice 5) **re-placed the galaxy from a fan map**: `data/placement/fan-map.json` is
168 positions digitised from "Honorverse map recreation" by starfleet (attributed;
the image is gitignored, never committed), and `hvsim-data place` (`just place`, in
`compile-data`) uses it as a soft bearing guide inside each canon direction's arc,
freezing `location.bearing_offset_deg` + `bearing_source` (`fan-map`/`hand`) and an
out-of-plane `location.y_offset_ly` (normal sd 35 ly within ±100 for new systems;
the 12 pre-046 ones ±10). The frame keeps canon distances exactly (Y gap capped at
d/2). `coord_y_ly` is now populated: contract **v0.8.0**. Sprint 047 (korg #5314, slice 6) loaded the
first batch of **canon systems** (#5306): every terminus of the modelled junctions
now leads to a built system (the stub `phoenix` became `terra-haute`), plus the
fan-map systems with a canon distance or direction (the Maya Sector, the
Talbott/Lynx chain, Casca, Candor, Barnett, Tiberian) and the **Asgard junction**
— 40 built systems, 18 nations, 3 junctions. The rest of #5306 (bound-only and
map-only systems, Silesia, the other junctions, the ship registry) is listed in
`sprints/047-canon-systems-batch-1.md`. Sprint 048 (korg #5334, slice 6.3) loaded **batch 2**:
the bound-only systems (each bound checked after framing), the rest of the
Talbott Cluster (Celebrant and Tillerman moved apart to canon's 400 ly), the
off-map systems with canon distances, and the **Visigoth, Yildun and Felix
junctions** plus the Idaho and Mannerheim–Warner **bridges** (junctions of
`class: "bridge"`) — 71 built systems, 23 nations, 8 junctions. What is still
missing (map-only systems, Silesia, stub termini, unanchored bridges, ships) is
listed in `sprints/048-canon-systems-batch-2.md`. Sprint 049 (korg #5335, slice 6.6) loaded **batch 3**: every remaining
fan-map row matched to canon (map-only systems, the Alliance/Haven front, the Maya
southern belt) and the **Silesian Confederacy** (the `silesia` stub is built), plus
the Congo and Roulette–Limbo bridges — 171 built systems, 29 nations, 10 junctions.
Bulk authoring goes through **`hvsim-data author SPEC`** (spec in `data/authoring/`).
The 12 unmatched map rows carry their reason on the row. Sprint 050 (korg #5336, slice 6.8) grew the **ship registry** from
40 to **302 ships** (202 canon, 100 non-canon) and 15 to 64 classes: named canon
ships per nation from the wiki, ten seeded non-canon merchant blocks, and the six
**Treecat-class** ships read once from the treecat project (non-canon, no runtime
link). `hvsim-data author` now writes `ship_classes`, `ships` and seeded
`generated` blocks (spec `data/authoring/050-ship-registry.json`; raise a block's
`count` to grow traffic). Every ship has a **home port** (`home_system_id`, a
built system, never a stub): contract **v0.9.0**.
Sprint 051 (korg #5307, slice 7) started the **Rust port** beside the Python
engine: a cargo workspace at the repo root (`crates/`, toolchain pinned in
`rust-toolchain.toml`) with **hv-core** (pure maths — `SimTime` i64 µs, unit
newtypes, frame-typed `Vec3<Heliocentric|Galactic>`, kinematics, Kepler, the §4
RNG, the segment model; no I/O, builds for wasm32) and **hv-universe** (the
artifact loaded once into typed memory; parent-chain body placement). Both are
**bit-exact** against the golden dump for every ephemeris case and every exact
route sample they cover (`crates/hv-universe/tests/golden.rs`); `just rust` is
in `just check`. The Python engine stays frozen and deployed until cutover.
Sprint 052 (korg #5315, slice 8) added **hv-sim**: the route compiler and the
route finder (a sparse graph — hyper edges only into wormhole endpoints and the
destination, the same optimum), and the **event model** of the queue spec — one
global pending queue ordered by `(t_us, kind_rank, tie_key, seq)`, commands
applied through it (`route_filed`, `route_aborted`, `clock_set`) and
`route_complete`, a route committed up to its first junction's open queue with
the rest forecast, repeating routes as the first **policy**, and the SQLite
`event_log` + `snapshot` + `engine_meta` with a verified restart replay
(`hv-sim-backlog` is the throughput meter: ~188 k events/s drained, ~96 k/s with
the log, on kai). Every exact golden route and planner case passes in full,
bit-exact (`crates/hv-sim/tests/golden.rs`). Missing data now refuses a route
instead of flying to the star centre. Contract **v0.10.0** adds
`transit_model.comm_range_ls` (N = 2 light-seconds) for slice 9's live junction
queue. Intended differences from Python are listed in
`docs/design/rust-port-intended-differences.md`.
Sprint 053 (korg #5348, slice 7.5) did Ken's **one-time galaxy re-fit** (#5340)
while Python could still regenerate the golden dump: the target is the fan map
**scaled to canon** (×512/546), 20 systems' non-canon knobs were re-chosen
(`bearing_source: "refit"`; Erewhon's invented 250 ly, Durandel so Asgard sits on
its dot, Barnett's Y, the Talbott bearings), every canon check holds, and every
non-canon fitting choice is recorded in **`docs/placement-source-of-truth.md`** —
the hv source of truth; read it before placing anything. `place`/`author` now
measure from the reference's framed position to the scaled map. The PD anchor
moved to **1905 PD** (#5347). The golden dump came out byte-identical.
Sprint 054 (korg #5316, slice 9) made the **wormhole junction a live queue** in
hv-sim (`crates/hv-sim/src/junction.rs`). A ship joins at **comm range**, 2
light-seconds from the nexus, solved in closed form on its run-out. The
junction serves **strict FIFO**, one transit per `interval(M)`. Simultaneous
crossings go in filing order. Each `transit_start` **recompiles** the ship's
later legs from the far side (`compile_route_with`) and commits them to the next
junction. Forecasts are refreshed at the ship's own events. Every junction runs
its own **phantom traffic** on `junction:<id>`, calibrated by M/D/1 so the mean
depth is `traffic_intensity`; over 10 sim-years every junction is within 2.6 %.
`WorldConfig::quiet` turns phantoms off for tests. Phantom traffic is 93 % of
events, and the log grows about 1 GB per sim-year. The as-built choices are in
spec §16; the shadow comparison's expectations are in
`docs/design/rust-port-intended-differences.md`.
Sprint 055 (korg #5317, slice 10) put the Rust engine behind HTTP: **hv-engine**
(`crates/hv-engine`, axum, one static musl binary on `scratch`, 12.9 MB) serves
every Phase 2 endpoint of `contracts/engine-openapi.json` (still Python-generated
until cutover; `tests/contract.rs` validates every Rust response against it), the
**SSE feed** `GET /feed` (snapshot on connect, then one message per change, forecasts
flagged, `Last-Event-ID` resume; its shapes in the Rust-generated
`contracts/engine-feed.json`, drift-gated in `just contracts`), the §12 knobs
(`phantom_scale_set` is a logged command; dev-gated `/dev/synthetic` files
`9999.k.n` ships) and meters, including event-log growth, on `/metrics` with
Python's metric names kept. §9.2 **pruning** is built (`HVSIM_LOG_RETAIN_DAYS`,
default 7 sim days). It runs in **shadow** on kubsdb:4668 (`just deploy-shadow`,
own compose project `~/hv-engine`, DB at `~/hv-engine/data/`, gated by
`hv-engine route-check`) beside the live Python service on 4667; nothing switched.
Junction-free routes match Python exactly; the comparison, the feed and resource
numbers are in `sprints/055-rust-port-4.md`, as-built notes in spec §17.
Sprint 056 (korg #5318, slice 11) moved the **contract source to Rust** and put
the **UI on the feed**. `contracts/engine-openapi.json` is generated by
`hv-engine contract` (`crates/hv-engine/src/openapi.rs`; it absorbed
`engine-feed.json`), `api.gen.ts` from it, both drift-gated in `just contracts`;
`Phase`/`SegmentKind`/`Frame` are hv-core enums. Python, still live on 4667 until
the cutover (korg #5355), is held to its frozen `engine/openapi.json`. The UI's
polling and dead reckoning (`live.ts`) are gone: `feed.ts` folds `GET /feed`
(snapshot, changes, `Last-Event-ID` resume) and `fleet.ts` evaluates every ship's
segments with **hv-core compiled to wasm** (`crates/hv-wasm`, a C ABI over one
f64 buffer, 49 KB; `just wasm` builds `ui/static/hv_core.wasm`). **The browser
never originates a draw or a committed value.** Open (queue) and forecast
segments draw distinctly; the junction panel reads the feed's queue. UI meters
(`p`, and `POST /dev/ui-metrics` -> `hvsim_ui_*`). The galaxy map culls,
aggregates in-system ships into count badges and declutters labels on a grid:
60 fps at 3,003 ships (frame 4.6 ms, eval 2.5 ms). `HVSIM_INSTANCE` labels a
deployment (the shadow shows a SHADOW badge). As-built notes in spec §18.
Sprint 057 (korg #5355, slice 11.5) was the **cutover**: **hv-engine is the
service** on kubsdb:4667 and the **Python engine is deleted** (`engine/`, its gate
legs, `engine/openapi.json`, the Python deploy path; the last commit with it is
tagged **`python-engine-final`**). `just deploy` builds the hv-engine image into the
same compose project (`~/hvsim`, container `hvsim`, volume `hvsim-data`, so the
Prometheus target, every metric name and the volume are unchanged), gated by
`hv-engine route-check`; the shadow on 4668 is retired and its world (Python's 18
routes, flying since Sprint 055) became the live one. Restart after an artifact
change under a crash tail **migrates** the tail (spec §19: verified replay first,
else re-apply the tail's commands under the new artifact). The golden file is
**generated by hv-sim** (`hv_sim::golden`, `crates/hv-sim/tests/golden/parity.json`,
`just golden`; exact cases still equal the Python values). `nav-planner` and
`shakedown.py` are HTTP clients of `POST /plan`. Deploy + rollback (incl. back to
Python): `docs/deploying.md`.
Sprint 058 (korg #5353, slice 10.5) was the **"Rust isn't Python" review**
(`docs/reviews/2026-12-11-rust-isnt-python.md`): what the port left as JSON,
strings, tuples and bare integers is typed (event results in `hv_sim::result`,
parsed routes held as `FiledRoute`/`RepeatingDoc`, error enums, `SimTime`
fields, `FrameKind`, `StarRole`), with no stored format and no number changed.
`crates/hv-sim/tests/compat.rs` restarts on a database written by the
pre-review engine (`HVSIM_COMPAT_DB` points it at any other). Where Rust mirrors
Python on purpose (rounding, the layover draw, float order, lenient documents)
the code says so and the report lists the decision each needs (K1-K7).
Sprint 059 (korg #5372, K6 and K7) typed the **identifiers**: `hv_core::id` holds
`SystemId`, `BodyId`, `JunctionId` and `Transponder` (each an `Arc<str>`,
serialised as the bare string, with no `Deref` to `&str`). They are used across all
five crates and in the HTTP path parameters, and an internal `BodyRef { system,
body }` replaces the `(system, body)` pairs. The stored, wire and feed shapes keep
their flat string fields, and no stored byte changed. Construction refuses nothing:
a name is validated by its lookup, which keeps its frozen refusal wording.
Sprint 060 (korg #5359; #5362 and part of #5357) dealt with **map overload**. The
galaxy map's labels are laid out by one pure module, `ui/src/lib/galaxyLayout.ts`
(a unit test holds "no two labels overlap" on the real galaxy at every zoom
step). Systems crowded together on screen become a **zone** that names only its
**key systems**; the **Systems panel** (`s`) pins more (default Sol + the
junction hosts, kept in `localStorage`). **Ships are not drawn on the galaxy map
by default**: count pills, zone totals and motes hint at traffic (layers
`traffic` / `galaxyShips`). Both maps share a dirty-flag render loop
(`frameLoop.ts`) and the label index; zoom-to-enter needs the cursor on a system
that stands alone; the galaxy camera survives a system visit; the system view
frames the primary star's system with edge pointers to the rest.
`just deploy-preview` puts a checkout on **kubsdb:4668** on a copy of the live
database (`deploy/preview/`, `just preview-down`).

**Galaxy data flow:** `data/` JSON (source of truth, CC BY-SA) → `just
compile-data`, which runs `derive-orbits` (fill-only) + `place` (fan-map bearing guide + out-of-plane Y, fill-only) + `frame` (fabricated orbits
+ Sol-origin galactic coords, canon:false), validates, and compiles →
`build/universe.db` (artifact, contract version on `schema.sql` line 1) → engine loads it (`HVSIM_UNIVERSE_DB`). The artifact carries systems
(coords, binary, per-star hyper limits), bodies, the wormhole route graph +
transit model (+ per-junction nexus location), and the hyperspace bands. Query via `where-is --system <sys>
<body>`, `GET /systems`, `/wormholes`, `/junctions`, `/systems/{a}/distance/{b}`
(canon wormhole span if linked, else frame). **Sol** keeps the real JPL
approximate elements (artistic license — Sol tracks the *actual* current planet
positions), but since Sprint 044 they live in its data file (`rates_per_century`)
and the artifact like any other system's orbits; Honorverse systems use
fabricated orbits.

**Growing the dataset:** use the `expand-galaxy` skill — it sequences the
`honorverse-*-scribe` skills (canon judgment) → the pipeline above → engine verify
→ a `docs/galaxy-changelog.md` entry. `just galaxy-summary` prints a markdown
snapshot of the artifact (built-vs-stubbed systems, counts of bodies/classes/ships/
links) so changelog entries are generated from truth, not memory.

**Harness:** Sprint 038 put the repo on the **kprojects minimal harness** — the
managed block above, `sprints/{planning,review}/`, and the root `planning/`
folded in as `sprints/planning/`. No behaviour changed; `just check` was already
the gate and was left as-is.

- `sprints/planning/004-project-plan.md` is the authoritative design; read it first.
  (`001`–`003` are earlier M365 Copilot transcripts kept for context.)
  `sprints/planning/roadmap.md` is the Now/Next/Later view.
- `sprints/` holds one short spec + task list per sprint. Check the highest-
  numbered file for what's in flight; a sprint is done only when every
  acceptance criterion in it is verified.

### What this project is

An "Honorverse" (David Weber) space-travel simulator. The **core value is
realism of the clock**: ships take real wall-clock hours/days/weeks to reach
their destinations, and the system reports where everything is *right now*.
It is deliberately **not** fast or flashy — do not optimize toward arcade-speed
travel or heavy graphics.

### Architecture intent (read before designing anything)

The system is decomposed so that the physics never mixes with world-building.
This separation is load-bearing — preserve it:

- **Ship simulator microservice (Phase 1, the current focus)** stays *dumb,
  deterministic, and math-driven*. It never invents lore, never computes routes.
  It compiles a filed flight plan into absolute-time `Segment` rows (each a
  closed-form piece of trajectory) and answers "where is everything at time T"
  analytically. **There is no game loop and no background physics tick** —
  state queries evaluate kinematics at the current timestamp. This gives zero
  drift and full cacheability; do not introduce a simulation loop.
- **`SimClock`** (epoch offset + rate multiplier) is the only time source.
  Production runs at rate 1.0 — that real-time pacing is the whole point.
  The rate/jump controls exist for dev and tests so a multi-hour trip can be
  fast-forwarded; never hardcode `now()` in domain code, go through the clock.
- **Universe builder, hyperspace/wormholes (Phase 2)** and **combat + LLM
  narrative + admiral agents (Phase 3)** are separate services added later.
  The ship simulator gains only new *segment kinds* (e.g. `hyper_cruise`,
  `wormhole_transit`); route planning and worldgen live outside it.

#### Physics facts that constrain the math (verified in `004`)

- Newtonian kinematics with a velocity cap (0.6c). Reaching 0.6c at 250 g needs
  ~44 AU of runway, so the cap rarely engages in-system; relativity is a 2–6%
  effect and is only *reported* (`subjective_time_delta`), not simulated.
- In-system Sol trips are **brachistochrone** (accel, flip at midpoint, decel) —
  Earth→Saturn ≈ 12.7 h peaking at ~0.187c. The solver must handle both the
  brachistochrone case and accel/coast/decel, plus a moving-target intercept
  (the destination planet moves during the trip; solve by fixed-point iteration).
- Planet positions come from analytic JPL approximate Keplerian elements
  (J2000) — deterministic and offline, no external API calls.

Keep `ephemeris` and `kinematics` as **pure functions** so they are testable
without running the service.

### Monorepo layout (since Sprint 009 / Phase 2.0)

```
crates/      the engine (Rust, MIT): hv-core (pure maths), hv-universe (artifact),
             hv-sim (route compiler + finder, event queue + log, live junction queue,
             golden generator), hv-engine (the axum service + SSE feed, on kubsdb:4667),
             hv-wasm (hv-core for the browser, a C-ABI wasm module)
tools/       hvsim-data (one package: validate/orbits/frame/compile/summary), nav-planner (POST /plan client), scribe helpers
data/        Honorverse dataset, JSON source of truth — SEPARATE license (CC BY-SA)
contracts/   the language-agnostic seam: universe-artifact SQL DDL + engine OpenAPI
ui/          Phase 2.5 front-end — SvelteKit + Canvas-2D galaxy app (Sprint 021)
sprints/     sprint records + `planning/` (design docs) + `review/`
deploy/ grafana/                      ops, observability
justfile     workspace orchestration
```

The engine is **Rust only** since the Sprint 057 cutover; the Python projects
left are the tools under `tools/` (each its own `uv` project). `data/` is **CC
BY-SA 3.0** (its own `LICENSE`); the code stays MIT. `contracts/` is versioned
and frozen per minor version — the seam between the engine, the data tools and
the UI.

### Toolchain & commands

The engine is a cargo workspace at the root (toolchain pinned in
`rust-toolchain.toml`); the tools are Python `>=3.12` under `uv` (run from each
tool's directory). A local engine:

```sh
just artifact ui-build
HVSIM_UNIVERSE_DB=build/universe.db HVSIM_ENGINE_DB=.scratch/dev.db \
  HVSIM_UI_DIST=ui/build HVSIM_DEV_CLOCK=1 HVSIM_BIND=127.0.0.1:4667 \
  cargo run --release -p hv-engine -- serve
```

From the repo root, the `justfile` orchestrates: `just rust` (cargo fmt/clippy/
test incl. the golden file + hv-core's wasm32 build), `just contracts` (the
generated OpenAPI + UI types are current, the DDL builds, the spec lints), `just
openapi` (regenerate both after an API change), `just build`/`deploy`/`rollback`/
`health`/`fleet`/`seed-routes`/`plan`, `just artifact` (compile only), `just
golden` (regenerate the golden file with hv-sim). The validation gate before
shipping is `just check` (artifact, the Rust gate, the tools' tests + ruff + ty,
data checks, contracts, UI), all clean; CI runs the same recipe.

Deployment is driven by the root `justfile` (`just` to list recipes): `just
deploy` ships the image to the host and brings the stack up, `just health` /
`just fleet` query it, `just seed-routes` files demo ships. The target host/port come
from `.env` (`HVSIM_HOST`/`HVSIM_PORT`, default `kubsdb:4667`); `cp .env.example
.env` to override. The deployed instance runs real time with `PUT /clock` off.

In comments/docstrings/strings, write math with the ASCII hyphen-minus `-`, not
the Unicode minus `−` (U+2212), which renders confusably. Ruff RUF001/002/003
enforce this; en/em dashes (`–`/`—`) are allowed for ranges and prose.

**The rest of this section describes the Python engine's design** (deleted at
the Sprint 057 cutover; read it at tag `python-engine-final`). The model it
describes carried over to the Rust crates — kinematics/ephemeris/segments →
hv-core, the artifact → hv-universe, `route/` + `des/` → hv-sim (now an event
queue, spec `docs/design/event-model-and-junction-queue.md`), `api/` →
hv-engine — and the differences are listed in
`docs/design/rust-port-intended-differences.md`.

Package layout under the Python `engine/src/hvsim/`: `ephemeris/`, `kinematics/`,
`flightplan/`, `route/`, `clock/`, `universe/`, `des/`, `api/`. Kinematics and
ephemeris stay **pure functions** — unit-testable without the service running.

**`des/` is the discrete-event execution core** (Sprint 013, Phase 2b
re-founding). Filed segments become boundary *events*; `Simulation.state(T)`
replays events up to `T` then evaluates the active segment analytically —
preserving the zero-drift, **no-loop** guarantee (events are sparse, one per
boundary; there is still no per-tick physics loop) while structurally admitting
the resolver-fixed, open-ended boundaries the Phase 2c wormhole queue needs.
`flightplan.state_at` delegates to it. The segment kinds are a closed set with
exhaustive dispatch (`des/model.py`) — the seam new travel modes plug into.
`SimClock` also carries the **PD calendar** (PD ↔ T-year ↔ epoch: 2026-01-01 is
1905 PD since Sprint 053, korg #5347; it was 1890 PD); it labels the sim timeline
without changing `now()`.

**`route/` is multi-mode interstellar travel** (Sprint 014). A filed `Route` of
mode-tagged legs (`nspace` / `hyper` / `wormhole`) compiles via `compile_route`
into DES segments: a hyper leg → an n-space **run out** past the origin star's
hyper limit + `hyper_cruise` (accel/coast/decel at apparent = band-multiplier × real velocity) + an n-space
**approach** to the target body; a wormhole leg → an n-space **run out to the
junction nexus** (Sprint 037, host-originating legs only) + `wormhole_queue` +
`wormhole_transit` (instant + fixed `buffer_normal_s`). (The run-out/approach are
the mundane impeller legs to and from the hyper limit — *not* the Honorverse band
"climb/descent".) Every
parameter (bands, per-star `hyper_limit_lmin`, distances, buffer) is **read from
the artifact** via new `Universe` accessors — the engine stays a configurable
physics box. In-system positions are heliocentric per system; an interstellar
`hyper_cruise` reports a **galactic-frame** position (`ShipState.frame` /
`.system` say which). The coast phase finally fires on long n-space legs. Demo:
`just demo-route` (Sol → Beowulf → Manticore → Grayson).

**Hyperspace band model** (Sprint 015) is **David Weber's own canon chart**
("Effective Speed By Hyper Band", recorded in `data/hyperspace/hyperspace.json`
with a special copyright note in [data/README.md](data/README.md)):
`apparent = velocity_multiplier(band) × real_cruise_velocity` (warship 0.6c /
merchant 0.5c). Each `ship_class` has a **`max_hyper_band`**; an individual ship
may **override** class stats (`ovr_*` columns → effective stat =
`COALESCE(ship.ovr_x, class.x)`, via `Universe.effective_ship`). Every ship must
have a class; a classless one gets an auto **`singleton`** class. The per-band
translation bleed-off + Iota-needs-streak-drive are recorded but not enforced on
v1 clocks (band-climb time is noise; only the 0.3c alpha-translation is a limit);
nation/era caps (e.g. Grayson pre-Alliance Gamma) await `ALLOW_ANACHRONISMS`
enforcement. Contract is **v0.2.0**.

**`tools/nav-planner/` is the route-finder** (Sprint 016) — the first tool that
depends on the engine package. Dijkstra over placed systems (hyper edges all-pairs
by frame distance with ship-aware band-speed weights; wormhole edges from the link
graph, weight ~buffer) → a **filed-route JSON** (`hvsim.route.to_filed` /
`from_filed`, the planner↔engine seam and the "flight plan for approval"). The
engine loads + flies it via `fly_filed_route`, guarded by
`Simulation.navigable_location(when)` — a phase-based derivation of the ship's
current navigable point (predeparture/layover/arrived → a body; in-motion → None):
outside dev mode the route origin must equal it, else reject (re-routing a moving
ship is deferred). `nav-plan` CLI / `just plan`.

**Route-finder relocated into the engine** (Sprint 026, Phase 2.5 Controller): the
Dijkstra finder now lives in **`hvsim.route.find`** (`plan_route` +
`plan_route_multi` for ordered multi-destination), so the API can plan over HTTP
without a circular dep. `tools/nav-planner` is now a **thin CLI wrapper**
re-exporting `plan_route`. The engine serves **`POST /plan`** → `{filed, route}`:
the filed-route doc to commit **plus** a compiled preview (segments + ETA),
*computed not filed* — the UI previews, then commits via `POST /fleet/routes`. (This
revises the earlier "route-finding stays in the tool"; HTTP planning makes finding
a first-class engine capability. Physics + finding live in the engine; the UI owns
no logic.) Sprint 027 added the **Flight Planner UI** (Controller): `m` opens it →
pick a ship (from `GET /fleet/ships` catalog) → origin + ordered destinations +
layovers (non-military default ≥2 h, UI-enforced) → `POST /plan` → preview (galaxy
route-path highlight + ETA + Ship Timeline) → submit (`POST /fleet/routes`) → the
ship joins the live board. Idle ships are the target; re-routing an under-way ship
is deferred (the at-origin guard). Remaining Controller extras (a later sprint):
saved routes, non-traditional waypoints, re-route a moving ship.

**Transponder identity** (Sprint 017): every ship has a canonical dotted
**`nation.class.hull`** transponder (stable integer codes authored on the records
since Sprint 042 — nation `code` in `data/nations/<id>.json`, class `code` and ship
`hull_code` in `data/ships/<nation-id>.json`; nation codes are non-sequential: 0 unaffiliated,
1 Sol, 2 Beowulf reserved, others random-ish in [42,999]) plus an engine-only
**`modified`** bit (1 iff the hull carries an `ovr_*` override). The compiler
assigns + validates uniqueness; the engine resolves a transponder → effective
(class ⊕ override) stats (`Universe.transponder` / `ship_by_transponder` /
`effective_ship_by_transponder`, + `parse_transponder`/`format_transponder`).
Slug ids stay primary keys (transponder supplements). False-flag spoofing is
wartime (deferred). Contract is **v0.3.0**.

**Galaxy fleet API** (Sprint 018) — the deployed service operates galaxy routes,
**addressed by transponder** (the Phase-1 Sol user-ship endpoints it sat beside were removed in Sprint 044):
`POST /fleet/routes` (a planner filed-route JSON; persisted as the doc in a
`RouteRow` and **recompiled on query** — no segment-row churn), `GET
/fleet/{transponder}/state` (adds `system`/`frame`/vector), `GET /fleet` (the
board), `DELETE /fleet/{transponder}/route`. The at-origin guard runs at the
boundary (dev bypass). The artifact is **bundled into the image** (`just build`
stages `build/universe.db` → `engine/universe.db`; `HVSIM_UNIVERSE_DB` in compose).
`just shakedown [url]` plans + files a fleet and prints the board (a `?at=` sim-time
sweep). Planner stays client-side (no `/plan` endpoint).

SI units (m, s) internally; convert to km/AU and human-readable durations only
at the API boundary.
