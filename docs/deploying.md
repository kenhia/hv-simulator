# Deploying hv-simulator

The service is **hv-engine**, the Rust engine (`crates/hv-engine`): one static
binary with the universe artifact and the built UI bundled into a `scratch`
image. It runs on `kubsdb` port 4667 in the compose project `~/hvsim`. Since the
Sprint 057 cutover (korg:5355) it is the only engine. The Python engine it
replaced is tagged `python-engine-final`.

## What runs where

| Thing | Value |
|---|---|
| Host / port | `kubsdb:4667` → container `:8000`, loopback + LAN (`HVSIM_HOST`/`HVSIM_PORT`/`HVSIM_LAN_IP` in `.env`) |
| Tailnet URL | `https://kubsdb.encke-wahoo.ts.net:4667` (tailscale serve, declared in k-homelab `manifests/kubsdb.yml`) |
| Compose project | `~/hvsim` on kubsdb: `compose.yaml`, `remote-up.sh`, `.env` (the pinned image) — all written by `just deploy` |
| Container | `hvsim` on `kubsdb-net` (Prometheus scrapes `hvsim:8000/metrics` by that name) |
| Image | `kubsdb.encke-wahoo.ts.net:5000/hv-engine:<12-char sha>` (and `:latest`) |
| Database | `/data/hv-engine.db` in docker volume `hvsim_hvsim-data` — the event log, snapshots and `engine_meta` (spec §9) |
| Log retention | `HVSIM_LOG_RETAIN_DAYS`, default 7 sim days (spec §9.2) |
| Clock | real time; `PUT /clock` is refused (no `HVSIM_DEV_CLOCK`) |

The same volume also holds `/data/hvsim.db`, the Python engine's database, frozen
at the cutover. It is kept so the rollback below works. Nothing reads it.

## Deploy

```sh
just deploy
```

The deploy runs these steps in order:

1. It refuses a dirty tree.
2. It runs `just check`.
3. It builds the image (`just build`), which compiles the artifact first.
4. It pushes `<sha>` and then `:latest`.
5. On the host, `remote-up.sh` runs `hv-engine route-check` against the **live**
   database using the **new** image's artifact. Every active route must still
   compile. If one does not, the deploy stops and the old container keeps
   serving.
6. It runs `docker compose up -d --wait`. The old container gets SIGTERM and 30 s
   to write a final snapshot, so the new container replays nothing.
7. It asserts that the running image ref and revision label are the ones built.

**After a crash**, the deploy may bring a new artifact while the database has log
rows after its newest snapshot. The engine then replays them verified. If the new
artifact derives them differently, it migrates the tail instead of refusing to
start (spec §19). The startup log (`just logs`) says which happened.

## Preview a change beside the service

For a change that has to be looked at with the real fleet before it ships (a UI
slice), `just deploy-preview` brings the current checkout up on
**`kubsdb:4668`**, in its own compose project (`~/hvsim-preview`, container
`hvsim-preview`), labelled **PREVIEW** in the UI:

- The same gates as a deploy: clean tree, `just check`, and `hv-engine
  route-check` against the database it will run on.
- It runs on a **copy** of the live database, taken through SQLite's backup API
  from a read-only connection (a plain file copy of a WAL database under a
  writer can be torn). From that moment the preview's world is its own.
- It pushes only the commit's own image tag. `:latest` is the service's and is
  not moved.
- It is on the default docker network, not `kubsdb-net`, so Prometheus does not
  scrape it. It publishes on loopback and the LAN address, like the service:
  `http://192.168.1.60:4668/ui/`.

`just preview-health` asks it for health, clock and fleet size.
**`just preview-down` removes it** (container, compose project, database copy);
do that when the change ships. The files are `deploy/preview/`.

## Roll back

**To an earlier hv-engine build:**

```sh
just image-tags            # the candidates
just rollback <sha12>      # uses that commit's deploy/compose.yaml + remote-up.sh
```

`rollback` refuses a commit from before the cutover. At that point
`deploy/compose.yaml` ran the Python image, and hv-engine builds were the shadow's.

The database goes back with it, as is. Sprint 058 retyped the engine's state
without changing a stored byte, and that was tested in this direction: the
build from `02a03f3` (the cutover, image `0e10572ccb20`) restores from a
snapshot written by the 058 build, repeating routes included, and replays a
tail the 058 build logged (2026-12-11, on a copy of the live database).
Sprint 059 (identifier newtypes) was tested the same way: the 058 build
(`e1d447d`, image `e1d447d9e1d9`) restores from a snapshot written by the 059
build and replays a 7-row tail it logged, 18 ships, then restarts from its own
snapshot (2026-12-11, on a copy of the live database). A later release that
does change a stored format must say so here.

**Back to the Python engine.** The live Python image at the cutover was
`kubsdb.encke-wahoo.ts.net:5000/hvsim:c035565ec3a4` (revision `c035565`). Its
data, `hvsim.db`, is still in the volume. From a checkout of the tag:

```sh
git worktree add ../hvsim-python python-engine-final
cd ../hvsim-python
just rollback c035565ec3a4        # the tag's own recipe: Python compose + hvsim-route-check
```

Rolling back this way:

- uses the same compose project, service and container name (`hvsim`), so it
  replaces the hv-engine container in place;
- leaves `hv-engine.db` untouched in the volume, so a later `just deploy` from
  `main` resumes the Rust world where it stopped.

What a Python rollback does **not** bring back: routes filed after the cutover.
Python's last-known fleet is its own 18 routes.

## Backups

k-homelab's nightly `grafana-backup` job carries a passenger: the hv-simulator
database, taken from the `hvsim_hvsim-data` volume. It names the file. Until
k-homelab moves that passenger from `hvsim.db` to `hv-engine.db`, the backup
keeps capturing the frozen Python file. See the Sprint 057 record.

## Observability

- `/metrics` keeps every metric name the Python service exported.
  - The Grafana "Ship Status" dashboard reads six of them.
  - The dashboard's source of truth is k-homelab
    `recipes/docker-services/files/grafana/dashboards/ship-status.json`.
  - `grafana/ship-status.json` here is a copy.
- The engine also exports the event-log and feed meters (spec §12.2) and the UI's
  `hvsim_ui_*` meters.
