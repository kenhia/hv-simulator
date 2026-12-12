# Honorverse Simulator — deploy & ops recipes.
# `just` is a command runner (https://just.systems). Run `just` to list recipes.

set shell := ["bash", "-cu"]
set dotenv-load := true   # load .env if present (copy .env.example -> .env)

# Deploy target + port come from .env (HVSIM_HOST / HVSIM_PORT), defaulting to
# the maintainer's homelab. Override per-machine in .env, not by editing here.
host := env_var_or_default("HVSIM_HOST", "kubsdb")
port := env_var_or_default("HVSIM_PORT", "4667")
# Client-side base URL: the host publishes via tailscale serve, so plaintext
# http://<host>:<port> no longer answers from tailnet machines.
base_url := env_var_or_default("HVSIM_URL", "https://" + host + ".encke-wahoo.ts.net:" + port)
image := "hvsim:latest"     # local build tag; the registry refs are derived per build
remote_dir := "hvsim"     # ~/hvsim on the host holds the deploy compose
# Images travel through the homelab docker registry (k-homelab docs/deploying.md):
# this machine pushes, the deploy host pulls. TLS comes from `tailscale serve`, so
# there is nothing to log in to and no insecure-registries entry to distribute.
registry := env_var_or_default("HVSIM_REGISTRY", "kubsdb.encke-wahoo.ts.net:5000")
# The host's LAN address the container also publishes on (deploy/compose.yaml).
lan_ip := env_var_or_default("HVSIM_LAN_IP", "192.168.1.60")
# The Rust engine's shadow (Sprint 055): its own port and compose project on {{host}}.
shadow_port := env_var_or_default("HV_ENGINE_PORT", "4668")
shadow_dir := "hv-engine"

# Show available recipes.
default:
    @just --list

# Build the image locally on this machine (context = engine/). Compiles a fresh
# universe artifact and stages it into the build context (engine/universe.db,
# gitignored) so the galaxy ships inside the image.
build:
    just compile-data
    docker build -f engine/Dockerfile -t {{image}} \
        --label "org.opencontainers.image.revision=$(git rev-parse HEAD)" .

# Refuse to deploy from a dirty tree, before anything is built: an image labelled
# with a commit it is not is one nothing can roll back.
deploy-preflight:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -n "$(git status --porcelain)" ]; then
        echo "!! working tree is dirty: the image would be labelled $(git rev-parse HEAD) without being it." >&2
        echo "   Commit first -- a build nothing can name is one nothing can roll back." >&2
        exit 1
    fi

# Refuse to ship the PYTHON image to {{host}}:{{port}} until the cutover (korg:5355).
# Since Sprint 056 the UI in this tree runs on the Rust engine's feed (/feed,
# /ui/hv_core.wasm), which the Python service does not serve: a Python image built
# from here would put a UI that cannot load ships on the live service. The cutover
# slice repoints `deploy` at the hv-engine image and deletes this guard.
# HVSIM_ALLOW_PYTHON_DEPLOY=1 overrides it, for a deliberate deploy you have checked.
python-deploy-guard:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "${HVSIM_ALLOW_PYTHON_DEPLOY:-}" != "1" ]; then
        echo "!! refusing to deploy the Python image to {{host}}:{{port}}." >&2
        echo "   This tree's UI needs the Rust engine's /feed and hv_core.wasm, which Python does not" >&2
        echo "   serve; the live service would show no ships. The cutover is korg:5355." >&2
        echo "   Shadow (Rust, :{{shadow_port}}): just deploy-shadow" >&2
        echo "   Roll back the live service:     just rollback <pre-056 tag>   (just image-tags)" >&2
        echo "   Deliberate override:            HVSIM_ALLOW_PYTHON_DEPLOY=1 just deploy" >&2
        exit 1
    fi
    echo ">> HVSIM_ALLOW_PYTHON_DEPLOY=1: deploying the Python image despite the guard (korg:5355)." >&2

