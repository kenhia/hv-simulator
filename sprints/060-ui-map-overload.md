# Sprint 060 — Map overload: zones, pinned systems, ships off the galaxy map

This is a slice of program **korg:5320**, run from proposal **korg:5359**. It
covers **#5362** (manage map overload — Ken's ask after looking at the shadow UI)
and **#5357** (the structural half of #5294). The overseer's order was #5362
first, and #5357 only as far as it serves #5362 or fits. The sprint ran on kai as
karc leg `hv-simulator-33de6f`, under oversight. Branch `060-ui-map-overload`.

**This slice does not ship on a description.** Layout is taste; Ken looks at the
preview instance and the screenshots, and at least one round of his feedback is
expected before the ship.

## Goal

At "fit" and at every zoom step down to one region, no two labels on the galaxy
map overlap, with the live fleet and with a few hundred ships. Crowded regions
read as zones with a few named systems, the user can pin more, and ships are not
drawn on the galaxy map by default.

Presentation only: no engine, contract, feed or artifact change.

## The diagnosis #5362 asked for first

Ken's captures showed system names piled on each other at fit and ship labels
stacked at Manticore, while sprint 056 reported that the declutter drops labels
in dense clusters. Both were looked at in the code and in 056's own shadow
screenshot (`.scratch/s056/shadow-galaxy.png`).

**The 056 declutter was applied in that state, and it was too weak to give a
readable map. It was also only partly a declutter.** Specifically:

- It checked **names against names only**. Dots were not obstacles, so a name
  printed across its neighbours' dots and their names started under them. In
  056's screenshot "Carlton", "Arendscheldt", "Manticore" and "Corrigan" are all
  struck through by other systems' dots. In a cluster of 60 systems that reads
  as overlap even though no two strings share a pixel.
- Every name was tried in **one position** (right of its dot). In a dense patch
  the first name to claim wins and its neighbours get nothing, so which names
  survive was an accident of iteration order, not importance.
- **Count badges were drawn unconditionally.** The badge asked the grid for its
  cell and drew whether or not it got it, so a badge could sit on a name.
- The grid was **8 x 6 px cells anchored to the screen**, so panning made labels
  flicker in and out as their boxes crossed cell lines.
- The names all ended in " System", which made every label about 45 px wider
  than it needed to be.

What I could **not** reproduce is ship transponder labels stacked on each other
at Manticore: in the 056 build, ships inside a system are a count badge, and
in-hyper labels went through the grid. Stacked ship labels at a system are what
the **pre-056** UI drew (one label per ship at the node, nudged). Ken's tab may
have been holding the older bundle; the SPA does not reload itself when the
service is redeployed. I did not find a path in the 056 code that draws them, so
that part of the report is explained rather than fixed. Either way the new
default removes the question: no ship is drawn on the galaxy map.

## What shipped

### Galaxy map (#5362)

All of the layout is one pure module, `ui/src/lib/galaxyLayout.ts`: screen
points in, boxes out. The component only draws what it returns.

- **Zones.** Systems within 30 px of each other on screen (single linkage), four
  or more, are a zone: a soft outline round the group, its members drawn as
  small dim dots, and a caption with the count (`66 systems · 78 ships`,
  prefixed with a nation's name when 70 % of the members are that nation's:
  `Silesia · 29 systems`). Zones belong to the view, not the data: zooming in
  pulls a zone apart into smaller zones and then single systems. **Clicking a
  zone opens it** (frames its members).
- **Key systems.** Inside a zone only key systems are named: the selected one,
  the **pinned** ones, and, where a zone has neither, one automatic key (its
  best-connected member). Outside zones every system is named where it fits.
- **Placement.** Every name, caption and count goes through one exact-rectangle
  index in priority order (selected, pinned, zone captions, automatic keys, the
  rest), trying eight positions round the dot. Named dots are obstacles. What
  does not fit is not drawn. The index is exact and translation-invariant, so
  panning does not make labels flicker.
- **Names lose " System"** on the map (`Manticore`, not `Manticore System`).
- **Hover** a dim dot to see its name; click it to select it (a selected system
  is always named).
- **The Systems panel** (`s`, or its header at the bottom right; collapsed by
  default): a searchable checklist of every placed system. Checked = pinned.
  The default is **Sol and the ten junction hosts**; "reset to default" goes
  back to it. A changed set is kept in `localStorage`
  (`hvsim.pinned-systems.v1`) and survives a reload; the default itself is never
  stored, so it follows the data.
