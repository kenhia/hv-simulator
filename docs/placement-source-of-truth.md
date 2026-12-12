# Galaxy placement: the hv-simulator source of truth

**Read this before placing, moving or re-referencing any system.**

Canon gives the Honorverse a handful of distances and compass words, never
coordinates. To fly ships we need every system somewhere, so the dataset makes
non-canon choices: a bearing inside a compass arc, a distance read off a fan map,
a height off the galactic plane, which of two contradicting facts wins. Ken's
ruling on the Sprint 053 re-fit (korg #5340, 2026-12-11):

> we do a one time refit, try to match canon but any non-canon decisions we make
> to get things to 'fit hv-sim' while we do so become the 'hv source of truth'.

So the choices below are **decided**. A later session does not re-derive or
re-litigate them; it changes one only with a new ruling, and records that here.
Each system file carries its own reasoning in `location.notes`; this page is the
index and the rules.

## The rules, in priority order

1. **Canon numbers and canon directions win.** A canon distance is exact in the
   frame (`hvsim-data frame` keeps it to the reference in 3-D). A canon compass
   word bounds the bearing to its arc (±22.5°). Where two canon facts cannot both
   hold in the frame, the system is placed by one and the *link* carries the other
   (a wormhole link reports its canon span; see "Canon held by the link").
2. **The scaled fan map is the target for everything canon leaves free.**
   `data/placement/fan-map.json` is the fan map "Honorverse map recreation" by
   starfleet, digitised (Sprint 046). Its own scale is about 6% long: it draws
   Manticore 546 ly from Sol where canon says 512. **Scaled by 512/546
   (0.9375)** the canon anchors land on their dots — Manticore 0 ly off, Basilisk
   1, Matapan 3, Lynx 7, Trevor's Star 7 — so the scaled map is the target, not
   the raw one (`place.map_scale`, `place.map_target`).
3. **Measure from where the reference is, not from its map dot.** A free bearing
   or a map-derived distance is taken from the reference's *framed* position to
   the system's *scaled* map position. Measuring dot to dot is what made whole
   groups drift before Sprint 053: a reference that sits off its own dot (because
   canon forced it there) carried every system measured from it off as well.
   `hvsim-data place` and `hvsim-data author` both work this way since Sprint 053;
   `just place --suggest <Name> --reference <ref>` prints the measurement.
4. **Anti-clunk rules beat the map**: no bearing within 3° of a compass point, no
   repeated constant offset, no collinear stacks (Sprint 028/030, #79).
5. **Out of plane (Y).** The twelve pre-046 systems and Barnett draw uniform
   ±10 ly; every other system draws normal, sd 35 ly, truncated at ±100 (Ken,
   2026-12-11, #5288). The draw is frozen in `location.y_offset_ly`. The frame
   caps the Y gap to the reference at half the distance, so a large draw shortens
   the in-plane leg (see Barnett below).
6. **Record the choice where it lives.** A non-canon location is
   `location.canon: false` with a note saying what was chosen and why. A bearing
   an author or a re-fit chose carries `bearing_source: "hand"` or `"refit"`;
   `place --refresh` re-derives only `fan-map` ones, and `hvsim-data author` keeps
   a `refit` location whole if an older spec is re-run.

## The Sprint 053 re-fit

A one-time pass over the groups whose drift from the map was **our** choice, not
canon's. Every canon distance and direction recorded in Sprints 046–049 still
holds (116 checks). Mean distance of the 156 mapped systems from their scaled
dots: 39.6 ly → 21.2 ly (median 24.4 → 14.8). Every system below carries
`bearing_source: "refit"` and a `Re-fit (Sprint 053 …)` note.

| System | What was chosen | Why | Off its scaled dot (before → after, ly) |
|---|---|---|---|
| erewhon | 365.3 ly east of Manticore (was 250), offset −17.9° | The 250 ly was ours, wrongly flagged canon; canon says only "east of Manticore, south of Haven" (both still hold). Location now `canon: false`. | 115.3 → 0.1 |
| maya | 68.2 ly south of Erewhon, +3° | Map-derived; re-measured from the re-fitted Erewhon. The Maya Sector (Poul, Sprague, Robert, Isaac, Murray at canon distances) and the southern belt follow it. | 115.8 → 1.3 |
| congo | 38.2 ly north-west of Erewhon, +15.2° | Map-derived; re-measured. | 112.8 → 0.0 |
| joshua | offset +16.3° (unchanged) | Canon 359 ly from Erewhon; moves with Erewhon. The map's ~450 ly cannot hold. | 213.5 → 202.8 |
| kay | 46.9 ly north of Tiberian, −14.1° (was hand) | Its hand placement existed only because Maya sat 135 ly west; on the map it is north-west of Maya and between Tiberian and Torch, as canon says. | 30.0 → 0.0 |
| degenhart | 50.4 ly south-west of Tiberian, −15.0° | Canon: west of the Maya Sector with Tiberian its northern neighbour. The map's dot puts Tiberian *east* of it, so it keeps the map distance and takes the bearing nearest the map's that keeps both relations. | 15.9 → 9.3 |
| durandel | 106.2 ly east of Gregor, +17.8° (was 60 ly west) | Durandel's position is ours; Asgard's distance from it (332 ly) is canon. Placed 332 ly north-east of Asgard's dot (canon: the Andermani are north-east of Asgard), 3° off the compass point, which keeps it next to Reevesport rather than inside the Silesian legend worlds. Rejected: the map's own bearing from Asgard (54°), which would have put Durandel 12 ly from Saginaw. | 34.4 → 134.7 |
| asgard | 332 ly south-west of Durandel, −3° | On its scaled dot. Canon borders all hold: Manticore east, the Andermani north-east, Midgard north, Matapan north-west. | 142.1 → 0.1 |
| midgard | 282.4 ly north of Asgard, +22.5° | Map-derived distance re-measured; canon "north of Asgard" clamps the bearing. | 95.6 → 42.1 |
| barnett | `y_offset_ly` 9.95 (was 91.6), bearing unchanged | The sd-35 draw hit the half-distance cap and shrank the canon 127 ly from Haven to 110 in the plane, dragging its 15 satellites. Re-drawn on the ±10 spread. Haven/Alliance front pairs: worst error against map separation 40.5 → 23.7 ly, mean 10.2 → 6.7. | 36.3 → 19.3 |
| monica | west +8.9° of Lynx | Canon 270 ly from Lynx; bearing aimed at the scaled dot. The map's 219 ly cannot hold. | 51.3 → 50.7 |
| meyers | south +12.9° of Monica (was south-west) | Canon 60 ly; compass word was map-derived. | 40.1 → 2.0 |
| new-tuscany | north −16.7° of Meyers | Canon 360 ly from Meyers (map 279) pushes it north; bearing only. | 68.2 → 70.1 |
| mesa | east −16.6° of Monica | Canon 221 ly from Monica (map 334) holds it far from its dot. | 156.6 → 158.3 |
| montana | north-west −21.9° of Mesa | Canon 210 ly from Mesa; bearing aimed at the dot. Spindle, Talbott, Split, Rembrandt, Prairie, Dresden and Mainwaring follow. | 102.4 → 56.2 |
| spindle | north-east −18.9° of Montana (was north) | Canon 82.5 ly; compass word was map-derived. | 107.6 → 15.9 |
| celebrant | 103.0 ly east +3° of New Tuscany | The 048 ruling keeps Celebrant on its map position, but measured off the canon-stretched New Tuscany it sat 67 ly off. Now on its dot, held ≥345 ly from Monica so Tillerman (canon 400 ly from Celebrant) stays the Cluster system nearest Monica. | 67.3 → 28.0 |
| nuncio | south-east −6.7° of Celebrant | Canon 75 ly from Celebrant; bearing aimed at the dot. | 58.9 → 8.6 |
| tillerman | south-west +5.0° of Celebrant | Canon 400 ly, along Celebrant → its map spot off Monica (the 048 method), re-aimed. Still the Cluster system nearest Monica. | 162.4 → 177.3 |
| kumang | south-east +11.6° of Montana | Canon 64 ly from Montana, its closest Quadrant member: the bearing nearest the old one that keeps every other Quadrant system over 72 ly away. | off the map |

**Routes this changed** (HMS Nike, planner): Manticore → Nuncio now goes through
the **Lynx Terminus** (28.0 d; was Gregor → Durandel → Asgard, 19.7 d).
Manticore → Celebrant goes through **Matapan** (27.6 d), a canon Manticore
Junction terminus sitting on its own map dot: even on the scaled map Celebrant
is 204 ly from Matapan and 224 from Lynx, so Matapan is the map's answer, not an
artefact. The Asgard junction is no longer a short cut into the Talbott Cluster.
Manticore → Spindle 29.2 → 20.4 d; → Kumang 23.5 → 16.5 d; → Tillerman now via
Lynx (47.8 d; was Visigoth and Mesa, 44.5 d).

**The southern belt** (Sherkhan, Limbo, Johanson, Meroa, Ajax, Aral, Dockhorn,
Sankar, Lima) stays referenced to Maya. It no longer *needs* that — with Maya on
its dot, measuring off the nearest built system lands it in the same place — but
canon describes the belt relative to the Maya Sector, so Maya remains the
reference.

## Residual drift that canon forces (leave it)

These sit far from their dots because canon distances will not let them closer.
Do not "fix" them without a ruling:

- **Talbott/Quadrant south:** Mesa (158 ly off; canon 221 from Monica vs the
  map's 334), Monica (51; canon 270 from Lynx vs 219), New Tuscany and its
  satellites (~70; canon 360 from Meyers vs 279), Tillerman (177; the 048 ruling).
- **Joshua** (203; canon 359 from Erewhon vs ~450).
- **Durandel** (135): the cost of putting Asgard on its dot at canon 332 ly
  (Ken's choice on #5340: move Durandel, whose position is ours).
- **The Andermani and Silesia** (~25 ly, uniform): Gregor is canon 180 ly from
  Manticore where the scaled map has 154.

## Canon held by the link, not the frame

Where a junction span cannot hold in the frame, the wormhole link carries the
canon number and `inter_system_distance` reports it (`wormhole-canon`):
Visigoth–Mesa 568 ly (frame 434; 446 before the re-fit), Terra Haute–Erewhon 390 ly (frame now 393,
was 497 before the re-fit).

## Standing choices from Sprints 046–049

Decided before the re-fit and still in force; each system's notes say more.

- **The Andermani are west of Manticore** (fan map; canon says east). Gregor's
  bearing is ours (046).
- **Canon directions clamped against the map:** Yeltsin's Star north-east,
  Trevor's Star east (046); Poul north-west of Maya, Midgard north of Asgard
  (047).
- **Celebrant/Tillerman:** canon 400 ly beats the map's ~213; Tillerman moves
  alone (overseer ruling on handoff korg:5338). "Nunico" on the map is Nuncio.
- **Bounds are checked, never stored:** Tequila 54 ly from Haven (canon < 55),
  Lytton 4 ly from Sasebo, Cerberus, Secour/Zanzibar, San Miguel (048).
- **Hand-solved bearings:** Split +12° (canon > 120 ly from Montana); Templar's
  bearing from Sol so 69.5 (Sol) and 135 (Yildun) both hold; Idaho, the best fit
  to ~190 (Sol) and ~150 (Beowulf); Visigoth pointed away from Mesa (048).
  Roulette on Beowulf's bearing from Sol, 63 ly out (049). Sasebo south, low
  confidence (047). MQ-L-1792-46A and its satellites Lynx and Scarlet hand-set
  (047).
- **Off-map systems** with only a canon distance take a seeded bearing (Yildun,
  Mobius, Felix, Darius, McIntosh, Mannerheim) (048).
- **Unmatched map rows** carry their reason on the fan-map row (049).
