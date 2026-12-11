# Sprint 049 — Canon systems, batch 3: the map-only systems and Silesia

Slice 6.6 of program **korg:5320** (the hv-simulator re-founding), from proposal
**korg:5335**, covering work item **#5332**. It ran on kai as karc leg
`hv-simulator-dcfd9b`, under oversight. The binding inputs were:

- #5332's body;
- the overseer's carry-forward (comment 5519 on korg:5335, which reads with
  comment 5512 on korg:5314);
- batch 2's handoffs, korg:5338 and korg:5339.

## Goal

Items 4 and 5 of batch 1's remaining list:

- author every fan-map row that has no canon location;
- replace the `silesia` stub with the Silesian systems;
- build the Congo and Roulette–Limbo bridges once their ends exist.

Data and Python tools only. The bulk authoring goes through a tested generator.
This is also the first real test of the UI map at full system count.

## What shipped

**100 systems, 6 nations and two hyper bridges.** Built systems went from 71 to
171, and the `silesia` stub is now built. The per-region list, the misspelling
table and the `galaxy-summary` block are in `docs/galaxy-changelog.md`.

- **`hvsim-data author SPEC`** (new, `tools/hvsim-data/hvsim_data/author.py`,
  with 16 tests in `tests/test_author.py`). It turns an authoring spec into
  ordinary data files:
  - it writes the system files;
  - it tags each fan-map row's `system_id`, and appends the reason to the notes of
    each unmatched row;
  - it creates the single-system nations the spec declares, and appends members to
    existing nations **in the file's own layout**, so hand-formatted files get
    additions only;
  - it adds the wiki pages to `ATTRIBUTION.md`'s source table.

  Re-running it is idempotent and keeps what `place`/`frame` filled. A bearing
  offset is dropped when the system's reference moves, because an offset only
  means something against its own reference. The spec is committed at
  `data/authoring/049-map-only-and-silesia.json`. It is the record of how the files
  were made; the system files remain the source of truth.
- **Bridges** (`class: "bridge"`, the built end as nexus):
  - the Congo Wormhole Bridge, Congo → `sgc-902-36-g`, which stays a stub;
  - the Roulette–Limbo Hyper Bridge, with Roulette as nexus.
- **Nations:** Princedom of Alizon, Yalta, Kingdom of Torch, Limbo, Republic of
  Sidemore and Roulette. Haven gains 31 member systems, Silesia 27 and the League 2.
- **Bodies:** canon-named only, 18 of them. Torch carries a canon orbit anchor:
  ~300 million km, 16.7 light-minutes.

## Decisions

