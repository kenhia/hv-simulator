---
name: honorverse-ship-scribe
description: >-
  Discovers Honorverse warship classes and builds the ship-class + ship
  registries for the hv-simulator dataset. Use when adding ships or ship classes
  — e.g. "add the Andermani battlecruisers", "capture the Nike and Invictus
  classes", "add some Solarian wall classes", "register HMS Unconquered". Covers
  category-based discovery via the MediaWiki API, parsing the {{Ship}} infobox
  (mass, dimensions, acceleration, armament), the canon acceleration-label rules
  (normal vs max vs single-value), the canon-vs-derived flagging convention,
  transponder codes (class code + hull_code), and appending to the nation's
  ships/<nation-id>.json with attribution.
---

# Honorverse Ship Scribe

Build and extend the per-nation ship registries for the `hv-simulator` dataset from the
Honorverse Wiki's `{{Ship}}` infoboxes (primary source still the David Weber
novels; wiki is CC BY-SA 3.0 — see `ATTRIBUTION.md`).

The headline goal is **correct canon accelerations** for correctly-named ships,
plus armament and physical specs for flavor and future naval combat.

All paths are relative to the **dataset root** (the directory holding `ships/`,
`systems/`, `schema/`, `ATTRIBUTION.md`). This skill lives at
`.claude/skills/honorverse-ship-scribe/`.

## Ground truth to read first

1. `schema/ship-registry.schema.json` — the contract. It is **strict**: an
   unknown key fails `just validate-data`, so a typo cannot silently compile to
   NULL.
2. `ships/<nation-id>.json` — one file per nation, holding that nation's
   `classes[]` and `ships[]`. `ships/star-kingdom-of-manticore.json` is the
   **gold reference**; mirror its shape exactly. The file's `nation_id` is every
   record's affiliation, so classes and ships carry no `affiliation_nation_id`.
3. `nations/<nation-id>.json` — the nation's transponder `code` lives here.
4. `ATTRIBUTION.md` — source-tag legend (`HH<n>`, `Companion`, etc.).

## Workflow

### 1. Discover what exists

The wiki browses poorly; its **categories** are the reliable index.

```sh
python tools/scribe/list_category.py "Manticoran Ship Classes"
```

Known class categories: `Manticoran Ship Classes`, `Grayson Ship Classes`,
`Havenite Ship Classes` (note: "Havenite", not "Haven"), `Andermani Ship
Classes`, `Solarian Ship Classes`, plus per-type categories like
`Battlecruiser (P) Ship Classes`. For individual ships, a class page's "Known
vessels"/"Known ships" section is the index.

### 2. Fetch the infobox

```sh
python tools/scribe/fetch_wikitext.py "Reliant class"
```

The data lives in the `{{Ship}}` template at the top: `type`, `affiliation`,
`date introduced`, `preceded by` / `succeeded by`, `mass`, `length`, `beam`,
`draught`, `acceleration`, `crew`, `power`, `electronics`, `armament`,
`magazines`, `auxiliary craft`.

**Classes without their own infobox** (e.g. the GSN *Honor Harrington* class is
the RMN *Medusa*-class design under another name): pull specs from the
referenced design page, set each block's `source` to that page, and say so in
the block `notes`.

### 3. Acceleration — read the LABELS, not the position (the tricky bit)

Canon gives a sustained ("80%"/normal) figure and an emergency (max, zero-margin)
figure, but infoboxes order and label them inconsistently. Rules:

- **Paren says "maximum"/"max"** → the primary value is `normal_g`, the paren is
  `max_g`. e.g. `542.8 G (678.4 G maximum)` → normal 542.8, max 678.4.
- **Secondary says "80% accel"** → the primary (often unlabeled, sometimes with a
  kps² value) is `max_g`, the "80%" one is `normal_g`. e.g.
  `674.3 G (6.613 kps²) / 539.4 G ... 80% accel` → max 674.3, normal 539.4.
- **Single unlabeled value** → treat it as `max_g` (the capability ceiling) and
  derive `normal_g = 0.8 × max_g`, listing `"normal_g"` in that block's
  `derived`. Reading the bare value as max avoids inventing an acceleration
  *higher* than any canon figure. Sanity-check against the class's
  predecessor/successor accel (a newer ship is usually faster).