# Build, push through the registry, and bring the stack up on {{host}} (real time).
# Order: clean tree -> the full gate (incl. validate-data) -> build -> push -> up.
deploy: python-deploy-guard deploy-preflight check build
    #!/usr/bin/env bash
    set -euo pipefail
    # Replaces `docker save | ssh docker load` (kwi #58, #1018). The registry is the
    # rollback history: every build stays addressable by its commit long after
    # :latest moves on, and rides the nightly /datastore backup -- where the old
    # path left history as a property of one host's local image store.
    #
    # The version is the 12-char git short SHA. The package version is a flat 0.1.0
    # that is not maintained per release, so a semver tag would collide on every
    # build and name nothing; the commit is hvsim's real version.
    rev=$(git rev-parse HEAD)
    just deploy-preflight   # again: check/build must not have dirtied the tree
    ref="{{registry}}/hvsim:${rev:0:12}"
    docker tag {{image}} "$ref"
    docker tag {{image}} "{{registry}}/hvsim:latest"
    # SHA first. If the :latest push then fails, the registry still holds a complete,
    # named build and :latest still points at the last good one -- the safe half-state.
    # The reverse order leaves :latest naming a build with no durable name.
    echo ">> pushing $ref …"
    docker push "$ref"
    docker push "{{registry}}/hvsim:latest"
    ssh {{host}} mkdir -p {{remote_dir}}
    scp deploy/compose.yaml deploy/remote-up.sh {{host}}:{{remote_dir}}/
    # remote-up.sh gates on hvsim-route-check, then `up --wait`s for healthy.
    ssh {{host}} env HVSIM_LAN_IP={{lan_ip}} bash {{remote_dir}}/remote-up.sh "$ref" "$rev"
    just health

# Roll back to any build still in the registry: `just rollback 1a2b3c4d5e6f`.
rollback tag:
    #!/usr/bin/env bash
    set -euo pipefail
    # Pins that image on the host without building anything. `just image-tags` lists
    # the candidates; deploying again moves it forward. No revision is passed: a
    # rollback runs a commit that is deliberately not the one checked out, so
    # remote-up.sh checks the image reference instead.
    #
    # The compose file and bring-up script come from THAT commit, not the checkout:
    # an old image beside a newer compose.yaml is a combination nobody ever ran.
    ref="{{registry}}/hvsim:{{tag}}"
    tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
    if ! git show "{{tag}}:deploy/compose.yaml" > "$tmp/compose.yaml" 2>/dev/null; then
        echo "!! {{tag}} is not a commit this checkout knows (git fetch?); no compose.yaml for it." >&2
        exit 1
    fi
    # A Python image built from Sprint 056 onward carries the feed UI, which the
    # Python service cannot drive (see python-deploy-guard, korg:5355).
    if git cat-file -e "{{tag}}:crates/hv-wasm/Cargo.toml" 2>/dev/null \
        && [ "${HVSIM_ALLOW_PYTHON_DEPLOY:-}" != "1" ]; then
        echo "!! {{tag}} is from Sprint 056 or later: its UI needs the Rust engine's feed, which the" >&2
        echo "   Python service does not serve. Pick an earlier tag, or wait for the cutover (korg:5355)." >&2
        echo "   Deliberate override: HVSIM_ALLOW_PYTHON_DEPLOY=1 just rollback {{tag}}" >&2
        exit 1
    fi
    git show "{{tag}}:deploy/remote-up.sh" > "$tmp/remote-up.sh"
    ssh {{host}} mkdir -p {{remote_dir}}
    scp "$tmp/compose.yaml" "$tmp/remote-up.sh" {{host}}:{{remote_dir}}/
    ssh {{host}} env HVSIM_LAN_IP={{lan_ip}} bash {{remote_dir}}/remote-up.sh "$ref"
    just health

# --- The Rust engine's shadow (Sprint 055) ---------------------------------------
# hv-engine runs beside the live Python service on {{shadow_port}}, in its own compose
# project (~/{{shadow_dir}}), until slice 11's cutover. Nothing switches to it.

# Build the hv-engine image (static musl binary + artifact + SPA; context = repo root).
build-shadow:
    just compile-data
    docker build -f crates/hv-engine/Dockerfile -t hv-engine:latest \
        --label "org.opencontainers.image.revision=$(git rev-parse HEAD)" .

# Gated like `deploy`: clean tree, the full gate, then `hv-engine route-check` on the host.
# Build, push and bring the shadow up on {{host}}:{{shadow_port}}.
deploy-shadow: deploy-preflight check build-shadow
    #!/usr/bin/env bash
    set -euo pipefail
    rev=$(git rev-parse HEAD)
    just deploy-preflight
    ref="{{registry}}/hv-engine:${rev:0:12}"
    docker tag hv-engine:latest "$ref"
    docker tag hv-engine:latest "{{registry}}/hv-engine:latest"
    docker push "$ref"
    docker push "{{registry}}/hv-engine:latest"
    ssh {{host}} mkdir -p {{shadow_dir}}
    scp deploy/shadow/compose.yaml deploy/shadow/remote-up.sh {{host}}:{{shadow_dir}}/
    ssh {{host}} env HVSIM_LAN_IP={{lan_ip}} bash {{shadow_dir}}/remote-up.sh "$ref" "$rev"
    just shadow-health

