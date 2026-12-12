# Honorverse Simulator (`hvsim`)

A space-travel simulator set in David Weber's *Honorverse*. The core value is
**realism of the clock**: ships take real wall-clock hours, days, and weeks to
reach their destinations, and the service reports where everything is *right
now* — evaluated analytically at the queried timestamp, with no game loop and
no drift. It is deliberately not fast or flashy.

![Live Sol map — ships in flight with phase, speed, and progress](docs/assets/hv-simulator-mvp-detail.png)

*The original Phase 1 Sol map (retired in Sprint 044; the galaxy app at `/ui/`
replaced it): ships labelled with phase, speed (fraction of c), and
percent-complete, dead-reckoned smoothly between polls.*

## Status

Early development. Phase 1 (the in-system Sol ship simulator) is complete and
has been folded into the galaxy engine: since Sprint 044 Sol is an ordinary
system in the universe artifact, and every route goes through one compiler.

The engine is **Rust** (`crates/`), the service since the Sprint 057 cutover; the
Python engine it replaced is tagged `python-engine-final`.

- Design: [`sprints/planning/004-project-plan.md`](sprints/planning/004-project-plan.md) is the
  authoritative plan. (`001`–`003` are earlier exploratory transcripts.)
- Execution: [`sprints/`](sprints/) — one short spec + task list per sprint.

## Galaxy data (Phase 2a)

The Honorverse galaxy lives as JSON under [`data/`](data/) (the source of truth,
CC BY-SA). Tools compile it into a read-only SQLite **universe artifact** the
engine loads:

```sh
just derive-orbits   # fill first-pass (fabricated, canon:false) orbits into data/
just frame           # fabricate the Sol-origin galactic coordinate frame into data/
just compile-data    # data/ JSON -> build/universe.db (the universe artifact)

# Query any system from a running engine:
curl -s localhost:4667/systems/manticore/bodies | jq
```

The compiled artifact also carries the **wormhole route graph**, the
**hyperspace bands + hyper-limit** model, and a galactic coordinate frame, so the
engine can answer inter-system distances (`GET /systems/{a}/distance/{b}` — the
canon wormhole span when two systems are directly linked, else frame-derived) and
expose the network (`GET /wormholes`, `GET /junctions`).

**Sol is special, on purpose.** Canon fixes Honorverse planet *order* but almost
no *geometry*, so fictional systems use **fabricated** orbits (flagged
`canon:false`). Sol, by contrast, keeps its real JPL ephemeris in its data file —
we take the artistic license of tying **Sol to the actual current positions of
the real planets** rather than inventing them. So a query for Earth shows where
Earth genuinely is today; a query for Manticore shows a plausible-but-invented
placement.

## Toolchain

- The engine: Rust, a cargo workspace at the root (toolchain pinned in
  `rust-toolchain.toml`). `cargo test --workspace` after `just artifact`.