- `kps²` (km/s²) values are just unit duplicates: 1 G = 0.00980665 kps². Store G;
  ignore kps².
- The normal:max ratio is **not constant** — 80% is common on pod-era ships, but
  e.g. Reliant is ~95%. Never assume 80% when both canon figures are given.
- **The sim's `max_accel_g` should take `max_g`** (fall back to `normal_g`).

### 4. Armament

Capture a verbatim `summary`, plus a structured `by_arc` breakdown
(`broadside` / `fore` / `chase` / `aft`) keyed by weapon code when the infobox
uses the compact form. Add an `inventory` array for itemized mount lists.
Weapon-code legend (also in the class description of `schema/ship-registry.schema.json`):

| Code | Meaning |
|---|---|
| M | Missile launcher / tube |
| MP | Missile-pod mount (pod-layer aft rail) — interpretation uncertain |
| L | Laser mount |
| G | Graser mount |
| CM | Countermissile launcher / tube |
| PD | Point-defense laser cluster |

### 5. Canon vs derived

Object- and block-level `canon` as elsewhere, **plus** a `derived` array on each
tech block naming the specific numeric fields we fabricated/inferred (e.g.
`"derived": ["normal_g"]`). A block can be `canon: true` while one field inside
it is derived. Where a value is simply absent in canon and we leave it null,
still flag it (`"canon": false`, list the field in `derived`) so it's clearly a
fabrication slot.

### 6. Map IDs and references

- Class `id`: lowercase-hyphen, no "class" suffix (`edward-saganami`, `sultan`).
- Ship `id`: prefix + name + hull (`hms-fearless-ca-286`, `pns-saladin`).
- The nation is the **file**: a Manticoran class and its hulls go in
  `ships/star-kingdom-of-manticore.json`; Havenite in `ships/republic-of-haven.json`
  (the People's Republic during the wars — note the era in `notes` if relevant).
  A new nation needs its `nations/<id>.json` first (system scribe step 5).
- Every ship's `class_id` MUST resolve to a class **in the same nation file**.
- Every ship carries a **`home_system_id`**: the built system it is based at.
  Canon rarely names one, so it is usually ours (a warship defaults to its
  nation's capital); it must never be a stub system. The validator enforces both.
- For more than a handful of ships, write an authoring spec and run
  `hvsim-data author` (see `data/authoring/050-ship-registry.json`) rather than
  hand-editing: it assigns the next free class `code` and `hull_code`.
- **Transponder codes live on the records — never renumber one** (transponders
  are identities). A ship's transponder is `<nation code>.<class code>.<hull_code>`:
  - each new class takes the next free `code` in its nation file (unique within
    the nation);
  - each new ship takes the next free `hull_code` in its class (unique within
    the class);
  - the nation code is already on `nations/<id>.json`.
  `just validate-data` fails on any reused code, naming the file and id.
- Watch for cross-links worth recording in `lore`/`notes`: ships tie to systems
  (HMS Fearless ↔ Yeltsin's Star; PNS Saladin/MNS Thunder of God ↔ Masada;
  Invictus hulls ↔ Grendelsbane Station). Use `renamed_to` for re-flagged hulls.

### 7. Append, attribute, validate

- **Append** to the nation file's `classes[]` and `ships[]` — don't overwrite
  existing entries. Create `ships/<nation-id>.json` if the nation has none yet
  (`schema_version`, `kind: "ship_registry"`, `nation_id`, `retrieved`,
  `classes`, `ships`).
- Add each class page to the `ATTRIBUTION.md` source table with the date.
- Validate — this is the gate, and it names the file and id of every problem
  (schema, orphan `class_id`, duplicate codes, unattributed wiki page):

```sh
just validate-data
```

## Output checklist

- [ ] Each class has dimensions + acceleration with correct normal_g/max_g.
- [ ] Single-value or absent fields flagged via `derived` (and canon:false).
- [ ] 1–3 ships per class, each with a resolving `class_id`, a `hull_code`, a `home_system_id` and a `source`.
- [ ] Each new class has a `code` unique within its nation.
- [ ] Cross-links to systems/nations captured where they exist.
- [ ] `ATTRIBUTION.md` updated; `just validate-data` prints `data OK`.
