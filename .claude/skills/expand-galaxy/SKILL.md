---
name: expand-galaxy
description: >-
  Orchestrates a full Honorverse galaxy expansion for the hv-simulator: scrape
  new systems / ship classes with the scribe skills, run the data pipeline
  (hvsim-data: validate -> orbits -> place -> frame -> compile), verify the engine sees
  the new content, and append a dated entry to docs/galaxy-changelog.md. Use when
  asked to "expand the galaxy", "add a system / ship class to the dataset", or
  "scrape and compile <system>" — anything that grows data/ and must end with a
  recompiled artifact + changelog entry. Delegates canon judgment to the scribes;
  this skill is the sequencer + verifier + bookkeeper.
---

# Expand the Galaxy

A runner that turns "add <systems / ships> to the universe" into a verified,
recorded change. The hard canon-vs-fabricated judgment lives in the scribe
skills; this skill **sequences** them, runs the deterministic pipeline, proves
the engine resolves the result, and keeps `docs/galaxy-changelog.md` honest.

All commands are run from the repo root (`hv-simulator/`). The data source of
truth is `data/`; the compiled artifact is `build/universe.db` (gitignored).

> Codified from the Sprint 012 run that added Beowulf (`sigma-draconis`),
> Trevor's Star, and the Solarian Nevada-class battlecruiser. Follow these steps
> in order; each is cheap to re-run (the pipeline is deterministic).

## When to use

- "Expand the galaxy" / "add the Gregor / Hennesy / Erewhon system".
- "Add a <navy> ship class (and a few ships)".
- Resolving a stubbed wormhole terminus into a real, placed system.

Not for: schema/contract changes, engine features, or travel/routing (Phase 2b).

## Prerequisites (read once)

- Scribe skills exist under `.claude/skills/honorverse-{system,ship,wormhole}-scribe/`
  — they fetch Fandom wikitext via the MediaWiki API and own the canon flagging.
- `just` recipes: `validate-data`, `compile-data` (runs `derive-orbits` + `place` + `frame`
  first, then validates, then compiles), `galaxy-summary`, `check`. All are
  subcommands of the one `tools/hvsim-data` package.
- `docs/galaxy-changelog.md` exists with a baseline entry (newest-first).

## Workflow

### 1. Snapshot the current state (for the changelog diff)

```sh
just compile-data    # ensure the artifact matches data/ before measuring
just galaxy-summary  # capture counts/lists BEFORE the expansion
```

Keep this output — the changelog entry reports deltas against it.

### 2. Scrape the new content (delegate to the scribes)

Invoke the right scribe per artifact; let it make the canon calls and write the
`data/` JSON. Per-fact `canon`/`determined` flags and CC BY-SA attribution are
the scribe's job, not this skill's.

