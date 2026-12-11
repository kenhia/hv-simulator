# Sprint 048 — Canon systems, batch 2: bounds, Talbott, off-map systems, junctions

Slice 6.3 of program **korg:5320** (the hv-simulator re-founding), from proposal
**korg:5334**, covering work item **#5331**. Ran on kai as karc leg
`hv-simulator-ebe8d0`, overseen. Binding inputs: the rulings in #5331's body
(Celebrant/Tillerman: canon separation wins; off-map termini: canon distance or
stay a stub, never invent), the overseer's carry-forward (comment 5512 on
korg:5314: tooling, sourcing bar), and handoff korg:5330 (what batch 1 did and
left).

## Goal

Items 1, 2, 3 and 6 of batch 1's remaining list: the bound-only systems, the rest
of the Talbott Cluster, the off-map systems that have canon distances, and the
Felix, Visigoth and Yildun junctions plus the hyper bridges. Data and Python
tools only, ending validated, before the Rust port reads the golden dump.

## What shipped

**31 systems, 5 nations, three junctions, two bridges.** Built systems went from
40 to 71. The full list and the `galaxy-summary` block are in
`docs/galaxy-changelog.md`.

- **Bound-only:** Tequila, Cerberus, Secour, Zanzibar, San Miguel.
- **Talbott Cluster:** Rembrandt, Dresden, Marian, Pequod, Prairie, Redoubt,
  Mainwaring, Talbott, Taylor, Zale, Howard, Saltash, Celebrant, Tillerman,
  Nuncio.
- **Off-map with canon distances:** Kumang, Mobius, McIntosh, Lytton.
- **Junction and bridge systems:** Visigoth, Yildun, Templar, Mannerheim, Felix,
  Darius, Idaho.
- **Junctions:** Visigoth (Mesa 568 ly, Epsilon Virgo), Yildun (Templar 135,
  Dickerson, Mascot), Felix (Darius 130, SGC-902-36-G).
- **Bridges** (`class: "bridge"`, the built end as the nexus): Idaho–Zunker,
  Mannerheim–Warner.
- **Nations:** Caliphate of Zanzibar, Chotěbořian Republika, Mobius, Republic of
  Mannerheim, Visigoth. Member lists updated on Haven, the Solarian League,
  Monica, Mesa and the Star Empire.
- `controlled_by` on every new terminus (inferences are marked as such in the
  terminus notes).

The system files were generated from one spec (kept in `.scratch/gen/`, not
committed) and then run through `just compile-data` like any scribe output.

## Decisions

- **Bounds.** A bound is checked, never stored as a value. Where the map's
  position broke one, the system moved the minimum distance along the map's
  bearing: Tequila (canon <55 ly from Haven, map ~60) sits at 54. The other bounds
  hold where the map put them: Cerberus–Barnett 170.5 (>168), Cerberus–Trevor's
  Star 162 (>135), Secour–Zanzibar 165 (>150), San Miguel–New Tuscany 80 (<130;
  referenced to New Tuscany so it holds by construction). Lytton's "within a few
  light years of Sasebo" is also a bound: placed at 4 ly.
- **Map-only Talbott systems** take the distance and compass word from the map,
  measured from the nearest already-built system on the map, and `place` sets the
  in-arc offset. Batch 1's frame already compresses and shifts the Cluster against
  the map (Spindle, for one, is ~87 ly from its map dot), so the nearest reference
  keeps that error smallest. The closest pair that results is Marian–Spindle at
  24 ly; nothing collides.
- **"Nunico" is Nuncio.** The fan map's "Nunico" sits ~68 ly from Celebrant, and
  canon has Nuncio 75 ly from Celebrant; no system called Nunico exists. #5331
  listed both, so they are one system here, with `Nunico` as an alias and the
  fan-map row tagged `nuncio`.