- **Ships.** Two new layers (`l`):
  - *traffic hints (galaxy)*, **on**: each named system carries a count pill
    after its name, each zone's caption totals its ships, and a ship in hyper is
    a small unnamed mote.
  - *ships on the galaxy map*, **off**: when on, every in-hyper ship is drawn and
    named where its name fits (four positions, never over a system's name).
  - The **selected** ship is always drawn and named, so Locate still works.
- **Wormhole links** into a zone end on their own system's dot.

### Both maps (#5357, the parts that served this)

- **Dirty-flag render loop** (`frameLoop.ts`, shared): a frame is drawn when
  something changed, when the view is continuous (a fast dev clock, a drag, a
  followed ship, a deep zoom), or after an idle interval (250 ms galaxy, 100 ms
  system). An idle map draws 4–10 frames a second, not 60.
- **Zoom-to-enter** no longer fires on whatever system is nearest the middle of
  the view. A zoom-in enters a system only when the cursor is on it **and** it
  stands alone (no other system within 220 px). In a crowd the wheel keeps
  zooming. This is what made dense regions impossible to zoom into.
- **The galaxy camera survives a system visit.** Esc returns to where you were.
- **In-system declutter.** Every name in the system view (stars, planets, moons,
  junction markers, parked-ship lists, in-flight tags) is placed through the same
  index. A parked-ship list shrinks to fit (six codes, three, or `N ships`).
- **Name click targets are the names actually drawn** on both maps. Before, a
  hidden name's box was still clickable.

### Cosmetic items the overseer listed

- **System view framing.** `f` (and the first view) frames the **primary star's
  own system**: the star, its planets, its hyper-limit ring, inside the part of
  the view the left column does not cover. A companion star or a junction nexus
  far outside that gets a **pointer at the edge** (`Manticore-B · 78 AU ▸`, the
  distance from the primary star); click it to go there. Pressing `f` twice frames the whole system, as before.
- **Galaxy collapsed to a point on first load.** The first fit ran against a pane
  that had no size yet. A pane under 50 px is no longer treated as a viewport,
  and until the user moves the camera a resize re-fits.

### Preview deployment

`just deploy-preview` brings this checkout up on **kubsdb:4668** beside the
service, in its own compose project (`~/hvsim-preview`), on a fresh copy of the
live database, labelled PREVIEW in the UI. Same gates as a deploy: clean tree,
`just check`, `hv-engine route-check`. It pushes only the commit's tag, never
`:latest`. `just preview-health`, `just preview-down`. Files in `deploy/preview/`.

### The preview as it stands (2026-12-11 23:39 PST)

- **http://192.168.1.60:4668/ui/** (from cleo), badge PREVIEW. Image
  `hv-engine:ec3f1e68bf26` (commit `ec3f1e6`; later commits on the branch are
  documents only). 18 ships, real-time clock, no dev controls.
- Gates passed: clean tree, `just check`, `route-check: active routes OK (18
  against contract 0.10.0; snapshot at log_seq 2377 + 13 rows after)`.
- The database is a copy taken at bring-up; the preview's world has been its own
  since.
- The service on 4667 was only read: still `hv-engine:a94108e03ef5`, same
  container, healthy, 18 ships. Checked on kubsdb itself, before and after.
- Synthetic load was run on local engines on kai, not on the preview or live.
- **At ship: `just preview-down`.**

### Ken's feedback round (2026-12-12): the spotter is green

Ken approved the slice from the preview with one change: the ring round a
clicked ("spotted") system was the accent orange, too close to the yellow
junction-host rings. It is now **green** (`#4cff7a`, `ui/src/lib/theme.ts`), and
everything that marks the same selection follows it: the ring, the system's name
on the map (a lightened `#b6ffc9`), its row in the Systems panel, and a legend
row. A merely hovered system's name is now plain bright, so green means
"selected" and nothing else.

The palette had no green fit for this: its two greens are muted and mean
something else (`#5aa06e` the layover glyph, `#3a5a44` the hyper-limit ring), so
this is one new named colour, not a reuse. Checked against every other green on
the map: those two, and the eight green-to-teal nation colours ships are drawn
in (`#c0ff6b`, `#a3c27a`, `#8a9a5b`, `#7fd0a0`, `#6bb58f`, `#5f9e6e`, `#2e8b57`,
`#4fd1c5`). None equals it; the nearest are the lime `#c0ff6b` and the mint
`#7fd0a0`, both paler, and ships are small filled dots where the spotter is a
10 px open ring, and are not drawn on the galaxy map by default. The selected
**ship's** ring stays orange: it is a different selection.

Ken's question about how count pills read at hundreds or thousands of ships is
recorded by the overseer for a later look with a large fleet; the pills are
unchanged.

## Choices that are taste (each built one way; the alternative in a sentence)

1. **What defines a zone: on-screen density.** Rejected: zones by polity from the
   data. Polities do not solve crowding (the Manticore / Haven front mixes
   nations in the same pixels, and Silesia is one nation spread wide) and they
   cannot dissolve as you zoom.
2. **Key systems by default: Sol + the junction hosts**, plus one automatic key
   per zone that has none. Rejected: nation capitals, because the API does not
   serve them (see "For the overseer"). So Haven is not named at fit until it is
   pinned; that is the first thing I would expect Ken to change.
3. **Traffic when ships are hidden: count pills, zone totals and unnamed motes.**
   Rejected: nothing at all (turn *traffic hints* off to see that), and one badge
   per zone only (it hides which system the traffic is in).
4. **Links into a zone end on the system's own dot**, drawn dim. Rejected: ending
   them on the zone's edge, which loses which system is the terminus.
5. **The pinned set persists across reloads.** Rejected: per session, which
   would make pinning a chore.
6. **A zone opens on click.** Rejected: a separate expand control per zone.
7. **System view frames the primary's system, with pointers.** Rejected: framing
   everything (what it did), which makes a binary with a distant junction a
   screen of empty space.

## Tests

- `galaxyLayout.test.ts`: on the real galaxy (`fixtures/galaxy.json`, 171 systems),
  **no two labels, captions or named dots overlap** at any of 61 zoom steps from
  fit to a single system, toward five targets (Manticore, Silesia, Sol, Haven,
  Spindle), at three viewport sizes, with no ships and with a few hundred. Plus:
  zones exist at fit and each names a system; zones dissolve on zoom; pinning
  names a zone member; the selected system claims first; counts; clustering,
  hull, zone hit-test, the box index; the zoom-to-enter rule.
- `pinned.test.ts`: the default set, storage round-trip, reset, corrupt storage.
- `frameLoop.test.ts`: draws on invalidate / idle / continuous, never when hidden.
- UI suite: 106 tests. `overlays.test.ts` went with `LabelGrid` and `labelHit`,
  which nothing uses any more.

## Measurements

Headless Chromium on kai, 1600 x 1000, local release engine, the `p` overlay.
"Frame" is the cost of a drawn frame. Sprint 056's numbers for comparison.

| Ships | View | frame p50 / p95 | 056 p50 | eval p50 |
|---|---|---|---|---|
| 303 | galaxy, default layers | 1.2 / 1.5 ms | 1.3–1.4 ms | 0.3–0.4 ms |
| 303 | galaxy, every ship drawn | 1.2 / 1.8 ms | 1.3–1.4 ms | 0.3 ms |
| 303 | system (Manticore) | 0.6–0.8 / 0.8–1.4 ms | 0.6 ms | 0.3 ms |
| 3,003 | galaxy, default layers | 3.8–4.0 / 4.3–5.0 ms | 4.5–4.7 ms | 2.4–2.5 ms |
| 3,003 | galaxy, every ship drawn | 4.7 / 5.3 ms | 4.5–4.7 ms | 2.5 ms |
| 3,003 | system (Manticore) | 2.9 / 3.2–4.9 ms | 3.1 ms | 2.3–2.5 ms |

No regression: the default view is cheaper than 056's, and the worst case (every
ship drawn) equals it. `requestAnimationFrame` held 60 fps throughout. On top of
that an idle map now draws a few frames a second instead of sixty, which the
per-frame number does not show. The layout itself is recomputed only when the
camera, the pinned set, the selection or a ship count changes.