# The shadow's health, clock and growth meters (from this machine, over the LAN name).
shadow-health:
    @printf 'health: '; curl -fsS http://{{host}}:{{shadow_port}}/health; echo
    @printf 'clock:  '; curl -fsS http://{{host}}:{{shadow_port}}/clock; echo
    @curl -fsS http://{{host}}:{{shadow_port}}/metrics | grep -E '^hvsim_(world_ships|events_applied_per_second|event_log_(bytes|rows|sim_days|bytes_per_sim_day)|feed_subscribers|drain_lag_seconds) '

# List the builds in the registry — the rollback candidates.
image-tags:
    @curl -fsS https://{{registry}}/v2/hvsim/tags/list | python3 -m json.tool

# Check the deployed service (health + clock) from this machine.
health:
    @printf 'health: '; curl -fsS {{base_url}}/health; echo
    @printf 'clock:  '; curl -fsS {{base_url}}/clock; echo

# Tail the deployed service logs (Ctrl-C to stop).
logs:
    ssh {{host}} 'cd {{remote_dir}} && docker compose logs -f'

# Stop and remove the deployed stack (the SQLite volume is preserved).
down:
    ssh {{host}} 'cd {{remote_dir}} && docker compose down'

# List the fleet as a text roster (ships + current plan state). Stopgap for the
# map's label crowding (kwi #57); "routes" will join this once kwi #59 lands.
fleet:
    ./deploy/fleet.sh {{base_url}}

# File repeating couriers so the galaxy runs itself (Sprint 039). Defaults to the
# deployed host; pass a base to override (e.g. http://localhost:4667).
seed-routes base=base_url:
    python3 tools/seed-routes.py {{base}}

# Print a junction's live transit queue (the "you are #3" board). Args: [junction] [at]
queue-board junction="manticore-junction" at="":
    ./deploy/queue-board.sh {{junction}} {{base_url}} "{{at}}"

# Run the validation gate: engine (tests, types, lint, format), the tools, the data,
# the contracts and the UI. CI runs exactly this (.github/workflows/check.yml).
check:
    just artifact
    just rust
    cd engine && uv run pytest
    cd engine && uv run ty check src
    cd engine && uv run ruff check . ../tools/seed-routes.py ../tools/shakedown.py ../tools/scribe
    cd engine && uv run ruff format --check . ../tools/seed-routes.py ../tools/shakedown.py ../tools/scribe
    cd tools/hvsim-data && uv run pytest -q
    cd tools/hvsim-data && uv run ty check hvsim_data
    cd tools/hvsim-data && uv run ruff check . && uv run ruff format --check .
    cd tools/nav-planner && uv run pytest -q
    cd tools/nav-planner && uv run ruff check . && uv run ruff format --check .
    just validate-data
    cd tools/hvsim-data && uv run hvsim-data orbits --check --data ../../data
    cd tools/hvsim-data && uv run hvsim-data frame --check --data ../../data
    just contracts
    just ui-check

# Rust gate (crates/): fmt, clippy (native + wasm32 for hv-core), tests including
# the golden-state parity against the Python engine (needs `just artifact` first),
# and hv-core's wasm32 build. Toolchain pinned in rust-toolchain.toml.
rust:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo clippy -p hv-core --all-features --target wasm32-unknown-unknown --locked -- -D warnings
    cargo clippy -p hv-wasm --target wasm32-unknown-unknown --locked -- -D warnings
    cargo test --workspace --locked
    cargo build -p hv-core --all-features --target wasm32-unknown-unknown --locked

# hv-core for the browser (crates/hv-wasm -> ui/static/hv_core.wasm, gitignored):
# the segment evaluator the UI's feed client calls. Every UI recipe builds it first.
wasm:
    mkdir -p ui/static
    cargo build -q -p hv-wasm --profile wasm --target wasm32-unknown-unknown --locked
    cp target/wasm32-unknown-unknown/wasm/hv_wasm.wasm ui/static/hv_core.wasm

# UI dev server (Vite); proxies the API to {{base_url}}.
ui-dev: wasm
    cd ui && HVSIM_API={{base_url}} npm run dev

# Build the galaxy SPA to ui/build (consumed by the engine + the image).
ui-build: wasm
    cd ui && npm run build

