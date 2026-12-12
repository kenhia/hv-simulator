# hv-engine (the Rust engine) as one static binary on an empty image, with the
# galaxy artifact and the built SPA beside it. Build context is the REPO ROOT:
#   docker build -f crates/hv-engine/Dockerfile -t hv-engine .   (see `just build-shadow`)
# Its ignore file is crates/hv-engine/Dockerfile.dockerignore (BuildKit reads the
# one named after the Dockerfile in preference to the root .dockerignore, which
# keeps the Rust workspace out of the Python image).

# --- Stage 0: hv-core for the browser (crates/hv-wasm -> /hv_core.wasm) ---------
# The UI evaluates the feed's segments with the same Rust maths (Sprint 056).
FROM rust:1.98-slim-bookworm AS wasm
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup target add wasm32-unknown-unknown
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked -p hv-wasm --target wasm32-unknown-unknown --profile wasm \
    && cp target/wasm32-unknown-unknown/wasm/hv_wasm.wasm /hv_core.wasm

# --- Stage 1: the galaxy SPA (ui/ -> /ui/build) --------------------------------
FROM node:22-slim AS ui
WORKDIR /ui
COPY ui/package.json ui/package-lock.json ./
RUN npm ci
COPY ui/ ./
COPY --from=wasm /hv_core.wasm ./static/hv_core.wasm
RUN npm run build

# --- Stage 2: the static binary (musl; rusqlite bundles SQLite) ---------------
FROM rust:1.98-slim-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends musl-tools \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup target add x86_64-unknown-linux-musl
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p hv-engine --target x86_64-unknown-linux-musl \
    && cp target/x86_64-unknown-linux-musl/release/hv-engine /hv-engine

# --- Stage 3: nothing but the binary and its two inputs ------------------------
FROM scratch
COPY --from=build /hv-engine /hv-engine
COPY build/universe.db /app/universe.db
COPY --from=ui /ui/build /app/ui-build
ENV HVSIM_UNIVERSE_DB=/app/universe.db \
    HVSIM_UI_DIST=/app/ui-build \
    HVSIM_ENGINE_DB=/data/hv-engine.db \
    HVSIM_BIND=0.0.0.0:8000
VOLUME ["/data"]
EXPOSE 8000
ENTRYPOINT ["/hv-engine"]
CMD ["serve"]
