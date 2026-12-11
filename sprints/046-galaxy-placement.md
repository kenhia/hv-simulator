# Sprint 046 — Galaxy placement: digitise the map, out-of-plane offset

Slice 5 of program **korg:5320** (the hv-simulator re-founding), from korg
proposal **#5313**, covering work item **#5288** (coordinate frame: multiple
references and a real third axis). Ran on kai as karc leg
`hv-simulator-6e3139`, overseen. Binding inputs: the placement rule Ken decided
on #5288 (2026-12-10), the Y spread he decided on 2026-12-11 (#5288 comment
5483, proposal comment 5484), and the overseer's carry-forward (proposal
comments 5493 and 5508): placement lives in the data tools, the Python engine is
frozen, the contract was v0.7.0, the golden dump must be regenerated on purpose
with ephemeris and kinematics cases unchanged, and the fan-map image must never
enter git.

## Goal

Turn the decided placement method into tooling: digitise the fan map into a
checked-in coordinates table, use it as a soft bearing guide, add the seeded
out-of-plane Y offset, and re-place the existing systems — before the canon
systems load (#5306).

## Decisions

- **The map picks the deflection, never the direction or the distance.** Per
  #5288's second comment, the simplest use of the map is as the bearing source,
  with canon supplying the distance. So `hvsim-data place` computes the map's
  bearing from a system's reference and sets `bearing_offset_deg` toward it,
  held inside the existing arc ([3°, 22.5°] either side of the compass word).
  Outside that arc the canon direction wins: the offset is clamped and the tool
  prints a CLASH. This keeps rule 1 (canon first), rule 3 (no 90° grid) and the
  "UI rules take precedence" ruling all true at once, and it needs no
  least-squares solver. The earlier least-squares suggestion on #5288 was
  superseded by that comment; I did not build it.
- **Knobs are chosen once and frozen in data; the frame only reads them.**
  `place` writes `location.bearing_offset_deg` + `bearing_source` and
  `location.y_offset_ly`; `frame` stays a pure function of the data. `place` is
  fill-only like `orbits`. `--refresh` re-derives map offsets but never touches
  `bearing_source: "hand"`, and never re-draws a frozen Y. It runs in
  `just compile-data` (orbits → place → frame → compile), so a new system gets
  frozen knobs automatically.
- **Y.** Ken's rule, exactly: the twelve systems placed before this sprint
  drew uniform ±10 ly (applied once with `place --y-spread existing`); new
  systems draw normal, sd 35 ly, truncated at ±100 (the default, and the
  frame's fallback when `y_offset_ly` is absent). Both draws are sha256 of
  `"y:<id>"`, never `hash()`, and the truncated normal is an inverse-CDF over the
  truncated range so it never rejects. `y_offset_ly` is the system's absolute
  height; the frame caps the gap to its reference at `d/2` and shortens the
  in-plane leg to `sqrt(d^2 - dy^2)`, so the canon distance is exact. Sol stays
  at 0.
- **Durandel's direction changed from south-west to west.** Its whole location
  is `canon:false`, so by the rule's order the map outranks it; the map puts it
  15° south of west of Gregor, outside the south-west arc. The canon directions
  that clash (Yeltsin's Star north-east, Trevor's Star east) were kept and
  clamped.
- **Contract → v0.8.0.** The artifact DDL's shape is unchanged, but `coord_y_ly`
  is now populated (it was always 0), which a consumer such as the Rust port
  could reasonably have relied on; the overseer called it a contract change. The
  bump touches the engine only in `CONTRACT_VERSION` (a string, not behaviour);
  the engine already computed distances in 3-D (`math.dist`), so it reads Y
  without change.
- **The table is validated like every other data file.** New kind `fan_map`
  (`data/placement/fan-map.json`, strict schema `fan-map.schema.json`): unique
  names and system ids, every `system_id` an authored system, every row's ly
  coordinates recomputed from its pixels at the stated scale (so a hand edit
  cannot drift), and its `wiki_page` must be in `ATTRIBUTION.md` — which caught
  the missing row on the first run.

## Digitising the map

The image is 2000 × 1600 px, flat, "1 square = 15 ly". A Fourier fit to the
grid lines gives 21.61 px across and 21.53 down, so 21.57 px per 15 ly
(0.695 ly/px). Its labelled distances disagree with that scale (Manticore–Sol
labelled 475 ly, measures ~546; canon 512), which is why it is a prior only.
Up = galactic north (+Z), right = east (+X), Sol at the origin — the same
orientation the dataset already used (the Andermani west of Manticore).

Dots were found by a colour-contrast detector, named by eye on zoomed crops,
and hand-placed dots refined to sub-pixel centroids (the hand reads were within
~1 px). 168 rows: 12 are the authored systems (`system_id` set; Yeltsin and
Endicott are the Alliance legend's #30 and #20), ~105 named systems, 33
Alliance-legend worlds and 29 Silesian-legend worlds. Each row carries a
confidence: high (labelled dot), medium (legend number or a judgment call), low
(the dense Silesian cluster, duplicate names, or no dot drawn). Not digitised:
Alliance #19 (no legend entry), Silesia #30/#31 (dashed leaders), five
unlabelled dots. Oddities recorded in row notes: two "Casca"s and two
"Slocum"s; the Silesian legend prints Creswell as a second "24" (recorded as
#23); Tamiu and Johansen have no dot (label position, low).

The image stays outside the repository (the staged copy in Ken's review
scratch on kai). The proposal notes said to copy it into the working tree,
gitignored; overseer comment 5508 ruled it must never be copied in at all, so
the working copy I made while digitising (never committed) and my derived
crops were deleted. `.gitignore` keeps `data/placement/*.webp` and `*.png` as a
guard. The table credits the map ("Honorverse map recreation" by starfleet, the
Honorverse Wiki file page, listed in `ATTRIBUTION.md`).

## What moved

The big shift is Manticore. Its stored-nothing hash jitter had put it 16° west
of north from Sol (x = -144 ly); the map has it 4.7° *east* (x = +42). Every
system chained off Manticore moved with it, ~180–265 ly, and the cluster now
has the map's shape (Haven north-east beside Trevor's Star, Erewhon east,
the Andermani west). Distances to references are unchanged; Y is within ±10 ly.

| system | direction | offset (source) | y_offset_ly | before (x, z) | after (x, y, z) | moved ly |
|---|---|---|---|---|---|---|
| all-the-vibes | galactic north-east | 11 (authored) | -1.29 | (139.8, 207.3) | (139.8, -1.3, 207.3) | 1.3 |
| basilisk | galactic north | -5.6 (fan-map) | 4.33 | (-123.5, 700.4) | (62.4, 4.3, 719.3) | 186.9 |
| durandel | galactic west | 15.1 (fan-map) | -2.64 | (-358.7, 476.0) | (-186.8, -2.6, 549.2) | 186.9 |
| endicott | galactic north-east | -17.3 (fan-map) | 6.46 | (-122.0, 522.6) | (75.4, 6.5, 527.8) | 197.6 |
| erewhon | galactic east | -17.9 (fan-map) | -6.17 | (102.7, 448.9) | (279.7, -6.2, 433.5) | 177.8 |
| gregor | galactic west | -17.6 (fan-map) | 6.69 | (-321.0, 522.7) | (-129.6, 6.7, 564.7) | 196.1 |
| haven | galactic north-east | -14.4 (fan-map) | 9.59 | (43.1, 726.2) | (300.1, 9.6, 662.9) | 264.9 |
| manticore | galactic north | -4.7 (fan-map) | 2.01 | (-143.7, 491.4) | (42.0, 2.0, 510.3) | 186.6 |
| new-berlin | galactic north-west | 3.0 (fan-map) | -5.53 | (-353.1, 559.7) | (-164.8, -5.5, 596.4) | 191.9 |
| sigma-draconis | galactic north | -7.2 (fan-map) | 8.71 | (6.0, 39.6) | (4.9, 8.7, 38.7) | 8.8 |
| trevors-star | galactic east | 22.5 (fan-map, clamped) | 9.82 | (61.7, 535.1) | (235.8, 9.8, 590.6) | 183.0 |
| yeltsins-star | galactic north-east | -22.5 (fan-map, clamped) | -4.07 | (-120.5, 512.0) | (70.0, -4.1, 521.9) | 190.9 |

## Golden parity dump

Regenerated with `just golden`. Unchanged: `ephemeris` (all 12 rows), `fleet`,
and five of the nine route cases. Changed, all because system
coordinates moved:

- `contract`: 0.7.0 → 0.8.0.
- The four route cases with a hyper leg. `hyper-multi-haven-grayson-masada`
  arrives 25.5 h later (Haven is farther from Yeltsin's Star now).
  `hyper-sol-beowulf` (-3.6 s), the canonical Sol→Beowulf→Manticore→Grayson
  wormhole route (-0.4 s) and `repeating-hyper-manticore-grayson` (+6.5 s)
  shift by seconds; their mid-cruise galactic positions now carry Y.
  The five unchanged cases are the three n-space ones, the host-originating
  wormhole run-out and `repeating-sol-earth-mars`.
- Planner cases: all four re-timed. Sol→Grayson and Sol→Medusa keep their
  legs. Haven→Potsdam now goes **via Trevor's Star** instead of Basilisk (-244 h),
  because Trevor's Star now sits beside Haven as on the map. Erewhon→San Martin
  keeps its legs, +551 h (Erewhon moved east, away from Trevor's Star).

## Tests

`tools/hvsim-data`: `test_place.py` (new — in-arc offset, clamp + CLASH, wrap
across west, the offset lands the frame on the map's bearing, fill-only and
`hand` respected under `--refresh`, Y draw by spread, `--suggest` on the real
map, the committed data is placed and `--check` clean with Manticore still 512
ly, and the fan-map validator catches pixel drift / duplicate names / unknown
system ids) and four new frame tests (Y keeps the canon distance, the `d/2`
cap, Sol on the plane, draws stable and bounded with a bell shape).
`test_reference_chain_placement` used to assert Y == 0; it now asserts the
opposite. Gate: `just check` green.

## Docs

`expand-galaxy` skill (placement now comes from `just place`, the map as a soft
guide, `--suggest`, `hand` vs `fan-map`, the Y draw), `docs/terminology.md`
(+Y is out of plane), `data/README.md` (the `placement/` directory),
`docs/galaxy-changelog.md`, `CLAUDE.md` status, DDL comment on `coord_y_ly`.

## Follow-ups

- Live routes: the deploy's route-check compiles every active route against
  the new artifact. Positions moved by up to ~265 ly, so in-flight hyper legs
  will report new positions and ETAs; Ken has said travel may be reset. If the
  check refuses, reset or re-file with the project's tooling (overseer comment
  5508) — that is the ship turn's job.
- #5306 (canon systems load) can now use `just place --suggest` and set
  `system_id` on the matching fan-map rows as each system is authored.

## Deployed

2026-12-11 13:43 PST (21:43 UTC), `just deploy` from merged `main` (6397246, PR #53)
to kubsdb:4667. Image `kubsdb.encke-wahoo.ts.net:5000/hvsim:6397246abd0e`; the
remote check confirmed the running container's revision label is 6397246abd0e…;
health ok; clock rate 1.0 with dev controls off. CI on the merge commit: success.

- **Route-check: `active routes OK`.** Every live route compiled against the
  v0.8.0 artifact, so nothing was reset or re-filed.
- **Fleet:** 18 ships before and after (14 arrived, 4 in transit).
- **`/systems`:** all 12 placed systems except Sol return the new coordinates
  with non-zero `y_ly` (e.g. Manticore 41.952, 2.01, 510.274; Haven 300.092,
  9.59, 662.938); Sol is 0, 0, 0. `/systems/sol/distance/manticore` = 512.0 ly
  (frame).
- **UI:** `/ui/` serves 200. The galaxy map draws systems from `/systems` x/z,
  which now carries the new positions. That feed was checked; a rendered
  screenshot was not taken (headless turn).