# UI gate: types (svelte-check) + format + unit tests.
ui-check: wasm
    cd ui && npm run check
    cd ui && npm run lint
    cd ui && npm test

# Validate the boundary contracts: the OpenAPI file (generated from the Rust service)
# and the UI types generated from it are current, the DDL builds, and the spec lints.
# The frozen Python engine is held to its own last contract (engine/openapi.json).
contracts:
    cargo run -q -p hv-engine --locked -- contract --check
    cd ui && npm run --silent api:check
    uv run --with openapi-spec-validator python contracts/validate.py
    cd engine && uv run hvsim-openapi --check

# Regenerate the API contract from the Rust service, then the UI types from it.
# Run after changing a shape in crates/hv-engine (api.rs, wire.rs, feed.rs, dev.rs);
# commit both.
openapi:
    cargo run -q -p hv-engine --locked -- contract
    cd ui && npm run --silent api:gen

# Fill fabricated orbits for planets that have none (fill-only). Commit the result.
derive-orbits:
    cd tools/hvsim-data && uv run hvsim-data orbits --data ../../data

# Choose bearing offsets (the fan map as a soft guide) and out-of-plane Y for systems
# that have none (fill-only; `--refresh` re-derives map offsets). Commit the result.
# `just place --suggest Asgard --reference manticore` prints a starting location.
place *args:
    cd tools/hvsim-data && uv run hvsim-data place --data ../../data {{args}}

# Fabricate the galactic coordinate frame into data/ JSON. Commit the result.
frame:
    cd tools/hvsim-data && uv run hvsim-data frame --data ../../data

# Validate the authored dataset: strict schemas, references, uniqueness, attribution.
validate-data:
    cd tools/hvsim-data && uv run hvsim-data validate --data ../../data

# Plan + file a fleet at a running service and print the board. Defaults to the
# deployed host (HVSIM_HOST:PORT, like `fleet`/`health`); pass a base to override
# (e.g. `just shakedown http://localhost:4667` for a local dev server). The target
# needs HVSIM_UNIVERSE_DB; the `?at=` clock sweep needs HVSIM_DEV_CLOCK=1 (403s in prod).
shakedown base=base_url:
    cd tools/nav-planner && uv run python ../../tools/shakedown.py {{base}} ../../build/universe.db

# Markdown snapshot of the compiled artifact (seeds galaxy-changelog entries).
galaxy-summary:
    cd tools/hvsim-data && uv run hvsim-data summary ../../build/universe.db

# Fly the canonical interstellar route (Sol -> Beowulf -> Manticore -> Grayson).
demo-route:
    cd engine && HVSIM_UNIVERSE_DB=../build/universe.db uv run demo-route

# Two couriers into the Manticore Junction: watch the transit queue count down.
queue-demo:
    cd engine && HVSIM_UNIVERSE_DB=../build/universe.db uv run queue-demo

# Plan a route for a ship (nav-planner) and show the engine's clock. Args:
# `just plan <ship> <from-system> <from-body> <to-system> <to-body>` (defaults to
# HMS Nike, Sol/earth -> Yeltsin's Star/Grayson).
plan ship="hms-nike-bc-562" fromsys="sol" frombody="earth" tosys="yeltsins-star" tobody="yeltsins-star:grayson":
    cd tools/nav-planner && uv run nav-plan --db ../../build/universe.db \
        --ship {{ship}} --from-system {{fromsys}} --from-body {{frombody}} \
        --to-system {{tosys}} --to-body {{tobody}}

# Compile data/ into build/universe.db without touching data/ (the gate's build; the
# golden-state test runs against it). Use compile-data to also fill orbits/frame.
artifact:
    cd tools/hvsim-data && uv run hvsim-data compile --data ../../data \
        --schema ../../contracts/universe-artifact/schema.sql --out ../../build/universe.db

# Regenerate the golden-state parity file (engine/tests/golden/parity.json) from the
# compiled artifact. Review the diff: it is every engine output that changed.
golden: artifact
    cd engine && uv run golden-dump ../build/universe.db

# Fill orbits, choose placement knobs + place systems (all write data/: commit the
# result), validate, and
# compile data/ JSON into the read-only SQLite universe artifact (build/universe.db).
# Fails -- writing nothing -- on any schema, reference or uniqueness error.
compile-data: derive-orbits place frame
    cd tools/hvsim-data && uv run hvsim-data compile --data ../../data \
        --schema ../../contracts/universe-artifact/schema.sql --out ../../build/universe.db
