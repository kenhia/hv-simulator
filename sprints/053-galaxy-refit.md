# Sprint 053 — Galaxy re-fit to the map, and the 1905 PD calendar anchor

Slice 7.5 of program **korg:5320** (the hv-simulator re-founding), from proposal
**korg:5348**, covering **#5340** (the re-fit, decided by Ken) and **#5347** (the
calendar anchor). Ran on kai as karc leg `hv-simulator-15c284`, overseen. Binding
inputs: Ken's ruling on #5340 (comment 5540), #5347's body, and the overseer's
carry-forward (proposal comment 5543).

It runs between Rust port 2 and port 3 on purpose: the golden parity dump comes
from the Python engine, which is deleted at cutover, so a re-fit after that could
not be checked against it.

## Goal

Ken's words on #5340: *"we do a one time refit, try to match canon but any
non-canon decisions we make to get things to 'fit hv-sim' while we do so become
the 'hv source of truth'."* Re-anchor the drifted groups (Asgard via Durandel, the
Maya cluster, Barnett and the Haven/Alliance front) closer to the fan map, keep
every canon distance, and record every non-canon choice. Plus: 2026-01-01 = 1905
PD in both engines.

## Finding the cause, not the symptom

Measured against the raw map, almost every system sat 25–40 ly off its dot. That
was the map, not the data: the fan map draws Manticore 546 ly from Sol where canon
says 512. **Scaled by 512/546 (0.9375)** the canon anchors land on their dots
(Manticore 0 ly, Basilisk 1, Matapan 3, Lynx 7, Trevor's Star 7), so the scaled
map became the target. Against it the real drift stood out, and each group's had
one cause that was **our** choice:

- **The Maya cluster** (~115 ly west): Erewhon sat 250 ly from Manticore. Its
  location was flagged `canon: true`, but its own note said the 250 was
  fabricated; canon says only "east of Manticore, south of Haven". The scaled
  map has it at 365 ly.
- **Asgard** (142 ly off): placed 332 ly (canon) from Durandel, whose position is
  ours.
- **Barnett** (36 ly off, with its 15 satellites): its out-of-plane draw was
  91.6 ly, a 2.6-sigma draw that hit the frame's half-distance cap and shrank the
  canon 127 ly from Haven to 110 in the plane.
- **The Talbott/Quadrant chain** (Spindle 108 ly off): every distance is canon,
  but each bearing was measured between two *map dots*, from references that are
  themselves off their dots, so the error compounded down the chain.

The last point is also why it happened at all: `place` and `author` measured dot
to dot, so a reference forced off its dot by canon carried its whole cluster off
with it.

## Decisions

- **Scope: the roots, not the leaves.** Only knobs that were ours were
  re-chosen, and only on the systems a group hangs from; members referenced to a
  root follow it and keep their local shape. The Andermani/Silesia offset (~25 ly)
  is canon's (Gregor 180 ly from Manticore vs the map's 154) and was left alone.
- **Erewhon:** 365.3 ly east of Manticore, offset unchanged; location
  `canon: false`. Maya and Congo re-measured from it. Kay back on its map dot
  (its hand placement existed only because Maya sat west). Degenhart keeps the
  map distance off Tiberian and takes the bearing nearest the map's that keeps
  canon's "Tiberian is its northern neighbour" (the map's own dot breaks it).
