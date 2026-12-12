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
# Images travel through the homelab docker registry (k-homelab docs/deploying.md):
# this machine pushes, the deploy host pulls. TLS comes from `tailscale serve`, so
# there is nothing to log in to and no insecure-registries entry to distribute.
registry := env_var_or_default("HVSIM_REGISTRY", "kubsdb.encke-wahoo.ts.net:5000")
# The service's image: hv-engine, the Rust engine (since the Sprint 057 cutover).
image := "hv-engine:latest"     # local build tag; the registry refs are derived per build
image_repo := "hv-engine"
remote_dir := "hvsim"     # ~/hvsim on the host holds the deploy compose
# The host's LAN address the container also publishes on (deploy/compose.yaml).
lan_ip := env_var_or_default("HVSIM_LAN_IP", "192.168.1.60")
# The preview instance (`just deploy-preview`): its own compose project and port.
preview_dir := "hvsim-preview"
preview_port := "4668"

# Show available recipes.
default:
    @just --list

# Build the hv-engine image locally (static musl binary + wasm + UI + artifact;
# context = repo root). Compiles a fresh universe artifact first, which the image
# bundles.
build:
    just compile-data
    docker build -f crates/hv-engine/Dockerfile -t {{image}} \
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

# Build, push through the registry, and bring the stack up on {{host}} (real time).
# Order: clean tree -> the full gate (incl. validate-data) -> build -> push ->
# `hv-engine route-check` on the host against the live database -> up.
deploy: deploy-preflight check build
    #!/usr/bin/env bash
    set -euo pipefail
    # The registry is the rollback history: every build stays addressable by its
    # commit long after :latest moves on, and rides the nightly /datastore backup.
    # The version is the 12-char git short SHA -- the commit is the real version.
    rev=$(git rev-parse HEAD)
    just deploy-preflight   # again: check/build must not have dirtied the tree
    ref="{{registry}}/{{image_repo}}:${rev:0:12}"
    docker tag {{image}} "$ref"
    docker tag {{image}} "{{registry}}/{{image_repo}}:latest"
    # SHA first. If the :latest push then fails, the registry still holds a complete,
    # named build and :latest still points at the last good one -- the safe half-state.
    echo ">> pushing $ref …"
    docker push "$ref"
    docker push "{{registry}}/{{image_repo}}:latest"
    ssh {{host}} mkdir -p {{remote_dir}}
    scp deploy/compose.yaml deploy/remote-up.sh {{host}}:{{remote_dir}}/
    # remote-up.sh gates on `hv-engine route-check`, then `up --wait`s for healthy.
    ssh {{host}} env HVSIM_LAN_IP={{lan_ip}} bash {{remote_dir}}/remote-up.sh "$ref" "$rev"
    just health

# Roll back to any hv-engine build still in the registry: `just rollback 1a2b3c4d5e6f`.
# (Back to the Python engine instead: see docs/deploying.md.)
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
    ref="{{registry}}/{{image_repo}}:{{tag}}"
    tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
    if ! git show "{{tag}}:deploy/compose.yaml" > "$tmp/compose.yaml" 2>/dev/null; then
        echo "!! {{tag}} is not a commit this checkout knows (git fetch?); no compose.yaml for it." >&2
        exit 1
    fi
    # Before the cutover (Sprint 057) deploy/compose.yaml ran the Python image and
    # hv-engine builds were the shadow's: neither belongs on {{host}}:{{port}} now.
    if ! grep -q '/hv-engine:' "$tmp/compose.yaml"; then
        echo "!! {{tag}} predates the cutover: its deploy/compose.yaml is not the hv-engine service." >&2
        echo "   To go back to the Python engine, follow docs/deploying.md." >&2
        exit 1
    fi
    git show "{{tag}}:deploy/remote-up.sh" > "$tmp/remote-up.sh"
    ssh {{host}} mkdir -p {{remote_dir}}
    scp "$tmp/compose.yaml" "$tmp/remote-up.sh" {{host}}:{{remote_dir}}/
    ssh {{host}} env HVSIM_LAN_IP={{lan_ip}} bash {{remote_dir}}/remote-up.sh "$ref"
    just health

# A PREVIEW of this checkout on {{host}}:{{preview_port}}, beside the service: the
# same gates as a deploy (clean tree, the full check, `hv-engine route-check`), on a
# fresh copy of the live database, labelled "preview" in the UI. It pushes only the
# commit's own tag -- never :latest, which is the service's. For looking at a UI
# change with the real fleet before it ships; `just preview-down` removes it.
deploy-preview: deploy-preflight check build
    #!/usr/bin/env bash
    set -euo pipefail
    rev=$(git rev-parse HEAD)
    just deploy-preflight   # again: check/build must not have dirtied the tree
    ref="{{registry}}/{{image_repo}}:${rev:0:12}"
    docker tag {{image}} "$ref"
    echo ">> pushing $ref (not :latest) …"
    docker push "$ref"
    ssh {{host}} mkdir -p {{preview_dir}}
    scp deploy/preview/compose.yaml deploy/preview/remote-up.sh {{host}}:{{preview_dir}}/
    ssh {{host}} env HVSIM_LAN_IP={{lan_ip}} bash {{preview_dir}}/remote-up.sh "$ref" "$rev"
    just preview-health
    echo ">> preview: http://{{lan_ip}}:{{preview_port}}/ui/"