## Screenshots

In `.scratch/s060/` on kai (gitignored). `b-*` = local engine, 303 ships (3 seeded
+ 300 synthetic, seed 6000); `k3-*` = the same with 3,003; `live-*` = the preview
on kubsdb with the live fleet.

| File suffix | What |
|---|---|
| `-1-galaxy-fit.png` | galaxy at fit |
| `-2-core-mid.png` | mid zoom on the dense core (Manticore / Haven front) |
| `-3-core-deep.png` | deeper: the zones have dissolved |
| `-4-manticore-region.png` | Manticore's neighbourhood |
| `-5-systems-panel.png` | the Systems panel open, Haven pinned |
| `-6-galaxy-ships-layer.png` | "ships on the galaxy map" on |
| `-7-manticore-system.png` | Manticore system view (entered by zooming) |
| `-8-manticore-whole.png` | the same after `f` `f`: the whole system |
| `-9-back-on-galaxy.png` | Esc: the galaxy camera where it was left |

## #5357: what is done and what is left

Done here: the dirty-flag render loop; zoom-to-enter; galaxy camera survival;
in-system label declutter; and "unit constants are duplicated" was already true
no longer (`units.ts` is their one home since 056; checked by grep).

Left open on #5357, not attempted: **Fleet Board virtualisation** (3,003 rows are
3,003 buttons), the **planner's searchable combobox**, the rest of a **shared
canvas base** (camera, resize and pointer handling are still copied between the
two maps; the loop and the label index are now shared), and the **page store**
(one active-right-panel union). None of them touches what Ken asked for in #5362,
and the first two are DOM work better judged at the fleet sizes automation
(korg:5319) will bring.

