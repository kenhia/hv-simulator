# Galaxy changelog

A human-readable log of how the Honorverse **dataset** grows — systems, ships,
classes, wormholes — complementary to git history. Each entry is a dated
snapshot/delta; counts are generated from the compiled artifact via
`just galaxy-summary` (so they're truth, not memory). Newest first.

Maintained by the `expand-galaxy` skill: every expansion appends an entry.

---

## 2026-12-11 — The one-time re-fit to the map (Sprint 053)

No systems, ships or junctions added; positions only, so the contract stays
**v0.10.0**. Ken ruled on korg #5340 for a one-time re-fit, with every non-canon
choice made to fit hv-sim becoming the **hv-simulator source of truth**:
[`docs/placement-source-of-truth.md`](placement-source-of-truth.md) lists the
rules and every choice. Read it before placing anything.

- **The target is the fan map scaled to canon** (×512/546, Sol–Manticore): the
  canon anchors land on their dots (Manticore 0 ly, Matapan 3, Lynx 7).
- **20 systems' knobs re-chosen** (`bearing_source: "refit"`), 66 systems moved.
  Erewhon's 250 ly from Manticore was ours, not canon: now 365.3, which brings
  the Maya cluster, Congo and the southern belt ~115 ly east onto the map. Durandel
  moved so Asgard (canon 332 ly from it) sits on its dot: the Asgard junction is
  no longer a short cut into the Talbott Cluster. Barnett's 91.6 ly out-of-plane
  draw was re-drawn on the ±10 spread, which straightens the Haven/Alliance front.
  The Talbott/Quadrant chain kept every canon distance and had its bearings
  re-aimed (Spindle 108 → 16 ly from its dot).
- **Mean distance from the scaled map**, 156 mapped systems: 39.6 → 21.2 ly.
- **All 116 canon checks** recorded in Sprints 046–049 hold.
- **Routes:** Manticore → Nuncio via the Lynx Terminus; → Celebrant via Matapan
  (the scaled map's own answer); → Spindle 29.2 → 20.4 d.
- `place` and `author` now measure from the reference's framed position to the
  scaled map, so the drift does not return.
- The PD calendar anchor moved: 2026-01-01 is now **1905 PD** (#5347).

The golden dump was regenerated and is byte-identical: no golden case touches a
moved system's galactic position.

## 2026-12-11 — The comm range at a junction (Sprint 052, contract v0.10.0)

No systems, ships or junctions changed. The wormhole network's `transit_model`
gained **`comm_range_ls` = 2.0**: a ship approaching a junction nexus joins its
queue on crossing 2 light-seconds (599,584,916 m), Ken's ruling on korg:5299
(non-canon, with a `comm_range_note`). It is the one contract change (v0.10.0,
an additive `NOT NULL` column), read by the Rust engine's live junction queue
(slice 9). The golden dump changed only in its contract string.

## 2026-12-11 — The ship registry: canon ships, merchant traffic, the Treecat class (Sprint 050, contract v0.9.0)

The last leg of the canon load (#5333). **The registry went from 40 ships to 302**
(202 canon, 100 non-canon) and from 15 classes to 64. Systems are unchanged (171
built). Every ship now has a **home port** (`home_system_id`, a built system), the
one contract change (v0.9.0, an additive column). The golden dump changed only in
its contract string. The files were written by `hvsim-data author` from one
committed spec, `data/authoring/050-ship-registry.json`.

| Nation | Before (canon/non) | After (canon/non) | Classes |
|---|---|---|---|
| Star Kingdom of Manticore | 20 (20/0) | 108 (80/28) | 7 → 24 |
| Republic of Haven | 7 (7/0) | 56 (46/10) | 2 → 12 |
| Solarian League | 4 (4/0) | 44 (22/22) | 2 → 6 |
| Protectorate of Grayson | 4 (4/0) | 32 (26/6) | 2 → 10 |
| Andermani Empire | 0 | 28 (20/8) | 0 → 5 |
| Silesian Confederacy | 1 (1/0) | 13 (5/8) | 1 → 3 |
| Republic of Erewhon | 0 | 8 (0/8) | 0 → 1 |
| Republic of Beowulf | 0 | 6 (0/6) | 0 → 1 |
| All-The-Vibes | 4 (0/4) | 4 (0/4) | 1 → 1 |
| Kingdom of Torch | 0 | 3 (3/0) | 0 → 1 |
| **Total** | **40** (36/4) | **302** (202/100) | 15 → 64 |

- **Canon classes (42 new; 7 non-canon: six generic merchant classes and the Treecat).** Figures from the wiki infoboxes, acceleration read by
  the scribe's label rules. Every derived figure is listed in its block's
  `derived` (a single unlabelled figure is the max, normal = 0.8 × max; an 80%-only
  figure gives max = normal / 0.8). Six classes have no canon acceleration and
  carry same-type estimates marked `canon: false`: Joseph, Nachtschatten, the
  Silesia and Telmach classes, and the Spica and Trumbull freighters.
- **Canon ships (166 new).** For each chosen class, up to a per-nation cap (4 for
  Manticore and Haven, 5 for Grayson and the Andermani, 6 for the League, all of
  Silesia's and Torch's), preferring ships with a hull number, then the
  longest wiki page. Fifteen ships whose page says they were destroyed carry
  `status: "destroyed"` (a text heuristic; verify before relying on it).
  Ships whose class belongs to another nation (Grayson's and Torch's ex-Havenite
  *Mars*-class cruisers, Monica's *Indefatigable*s) were left out: a ship lives in
  its class's nation file.
- **Non-canon merchant traffic (90).** Ten seeded blocks: Manticoran haulers (18)
  and couriers (4), Solarian *Dromedary*s (18) and couriers (4), Havenite
  *Trumbull*s (10), Andermani *Spica*s (8), Silesian *Starhauler*s (8), and generic
  Erewhonese (8), Beowulfan (6) and Grayson (6) freighters. Raise a block's `count`
  and re-run to grow it; existing ships do not move.
- **The Treecat class (6 ships, non-canon).** HMS *Sorrow Singer*, *Leaps From
  Shadow*, *Stands Between*, *Patient Claw*, *Laughs at Storms* and *Many Voices*,
  RMN, 125,000 t, 850 G. Read from the treecat project's bible
  (kenhia/treecat at `72baad1`, `docs/bible/treecat-class.md` and `tech.md`). No
  runtime link.
- **Home ports** are ours: warships at their nation's capital, merchants spread
  over the nation's built member systems. The 40 existing ships took their
  nation's capital.
- **Live fleet.** The 18 active routes on kubsdb compile against this artifact,
  and their transponders and classes are unchanged.

---

## 2026-12-11 — Canon systems batch 3: the map-only systems and Silesia (Sprint 049)

The third leg of loading every canon system (#5332). **100 systems, 6 nations and
two hyper bridges** were added; the `silesia` stub is now the built Silesia System.
Built systems went from 71 to 171. Contract unchanged (v0.8.0); the golden dump did
not change. The files were written by the new `hvsim-data author` from one
committed spec (`data/authoring/049-map-only-and-silesia.json`), not by hand.

- **Placement.** Every fan-map row was matched to a canon wiki page. The systems
  are map-placed off the nearest system built before this batch, the batch-2
  rule (`location.canon: false`). **The exception is the southern belt** (Sherkhan,
  Limbo, Johanson, Meroa, Ajax, Aral, Dockhorn, Sankar, Lima). Canon locates it
  relative to the Maya Sector, so it is measured off `maya`. The nearest
  references (Poul, Robert, Tiberian, Beowulf) sit at frame offsets up to ~135 ly
  apart, which split the belt. **Kay** and **Degenhart** are hand-placed to keep
  their canon relations (Kay NW of Maya, between Tiberian and Torch; Degenhart W of
  Maya, south of Tiberian). **Zoraster** is 24 ly from Marsh (canon), and
  **Roulette** is 63 ly from Beowulf and 103 from Sol (canon: "a little more than a
  hundred"). Roulette is off the map; it was added for the bridge.
- **Misspelled map labels** matched to canon, with the map spelling kept as an
  alias: York → `yorik`, Gendelsbane → `grendelsbane`, Seaford 9 → `seaford-nine`,
  Gault → `gualt`, Micha → `micah`, Johansen → `johanson`, Hendrikson →
  `hendrickson`, Arendschelt → `arendscheldt`, Creswell → `cresswell`, Zorester →
  `zoraster`, and Lua Hiler → `walther` (the wiki notes the misspelling on maps).
  The two Slocums are `slocum-haven` and `slocum-silesia`.
- **Alliance worlds:** reevesport, minorca, reiko, yorik, alizon, quentin, minette,
  poicters, talbot (not Talbott), chelsea, mendoza, hancock (M5, canon 11-lmin
  limit), seaford-nine, talisman, clearaway, zuckerman, doreas, grendelsbane, nuada,
  elric, sallah.
- **Haven Sector (neutral):** aphid, gemini, hannahs-star, yalta, suchien, allman.
- **People's Republic of Haven:** santander, sun-yat, welladay, solway, gaston,
  tambourin, joust, michael, maastricht, lowell, seabring, tahlman, thetis, gualt,
  slocum-haven, hallman, samson, solan, macgregor, owens, mylar, seljuk, madras,
  corrigan, mathias, adler, micah, treadway, clairmont, quest.
- **Erewhon / Congo and the southern belt:** congo (Torch), kay, degenhart, okada,
  sherkhan, limbo, johanson, meroa, ajax, aral, dockhorn, sankar, lima, roulette.
- **Silesia and its border:** marsh (Sidemore), willis, hendrickson, jarmon,
  terrance, tumult, sarah, carlton, silesia, brinkman, hume, breslau, telmach,
  libau, gosset, walther, hillman, tylers-star, zoraster, lutrell, posnan,
  arendscheldt, sigma, cresswell, saginaw, psyche, sachsen, trellis,
  slocum-silesia. Silesian rows are low confidence on the map; canon does not say
  which half of the 1921 PD partition took each one.
- **Bridges** (new, `class: bridge`, the built end as nexus): the Congo Wormhole
  Bridge (Congo → `sgc-902-36-g`, still a stub) and the Roulette-Limbo Hyper Bridge.
- **Nations** (new): Princedom of Alizon, Yalta, Kingdom of Torch, Limbo, Republic
  of Sidemore, Roulette. 31 systems join Haven, 27 join Silesia and 2 the League.
  Alliance-held and neutral systems with no named polity are unaffiliated, and each
  carries a note saying so.
- **Bodies: canon-named only.** Everest, Zelda, Toulon, Sigismund (gas giant),
  Chembrambakam, Smaragdenio, Samovar, Torch (canon ~300 million km orbit, anchored),
  Sidemore, Terrance, Jeremiah, Telmach, Walther Prime, Hadrian, Quarre, Central,
  Jasper, Sachsen.

**Not built, with the reason on each fan-map row:** Tamiu, Portillo, Rasmussen,
Corovic, Chommand, Osmani, Babiiha, Tyrel and Foshee have no canon system page;
Elf is a ship. Casca (Alliance #28) is a second dot for a system that is already
built. Hera (Silesia #24) is canon Havenite, so it cannot be this Silesian dot.

Routing: Sol → Limbo now runs over the Roulette-Limbo bridge (~16 days); Manticore →
Silesia and Marsh go through Gregor.

```
- **Contract** v0.8.0
- **Systems** 177 — built (171): adler, ajax, alizon, all-the-vibes, allman, aphid, aral, arendscheldt, asgard, barnett, basilisk, breslau, brinkman, candor, carlton, casca, celebrant, cerberus, chelsea, clairmont, clearaway, congo, corrigan, cresswell, darius, degenhart, dockhorn, doreas, dresden, durandel, elric, endicott, erewhon, felix, gaston, gemini, gosset, gregor, grendelsbane, gualt, hallman, hancock, hannahs-star, haven, hendrickson, hennesy, hillman, howard, hume, idaho, isaac, jarmon, johanson, joshua, joust, kay, kumang, libau, lima, limbo, lowell, lutrell, lynx, lytton, maastricht, macgregor, madras, mainwaring, mannerheim, manticore, marian, marsh, matapan, mathias, maya, mcintosh, mendoza, meroa, mesa, meyers, micah, michael, midgard, minette, minorca, mobius, monica, montana, mq-l-1792-46a, murray, mylar, new-berlin, new-tuscany, nuada, nuncio, okada, owens, pequod, poicters, posnan, poul, prairie, psyche, quentin, quest, redoubt, reevesport, reiko, rembrandt, robert, roulette, sachsen, saginaw, sallah, saltash, samson, san-miguel, sankar, santander, sarah, sasebo, scarlet, seabring, seaford-nine, secour, seljuk, sherkhan, sigma, sigma-draconis, silesia, slocum-haven, slocum-silesia, sol, solan, solway, spindle, split, sprague, suchien, sun-yat, tahlman, talbot, talbott, talisman, tambourin, taylor, telmach, templar, tequila, terra-haute, terrance, thetis, tiberian, tillerman, treadway, trellis, trevors-star, tumult, tylers-star, visigoth, walther, welladay, willis, yalta, yeltsins-star, yildun, yorik, zale, zanzibar, zoraster, zuckerman
  - stubbed (6): dickerson, epsilon-virgo, mascot, sgc-902-36-g, warner, zunker
- **Stars** 174 · **Bodies** 117 · **Belts** 20 · **Places** 49
- **Nations** 29
- **Ship classes** 15: atlas-manticore, courageous, dromedary, edward-saganami, honor-harrington, invictus, nevada, nike, raoul-courvosier-ii, reliant, star-knight, starhauler, starterkit, sultan, warlord
- **Ships** 40
- **Wormhole** junctions 10, links 25
- **Hyperspace** bands 10, hyper-limits 44
```

---

## 2026-12-11 — Canon systems batch 2: bounds, the rest of Talbott, off-map systems, three junctions (Sprint 048)

The second leg of loading every canon system (#5331, following #5306).
**31 systems, 5 nations, three junctions and two hyper bridges** were added.
Contract unchanged (v0.8.0); the golden dump did not change.

- **Bound-only systems** (canon gives a limit, not a value; each bound checked
  after framing): `tequila` (canon <55 ly from Haven; the map's ~60 broke it, so
  it sits at 54 ly on the map bearing), `cerberus` (>168 from Barnett: 170.5;
  >135 from Trevor's Star: 162), `secour` and `zanzibar` (>150 apart: 165),
  `san-miguel` (<130 from New Tuscany: 80).
- **Talbott Cluster remainder** (map-placed off the nearest built system):
  `rembrandt`, `dresden`, `marian`, `pequod`, `prairie`, `redoubt`, `mainwaring`,
  `talbott`, `taylor` (Monica), and south of the Cluster `zale`, `howard` (Madras
  Sector) and `saltash`. `nuncio` (the map's "Nunico") is 75 ly from `celebrant`
  (canon). **Celebrant and Tillerman are 400 ly apart** (canon) instead of the
  map's ~213: Celebrant keeps its map position, and Tillerman was moved alone
  along the line joining them to 400 ly (overseer ruling). It still sits nearest
  Monica, at 43.7 ly.
- **Off-map systems with canon distances:** `kumang` (64 ly from Montana),
  `mobius` (~190 from Montana), `mcintosh` (~50 S of Meyers), `lytton` (within
  "a few" ly of Sasebo: placed at 4).
- **Visigoth Wormhole Junction** (new): host `visigoth` (~60 ly from Beowulf),
  termini `mesa` (568 ly, carried by the link: the frame gives 446) and
  `epsilon-virgo` (stub).
- **Yildun Wormhole Junction** (new): host `yildun` (183 ly from Sol), termini
  `templar` (69.5 ly from Sol, 135 from Yildun: both hold), `dickerson` and
  `mascot` (stubs).
- **Felix Wormhole Junction** (new): host `felix` (10 ly from `mannerheim`, which
  is ~500 ly south of the Maya Sector), termini `darius` (130 ly) and
  `sgc-902-36-g` (stub); its two unnamed termini are not modelled.
- **Hyper bridges** (new, `class: bridge`, the built end as nexus): Idaho–Zunker
  (`idaho` ~188 ly from Sol and 152 from Beowulf; `zunker` a stub, the span only
  ">400") and Mannerheim–Warner (`warner` a stub).
- **Nations** (new): Caliphate of Zanzibar, Chotěbořian Republika, Mobius,
  Republic of Mannerheim, Visigoth. Tequila, Cerberus and Secour join Haven;
  Zale, Howard, McIntosh, Yildun and Templar the League; Taylor joins Monica;
  Darius is recorded under Mesa; the Cluster systems join the Star Empire
  (Talbott Quadrant). Saltash, Lytton and Idaho are unaffiliated.

Stubs left on purpose (canon gives no distance and the map has no row):
`epsilon-virgo`, `dickerson`, `mascot`, `sgc-902-36-g`, `zunker`, `warner`.
The twelve other known bridges are not captured: neither end is anchored.
Routing: Sol → Mesa now goes through Visigoth, and Mesa → Darius through
Visigoth and Felix.

```
- **Contract** v0.8.0
- **Systems** 78 — built (71): all-the-vibes, asgard, barnett, basilisk, candor, casca, celebrant, cerberus, darius, dresden, durandel, endicott, erewhon, felix, gregor, haven, hennesy, howard, idaho, isaac, joshua, kumang, lynx, lytton, mainwaring, mannerheim, manticore, marian, matapan, maya, mcintosh, mesa, meyers, midgard, mobius, monica, montana, mq-l-1792-46a, murray, new-berlin, new-tuscany, nuncio, pequod, poul, prairie, redoubt, rembrandt, robert, saltash, san-miguel, sasebo, scarlet, secour, sigma-draconis, sol, spindle, split, sprague, talbott, taylor, templar, tequila, terra-haute, tiberian, tillerman, trevors-star, visigoth, yeltsins-star, yildun, zale, zanzibar
  - stubbed (7): dickerson, epsilon-virgo, mascot, sgc-902-36-g, silesia, warner, zunker
- **Stars** 74 · **Bodies** 99 · **Belts** 16 · **Places** 39
- **Nations** 23
- **Ship classes** 15: atlas-manticore, courageous, dromedary, edward-saganami, honor-harrington, invictus, nevada, nike, raoul-courvosier-ii, reliant, star-knight, starhauler, starterkit, sultan, warlord
- **Ships** 40
- **Wormhole** junctions 8, links 23
- **Hyperspace** bands 10, hyper-limits 44
```

---

## 2026-12-11 — Canon systems batch 1: the termini and the canon-located systems (Sprint 047)

The first leg of loading every canon system (#5306). **27 systems, 7 nations and
the Asgard Wormhole Junction** were added. Every wormhole terminus of the
modelled junctions now leads to a built system. Contract unchanged (v0.8.0).

- **Termini resolved (stub → built):** `hennesy` (712 ly SE of Manticore),
  `matapan` (472 W), `mq-l-1792-46a` (the Lynx Terminus star, 612 SW),
  `terra-haute` (**renamed from the stub `phoenix`**: canon puts the Erewhon
  terminus in the Terra Haute System, 25 ly from Hennesy), plus `joshua` (359 ly)
  and `sasebo` (859 ly), the two Erewhon termini that had no system id.
  The Terra Haute–Hennesy transfer (the "Phoenix Junction") is now canon at 25 ly.
- **Canon distance and/or direction to a built system:** `casca` (22 ly E of
  Yeltsin's Star), `candor` (E of Manticore, distance from the map),
  `barnett` (127 ly from Haven), `tiberian` (~300 ly from Manticore),
  `asgard` (332 ly from Durandel).
- **Maya Sector:** `maya` (map-placed off Erewhon: no canon anchor) and the
  five systems canon places from it by distance and direction: `isaac`, `murray`,
  `poul`, `robert`, `sprague`.
- **Talbott / Lynx chain**, each from the previous by a canon distance:
  `lynx` (4 ly from MQ-L-1792-46A) → `monica` (270) → `meyers` (60) →
  `new-tuscany` (360); `monica` → `mesa` (221) → `montana` (210) → `spindle`
  (82.5) → `split` (60.6); `scarlet` (230 from the Lynx Terminus).
- **Asgard Wormhole Junction** (new): host `asgard`, termini `durandel` (332 ly,
  built since 030; its terminus was lore-only until now) and `midgard`
  (map-placed, north of Asgard per canon).
- **Nations** (new): Republic of Candor, Phoenix Republic, Republic of Monica,
  New Tuscany, Mesa, Asgard Association, Midgard Federation. Barnett joins
  Haven; the Maya Sector, Meyers and Joshua join the Solarian League; Spindle,
  Montana, Split and Scarlet join the Star Empire (Talbott Quadrant).
  Casca, Tiberian, Matapan and Sasebo are unaffiliated: canon names no polity.

Where canon gives a distance but no direction, the compass word and offset come
from the fan map, and `location.notes` says so. Where it gives neither (Maya,
Midgard's distance, Candor's distance), the value is the map's, also marked.
Canon cross-distances that are not the reference link were checked after
framing: Split–Montana 121 ly (canon >120; Split's offset was hand-set to clear
it), New Tuscany–Sol 548 (>500), Candor–Manticore 48 (<100). Routing: a ship
now reaches Spindle and Mesa through the Lynx Terminus, and Maya through the
Phoenix Junction. In the golden dump, Erewhon → San Martin now goes that way
(Terra Haute, Hennesy, Manticore, Trevor's Star) and arrives ~45 days earlier.

```
- **Contract** v0.8.0
- **Systems** 41 — built (40): all-the-vibes, asgard, barnett, basilisk, candor, casca, durandel, endicott, erewhon, gregor, haven, hennesy, isaac, joshua, lynx, manticore, matapan, maya, mesa, meyers, midgard, monica, montana, mq-l-1792-46a, murray, new-berlin, new-tuscany, poul, robert, sasebo, scarlet, sigma-draconis, sol, spindle, split, sprague, terra-haute, tiberian, trevors-star, yeltsins-star
  - stubbed (1): silesia
- **Stars** 42 · **Bodies** 79 · **Belts** 12 · **Places** 37
- **Nations** 18
- **Ship classes** 15: atlas-manticore, courageous, dromedary, edward-saganami, honor-harrington, invictus, nevada, nike, raoul-courvosier-ii, reliant, star-knight, starhauler, starterkit, sultan, warlord
- **Ships** 40
- **Wormhole** junctions 3, links 14
- **Hyperspace** bands 10, hyper-limits 44
```

---

## 2026-12-11 — Re-placed from the fan map, systems off the plane (Sprint 046, contract v0.8.0)

No new systems or ships. The fan map "Honorverse map recreation" (by starfleet)
is digitised into `data/placement/fan-map.json` — 168 positions, attributed;
the image itself stays out of git — and `hvsim-data place` now uses it as a soft
bearing guide: inside each canon direction's arc it points the system toward
where the map has it. Every placed system was re-placed that way. Manticore had
been sitting 16° west of north from Sol (a hash fallback); the map has it
4.7° east, so the whole Manticore-anchored cluster swung ~180–265 ly east and
now has the map's shape (Haven beside Trevor's Star to the north-east, Erewhon
east, the Andermani west). Durandel's fabricated direction became `west` to fit
the map; Yeltsin's Star and Trevor's Star keep their canon directions and are
clamped at the arc's edge. Canon distances are unchanged.

Systems are no longer flat: `location.y_offset_ly` lifts each off the galactic
plane, ±10 ly for these twelve (a one-time narrow draw), normal sd 35 ly within
±100 for every new one. The canon distance to the reference is kept exactly.
`coord_y_ly` is therefore populated, hence **v0.8.0**.

---

## 2026-12-11 — Sol becomes an authored system (Sprint 044, contract v0.7.0)

No new systems or ships. **Sol** used to be a compiler stub that the engine
special-cased with its own hard-coded JPL tables; it is now
`data/systems/sol-system.json` like every other built system: star `sol` (G2),
the eight planets with their JPL J2000 elements **and per-century rates**
(`rates_per_century`, a new optional orbit field), Titan as a moon of Saturn,
and `titan-station` riding Titan. The artifact's `bodies` table gained six rate
columns (`*_cy`), hence the contract bump to **v0.7.0**. Positions are
unchanged: the golden dump came back bit-identical for every planet, and within
2e-15 relative for Titan (now on the generic moon path).

`hvsim-data validate` now warns about bodies the frame cannot place (five
fabricated moons in Manticore and Yeltsin's Star have no orbit yet).

Engine side, not data: phantom junction traffic now draws from the portable
spec-§4 generator, so seeded queue depths changed once at this deploy.

---

## 2026-12-11 — Data pipeline hardening (Sprint 042, contract v0.6.0)

No new systems or ships. The dataset's **shape** changed, and the data is now
gated:

- **Layout.** `data/ships/ship-classes.json` + `ships.json` became one file per
  nation, `data/ships/<nation-id>.json`. `data/transponder-codes.json` is gone:
  each code lives on its record (nation `code`, class `code`, ship `hull_code`).
  Nations gained `short_name` and map `color`, which the UI now reads from
  `GET /nations`. Wormhole links derive from the junction termini, so two link
  ids moved (`wl-manticore-sigma-draconis` -> `wl-manticore-beowulf`,
  `wl-erewhon-phoenix` -> `wl-erewhon-terra-haute`). Canon orbit anchors
  (Manticore 1.73 T-yr, Grayson 13.5 lm, Medusa 7 lm, Masada 3.4 lm) moved from
  code into the system files (`orbit_anchor`).
- **Gate.** Strict schemas for every file; `just check` and `just compile-data`
  fail on any schema, reference or uniqueness error. The first run caught New
  Berlin's **Alpha Station**, which had `rides_on_body` instead of `rides_on`
  and so rode nothing; it now rides **Potsdam**.
- **Artifact.** `star_systems.distance_ly` is now distance from Sol (it held the
  distance from each system's reference: Erewhon read 250 ly, it is ~460).
  Stub systems are `canon = 0`. Ship classes carry `warship`.
- Every transponder, orbit, coordinate and class stat is unchanged (artifact
  diffed table by table against the pre-sprint build).
- **Systems** 18 — built 12, stubbed 6; **nations** 11; ship classes 15,
  ships 40, junctions 2, links 12 — all unchanged

## 2026-11-09 — The last three nation stubs authored (Sprint 041, #66)

No new systems or ships: the three nations that were still **compiler stubs**
(`name = id`, no government) are now real `nations/` records, sourced from their
wiki pages and the canon those pages cite:

- **Masada** (`masada`, code 489) — the theocracy of the exiled Faithful, capital
  world Masada in **Endicott** (HH2); under Manticoran occupation since 1903 PD
  (HH3, HH5). Endicott's affiliation is now a real record.
- **Silesian Confederacy** (`silesia`, code 555) — the ~60-system confederation,
  partitioned in 1921 PD between the Andermani Empire and the Star Kingdom
  (HH12, Companion). Owner of the Starhauler-class freighter CMS *Starhauler*.
  Its capital, the **Silesia System**, is referenced by id and compiler-stubbed
  until a system file exists.
- **Star Empire of Manticore** (`star-empire-of-manticore`, code 419) — the
  Star Kingdom's 1921 PD successor (SK + Talbott Quadrant), capital Manticore
  (SI1, SI2). The built Manticoran systems stay affiliated to the Star Kingdom.

From now on a built system's nation must be authored, not stubbed:
`just validate-data` fails otherwise, and the system scribe authors a missing
nation in the same pass as the system.

- **Systems** 18 — built 12 (unchanged); stubbed 6 (`silesia` new: Silesia's
  capital, coordless like the other stubs)
- **Nations** 11 — stubbed 0 (was 3)
- Ship classes 15, ships 40, junctions 2, links 12 — unchanged

## 2026-08-04 — Junction nexus location (Sprint 037, contract v0.5.0)

Not new worlds — a schema/data addition. `wormhole_junctions` gained an in-system
**nexus location** so a ship flies out to the junction before it queues (fixing the
"teleport to the queue" bug, #76):

- **`nexus_dist_lmin`** — radial distance of the nexus (central node) from the host
  primary. **Canon** for the **Manticore Junction** at **420 lmin (7 light-hours,
  SI1)**; a fabricated default (also 420 lmin) elsewhere (e.g. Erewhon), `canon:false`.
- **`nexus_bearing_deg`** — fabricated (`canon:false`), deterministic per junction
  (a stable id hash), since canon fixes the radius but not the direction.

The in-system nexus point is `nexus_dist_lmin · unit(nexus_bearing_deg)` (Z~0) in
the host system's heliocentric frame. No systems/bodies/ships changed; both built
junctions (Manticore, Erewhon) carry the new fields.

## 2026-06-19 — ATV ship intake: ATV Singularity (Sprint 034, non-canon)

Community ship intake for the All-The-Vibes fleet. Added an `atv-add-ship` skill
that turns an "add a ship" GitHub issue into a StarterKit hull, and processed the
first request: **ATV Singularity** (`atv-singularity`, hull 4, transponder
**42.1.4**), commanded by Captain Shyam — submitted by @shyamsridhar123 (GH #37).
StarterKit class, `all-the-vibes` nation, `canon:false`. Ships count 39 → 40.

## 2026-06-18 — All-The-Vibes tribute system (Sprint 033, non-canon)

A fun, **non-canon Easter egg** (everything `canon:false`) for the All-The-Vibes
(ATV) community — an internal Microsoft community of AI enthusiasts
(https://github.com/All-The-Vibes). Not Honorverse canon; it just lives in the
dataset for the demo.

- **System** **All-The-Vibes** (id `all-the-vibes`, ~250 ly galactic-NE of Sol):
  G2 star **Vibe** with five worlds named for LLMs — **Phi** (small rocky inner),
  **GPT** + **Claude** (habitable; Claude is the capital, Prompt Town), **Gemini**
  and **Llama** (gas giants).
- **Nation** **All-The-Vibes** (transponder code **42**), an "AI Enthusiast
  Collective."
- **Ship class** **StarterKit** (code 1) — a highly experimental 1,200-ton light
  personal transport rated to **927 G** and the **Theta band (8)** (apparent =
  5000 x 0.6c). Hulls: **ATV Phoenix** (42.1.1), **ATV TokenMasterX** (42.1.2),
  **ATV PaperBoard** (42.1.3). Verified: a StarterKit plans + flies a full
  multi-mode route (n-space + Theta hyper + the Manticore Junction).

Counts after: systems 17, nations 11, ship classes 15, ships 39.

## 2026-06-18 — Living galaxy: Haven, Gregor, Erewhon + real nations (Sprint 030)

A demo-weighted expansion. Three systems added/resolved, five nations made real
(no longer compiler stubs), and the Havenite fleet grown.

**Systems** (13 → 16; built 6 → 11):
- **Haven** (new) — capital system of the Republic of Haven (capital world Haven,
  city Nouveau Paris); 667 ly from Earth, ~300 ly from Manticore (HH1/HH3).
- **Gregor** (resolved stub) — **binary**: Gregor-A (F9, uninhabitable) carries the
  Manticoran **Gregor Terminus** of the Manticore Junction; Gregor-B (Andermani)
  holds the system's one habitable world (former Gregor Republic). 180 ly from
  Manticore (HH6).
- **Erewhon** (resolved stub) — K5 system governed by the Republic of Erewhon,
  **host of the Erewhon Wormhole Junction** (the second junction now lands on a
  placed system). East of Manticore, south of Haven.
- **New Berlin** (new) — capital of the **Andermani Empire**, G4 star + capital
  world **Potsdam** + Alpha Station (Imperial Andermani Navy base); ~49 ly from
  Gregor (HH6).
- **Durandel** (new) — Andermani system holding the Durandel Terminus of the
  *Asgard* Junction (Asgard not yet built → lore only, no graph edge).

**Map balance (demo):** the Andermani trio (Gregor, New Berlin, Durandel) is placed
to the galactic **west / left of Manticore** to match a downloaded reference fan map
and fill the empty left of the galaxy view. Canon describes the Andermani as
*east* of Manticore; the westward bearing is deliberate artistic license
(`canon:false`), canon distances preserved (Gregor 180 ly, New Berlin↔Gregor 49 ly).
Several **non-canon planets** were added to Haven, Gregor, New Berlin, and Durandel
so no built system is "star + 1 planet" (all `canon:false`).

**Nations** (now real records): Republic of Haven, Protectorate of Grayson,
Republic of Beowulf, Solarian League, Republic of Erewhon (code 661), and the
**Andermani Empire** (code 734). Every built system's affiliation is authored.

**Ships** (33 → 36): +3 canon People's Navy **Sultan-class** battlecruisers (PNS
Barbarossa, Mehmed, Murad), growing the Havenite fleet on the board to 7.

**Placement model (Sprint 028 → refined):** the bearing-arc deflection is now
floored to **|θ| ∈ [3°, 22.5°]** (no system sits ~on a cardinal — fixes the old
near-axis cases like Basilisk/Trevor's) and a system may store an explicit
**`location.bearing_offset_deg`** (random-at-incorporation, frozen for stable
coords). **All coordinates were regenerated**; existing systems shifted within
their canon distances (canon:false bearings only). Trevor's Star converted to an
explicit +12° offset (was a +10° nudge) so its tuning is decoupled from the hash.

Counts after: systems 16 (11 built), stars 13, bodies 49, places 24, nations 10,
ships 36. Placed systems (Sol-galactic frame, ly): basilisk (−123.5, 700.4),
durandel (−358.7, 476.0), endicott (−122.0, 522.6), erewhon (+102.7, 448.9), gregor
(−321.0, 522.7), haven (+43.1, 726.2), manticore (−143.7, 491.4), new-berlin
(−353.1, 559.7), sigma-draconis (+6.0, 39.6), trevors-star (+61.7, 535.1),
yeltsins-star (−120.5, 512.0); Sol at the origin. The Andermani cluster (gregor,
new-berlin, durandel) anchors the galactic-west/left of the view.

_Deferred:_ Beowulf / Erewhon ship rosters (their System-Defense / shipyard navies
aren't well-specified in canon — left rather than fabricated). Andermani Empire not
authored as a nation (Gregor's system-level affiliation set to Manticore, the
terminus owner; Gregor-B's Andermani ownership is in lore).

## 2026-06-18 — Bearing-arc galactic spread (Sprint 028)

The frame tool (`tools/coordinate-frame`) now applies a deterministic **±22.5°
bearing-arc jitter** to each system's placement (a `canon:false` artistic-license
spread within the canon compass wedge), so systems sharing a coarse bearing no
longer stack on one axis. **All placed-system coordinates were regenerated**
(`just frame` → `just compile-data`); canon **distances are preserved** (the jitter
is a pure in-plane rotation), only the in-bearing direction shifted. The galaxy map
reads as a believable spread instead of a vertical X=0 column. The jitter is a
stable hash of the system id — re-running the tool reproduces identical coordinates.

A per-system hand-tune hook accompanies the auto spread: an optional
`location.bearing_nudge_deg` (canon:false, +CCW in the galactic plane, additive to
the jitter) rotates a system's placement about its reference for cases where the
seeded spread reads wrong. **Trevor's Star** carries a +10° nudge (rotated ~10°
counter-clockwise about Manticore, its placement reference; the 210 ly canon
terminus span is preserved) for a more natural layout.

Placed systems (Sol-galactic frame, ly): basilisk (+3.9, +703.1), endicott
(−53.8, +540.7), manticore (−71.3, +507.0), sigma-draconis (+15.2, +37.0),
trevors-star (+136.1, +540.0), yeltsins-star (−47.7, +527.1); Sol at the origin.
No systems/ships/classes added — placement only.

## 2026-06-16 — Wormhole transit queues (Sprint 019, Phase 2c)

The engine's **first stateful resolver**. A ship reaching a wormhole junction now
joins a **transit queue** instead of translating instantly: the nexus
destabilises for `interval = max(tau(M), buffer)` after each transit, so transits
serialise. A ship reports `queued` with a **position** (`#3 -> #2 -> #1 -> pops`)
and a transit ETA, counting down as sim time advances — all analytic on the
discrete-event core, no per-tick loop. Queue depth comes from two sources: a
fabricated per-junction **`traffic_intensity`** knob (Manticore Junction busy = 6,
Erewhon quiet = 1) drives a seeded **phantom-traffic** stream (Poisson-drawn, a
pure function of `(seed, junction, transponder)` — reproducible, never a
constant), and other filed ships **interleave deterministically** by arrival
(stable-key tiebreak). Try it: `just queue-demo` (two RMN cruisers into the
Manticore Junction). **Contract -> v0.4.0** (`wormhole_junctions.traffic_intensity`).
The deployed `/fleet` queue board is Sprint 020.

---

## 2026-06-16 — Transponder ship identity (Sprint 017)

A data/identity change (no new astrography). Every ship now has a canonical
**`nation.class.hull`** transponder built from stable integer codes in
`data/transponder-codes.json`, plus an engine-only `modified` bit (set when a hull
overrides its class). Nation codes are non-sequential for a lived-in feel: **0**
unaffiliated, **1** Sol (Solarian League), **2** Beowulf (reserved), others
random-ish in [42, 999]. All 33 ships got unique transponders (e.g. SLNS *Nevada*
= `1.2.3`, GNS *Honor Harrington* = `213.1.1`). Slug ids stay the primary keys
(transponder supplements). **Contract → v0.3.0.** Sets up the deployed galaxy
service (Sprint 018) and Phase-3 combat/narrative (where transponders + false-flag
matter). Realizes kwi #65.

---

## 2026-06-16 — Hyperspace band model + ship tech-data model (Sprint 015)

A modeling change rather than new astrography. Encoded **David Weber's own
"Effective Speed By Hyper Band" chart** into `data/hyperspace/hyperspace.json`:
per-band `velocity_multiplier` + `translation_bleed_off_pct` (canon), with
`apparent = multiplier × real_cruise_velocity` (warship 0.6c / merchant 0.5c).
See [data/README.md](../data/README.md) for the source + copyright note (the
chart is "All Rights Reserved"; authorization to be sought at v1.0.0+).

Ship tech-data model: each `ship_class` now carries a **`max_hyper_band`**
(inferred by hull type — warships Zeta/Eta, merchants Delta, canon:false) and a
real cruise velocity; an individual ship can **override** class stats
(`ovr_*` → effective = class ⊕ override). Every ship must resolve to a class
(classless → auto `singleton` class). **Contract → v0.2.0.**

Counts unchanged (13 systems / 14 classes / 33 ships); the artifact gains the
`hyperspace_model` globals row. Effect: interstellar trips now vary by ship —
e.g. a Nike-class BC (Eta) flies Sol→Grayson in ~11.1 d vs a Starhauler freighter
(Delta) in ~26.2 d (was a flat 130 d under the 014 single-band placeholder).

---

## 2026-06-15 — Expansion: Beowulf + Trevor's Star, Solarian Nevada class

First Phase 2a.1 expansion — proves the data→artifact→engine pipeline handles
real dataset growth end-to-end (scribe → orbit-derive → frame → compile →
engine verify). Two stubbed wormhole termini become real systems.

**Added**

- **Sigma Draconis (Beowulf)** — Solarian K0 system 40 ly from Sol on the
  Sol-Manticore line. Worlds: Beowulf (humanity's first extrasolar colony,
  biosciences capital) and Cassandra; gas giant Enlil; the Diomedes Belt. Hosts
  the Beowulf Terminus of the Manticore Junction — the principal Manticore↔Solarian
  gateway.
- **Trevor's Star** — G2 system 210 ly galactic-east of Manticore (former Havenite
  space). Sole world: the high-gravity San Martin. Holds the Trevor's Star Terminus
  of the Manticore Junction.
- **Nevada class** (Solarian League Navy battlecruiser, intro 1920 PD) — first SLN
  hull in the dataset; 911,250 t, 487.7 G max, crew ~3,000. Ships: SLNS *Nevada*,
  *Camperdown*, *Jean Bart*.

**Resolved stubs → built:** `sigma-draconis`, `trevors-star` (were bare wormhole
termini; now carry stars, bodies, frame coordinates).

**Verified in the engine:** both systems place in the frame (Sigma Draconis at
(0,0,40) ly, Trevor's Star at (210,0,512) ly); bodies are placeable; the Manticore
wormhole links resolve (475 ly to Sigma Draconis, 210 ly to Trevor's Star);
`inter_system_distance` returns Sol↔Sigma-Draconis = 40 ly (frame) and the
Manticore links via canon wormhole spans. Nevada class + 3 ships compile.

**Count deltas (vs. baseline):** systems built 4 → 6 (stubbed 9 → 7) · stars
5 → 7 · bodies 31 → 35 · belts 5 → 6 · places 17 → 20 · ship classes 13 → 14 ·
ships 30 → 33. Contract unchanged (v0.1.1); nations unchanged (7 — `solarian-league`
was already referenced).

```
- **Contract** v0.1.1
- **Systems** 13 — built (6): basilisk, endicott, manticore, sigma-draconis, trevors-star, yeltsins-star
  - stubbed (7): erewhon, gregor, hennesy, matapan, mq-l-1792-46a, phoenix, sol
- **Stars** 7 · **Bodies** 35 · **Belts** 6 · **Places** 20
- **Nations** 7
- **Ship classes** 14: atlas-manticore, courageous, dromedary, edward-saganami, honor-harrington, invictus, nevada, nike, raoul-courvosier-ii, reliant, star-knight, starhauler, sultan, warlord
- **Ships** 33
- **Wormhole** junctions 2, links 12
- **Hyperspace** bands 10, hyper-limits 44
```

---

## 2026-06-15 — Baseline (pre-expansion)

State after Phase 2a (Sprints 010–011): the four scribed systems placed in the
galactic frame, the wormhole network + hyperspace model compiled in. Captured
before the first Phase 2a.1 expansion.

- **Contract** v0.1.1
- **Systems** 13 — built (4): basilisk, endicott, manticore, yeltsins-star
  - stubbed (9): erewhon, gregor, hennesy, matapan, mq-l-1792-46a, phoenix, sigma-draconis, sol, trevors-star
- **Stars** 5 · **Bodies** 31 · **Belts** 5 · **Places** 17
- **Nations** 7
- **Ship classes** 13: atlas-manticore, courageous, dromedary, edward-saganami, honor-harrington, invictus, nike, raoul-courvosier-ii, reliant, star-knight, starhauler, sultan, warlord
- **Ships** 30
- **Wormhole** junctions 2, links 12
- **Hyperspace** bands 10, hyper-limits 44

(Stubbed systems are referenced by wormhole termini / nation capitals but not yet
built; building them resolves the stubs. Sol is a stub here only as a wormhole
endpoint — the engine places Sol via its real JPL ephemeris, not the artifact.)