- **Asgard via Durandel (Ken's choice).** Asgard on its scaled dot; Durandel
  332 ly north-east of it (canon: the Andermani are NE of Asgard), at 42° — the
  3° anti-clunk floor off due NE — which puts it 30 ly from Reevesport and 106
  from Gregor, clear of the Silesian legend worlds. At the map's own bearing
  (54°) it would have landed 12 ly from Saginaw, inside Silesia. Every Asgard
  border holds (Manticore E, Andermani NE, Midgard N, Matapan NW). Midgard
  (map-derived distance) re-measured.
- **Barnett:** Y re-drawn on the ±10 heartland spread (9.95 ly). Haven/Alliance
  front, map-placed pairs under 60 ly: worst error vs map separation 40.5 →
  23.7 ly, mean 10.2 → 6.7.
- **Talbott (bearings only):** Monica, Meyers, New Tuscany, Mesa, Montana and
  Spindle re-aimed at their scaled dots from their framed references; compass
  words that were map-derived were allowed to change (Meyers SW → S, Spindle
  N → NE). Celebrant onto its dot — the 048 ruling's intent ("Celebrant keeps its
  fan-map position") — but held ≥345 ly from Monica, because Tillerman is canon
  400 ly from Celebrant and must stay the Cluster system nearest Monica. Nuncio
  re-aimed (canon 75 ly). Tillerman re-aimed by the 048 method. Kumang re-aimed
  (Spindle had come within 32 ly of it, breaking "Montana is its closest").
- **`bearing_source: "refit"`** is a new value in the data schema (data only,
  not the artifact contract). `place --refresh` leaves it alone, and `author`
  keeps a `refit` location whole if an older spec is re-run over it.
- **Contract unchanged (v0.10.0).** Positions only; no field added.
- **The tools now measure the new way**, so the drift does not come back:
  `place` (offsets, `--suggest`) and `author` (map-placed systems) measure from
  the reference's framed position to the scaled map. Existing `fan-map` offsets
  are untouched (fill-only); only `--refresh` would re-derive them.

The fitter was a scratch script (`.scratch/gen053/fit.py`, not committed); its
choices are frozen in the system files and listed in
`docs/placement-source-of-truth.md`.

## Okada is not a canon relation

Batch 3's record listed "Okada's nearest are Johanson and Limbo" under canon
neighbours. Okada's file, its spec entry and its sources carry no such claim; it
was an observation of the 049 frame, true only because the belt sat 135 ly west.
With the belt on the map, Okada's nearest are All-the-Vibes and Sherkhan (on the
scaled map: Sherkhan). It is not in the canon gate.

## Canon checks

Every relation recorded in Sprints 046–049, re-run before and after: 116 pass on
both (57 distances and bounds, 53 directions, Kumang/Tillerman/Seabring–Tahlman/
Ajax neighbours, no collisions: the closest pairs are the canon 4 ly ones, MQ-L-1792-46A–Lynx and Lytton–Sasebo, then Willis–Jarmon at 5.9). They are now a
committed test, `tools/hvsim-data/tests/test_canon_relations.py`, so a later
placement cannot break one silently.

Mean distance of the 156 mapped systems from their scaled dots: **39.6 → 21.2 ly**
(median 24.4 → 14.8). What remains is canon's: Mesa, Monica, New Tuscany and its
satellites, Tillerman, Joshua, and Durandel (the price of Asgard on its dot).

## Routes (HMS Nike, `plan_route`)

| Route | Before | After |
|---|---|---|
| Manticore → Nuncio | 19.7 d, Gregor → Durandel → **Asgard** | 28.0 d, **Lynx Terminus** |
| Manticore → Celebrant | 15.7 d, Gregor → Durandel → **Asgard** | 27.6 d, **Matapan** |
| Manticore → Spindle | 29.2 d, Lynx | 20.4 d, Lynx |
| Manticore → Tillerman | 44.5 d, Visigoth → Mesa | 47.8 d, Lynx |
| Manticore → Kumang | 23.5 d, Lynx | 16.5 d, Lynx |
| Manticore → Asgard | 10.4 d | 16.9 d (Durandel is farther from Gregor) |
| Manticore → Maya | 14.2 d | 14.7 d (same path) |
| Erewhon → Congo / Congo → Maya | 5.5 / 11.7 d | 6.0 / 12.5 d |
| Sol → Limbo, Manticore → Marsh, Mesa, Haven → Cerberus | unchanged | unchanged |

**The target outcome, half met, and why.** Nuncio now routes through the Lynx
Terminus. Celebrant routes through **Matapan**, not Lynx, and not Asgard: Matapan
is a canon Manticore Junction terminus (472 ly west) and sits on its own scaled
dot (3 ly off), and even on the scaled map Celebrant is 204 ly from Matapan and
224 ly from Lynx. Forcing Lynx would mean moving Celebrant or Matapan *off* the
map, the opposite of the brief. Flagged for the overseer.