- **System** → `honorverse-system-scribe` (writes `data/systems/<id>-system.json`).
  - Pick the system `id` to match any existing stub it resolves (e.g. the
    wormhole terminus already points at `sigma-draconis`).
  - Author `location` with a **reference + distance_ly + direction** the frame
    can resolve (`north/south/east/west` and intercardinals such as `north-east`
    or `northwest`, optionally prefixed `galactic`; the reference chains back to
    `sol`). An unknown word (`spinward`) is an error, not a silent north.
    Choose a bearing consistent with canon distances to *other* anchors when you
    can (e.g. Sigma Draconis is 40 ly from Sol and ~475 from Manticore → roughly
    on the Sol-Manticore line → `reference: sol, direction: galactic north`).
    Prefer a **specific** canon bearing (an intercardinal like `north-east`, or a
    terminus direction) over a bare cardinal when canon supports it — the more
    specific, the less the frame has to fabricate.
  - **Read `docs/placement-source-of-truth.md` first.** It is the hv-simulator
    source of truth for placement (Ken, korg #5340): the rules, and every
    non-canon fitting choice already made (the Sprint 053 re-fit included).
    Those are decided; do not re-derive or move them without a new ruling, and
    record any new fitting choice you make there.
  - **Placement knobs (canon:false) come from `just place`, not from you.**
    Canon gives only a coarse compass bearing, so the frame spreads systems within
    a wedge about it (`location.bearing_offset_deg`: deflection from the
    direction, **+CCW in the galactic plane**, magnitude in [3°, 22.5°]) and lifts
    each off the plane (`location.y_offset_ly`). Since Sprint 046 `just place`
    (run by `compile-data`) chooses both and freezes them into the system file:
    - **Bearing — the fan map is a soft guide.** `data/placement/fan-map.json`
      holds ~170 positions digitised from the fan map "Honorverse map recreation"
      by starfleet. If the new system and its reference are both in it (match by
      `system_id`; add the `system_id` to the row when you author a system the
      map names), `place` sets the offset toward the map's bearing **inside the
      direction's arc** and writes `bearing_source: "fan-map"`. The bearing is
      measured from where the reference **is framed** to the system's dot on the
      map **scaled to canon** (×512/546, Sol–Manticore), never dot to dot — a
      reference that sits off its own dot would otherwise drag everything
      measured from it (Sprint 053). When the map
      disagrees with a canon direction it reports a CLASH and canon wins. When
      the direction itself is fabricated (canon:false), prefer the compass word
      the map fits. For a system not yet authored, `just place --suggest
      <Name> --reference <ref>` prints the scaled map's distance, nearest compass
      word and offset from the framed reference as a starting point — **use
      canon distances over the map's**.
    - Off the map, pick `bearing_offset_deg` yourself, varied per system (never
      ~0°, never a repeated constant; e.g. `+7.4`, `-16.2`) and mark it
      `bearing_source: "hand"` — `place --refresh` never overwrites `hand` (or
      `refit`, the Sprint 053 re-fit's choices). The
      UI-driven rules (no collinear stacks, nothing on a cardinal) beat the map:
      if a map-derived offset reads wrong, set a `hand` value.
    - **Y (out of plane):** leave `y_offset_ly` out; `place` draws it once
      (normal, sd 35 ly, truncated at ±100 ly — Ken, 2026-12-11) and freezes it.
      The frame keeps the canon distance to the reference exactly: it caps the Y
      gap at half that distance and shortens the in-plane leg to
      `sqrt(d^2 - dy^2)`. (The twelve systems placed before Sprint 046 drew a
      narrow ±10 ly instead, once.)
    - `location.bearing_nudge_deg` still adds on top for a later tweak.
  - **Do not** hand-write `coordinates` — the frame writes them. Leave a
    fabricated planet's `orbit` out (or `determined: false`) and the orbit fill
    supplies it; it is **fill-only**, so a canon or hand-tuned orbit you author
    with `determined: true` is never overwritten. Where canon gives one planet's
    period or distance, put it on that body as `orbit_anchor` (`period_yr` or
    `a_lmin`, with `canon`/`notes`); the star's other planets are spaced from it.
    Bodies otherwise need `type` (`planet` for gas giants too, with
    `subtype: gas_giant`), `orbit_index`, `habitable`, and lore.
  - Spectral type drives the hyper-limit lookup; use a class the hyperspace
    table covers (O/B/A with an optional subclass, F0–F9, G0–G9, K0–K9, M0–M9,
    with or without a luminosity class like `M2V`). An unresolvable type fails
    the build. Fabricated → flag it.
  - **The system's nation comes in with it.** If `star_nation_id` names a nation
    with no `data/nations/<id>.json`, the system scribe authors that record in
    the same pass (its step 5) — `just validate-data` (in `just check`) fails on
    a built system pointing at a compiler stub (#66).
- **Ship class** → `honorverse-ship-scribe` (appends the class and its ships to
  the nation's `data/ships/<nation-id>.json`, with a class `code` and per-ship
  `hull_code`, and a `home_system_id` on every ship — a built system, never a
  stub; the validator refuses both a missing and a stub home).
  - **Bulk ships go through `hvsim-data author SPEC`** (Sprint 050): a spec's
    `ship_classes`, `ships` and seeded `generated` (non-canon merchant) blocks
    write ordinary ship files, append-only, with the next free codes. See
    `data/authoring/050-ship-registry.json`; to grow merchant traffic, raise a
    block's `count` and re-run (existing ships do not move).
  - Normalize European decimal commas in infobox accel (`487,7` → `487.7`).
  - Read the unlabelled accel as **max**; the `80%` figure is normal. Use
    `max_g` for the sim.
  - A class for a nation with no ship file yet starts `data/ships/<nation-id>.json`.
    The nation itself must be authored (`data/nations/<id>.json`, with its
    transponder `code`, `short_name` and map `color`); nations are never
    stubbed.

> **Bulk loads (dozens of systems):** write the canon judgment down once as an
> authoring spec and run `hvsim-data author <spec> --data ../../data` (from
> `tools/hvsim-data`; `--dry-run` first). It writes ordinary system files, map-places
> a system with no `location` off the nearest system already built (or off
> `location.map_from` when canon relates it to a named one) — measured from that
> system's framed position to the scaled map, as `place` does — tags the fan-map row,
> appends nation members in the file's own layout, and adds the wiki pages to
> `ATTRIBUTION.md`. It is idempotent and keeps what `place`/`frame` filled. Commit
> the spec under `data/authoring/` (Sprint 049's is the worked example).

> **Editing JSON by hand:** append to existing registry files with a targeted
> edit (match the last object's close + `]`), not a full rewrite — preserve the
> 2-space indent so the diff stays small.

### 3. Run the pipeline

```sh
just compile-data    # orbits (fill-only) -> place (fill-only) -> frame -> validate -> build/universe.db
```

One command. It writes the filled orbits and coordinates back into `data/`
(commit them), then **refuses to compile** on any schema, reference or
uniqueness error, printing the file and id of each — fix and re-run. Watch the
output: `frame` prints each system whose XYZ changed; `compile-data` prints the
row counts. `just check` re-runs both fills in `--check` mode, so forgetting to
commit them fails the gate.

**Eyeball the spread** after `just frame`: no two placed systems should share an
axis (collinear stack) or sit ~on a pure cardinal, and new systems shouldn't
collide with neighbours on the map. If one reads wrong, adjust its
`bearing_offset_deg` (mark it `bearing_source: "hand"`, or add a
`bearing_nudge_deg`) and re-run `just frame` — it's cheap and deterministic.
Distance to the reference never changes (rotation in the plane, Y gap capped).

### 4. Verify the engine sees it

```sh
just galaxy-summary  # confirm built-count rose, stubs fell, classes/ships rose
```

Then prove the engine *resolves* the new content (not just that rows exist):

```sh
cd engine && uv run python - <<'PY'
from hvsim.universe import Universe, star_positions, body_positions, inter_system_distance
import datetime as dt
u = Universe.open("../build/universe.db")
t = dt.datetime(2026, 6, 15, tzinfo=dt.timezone.utc)
for sid in ("<new-system-id>",):
    print(sid, "coords:", u.system(sid).get("coord_z_ly"))
    print("  stars:", list(star_positions(u, sid, t)))
    print("  bodies:", list(body_positions(u, sid, t)))
print(inter_system_distance(u, "manticore", "<new-system-id>"))
PY
```

Expected: coordinates set, stars/bodies place with system-namespaced ids
(`<system>:<body>`), wormhole links present, `inter_system_distance` returns a
`frame` or `wormhole-canon` method. (Optionally hit the running API:
`/systems`, `/systems/{id}/bodies`, `/wormholes`.)

### 5. Append a changelog entry

Edit `docs/galaxy-changelog.md` — add a **new dated section at the top**
(newest-first), with: what was added (one bullet per system/class), stub→built
resolutions, the engine-verification facts, and **count deltas** computed from
the step-1 snapshot vs. the step-4 `galaxy-summary`. Paste the post-expansion
`galaxy-summary` block verbatim so the numbers are auditable.

### 6. Gate + commit

```sh
just check           # engine tests + lint + format, and all tools' tests
```

Commit `data/`, `build/`-adjacent code if any, and `docs/galaxy-changelog.md`
together. (`build/universe.db` itself is gitignored — it recompiles from `data/`.)

## Output checklist

- [ ] New `data/` files written by the scribe(s), canon-flagged + attributed.
- [ ] `derive-orbits` / `frame` / `compile-data` ran clean; `frame` placed the
      new system(s); `compile-data` row counts rose as expected.
- [ ] Engine verify: new systems carry coordinates, bodies place, wormhole links
      resolve, `inter_system_distance` works.
- [ ] `docs/galaxy-changelog.md` has a new dated entry with deltas + the
      `galaxy-summary` block.
- [ ] `just check` green; contract version unchanged unless a real need surfaced.

## Notes

- **Scribes own canon; this skill owns sequencing + proof + bookkeeping.** If a
  run reveals the scribe should emit something this flow needs (e.g. a
  machine-readable "what I added" summary), fold that back into the scribe — but
  only when the run actually shows the need. The Sprint 012 run did not: the
  `galaxy-summary` helper over the artifact was enough to keep the changelog
  honest.
- The pipeline is deterministic and recompilable — re-running it never loses
  hand-authored data, so iterate freely.
