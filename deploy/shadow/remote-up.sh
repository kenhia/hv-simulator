#!/usr/bin/env bash
# Bring the hv-engine SHADOW stack up on the deploy host from a registry image.
# The shadow twin of deploy/remote-up.sh, for its own compose project; the Python
# stack and its gate are untouched.
#
#   remote-up.sh <image-ref> [expected-revision]
#
# Environment: HVSIM_LAN_IP (the LAN address to publish on; the justfile passes it).
set -euo pipefail

ref=${1:?usage: remote-up.sh <image-ref> [expected-revision]}
expected=${2:-}
cd "$(dirname "$0")"

printf 'HV_ENGINE_IMAGE=%s\nHVSIM_LAN_IP=%s\n' "$ref" "${HVSIM_LAN_IP:-192.168.1.60}" > .env
mkdir -p data
docker compose pull

# The Rust equivalent of hvsim-route-check (#5289): load the NEW image's artifact,
# read the newest snapshot in the LIVE database, and recompile every active ship's
# route against it. A route that broke stops the deploy with the old container
# still serving. No database yet (first deploy) passes.
if ! docker compose run --rm --no-deps -T hv-engine route-check; then
    echo "ROUTE CHECK FAILED: not swapping; the running container is untouched." >&2
    exit 1
fi

docker compose up -d --wait

actual_ref=$(docker inspect hv-engine --format '{{.Config.Image}}')
if [ "$actual_ref" != "$ref" ]; then
    echo "IMAGE MISMATCH: running ${actual_ref:-<none>}, asked for $ref" >&2
    exit 1
fi
if [ -n "$expected" ]; then
    actual=$(docker inspect hv-engine \
        --format '{{index .Config.Labels "org.opencontainers.image.revision"}}')
    if [ "$actual" != "$expected" ]; then
        echo "REVISION MISMATCH: running ${actual:-<none>}, built $expected" >&2
        exit 1
    fi
fi
echo ">> shadow running $ref${expected:+ (revision $expected)}"