## For the overseer

- **Nation capitals are in the artifact but not on the API.** `nations` carries
  `capital_system_id`; `NationOut` does not serve it. With it, the default key
  systems could be "capitals + junction hosts", which is closer to what Ken
  described. That is a contract change, so it is not in this slice.
- **A copy of the live database does not replay on a glibc build.** A local
  `cargo build --release` engine refused the copy: `replay diverged at log_seq
  2119`, a `phantom_arrival` whose logged `mass_t` is `7191244.230089162` and
  re-derived `7191244.2300891625`: the last bit, musl's libm against glibc's.
  The deployed image and its replay are both musl, so the service is not
  affected. It does mean the event log is only bit-reproducible on the libc that
  wrote it. Filed as **#5374**, which names the decision it needs.
- **In the system view, ships in flight that share a pixel are one dot.** At
  3,003 ships Manticore has 159, and those leaving a planet together draw on top
  of each other with one tag. Nothing overlaps, but the count is not visible. A
  per-body in-flight count would be the galaxy's pill again; not built.

## Repaired in passing

- Keyboard shortcuts died after ticking a checkbox (the layer toggles): the
  "is the user typing?" test treated every `<input>` as a text field. It now
  ignores only text-entry controls. Gate: `just ui-check`; seen in the headless
  run, where `f` after a layer toggle did nothing.
- A wheel gesture that entered a system kept zooming the system view it landed
  in. The system view ignores the wheel for 400 ms after its first fit.
- A hidden label's box was still a click target on both maps (the hit-test
  measured where the name would have been). Click targets are now the drawn
  names.
- `LabelGrid`, `labelHit` and their tests removed: nothing calls them.

## Deployed

2026-12-12 12:28 PST, by `just deploy` from merged `main` (`befb9d1`, PR #67),
on the overseer's clearance (korg:5359 comment 5588).

- **What:** `hv-engine:befb9d1d27a1` to the live service on kubsdb:4667 (compose
  project `~/hvsim`, container `hvsim`, volume `hvsim-data` unchanged). The
  previous image was `hv-engine:a94108e03ef5`, which is the rollback target
  (`just rollback a94108e03ef5`).
- **Gates:** the full `just check`, the build, and `hv-engine route-check` on the
  host against the live database: 18 active routes OK against contract 0.10.0
  (snapshot at log_seq 5709 + 255 rows after). `compose up --wait` came back
  healthy.
- **Verified live:** `/health` `{"status":"ok","catching_up":false,"backlog":0}`;
  `/fleet` lists 18 ships and `hvsim_world_ships` is 18; the clock runs at rate
  1.0 with dev controls off. A headless browser on `http://192.168.1.60:4667/ui/`
  shows the zones (Silesia, the Manticore/Haven region, the west), the pinned
  junction hosts ringed and named, no ships drawn on the galaxy map, the Systems
  panel, and Ajax spotted in green on the map, in the panel and in the legend,
  with no page errors and no instance badge
  (`.scratch/s060/live-after-deploy.png`).
- **Preview removed:** `just preview-down` stopped and removed `hvsim-preview`
  and its network on kubsdb:4668 and deleted `~/hvsim-preview` with its copy of
  the database. Port 4668 no longer answers. The preview's image tags stay in
  the registry.
