# Sprint 047 — Canon systems, batch 1: termini and canon-located systems

Slice 6 of program **korg:5320** (the hv-simulator re-founding), from proposal
**korg:5314**, covering work item **#5306** (load all canon systems and known
locations). Ran on kai as karc leg `hv-simulator-084fd7`, overseen. Binding
inputs: the overseer's carry-forward (proposal comment 5512), Ken's placement
rule (#5288: canon first, the fan map a soft guide, anti-clunk rules win), and
Ken's order (systems first, then the ship registry, then automation).

## Goal

#5306 is XL and expected to take several legs. The overseer's recommended first
batch was every fan-map system with a canon distance or direction, plus all
wormhole junction termini, ending validated. The wrap-up then lists what
remains so the overseer can insert follow-on slices.

## What shipped

**27 systems, 7 nations, one new junction.** Built systems went from 13 to 40.
`silesia` is the only stub left. The full list and the
`galaxy-summary` block are in `docs/galaxy-changelog.md`. In outline:

- **Every terminus of the modelled junctions now leads to a built system.**
  Hennesy, Matapan, MQ-L-1792-46A (the Lynx Terminus star), Terra Haute,
  Joshua and Sasebo.
- **Systems with a canon distance and/or direction to a built system:** Casca,
  Candor, Barnett, Tiberian and Asgard.
- **The Maya Sector:** Maya plus the five systems the Infodump places from it.
- **The Talbott/Lynx chain:** Lynx, Monica, Meyers, New Tuscany, Mesa,
  Montana, Spindle, Split and Scarlet.
- **The Asgard Wormhole Junction** (Asgard, Durandel, Midgard).
- **New nations:** Candor, Phoenix Republic, Monica, New Tuscany, Mesa, Asgard
  Association and Midgard Federation.

## Decisions

- **Scope of "all wormhole junction termini".** I read it as the termini of the
  junctions already modelled (Manticore, Erewhon), all six of which were stubs
  or had no system id. I added the Asgard junction as well: Asgard has a canon
  distance from a built system (Durandel, 332 ly), it and Midgard are on the fan
  map, and Durandel's terminus had been lore-only. Felix, Visigoth, Yildun and
  the ~14 hyper bridges are left. Almost none of their termini are on the fan
  map or anchored to anything built, so they need a placement call
  (see Remaining).
- **The stub `phoenix` became `terra-haute`.** Canon puts the Erewhon Junction's
  Phoenix terminus in the Terra Haute System, 25 ly from Hennesy (CS1). The
  stub id named the cluster, not a system. Nothing persisted pointed at it
  (it was a compiler stub), and `manticore:phoenix` (the planet) is unrelated.
  The transfer link became `tr-terra-haute-hennesy` and is now canon at 25 ly.
  The deploy's route-check will refuse if any live route named the old id.
- **What a "canon distance" is.** Only a stated value counts. A bound
  ("less than 100 ly", "more than 150") is not one. Candor qualifies on its canon
  *direction* (east of Manticore) and takes its distance from the map, marked as
  such. Systems with only bounds (Tequila, Cerberus, Secour, Zanzibar,
  San Miguel) are left for a later leg. Each bound I could check after framing is
  checked and holds.
- **One canon reference per system, others checked.** The frame takes one
  reference. Where canon gives several distances, the reference is the one that
  chains to something built, and the rest were measured after framing:
  - Split–Montana came out at 112 ly against canon's ">120". Split's offset is
    now hand-set (+12°), which gives 121.2.
  - New Tuscany–Sol is 548 (canon ">500").
  - Monica–Meyers is 60 (reference); Monica–Mesa is 221 (reference).
  - Terra Haute–Erewhon frames at 497 against the 390 junction span. The
    wormhole link carries the canon 390, as `inter_system_distance` reports.
- **Where canon gives a distance but no direction**, the compass word is the
  fan map's nearest wind and `place` picks the in-arc offset. The location's
  `canon` is `false` and `notes` say which half is canon. The two systems
  referenced from MQ-L-1792-46A (Lynx and Scarlet) are measured from Lynx's map
  dot, because MQ-L is not on the map; they are marked `hand`. Sasebo is on no
  map and canon gives no direction. Its `galactic south` and its offset are
  hand-picked and flagged low-confidence.
- **Canon directions beat the map:** Poul (canon NW of Maya; the map draws it
  SW) and Midgard (canon north of Asgard; the map draws NW) are clamped, with a
  CLASH reported.
- **Joshua.** Canon gives 359 ly from Erewhon. The map measures 598 and puts it
  south-east of Sol. With the canon distance it frames at (108, -31, 119),
  north-east of Sol. That fits the distance, not the map's position or the wiki's
  "galactic south-east of the League". I kept canon's number.
- **Bodies: canon only.** Named worlds, belts and stations go in; I did not invent
  filler planets. That leaves Matapan, MQ-L-1792-46A, Terra Haute, Hennesy,
  Candor and the five Maya satellites with a star and nothing else (or a
  terminus place). The engine flies to the star when a system has no bodies.
  Orbits are left to `orbits` (fill-only), except Mesa, which carries a canon
  `orbit_anchor` (149.3 million km = 8.30 light-minutes). Spectral types are
  canon where given; the rest are fabricated and say so in the star's notes,
  as the hyper-limit lookup needs one.
- **Affiliation and junction control (for the queue's military rule, #5299).**
  New termini carry `controlled_by`:
  - Lynx and Matapan: Star Kingdom of Manticore.
  - Hennesy: Manticore, shared with the Phoenix host, matching the
    Star Kingdom record's existing entry.
  - Terra Haute: Phoenix Republic.
  - Joshua: Solarian League.
  - Asgard junction: the Asgard Association. This is an inference (canon names
    no controller) and is marked as one.

  Systems whose polity canon does not name (Casca, Tiberian, Matapan, Sasebo)
  are `star_nation_id: null` with a `star_nation_note`, rather than invented.
  The Asgard/Midgard protection arrangement is stated in opposite directions on
  two uncited wiki pages, so it is recorded as unresolved, not as fact.

## Golden parity dump

Regenerated. Exactly one case changed: planner case 3, **Erewhon → San Martin**.
It used to be one hyper leg. It now goes wormhole to Terra Haute, hyper 25 ly to
Hennesy, then wormholes to Manticore and Trevor's Star, and arrives ~45 days
earlier. That is the Phoenix Junction doing its canon job, and it exists only
because the stub termini are now built. Being a junction route, the case is
marked as an intended break (queue depth / fairness) like the other junction
cases. The Asgard addition changed nothing in the dump. Routes, ephemeris and
fleet cases are otherwise unchanged.

## Tests

The gate was green before the tests were adjusted, apart from two tests that
encoded the old dataset:

- `test_place.py::test_committed_data_is_placed_and_stable` asserted |Y| ≤ 10
  for *every* system. That was true only while every system predated 046. It now
  holds the 13 pre-046 systems (with Sol) to ±10 and every later one to the
  ±100 truncation, which is Ken's rule as stated on #5288.
- `test_validate.py::test_junction_host_must_be_built` used `hennesy` as its
  example of an unbuilt system. It now uses `nowhere`.

Engine check: Manticore → Spindle and → Mesa route through the Lynx Terminus;
Manticore → Maya routes through Hennesy, Terra Haute and Erewhon.
`inter_system_distance` gives `wormhole-canon` for the new junction links. Gate:
`just check` green.

## Repaired in passing

- The `data/ATTRIBUTION.md` source-tag legend lacked `MA<n>`, `Infodump` and
  `Story:<abbr>`, all already used in the data. Added; `just check` passes.
- The wormhole network said the Joshua terminus's system was "unspecified".
  The wiki's Joshua System page names it, so the note is corrected and the
  terminus wired.
- Durandel's terminus place said the Asgard junction was not modelled. It now is,
  and the lore says so.

## Remaining for #5306 (for the next legs)

1. **Bound-only systems** (canon gives limits, not a value): Tequila (<55 ly from
   Haven), Cerberus (>168 from Barnett, >135 from Trevor's Star), Secour and
   Zanzibar (>150 apart), San Miguel (<130 from New Tuscany). These can be placed
   from the map, with each bound checked.
2. **Talbott Cluster remainder** (all on the map): Rembrandt, Dresden, Marian,
   Pequod, Nunico, Prairie, Redoubt, Mainwaring, San Miguel, Talbott, Zale,
   Taylor (part of the Republic of Monica), Howard, Saltash, Celebrant,
   Tillerman. Celebrant and Tillerman are canon 400 ly apart while the map has
   them ~213 apart, so placing them is a decision.
3. **Off-map systems with canon distances:** Kumang (64 from Montana), Mobius
   (190 from Montana), McIntosh (50 from Meyers), Nuncio (75 from Celebrant),
   Lytton (near Sasebo).
4. **Map-only systems, no canon location.** The rest of the 131 untagged fan-map
   rows:
   - the Alliance-legend worlds around Manticore and Yeltsin (Hancock, Zanzibar,
     Alizon, Clearaway, Zuckerman, Doreas …);
   - the Haven-sector worlds (Gaston, Joust, Secour, Tequila, Seabring, Thetis …);
   - the Erewhon/Congo region (Congo, Kay, Sprague-adjacent Degenhart …);
   - the southern belt (Okada, Sherkhan, Limbo, Ajax, Aral, Dockhorn, Sankar,
     Lima);
   - the western marches (Corovic, Chommand, Osmani, Tyrel, Babiiha, Rasmussen,
     Portillo, Tamiu).
5. **Silesia:** the `silesia` stub and its ~29 legend worlds, all low-confidence
   on the map.
6. **Other junctions and bridges:**
   - Felix: four termini, Darius at 130 ly.
   - Visigoth: Mesa at 568 ly (Mesa is now built), Epsilon Virgo.
   - Yildun: Templar 135, Dickerson, Mascot.
   - The ~14 hyper bridges (Congo Wormhole Bridge and others).

   Most hosts and termini are off the fan map and unanchored, so their
   placement needs a rule.
7. **The ship registry expansion**, including treecat ships as ordinary non-canon
   ships. Untouched in this leg (Ken's order: systems first).

## Docs

`docs/galaxy-changelog.md` (new entry), `data/ATTRIBUTION.md` (41 pages, the
legend), `CLAUDE.md` status.

## Deployed

2026-12-11 14:01 PST (22:01 UTC). `just deploy` ran from merged `main` (b3a25dd, PR #54) to kubsdb:4667, with image `kubsdb.encke-wahoo.ts.net:5000/hvsim:b3a25dd26557`. The remote check confirmed that the running container's revision label is b3a25dd2655778e9…. Health is ok; the clock runs at rate 1.0 with dev controls off. CI passed on the merge commit (run 48884698787). The deploy and live checks were run from kai.

- **Route-check: `active routes OK`.** Every live route compiled against the 40-system artifact, so the `phoenix` -> `terra-haute` rename needed no re-filing.
- **Fleet:** 18 ships before and after.
- **`/systems`:** 41 systems listed, 40 with coordinates; `silesia` is the only stub. Spindle is at (-478.4, 10.9, 77.0).
- **`/junctions`:** `asgard-junction`, `erewhon-junction`, `manticore-junction`.
- **`/wormholes`:** 14 links, including `wl-erewhon-terra-haute`, `tr-terra-haute-hennesy`, `wl-asgard-durandel` and `wl-asgard-midgard`.
- **Distance:** `/systems/erewhon/distance/terra-haute` returns 390 ly (`wormhole-canon`).
- **UI:** `/ui/` serves 200. A rendered screenshot was not taken (headless turn).