## Golden parity dump

Regenerated with `just golden`: **byte-identical**. No route or planner case
touches a moved system's galactic position — Erewhon → San Martin leaves through
Erewhon's junction, which is in-system, and the rest run in the
Sol/Manticore/Haven/Trevor's Star core — and no case carries a PD date. The Rust
parity suites (`crates/hv-universe/tests/golden.rs`, `crates/hv-sim/tests/golden.rs`)
pass against it with no Rust change beyond #5347's constant.

## #5347 — the PD anchor

2026-01-01T00:00:00Z is now **1905 PD** (was 1890). One constant per engine:
`SimClock.pd_epoch_year` in `engine/src/hvsim/clock/clock.py` (the frozen Python
engine's one permitted change) and `PD_EPOCH_YEAR` in `crates/hv-core/src/clock.rs`.
Tests changed: `engine/tests/test_des.py` (the five PD tests: 1890 → 1905, 1893 →
1908, 1891/1900 → 1906/1915) and hv-core's `the_anchor_is_1905` (pinned
1905.914442162902; the micro-second round-trip is unchanged). No golden case
carries a PD date. The many `datetime(1890, 1, 1)` in tests are Gregorian test
instants, not PD labels, and were left alone.

The canon setting #5347 asked about: **`ALLOW_ANACHRONISMS` exists only on
paper** — in `contracts/universe-artifact/README.md` and a `schema.sql` comment.
`ship_classes.date_introduced_pd` is carried in the artifact (64 classes), but
neither engine reads or enforces either. Nothing was added or changed. Ken's
context (ships from the future stay allowed; Treecat is late 1922 PD) is in
`docs/terminology.md` under PD.

## Repaired in passing

- **JSON escaping churn in `frame`/`place`/`orbits`.** They rewrote files with
  `ensure_ascii=True`, while `author` writes raw UTF-8, so re-framing an
  author-written system mangled names (`Hélène` → `Hélène`). They now
  keep each file's own style (`dataset.write_json_like`, tested). Gate:
  `tools/hvsim-data` pytest.
- `data/hyperspace/hyperspace.json` said "after this sim's 1890 PD epoch"; now
  1905. Gate: `validate-data`.
- `tools/hvsim-data/tests/test_compile.py::test_distance_ly_is_from_sol` pinned
  Erewhon's authored 250 ly; it now pins the re-fitted position.

## Docs

`docs/placement-source-of-truth.md` (new; linked from `data/README.md` and the
`expand-galaxy` skill), `docs/galaxy-changelog.md`, `docs/terminology.md` (PD),
`CLAUDE.md` status, the `expand-galaxy` skill's placement section.

## Follow-ups

- Live fleet: 18 routed ships. Positions moved by up to 165 ly; the deploy's
  route-check is the gate (Ken allows resetting travel). A route only fails to
  compile on missing data, and no system or body was removed or renamed, so it
  is expected to pass.

## Deployed

2026-12-11 16:22 PST, `just deploy` from merged `main` (82bd97a, PR #60) to kubsdb:
image `kubsdb.encke-wahoo.ts.net:5000/hvsim:82bd97a533e8`, container healthy, revision
label asserted by `deploy/remote-up.sh`.

- **Route-check gate:** `active routes OK`. All 18 live routes compiled against the
  re-fitted artifact, so none were reset or re-filed.
- **Fleet:** `GET /fleet` lists 18 ships.
- **New positions live:** `GET /systems` shows Asgard at (-275.6, -5.2, 374.9), Maya at
  (392.7, -37.6, 337.6), Erewhon at (389.5, -6.2, 398.0), Durandel at (-28.8, -2.6, 597.0)
  and Barnett at Y 9.95. `GET /systems/asgard/distance/durandel` returns 332.0
  (wormhole-canon).
- **UI:** `/ui/` returns 200.
- **PD date:** the running container's `SimClock` reports `pd_epoch_year` 1905.0, and now
  reads as 1905.945 PD. The HTTP API does not expose a PD date, so this was read inside the
  container.