# The preview's health, clock and fleet size (asked on the host, over loopback).
preview-health:
    @ssh {{host}} 'printf "health: "; curl -fsS http://127.0.0.1:{{preview_port}}/health; echo; printf "clock:  "; curl -fsS http://127.0.0.1:{{preview_port}}/clock; echo; curl -fsS http://127.0.0.1:{{preview_port}}/metrics | grep -E "^hvsim_world_ships "'

# Stop the preview and delete its compose project and database copy.
preview-down:
    ssh {{host}} 'cd {{preview_dir}} && docker compose down --remove-orphans && cd .. && rm -rf {{preview_dir}}'

# List the builds in the registry — the rollback candidates.
image-tags:
    @curl -fsS https://{{registry}}/v2/{{image_repo}}/tags/list | python3 -m json.tool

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

# Run the validation gate: the Rust engine (fmt, clippy, tests incl. golden), the
# tools, the data, the contracts and the UI. CI runs exactly this
# (.github/workflows/check.yml).
check:
    just artifact
    just rust
    cd tools/hvsim-data && uv run pytest -q
    cd tools/hvsim-data && uv run ty check hvsim_data
    cd tools/hvsim-data && uv run ruff check . && uv run ruff format --check .
    cd tools/nav-planner && uv run pytest -q
    cd tools/nav-planner && uv run ruff check . ../seed-routes.py ../shakedown.py ../scribe
    cd tools/nav-planner && uv run ruff format --check . ../seed-routes.py ../shakedown.py ../scribe
    just validate-data
    cd tools/hvsim-data && uv run hvsim-data orbits --check --data ../../data
    cd tools/hvsim-data && uv run hvsim-data frame --check --data ../../data
    just contracts
    just ui-check

# Rust gate (crates/): fmt, clippy (native + wasm32 for hv-core), tests including
# the golden-state regression (needs `just artifact` first), and hv-core's wasm32
# build. Toolchain pinned in rust-toolchain.toml.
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
contracts:
    cargo run -q -p hv-engine --locked -- contract --check
    cd ui && npm run --silent api:check
    uv run --with openapi-spec-validator python contracts/validate.py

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

# Plan + file a fleet at a running service (POST /plan, POST /fleet/routes) and print
# the board across a ?at= sweep. Pass a base for a local dev server, e.g. `just
# shakedown http://localhost:4667`. It RE-FILES five ships' routes: not for the
# live service unless you mean it.
shakedown base:
    python3 tools/shakedown.py {{base}}

# Markdown snapshot of the compiled artifact (seeds galaxy-changelog entries).
galaxy-summary:
    cd tools/hvsim-data && uv run hvsim-data summary ../../build/universe.db

# Ask the engine for a route (POST /plan, via nav-planner) without filing it. Args:
# `just plan <transponder> <from-system> <from-body> <to-system> <to-body>` (defaults
# to HMS Nike 347.5.3, Sol/earth -> Yeltsin's Star/Grayson), against {{base_url}}.
plan ship="347.5.3" fromsys="sol" frombody="earth" tosys="yeltsins-star" tobody="yeltsins-star:grayson":
    cd tools/nav-planner && uv run nav-plan --url {{base_url}} \
        --ship {{ship}} --from-system {{fromsys}} --from-body {{frombody}} \
        --to-system {{tosys}} --to-body {{tobody}}

# Compile data/ into build/universe.db without touching data/ (the gate's build; the
# golden-state test runs against it). Use compile-data to also fill orbits/frame.
artifact:
    cd tools/hvsim-data && uv run hvsim-data compile --data ../../data \
        --schema ../../contracts/universe-artifact/schema.sql --out ../../build/universe.db

# Regenerate the golden-state file (crates/hv-sim/tests/golden/parity.json) from the
# compiled artifact with hv-sim. Review the diff: it is every engine output that changed.
golden: artifact
    cargo run -q -p hv-sim --bin hv-sim-golden --locked -- build/universe.db

# Fill orbits, choose placement knobs + place systems (all write data/: commit the
# result), validate, and
# compile data/ JSON into the read-only SQLite universe artifact (build/universe.db).
# Fails -- writing nothing -- on any schema, reference or uniqueness error.
compile-data: derive-orbits place frame
    cd tools/hvsim-data && uv run hvsim-data compile --data ../../data \
        --schema ../../contracts/universe-artifact/schema.sql --out ../../build/universe.db