- The tools: Python 3.12+ under [`uv`](https://docs.astral.sh/uv/), linted with
  [`ruff`](https://docs.astral.sh/ruff/), tested with `pytest`.
- The UI: SvelteKit under `ui/` (`npm`).

The whole gate, from the repo root: `just check`.

## Layout

Monorepo (since Phase 2.0):

```
crates/      the engine (MIT): hv-core (pure maths) · hv-universe (artifact) ·
             hv-sim (route compiler/finder, event queue + log) · hv-engine (axum
             service + SSE feed) · hv-wasm (hv-core for the browser)
tools/       hvsim-data (validate/orbits/frame/compile), nav-planner (POST /plan client), scribe helpers
data/        Honorverse dataset, JSON source of truth — CC BY-SA 3.0 (own LICENSE)
contracts/   universe-artifact SQL DDL + engine OpenAPI (the language-agnostic seam)
ui/          the galaxy app — SvelteKit + Canvas-2D, served by the engine at /ui/
sprints/     sprint records + `planning/` (design docs) + `review/`
deploy/ grafana/                      ops, observability
justfile     workspace orchestration
```

## Running the service

The service listens on port **4667** ("HONR"). The root URL redirects to the
galaxy app at `/ui/` (when the UI is built). The API is described by
[`contracts/engine-openapi.json`](contracts/engine-openapi.json). The service
needs the universe artifact (`HVSIM_UNIVERSE_DB`, built by `just artifact`).

```sh
# Local (dev): enable the clock controls so you can fast-forward a multi-hour trip.
just artifact ui-build
HVSIM_UNIVERSE_DB=build/universe.db HVSIM_ENGINE_DB=.scratch/dev.db \
  HVSIM_UI_DIST=ui/build HVSIM_DEV_CLOCK=1 HVSIM_BIND=127.0.0.1:4667 \
  cargo run --release -p hv-engine -- serve

# Or in Docker (maps host 4667 → container 8000):
just artifact && docker compose up --build      # serves on http://localhost:4667
```

The canonical merchant run over HTTP — Earth → Titan Station (6 h) → Earth,
flown by the freighter *Starhauler* (transponder `555.1.1`):

```sh
# 1. File the route (6h layover = 21600s).
curl -s -X POST localhost:4667/fleet/routes -H 'content-type: application/json' -d '{
  "ship": "555.1.1", "origin": {"system": "sol", "body": "earth"},
  "legs": [{"mode": "nspace", "to_system": "sol", "to_body": "titan-station", "layover_s": 21600},
           {"mode": "nspace", "to_system": "sol", "to_body": "earth"}]}' | jq

# 2. Ask where it is right now.
curl -s localhost:4667/fleet/555.1.1/state | jq

# 3. Where is everything in Sol?
curl -s localhost:4667/systems/sol/bodies | jq
```

With `HVSIM_DEV_CLOCK=1` you can fast-forward: `PUT /clock` with
`{"rate": 3600}` (1 real second = 1 sim hour) or `{"jump_to": "<iso8601>"}`
(forward only). `GET /feed` is the live push feed (server-sent events) the UI
runs on.

## Deploying

Deploy is driven by [`just`](https://just.systems) from this machine (`just` to
list recipes). The target host/port come from `.env` (`cp .env.example .env` and
edit `HVSIM_HOST` / `HVSIM_PORT`); they default to `kubsdb:4667`. The deployed
instance runs **real time** with the clock locked (no dev controls).

```sh
just deploy      # build -> push to the registry -> host pulls -> compose up -> health
just health      # curl the deployed /health and /clock
just image-tags  # the builds in the registry — the rollback candidates
just rollback X  # re-pin the host to build X, without rebuilding anything
just fleet       # text roster of ships + current state (stopgap for the map's labels)
just logs        # tail the deployed logs
just down        # stop/remove the stack (the SQLite volume is preserved)
```

Images travel through the **homelab docker registry**
(`HVSIM_REGISTRY`, default `kubsdb.encke-wahoo.ts.net:5000`): this machine
pushes, the host pulls. TLS comes from `tailscale serve`, so there is nothing to
log in to and no `insecure-registries` entry. Each build is pushed under its
12-char git short SHA *and* `:latest` — the SHA tag is what `just rollback`
reverts to, and it survives the host pruning its local images. A dirty working
tree refuses to deploy, because the image carries the commit as a label and a
build nothing can name is one nothing can roll back. Before the swap the host
runs `hv-engine route-check`: every active route must compile against the new
artifact.

The event log and snapshots live in SQLite on a named volume and the container
is `restart: unless-stopped`, so the world survives restarts and host reboots.
Details, and the rollback to the Python engine, are in
[`docs/deploying.md`](docs/deploying.md).

## Observability

The API exposes Prometheus metrics at `GET /metrics` (per-ship speed, distance,
percent-complete, ETA, phase, fleet counts, junction queues, and the event log's
growth) — computed on each scrape, no background loop. On the homelab, Prometheus scrapes it and a Grafana **"Ship
Status"** dashboard (`grafana/ship-status.json`) visualizes the fleet. Wiring
details are in [`grafana/DEPLOY.md`](grafana/DEPLOY.md).

## License

[MIT](LICENSE)