- **Celebrant / Tillerman (overseer's rulings).** #5331's ruling had canon's
  400 ly win over the map's ~213. My first cut split the move symmetrically,
  62.4 ly each. That left Celebrant 281 ly from Spindle and 66 ly from Asgard. On
  handoff korg:5338 the overseer ruled to **move Tillerman alone**:
  - **Celebrant keeps its fan-map position** (from New Tuscany, a `fan-map`
    offset), and Nuncio follows it at 75 ly.
  - **Tillerman** is referenced to Celebrant at exactly 400 ly, along the line
    from Celebrant through its map-placed position (off Monica). Its location is
    hand-set and canon:false; the separation is canon and the position is
    derived.
  - **Result:** Celebrant–Tillerman is 400.0. Tillerman moved ~125 ly south and
    is still the Cluster system nearest Monica (43.7 ly). Its nearest neighbours
    are now Taylor (37.8) and Meyers (41.1). Celebrant is 215.5 ly from Spindle.
  - **Manticore → Nuncio still routes Gregor → Durandel → Asgard, not through the
    Lynx Terminus.** The ruling expected the move to fix this. The cause is
    batch 1's Asgard: it sits 332 ly south-west of Durandel, at the Cluster's
    northern edge. Even on its map dot, Celebrant is 40 ly from Asgard, and
    Nuncio is 65.6 ly from Asgard against 252 from Lynx. Flagged; no third
    layout was tried.
- **Kumang.** Canon makes Montana its *closest* Quadrant system. The seeded
  fallback bearing put it 16 ly from Talbott, so the bearing is the nearest one
  to the seed that keeps every other Quadrant system over 72 ly away (east of
  Montana, hand-set).
- **Visigoth.** Canon puts it ~60 ly from Beowulf and 568 ly from Mesa. With Mesa
  where batch 1's Monica chain placed it (~394 ly from Beowulf), no point honours
  both: the most Visigoth can be from Mesa is ~454. Best fit: the bearing points
  directly away from Mesa (446 ly), and the wormhole link carries the canon 568,
  which is what `inter_system_distance` reports. This is the same shape as batch
  1's Terra Haute–Erewhon (frame 497, link 390).
- **Yildun and Templar.** Yildun is 183 ly from Sol (seeded bearing). Templar's
  bearing from Sol was solved so that both of its canon distances hold: 69.5 from
  Sol and 135 from Yildun.
- **Idaho.** "Roughly 190 ly from Sol" and "just over 150 from Beowulf" only fit
  together with Idaho almost straight out past Beowulf. The bearing is the best
  fit to those two numbers (152 from Beowulf, 188 from Sol), and "almost directly
  between Beowulf and Asgard" is honoured only loosely.
- **Mannerheim and Felix.** Mannerheim is "approximately 500 ly 'south' of the
  Maya Sector" (HH14), measured from Maya, the sector capital, and marked canon.
  Felix is 10 ly from it and Darius 130 from Felix, both on seeded bearings.
- **Bridges are junctions of `class: "bridge"`.** The schema has no bridge type,
  and a junction needs a built host and exactly one nexus, so the built end plays
  the nexus. Only the two bridges with one end anchored could be built.
- **Bodies: canon only**, as in batch 1. Canon orbit anchors: Celebrant at 11
  light-minutes, Pontifex at 6 light-minutes (from Nuncio-B), Cinnamon at ~9.
  Nuncio is a modelled binary (G0/K2, geometry fabricated). The Cerberus and
  Secour trinaries model only the primary, and say so. Cerberus's three moons
  have no determined orbit, because the orbit fill does planets only by design.
  They join Manticore's moons in the gate's existing "cannot be placed" warning.
- **Polity.** `null` with a `star_nation_note` where canon names no nation page:
  Saltash (Lochore/McPhee under OFS management), Lytton (nominally independent),
  Idaho. Darius is recorded under Mesa, for the Alignment.

## Golden parity dump

Regenerated: **no case changed.** None of the nine planner routes, the ephemeris
rows or the fleet cases touch the new junctions.

## Engine check

`inter_system_distance` gives `wormhole-canon` for Visigoth–Mesa (568),
Yildun–Templar (135) and Felix–Darius (130). New routes compile:
- Sol → Mesa: hyper to Visigoth, then wormhole to Mesa.
- Mesa → Darius: Visigoth, then hyper to Felix, then wormhole to Darius.
- Haven → Cerberus: one hyper leg.
- Manticore → Saltash: Beowulf, Visigoth, Mesa, then 35 ly of hyper. Saltash,
  map-placed off Lynx, frames next to Mesa.
- Manticore → Tillerman also runs via Visigoth and Mesa, now that Tillerman sits
  south, by Meyers.
- Manticore → Nuncio and → Celebrant run Gregor → Durandel → Asgard (see the
  Celebrant/Tillerman decision).
- Manticore → Kumang runs through the Lynx Terminus. Spindle → Nuncio is one hyper
  leg.

Gate: `just check` green.

## Remaining for the canon load (for the next legs)

1. **Map-only systems** (batch 1's item 4): the rest of the untagged fan-map
   rows. That includes **Congo** (Torch) and **Limbo**, which would make the
   Congo Wormhole Bridge and the Roulette–Limbo Hyper Bridge buildable.
2. **Silesia** (batch 1's item 5).
3. **Stub termini with no canon distance:** `epsilon-virgo`, `dickerson`,
   `mascot`, `sgc-902-36-g`, `zunker` (only ">400 ly"), `warner`. The Felix
   junction's two unnamed termini are not modelled.
4. **Bridges with neither end anchored** (not captured): Agueda–Stine,
   Clarence–Artesia (~370 ly), Dionigi–Katharina (730), Franzeki–Bessie (125),
   J-156-18(L)–Calvin (653.17), Nolan–Katharina (915), Prime–Ajay (103),
   Syou-tang–Olivia, Titania–Mullins (>900), Włocławek–Sarduchi. Congo and
   Roulette–Limbo wait on item 1.
5. **The ship registry expansion** (batch 1's item 7), including treecat ships.

## Docs

`docs/galaxy-changelog.md` (new entry), `data/ATTRIBUTION.md` (40 pages),
`CLAUDE.md` status.

## Deployed

2026-12-11 14:19 PST (22:19 UTC). `just deploy` ran from merged `main` (6557681, PR #55) to kubsdb:4667, with image `kubsdb.encke-wahoo.ts.net:5000/hvsim:655768130d26`. The remote check confirmed that the running container's revision label is 655768130d26…. Health is ok; the clock runs at rate 1.0 with dev controls off. CI passed on the merge commit (run 48887724237). The deploy and live checks were run from kai.

- **Route-check: `active routes OK`.** Every live route compiled against the 71-system artifact.
- **Fleet:** 18 ships before and after.
- **`/systems`:** 78 systems listed, 71 with coordinates. The 7 stubs are `dickerson`, `epsilon-virgo`, `mascot`, `sgc-902-36-g`, `silesia`, `warner` and `zunker`.
- **`/junctions`:** 8, among them `visigoth-junction`, `yildun-junction`, `felix-junction`, `idaho-bridge` and `mannerheim-warner-bridge`.
- **`/wormholes`:** 23 links.
- **Distances:**
  - `/systems/visigoth/distance/mesa` returns 568 ly (`wormhole-canon`).
  - `/systems/celebrant/distance/tillerman` returns 400 ly (`frame`).
- **UI:** `/ui/` serves 200. A rendered screenshot was not taken (headless turn).
