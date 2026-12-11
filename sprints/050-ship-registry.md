# Sprint 050 — The ship registry: canon ships, merchant traffic, the Treecat class

Slice 6.8 of program **korg:5320** (the hv-simulator re-founding), from proposal
**korg:5336**, covering work item **#5333**. It ran on kai as karc leg
`hv-simulator-10f7f2`, under oversight. The binding inputs were:

- #5333's body;
- the overseer's carry-forward (comment 5525 on korg:5336, read with comment
  5512 on korg:5314);
- batch 1's handoff, korg:5330 (its remaining-list item 7).

## Goal

Grow the ship registry to about 300 ships, so that automation (korg:5319) has
enough to make traffic:

- named canon ships per nation, with classes added where canon has them;
- a seeded, clearly non-canon merchant block per major trading nation;
- a selection of the treecat project's ships as ordinary non-canon ships.

Every ship carries its nation, class, transponder and home system, and warships
carry their navy. Data and Python tools only.

## What shipped

**302 ships (202 canon, 100 non-canon) in 64 classes, up from 40 ships in 15.**
The per-nation table is in `docs/galaxy-changelog.md`.

- **Home ports — contract v0.9.0.** Ships had no home system field, so the brief's
  "home system" and the overseer's "no ship may be homed in a stub" needed one:
  - `home_system_id` is now **required** on every ship in the strict schema;
  - the validator refuses a home that is not a built system;
  - the artifact's `ships` table gains a `home_system_id` column. This is an
    additive column, so the contract goes 0.8.0 → 0.9.0.
  - The engine change is the version string only. Nothing reads the column yet;
    automation will. The golden dump changed only in `contract`.
  - The 40 existing ships took their nation's capital (`home_defaults` in the
    spec). Their records are otherwise byte-for-byte unchanged, which was checked
    record by record.
- **`hvsim-data author` writes ships** (new `hvsim_data/author_ships.py`, with 6
  new tests). The spec gained three sections, plus `home_defaults`:
  - `ship_classes`: compact class entries. Each becomes a scribe-shaped class with
    `canon` and `derived` on every block, and takes the next free class `code`.
  - `ships`: named ships, each given the next free `hull_code` in its class.
  - `generated`: seeded non-canon blocks. Ship *i* depends only on the seed, the
    name pools and the reserved canon names, so raising `count` appends ships and
    never reshuffles the existing ones (tested).
  - Everything is append-only and keyed by id. A re-run changes nothing (tested),
    and existing transponders are never renumbered.
- **The spec** is `data/authoring/050-ship-registry.json`. It holds the curation:
  - **Classes.** 42 canon classes come from wiki infoboxes, with acceleration read
    by the scribe's label rules. Six of them have no canon acceleration and carry
    same-type estimates marked `canon: false`: Joseph, Nachtschatten, the Silesia
    and Telmach classes, and the Spica and Trumbull freighters.
  - **Generic classes.** Six non-canon merchant and courier classes, for nations
    whose canon merchant fleet has no class.
  - **Treecat.** The Treecat class (non-canon).
- **Canon ships.** The wiki's `Naval Ships of …` categories were the index, with a
  page's class read from its infobox or lead sentence:
  - **Selection:** for each chosen class, up to a per-nation cap, ships with a hull
    number first, then the longest pages.
  - **Citation:** `source` is the page's first book citation, or `Honorverse Wiki`
    when the page has none. That tag was added to the `ATTRIBUTION.md` legend.
  - **Status:** fifteen pages say the ship was destroyed, and those ships carry
    `status: "destroyed"`. This is a text heuristic.
- **Merchant traffic: ten seeded blocks, 90 ships.** They are homed over each
  nation's built member systems, and the Manticore, Sol and Haven blocks are
  weighted toward the capital.
- **Treecat ships.** HMS *Sorrow Singer*, *Leaps From Shadow*, *Stands Between*,
  *Patient Claw*, *Laughs at Storms* and *Many Voices*:
  - RMN, Treecat class, 125,000 t, 850 G maximum, a crew of 20, homed at Manticore;
  - read from **kenhia/treecat at `72baad1`** (`docs/bible/treecat-class.md` for
    the ships and their names, `docs/bible/tech.md` for the figures).

## Decisions

