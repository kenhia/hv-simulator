#!/usr/bin/env bash
# Bring the hv-engine PREVIEW up on the deploy host from a registry image, on a
# fresh copy of the live database. The preview twin of deploy/remote-up.sh, for its
# own compose project; the service on 4667 is only read.
#
#   remote-up.sh <image-ref> [expected-revision]
#
# Environment: HVSIM_LAN_IP (the LAN address to publish on; the justfile passes it),
# HVSIM_LIVE_VOLUME (the live service's data volume; default hvsim_hvsim-data).
set -euo pipefail

ref=${1:?usage: remote-up.sh <image-ref> [expected-revision]}
expected=${2:-}
volume=${HVSIM_LIVE_VOLUME:-hvsim_hvsim-data}
cd "$(dirname "$0")"

printf 'HVSIM_PREVIEW_IMAGE=%s\nHVSIM_LAN_IP=%s\n' "$ref" "${HVSIM_LAN_IP:-192.168.1.60}" > .env
docker compose pull

# A preview always starts from the live world as it is now: stop the old preview
# and replace its database.
docker compose down --remove-orphans
rm -rf data
mkdir -p data

# The copy goes through SQLite's backup API, from a read-only connection, so it is
# a consistent database even while the live engine is writing its WAL. (A plain
# file copy of a WAL database under a writer can be torn.) The volume is mounted
# writable only because a WAL reader needs the -shm file; nothing writes the
# database.
docker run --rm -v "$volume":/src -v "$PWD/data":/dst python:3.13-slim python -c '
import os, sqlite3
src = sqlite3.connect("file:/src/hv-engine.db?mode=ro", uri=True)
dst = sqlite3.connect("/dst/hv-engine.db")
src.backup(dst)
ok = dst.execute("pragma integrity_check").fetchone()[0]
dst.close(); src.close()
if ok != "ok":
    raise SystemExit("copy failed integrity_check: " + ok)
os.chown("/dst/hv-engine.db", 1000, 1000)
os.chown("/dst", 1000, 1000)
print("copied the live database:", os.path.getsize("/dst/hv-engine.db"), "bytes")
'

# The deploy gate, against the copy: every active route must compile under the
# preview image's artifact.
if ! docker compose run --rm --no-deps -T hvsim-preview route-check; then
    echo "ROUTE CHECK FAILED: the preview was not started." >&2
    exit 1
fi

docker compose up -d --wait

actual_ref=$(docker inspect hvsim-preview --format '{{.Config.Image}}')
if [ "$actual_ref" != "$ref" ]; then
    echo "IMAGE MISMATCH: running ${actual_ref:-<none>}, asked for $ref" >&2
    exit 1
fi
if [ -n "$expected" ]; then
    actual=$(docker inspect hvsim-preview \
        --format '{{index .Config.Labels "org.opencontainers.image.revision"}}')
    if [ "$actual" != "$expected" ]; then
        echo "REVISION MISMATCH: running ${actual:-<none>}, built $expected" >&2
        exit 1
    fi
fi
echo ">> preview running $ref${expected:+ (revision $expected)}"