- **Matching.** Every untagged fan-map row was checked against the wiki: the page
  itself, a search, and a fuzzy match against `Category:Systems`.
  - Eleven map labels are misspellings of canon systems. Each keeps the map
    spelling as an alias, the same way batch 2 handled Nunico.
  - 12 rows stay unbuilt. The reason is on each row's `notes`:
    - nine have no canon system: Tamiu, Portillo, Rasmussen, Corovic, Chommand,
      Osmani, Babiiha, Tyrel (an admiral) and Foshee;
    - Elf is a ship;
    - Casca (Alliance #28) is a second dot for the Casca already built;
    - Hera is canon Havenite and cannot be the Silesian dot #24.
  - "Creswell" (Silesia #23) is matched to the Cresswell System. The wiki's
    "Creswell" page is a different thing, a Silesian planet, and is not modelled.
- **Placement: the nearest built system** (batch 2's rule), measured only off
  systems built *before* this batch. Every cluster member then shares one
  reference error, and the out-of-plane draws cannot chain into a random walk.
  There are three departures, each with its reason in the location notes:
  1. **The southern belt is measured off `maya`.** This covers Sherkhan, Limbo,
     Johanson, Meroa, Ajax, Aral, Dockhorn, Sankar and Lima.
     - Batch 1 framed Maya, Erewhon, Poul and Robert ~135 ly west of their map
       dots, while Tiberian and Beowulf sit on theirs.
     - Off the nearest reference, the belt split across both groups. That broke
       canon's neighbour relations: Sherkhan has Limbo to its south, and Limbo
       has Johanson to its east.
     - Canon describes the whole belt relative to the Maya Sector, so `maya` is
       the reference canon itself uses. `location.map_from` in the spec does
       this.
  2. **Kay and Degenhart are hand-placed.**
     - Kay goes halfway from Tiberian to Congo. That is north-west of Maya and
       between Tiberian and Torch, as canon says.
     - Degenhart goes south-west of Tiberian, west-south-west of Maya.
     - Both map dots, measured off Tiberian, landed on the wrong side of the
       framed Maya.
  3. **Zoraster is 24 ly from Marsh (canon)**, with its direction from the map.
     **Roulette is 63 ly from Beowulf (canon)**, on Beowulf's own bearing from
     Sol, which puts it 103 ly from Sol. That matches canon's "little more than a
     hundred", the one bearing that can. Roulette is not on the fan map; it was
     added because the Roulette–Limbo bridge needs it.
- **Polity.**
  - Havenite systems go to Haven, including those the Alliance captured, with a
    note.
  - The Silesian systems go to the Confederacy. Each carries a note that canon
    does not say which half of the 1921 PD partition took it.
  - Alliance-held, RMN-station and neutral Haven Sector systems whose canon names
    no star nation are `null`, with a note. Yorik is described as a member nation
    but has no nation page.
  - Samson's nominally independent republic is recorded under Haven, with a note.
  - New nation records were written only where the wiki files the system as a
    star nation: Alizon, Yalta, Torch, Limbo, Sidemore and Roulette.
- **Stars.** Canon spectral types are used where given: Marsh G6, Seaford Nine K2,
  Hancock M5, Slocum F8, Corrigan G6, Mathias G4, Adler G0, Congo F6, Walther G2,
  Zoraster G4 and Arendscheldt G3. Every other type is a stable sha256 draw from
  F8–K4, marked `canon:false`. Grendelsbane is set to M4 on the wiki's reading
  that it is a red dwarf, marked as an inference.
  - Hancock's canon 11-light-minute hyper limit is exactly the dataset's M5 entry.
- **Bridge controllers.** The Congo bridge is the Kingdom of Torch's, and its far
  terminus Mannerheim's (CS2). Roulette–Limbo is recorded as Manticore's after the
  RMN seized it in 1922 PD, a reading of the latest state marked `canon:false`.

**Overseer rulings (comment 5523 on korg:5335):** all accepted. These are: the
Maya-referenced southern belt and the hand-placed Kay and Degenhart (canon
neighbour relations outrank the nearest-built rule); Roulette off-map; and the
Haven/Alliance distortion left as is. The root cause, batch 1's Maya cluster
sitting ~135 ly off its map dots, joins #5340.

## Canon checks after framing

`.scratch/gen049/check.py`, all passing:

- **Batch 1 and 2 relations still hold.**
  - Every bound: Tequila, Cerberus, Secour/Zanzibar and San Miguel.
  - Celebrant–Tillerman 400.0 and Celebrant–Nuncio 75.0.
  - Templar 69.5/135, Yildun 183, Visigoth 60, McIntosh 50, Kumang 64, Mobius 190,
    Felix 10, Darius 130, Lytton 4 and Mannerheim 500.
  - Montana is still Kumang's closest Quadrant system (64.0, then Spindle 72.6).
  - Tillerman is still 43.7 ly from Monica.
- **New canon values:** Zoraster–Marsh 24.0, Roulette–Beowulf 63.0, Roulette–Sol
  103.0.
- **Canon directions hold within a compass arc** (36 relations), among them:
  - Hancock north-east of Manticore and south-west of Seaford Nine;
  - Alizon's three borders;
  - Minette east of Manticore, and Elric and Zuckerman south-east of it;
  - Aphid and Hannah's Star north of Manticore;
  - Seabring and Tahlman north-east of Trevor's Star;
  - every southern-belt relation, Kay, Degenhart, and Marsh north of New Berlin.
- **Canon neighbours:** Seabring and Tahlman are each other's nearest system
  (12.0 ly). Ajax's nearest is Lima. Okada's nearest are Johanson and Limbo.
- **Collisions:** none. The closest new pair is Willis–Jarmon at 5.9 ly, inside
  Silesia.
- **Cluster distortion.** In the Haven/Alliance region, map-placed pairs sit up to
  ±37 ly off their map separation. The cause is the same reference-error spread
  batch 2 saw: Barnett is framed ~25 ly from where Trevor's Star and Haven put the
  map. No canon relation breaks.

## Golden parity dump

I regenerated it, and **no case changed**.

## Engine check

Routes plan and compile into the new content (Nike, `plan_route` +
`compile_route`):

| Route | Time | Path |
|---|---|---|
| Sol → Silesia | 24.9 d | Beowulf, Manticore and Gregor, then hyper |
| Manticore → Marsh | 13.8 d | via Gregor |
| Erewhon → Congo | 5.5 d | one hyper leg |
| Sol → Limbo | 15.9 d | hyper to Roulette, then **the Roulette–Limbo bridge** |
| Trevor's Star → Seabring | 3.0 d | |
| Maya → Dockhorn | 29.0 d | |
| Congo → Maya | 11.7 d | |

Manticore → Hancock, Zoraster and Walther also route.

## UI at full system count

I served the built UI from two local engines, main's 71-system artifact against
this one, and drove headless Chromium at 1600×1000 on the galaxy view. There was
no fleet on either; ships are a separate cost. Three runs each:

| Measure | 71 systems | 171 systems |
|---|---|---|
| Frame rate | 60 fps, p95 16.7 ms | 60 fps, p95 16.7 ms |
| Main thread busy | ~7.5% | ~9.7% (about ×1.3) |
| Script time | ~2.7% | ~4.2% (about ×1.55) |
| JS heap | ~3.3 MB | ~3.8 MB |
| `/systems` payload | 13 KB | 30 KB |

**No rendering strain yet.** The visible cost is **label clutter**: at galaxy
zoom the Silesian cluster and the Haven/Alliance front are dense, overlapping
text. That is a legibility finding, not a performance one. Following the brief, I
report it and leave it unfixed.

## Repaired in passing

- `data/nations/silesia.json`'s territory note said "No Silesian system is built
  yet". It now describes what is built. The gate passes.
- The wormhole network's `_notes` said Congo and Limbo were "a later batch". I
  updated it to what is captured. The gate passes.
- `ATTRIBUTION.md`'s tag legend gained `Jayne's Intelligence Review v2` and `EH1`,
  both of which this batch cites. The gate passes.

## Docs

- `docs/galaxy-changelog.md` (new entry)
- `data/ATTRIBUTION.md` (106 pages)
- `tools/README.md` and the `expand-galaxy` skill (`author` for bulk loads)
- `CLAUDE.md` status

## Remaining for the canon load

1. **Stub termini with no canon span:** `epsilon-virgo`, `dickerson`, `mascot`,
   `sgc-902-36-g` (now the far end of two connections), `zunker` and `warner`.
2. **The ten bridges with neither end anchored.**
3. **Silesia beyond the map legend.** Canon has around sixty inhabited systems;
   about 28 are built.
4. **The ship registry**, including the treecat ships.

## Deployed

On 2026-12-11 at about 14:44 PST (22:44 UTC), `just deploy` ran from merged `main` (8fff517, PR #56) to kubsdb:4667.

- **Image:** `kubsdb.encke-wahoo.ts.net:5000/hvsim:8fff517fe370`. The remote check confirmed that the running container's revision label is 8fff517fe370….
- **Service:** health is ok, the clock runs at rate 1.0, and dev controls are off.
- **CI:** passed on the PR and on the merge commit (run 48891502884).
- **Host:** the deploy and the live checks ran from kai.

Live checks:

- **Route-check:** `active routes OK`. Every live route compiled against the 171-system artifact.
- **Fleet:** 18 ships before and after.
- **`/systems`:** 177 listed, 171 placed. The six stubs are `dickerson`, `epsilon-virgo`, `mascot`, `sgc-902-36-g`, `warner` and `zunker`. `silesia` is no longer a stub.
- **`/junctions`:** 10, including `congo-bridge` and `roulette-limbo-bridge`.
- **`/wormholes`:** 25.
- **Distances:**
  - `/systems/zoraster/distance/marsh` returns 24.0 ly.
  - `/systems/roulette/distance/sigma-draconis` returns 63.0 ly.
- **UI:** `/ui/` serves 200.