- **Treecat was read from GitHub, not from kai.** The brief said to locate the repo
  on kai under `~/src`, but it is not there. klams records it as living on cleo
  (`D:\ClaudeWorks\treecat`). The same repo is on GitHub (private, last pushed
  2026-12-10), and I read it there through `gh api`. That read was read-only, and
  nothing was cloned or changed.
- **Treecat hull classification `DD` is ours.** The bible calls the class
  destroyer-sized and names no designator. A class is a warship only if it has a
  navy and a hull classification, and the queue's military rule reads that.
- **A ship lives in its class's nation file** (the validator's rule), so ships of
  another nation's class were left out. These are the Grayson and Torch *Mars*
  cruisers, Monica's *Indefatigable*s, and the People's Navy in Exile *Warlord*s.
  Recording them would need per-nation class ids, which is a later choice.
- **The canon registry spans eras** (1786–1922 PD designs). Anachronism
  enforcement is still deferred (`ALLOW_ANACHRONISMS`), so nothing is filtered by
  date.
- **No classless (singleton) canon freighters.** The compiler numbers singleton
  class codes from 900 in file order, so adding one could renumber another's
  transponder. Freighter pages with no class were skipped.

## Verification

- `just check` green: the artifact, 196 engine tests, 76 tool tests, ty, ruff, the
  data checks, contracts and the UI. `just golden` was regenerated, and only the
  contract string changed.
- **Live routes.** I copied the live database read-only from kubsdb, probing from
  kai, the host that deploys. `hvsim-route-check` against the new artifact
  returned `active routes OK`. All **18** active routes compile, and their 18
  transponders resolve to the same ship and class in both artifacts.
- **No ship references an unbuilt system.** The validator enforces it, and the
  compile test asserts every ship's home has stars.

## UI with the full registry, no routes filed

Two local engines served the built UI: main's 40-ship artifact and this 302-ship
one. Each had an empty database. Headless Chromium ran at 1600×1000, three runs
each:

| Measure | 40 ships | 302 ships |
|---|---|---|
| `GET /fleet/ships` (median) | 1.0 ms, 7 KB | 3.6 ms, 55 KB |
| Planner open (`m`) until the ship picker is filled | 27–31 ms | 33–35 ms |
| Ship picker entries | 40 | 302 |
| Galaxy view idle | 60 fps, p95 16.7 ms | 60 fps, p95 16.7 ms |
| Main thread busy / script time | ~10% / ~4.7% | ~9.6% / ~4.3% |
| JS heap | 3.5 MB | 3.6–3.8 MB |

**There is no slowdown worth reporting to #5294.** The visible cost is usability:
the planner's ship picker is a plain `<select>` with 302 entries.

## Repaired in passing

- **The ship skills** (`atv-add-ship`, `honorverse-ship-scribe`, `expand-galaxy`)
  now write `home_system_id`. Without it, the next ATV intake would fail the gate.
- **The `ATTRIBUTION.md` legend** gained `Honorverse Wiki`, `ours`, the treecat
  bible and the generated-block source, all of which the data now uses.

## Follow-ups

- Nothing reads `home_system_id` yet. An idle ship with no route still reports
  `location_system: null` in `/fleet/ships`. Whether a home port becomes an idle
  ship's location is automation's call (korg:5319).

## Deployed

- **When and how:** 2026-12-11 at 15:04 PST (23:04 UTC), by `just deploy` from merged `main` (`79aca12`, PR #57), after the overseer's clearance (comment 5528 on korg:5336).
- **Where:** `kubsdb`, running image `kubsdb.encke-wahoo.ts.net:5000/hvsim:79aca124f11c`. `remote-up.sh` confirmed the revision label.
- **Gates:** the route-check gate inside the new image printed `active routes OK` against the live volume. The container came up `Healthy`. The clock runs at rate 1.0 and dev controls are off.
- **Verified live:**
  - `/fleet` still lists the same 18 routed ships, with identical transponders and names. I diffed the list from before the deploy against the list after it.
  - `/fleet/ships` lists 302 ships. The Treecat ships are there (for example `347.24.1` HMS Sorrow Singer, military).
  - `/systems` lists 177 systems.
  - `/ui/` returns 200.
  - In headless Chromium, the planner (`m`) opens with 302 ships in its picker.
  - CI on the merge commit passed.
