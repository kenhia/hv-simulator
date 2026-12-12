"""Author many systems from one spec: ``hvsim-data author SPEC``.

Bulk canon loads (Sprint 049: ~100 map-only and Silesian systems) are mechanical
once the judgment is made: each system is a wiki page's facts plus a fan-map row.
This turns an *authoring spec* -- that judgment, written down once -- into
ordinary ``data/`` files, so the result is exactly what a scribe would have
written by hand and the rest of the pipeline (``place``, ``frame``, ``compile``)
treats it like any other system.

It writes:

- ``data/systems/<id>-system.json`` per spec system. A system with no explicit
  ``location`` is **map-placed**: distance and compass word measured from where
  the nearest system that was already built (has coordinates) before this run
  *is framed* to where the *scaled* fan map puts the new one (Sprint 053; the
  batch rule since Sprint 048 measured dot to dot, which carried every
  reference's own error into its whole cluster). Measuring off pre-existing
  systems only stops the out-of-plane draws chaining into a walk.
- the fan-map row's ``system_id`` tag (and ``notes`` on rows the spec lists as
  unmatched, saying why).
- single-system nation records the spec declares, and the spec's systems
  appended to their nation's ``territory.member_systems``.
- missing wiki pages appended to ``data/ATTRIBUTION.md``'s source table.
- ship classes, named ships and seeded non-canon ship blocks into
  ``data/ships/<nation>.json`` (Sprint 050; see ``author_ships``).

Re-running is idempotent: a system file that already exists keeps what the
pipeline filled in (bearing offset, out-of-plane Y, coordinates, orbits).

The spec is JSON (see ``data/authoring/``). The system files stay the source of
truth; the spec is the record of how they were made.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import pathlib
from typing import Any

from hvsim_data import author_ships
from hvsim_data.place import SCALE_ANCHOR, SCALE_ANCHOR_LY

WIKI = "https://honorverse.fandom.com/wiki/"
LICENSE = "Text adapted from the Honorverse Wiki (Fandom), CC BY-SA."
SCHEMA_VERSION = "0.1.0"

WINDS = [
    "galactic east",
    "galactic north-east",
    "galactic north",
    "galactic north-west",
    "galactic west",
    "galactic south-west",
    "galactic south",
    "galactic south-east",
]

# Spectral types drawn for a canon system whose star canon does not describe.
# Main-sequence F/G/K only: each resolves in hyperspace.json's hyper-limit table,
# and none is exotic enough to read as a claim.
FABRICATED_TYPES = ["F8", "G0", "G2", "G4", "G6", "G8", "K0", "K2", "K4"]

# Fields the pipeline fills into a system file; a re-run must not lose them.
_KEPT_LOCATION = ("bearing_offset_deg", "bearing_source", "y_offset_ly")


class SpecError(ValueError):
    """The spec asks for something the dataset cannot satisfy."""


def wind(bearing: float) -> str:
    """The compass word for an in-plane bearing (deg CCW from east, +Z north)."""
    return WINDS[round(bearing / 45.0) % 8]


def bearing_deg(frm: tuple[float, float], to: tuple[float, float]) -> float:
    return math.degrees(math.atan2(to[1] - frm[1], to[0] - frm[0]))


def fabricated_type(system_id: str) -> str:
    """A stable spectral type for ``system_id`` (sha256, not Python's hash)."""
    h = int(hashlib.sha256(system_id.encode()).hexdigest()[:8], 16)
    return FABRICATED_TYPES[h % len(FABRICATED_TYPES)]


def nearest_reference(
    pos: tuple[float, float], built: dict[str, tuple[float, float]]
) -> tuple[str, float, str]:
    """The nearest built system to map position ``pos``: (id, distance, wind)."""
    if not built:
        raise SpecError("no built system on the fan map to measure from")
    ref = min(built, key=lambda k: (math.dist(pos, built[k]), k))
    rp = built[ref]
    return ref, round(math.dist(pos, rp), 1), wind(bearing_deg(rp, pos))


def _fan_rows(fan: dict) -> dict[str, dict]:
    return {r["name"]: r for r in fan["systems"]}


def map_position(fan: dict, key: str) -> tuple[float, float]:
    """Map position by row name or by tagged system id."""
    for r in fan["systems"]:
        if r["name"] == key or r.get("system_id") == key:
            return float(r["x_ly"]), float(r["z_ly"])
    raise SpecError(f"{key!r} is not a fan-map row or tagged system")


def map_scale(fan: dict) -> float:
    """canon Sol-Manticore / the map's (see ``place.map_scale``); 1.0 with no Manticore row."""
    try:
        x, z = map_position(fan, SCALE_ANCHOR)
    except SpecError:
        return 1.0
    return SCALE_ANCHOR_LY / math.hypot(x, z)


def map_target(fan: dict, key: str) -> tuple[float, float]:
    """Where the scaled fan map puts ``key`` in the frame (x_ly, z_ly)."""
    k = map_scale(fan)
    x, z = map_position(fan, key)
    return (x * k, z * k)


def built_positions(fan: dict, systems: dict[str, dict]) -> dict[str, tuple[float, float]]:
    """Framed (x_ly, z_ly) of the systems that are built and tagged on the fan map.

    The framed position, not the map dot: a new system is measured from where its
    reference actually is (Sprint 053)."""
    out: dict[str, tuple[float, float]] = {}
    for r in fan["systems"]:
        sid = r.get("system_id")
        if sid and sid in systems and (c := systems[sid].get("coordinates")):
            out[sid] = (float(c["x_ly"]), float(c["z_ly"]))
    return out


def build_location(
    spec: dict, fan: dict, built: dict[str, tuple[float, float]], source: str | None
) -> dict:
    loc = spec.get("location")
    if loc is None or "map_from" in loc:  # map-placed
        row = spec["map_row"]
        pos = map_target(fan, row)
        conf = _fan_rows(fan)[row]["confidence"]
        if loc is None:  # off the nearest pre-existing built system
            ref, dist, word = nearest_reference(pos, built)
            why = "the nearest system built before this batch"
        else:  # off a named built system, when canon relates the two
            ref = loc["map_from"]
            if ref not in built:
                raise SpecError(f"{spec['id']}: map_from {ref!r} is not a built, mapped system")
            dist = round(math.dist(pos, built[ref]), 1)
            word = wind(bearing_deg(built[ref], pos))
            why = loc["why"]
        note = (
            f"Canon gives no location. Distance and compass word from the scaled fan map "
            f"(row '{row}', {conf} confidence), measured from {ref}, {why} (canon:false)."
        )
        if spec.get("location_note"):
            note += " " + spec["location_note"]
        return {
            "canon": False,
            "reference": ref,
            "distance_ly": dist,
            "direction": word,
            "galactic_coordinates": None,
            "source": source,
            "notes": note,
        }
    out: dict[str, Any] = {
        "canon": loc.get("canon", False),
        "reference": loc["reference"],
        "distance_ly": loc["distance_ly"],
    }
    if loc.get("direction_from_map"):
        out["direction"] = wind(
            bearing_deg(
                built.get(loc["reference"]) or map_target(fan, loc["reference"]),
                map_target(fan, spec["map_row"]),
            )
        )
    else:
        out["direction"] = loc["direction"]
    out["galactic_coordinates"] = None
    out["source"] = loc.get("source", source)
    out["notes"] = loc["notes"]
    for k in _KEPT_LOCATION:
        if k in loc:
            out[k] = loc[k]
    return out


def _star(spec: dict, source: str | None) -> dict:
    sid = spec["id"]
    canon_type = spec.get("spectral")
    if canon_type:
        note = spec.get("star_note") or f"Spectral type {canon_type} is canon ({source})."
        sp = canon_type
    else:
        sp = fabricated_type(sid)
        note = spec.get("star_note") or (
            f"System existence is canon; spectral type not stated. {sp} fabricated "
            "(canon:false) to drive the hyper-limit lookup."
        )
    star_name = spec.get("star_name") or spec["name"].removesuffix(" System")
    return {
        "id": f"{sid}-a",
        "name": star_name,
        "role": "primary",
        "spectral_type": sp,
        "mass_solar": None,
        "canon": True,
        "source": source,
        "notes": note,
    }


def _body(b: dict, star_id: str, source: str | None) -> dict:
    out: dict[str, Any] = {
        "id": b["id"],
        "name": b["name"],
        "designation": None,
        "parent_star": star_id,
        "orbit_index": b.get("orbit_index"),
        "type": b.get("type", "planet"),
        "subtype": b.get("subtype", "terrestrial"),
        "habitable": b.get("habitable", True),
        "capital": b.get("capital", False),
        "canon": True,
        "source": b.get("source", source),
        "lore": b["lore"],
        "moons": b.get("moons", []),
    }
    if "anchor_lmin" in b:
        out["orbit_anchor"] = {
            "canon": True,
            "a_lmin": b["anchor_lmin"],
            "source": b.get("source", source),
            "notes": b["anchor_note"],
        }
    if b.get("notes"):
        out["notes"] = b["notes"]
    return out


def _belt(b: dict, star_id: str, source: str | None) -> dict:
    return {
        "id": b["id"],
        "name": b["name"],
        "parent_star": star_id,
        "after_body": b.get("after_body"),
        "type": "asteroid_belt",
        "canon": True,
        "source": b.get("source", source),
        "lore": b["lore"],
        "orbit": {
            "canon": False,
            "determined": False,
            "inner_au": None,
            "outer_au": None,
            "notes": "Belt extent not given in canon.",
        },
    }


def _place(p: dict, star_id: str, source: str | None) -> dict:
    return {
        "id": p["id"],
        "name": p["name"],
        "type": p.get("type", "station"),
        "parent_star": star_id,
        "canon": True,
        "source": p.get("source", source),
        "lore": p["lore"],
        "position": {
            "canon": False,
            "determined": False,
            "notes": "Location within the system not given.",
        },
    }


def build_system(
    spec: dict, fan: dict, built: dict[str, tuple[float, float]], retrieved: str
) -> dict:
    """The system document for one spec entry (pure)."""
    source = spec["sources"][0] if spec.get("sources") else None
    star = _star(spec, source)
    doc: dict[str, Any] = {
        "schema_version": SCHEMA_VERSION,
        "kind": "star_system",
        "id": spec["id"],
        "name": spec["name"],
        "aliases": spec.get("aliases", []),
        "star_nation_id": spec.get("nation"),
    }
    if spec.get("nation_note"):
        doc["star_nation_note"] = spec["nation_note"]
    doc.update(
        {
            "canon": True,
            "sources": spec["sources"],
            "wiki_pages": [WIKI + p.replace(" ", "_") for p in spec["pages"]],
            "retrieved": retrieved,
            "license": LICENSE,
            "location": build_location(spec, fan, built, source),
            "stars": [star],
            "bodies": [_body(b, star["id"], source) for b in spec.get("bodies", [])],
            "belts": [_belt(b, star["id"], source) for b in spec.get("belts", [])],
            "places": [_place(p, star["id"], source) for p in spec.get("places", [])],
            "demographics": {
                "canon": False,
                "total_population": None,
                "as_of_pd": None,
                "source": None,
                "notes": "Population not captured in this pass.",
            },
            "lore": {"summary": spec["lore"]},
        }
    )
    return doc


def merge_existing(new: dict, old: dict) -> dict:
    """Keep what the pipeline filled into an earlier copy of this file.

    The bearing offset belongs to a (reference, direction) pair: when the spec
    moves a system to a new reference or compass word, the old offset would
    point somewhere else, so it is dropped and ``place`` derives a fresh one.
    The out-of-plane Y is the system's own and always kept, and a location the
    Sprint 053 re-fit chose (``bearing_source: refit``) is kept whole.
    """
    old_loc = old.get("location", {})
    if old_loc.get("bearing_source") == "refit":
        # The Sprint 053 re-fit is the source of truth for this location
        # (docs/placement-source-of-truth.md): an older spec must not undo it.
        new["location"] = old_loc
    same_bearing = all(old_loc.get(k) == new["location"].get(k) for k in ("reference", "direction"))
    for k in _KEPT_LOCATION:
        if k == "y_offset_ly" or same_bearing:
            if k in old_loc and k not in new["location"]:
                new["location"][k] = old_loc[k]
    if "coordinates" in old:
        new["coordinates"] = old["coordinates"]
    orbits = {b["id"]: b.get("orbit") for b in old.get("bodies", [])}
    for b in new["bodies"]:
        if "orbit" not in b and orbits.get(b["id"]):
            b["orbit"] = orbits[b["id"]]
    return new


def tag_fan_map(fan: dict, spec: dict) -> list[str]:
    """Tag each spec system's row; note each unmatched row. Returns problems."""
    rows = _fan_rows(fan)
    problems: list[str] = []
    for s in spec["systems"]:
        row_name = s.get("map_row")
        if row_name is None:
            continue
        row = rows.get(row_name)
        if row is None:
            problems.append(f"{s['id']}: no fan-map row named {row_name!r}")
            continue
        if row.get("system_id") not in (None, s["id"]):
            problems.append(f"{s['id']}: row {row_name!r} is already {row['system_id']!r}")
            continue
        row["system_id"] = s["id"]
    for u in spec.get("unmatched", []):
        row = rows.get(u["row"])
        if row is None:
            problems.append(f"unmatched: no fan-map row named {u['row']!r}")
        elif row.get("system_id"):
            problems.append(f"unmatched: row {u['row']!r} is tagged {row['system_id']!r}")
        elif u["reason"] not in row.get("notes", ""):
            prior = row.get("notes")
            row["notes"] = f"{prior}. {u['reason']}" if prior else u["reason"]
    return problems


def nation_doc(n: dict, retrieved: str) -> dict:
    return {
        "schema_version": SCHEMA_VERSION,
        "kind": "star_nation",
        "id": n["id"],
        "name": n["name"],
        "short_name": n["short_name"],
        "code": n["code"],
        "color": n["color"],
        "government": n.get("government"),
        "capital_system_id": n.get("capital_system_id"),
        "capital_planet": n.get("capital_planet"),
        "capital_city": n.get("capital_city"),
        "founded_pd": n.get("founded_pd"),
        "succeeded_by": None,
        "canon": True,
        "source": n["source"],
        "wiki_pages": [WIKI + p.replace(" ", "_") for p in n["pages"]],
        "retrieved": retrieved,
        "lore": {"summary": n["lore"]},
        "territory": {"member_systems": []},
    }


def add_members(nation: dict, systems: list[dict]) -> int:
    """Append ``systems`` (spec entries) to the nation's member list; returns count."""
    terr = nation.setdefault("territory", {})
    members = terr.setdefault("member_systems", [])
    have = {m["system_id"] for m in members}
    added = 0
    for s in systems:
        if s["id"] in have:
            continue
        entry = {
            "system_id": s["id"],
            "name": s["name"],
            "role": s.get("member_role", "member"),
            "canon": True,
            "source": ", ".join(s["sources"][:2]),
        }
        if s.get("id") == nation.get("capital_system_id"):
            entry["role"] = "capital"
        members.append(entry)
        added += 1
    return added


def attribution_rows(text: str, pages: list[str], retrieved: str) -> tuple[str, int]:
    """Add a source-table row per wiki page not already in ATTRIBUTION.md.

    Rows go at the end of the table that holds the wiki URLs (the "Source pages
    used" table), not the end of the file, which carries the tag legend.
    """
    lines = text.split("\n")
    url_rows = [i for i, ln in enumerate(lines) if ln.startswith("| ") and WIKI in ln]
    if not url_rows:
        raise SpecError("ATTRIBUTION.md has no wiki source table to extend")
    have = {ln.split(" | ")[-1].rstrip(" |") for ln in (lines[i] for i in url_rows)}
    new = []
    for p in pages:
        url = WIKI + p.replace(" ", "_")
        if url not in have:
            have.add(url)
            new.append(f"| {retrieved} | {p.replace('_', ' ')} | {url} |")
    at = url_rows[-1] + 1
    lines[at:at] = sorted(new)
    return "\n".join(lines), len(new)


def _dump(path: pathlib.Path, doc: dict) -> None:
    path.write_text(json.dumps(doc, indent=2, ensure_ascii=False) + "\n")


def dump_like(raw: str, doc: dict) -> str | None:
    """``doc`` serialised the way ``raw`` was, if ``raw`` is a plain indent-2 dump
    (either ASCII setting); ``None`` when ``raw`` is laid out by hand."""
    before = json.loads(raw)
    for ascii_ in (False, True):
        if json.dumps(before, indent=2, ensure_ascii=ascii_) + "\n" == raw:
            return json.dumps(doc, indent=2, ensure_ascii=ascii_) + "\n"
    return None


def append_members_text(raw: str, entries: list[dict]) -> str:
    """Add ``entries`` to a hand-formatted nation file's ``member_systems``
    array, one compact line each in the file's own style, touching nothing else."""
    if not entries:
        return raw
    key = raw.find('"member_systems"')
    if key < 0:
        raise SpecError("no member_systems array to extend")
    start = raw.index("[", key)
    depth, i = 0, start
    in_str = esc = False
    while True:  # find the matching ']' (strings may hold brackets)
        c = raw[i]
        if in_str:
            if esc:
                esc = False
            elif c == "\\":
                esc = True
            elif c == '"':
                in_str = False
        elif c == '"':
            in_str = True
        elif c == "[":
            depth += 1
        elif c == "]":
            depth -= 1
            if depth == 0:
                break
        i += 1
    body = raw[start + 1 : i]
    last_nl = raw.rfind("\n", start, i)
    close_indent = raw[last_nl + 1 : i] if last_nl > start else ""
    item_indent = close_indent + "  "
    lines = [item_indent + json.dumps(e, ensure_ascii=False) for e in entries]
    if body.strip():
        end = start + 1 + len(body.rstrip())
        return raw[:end] + ",\n" + ",\n".join(lines) + raw[end:]
    return raw[: start + 1] + "\n" + ",\n".join(lines) + "\n" + close_indent + raw[i:]


def run(spec: dict, data_dir: pathlib.Path, *, dry_run: bool = False) -> list[str]:
    """Apply ``spec`` to ``data_dir``. Returns report lines; raises SpecError."""
    retrieved = spec["retrieved"]
    fan_path = data_dir / "placement" / "fan-map.json"
    fan = json.loads(fan_path.read_text())
    systems_dir = data_dir / "systems"
    existing = {
        (d := json.loads(p.read_text()))["id"]: d for p in sorted(systems_dir.glob("*.json"))
    }
    spec.setdefault("systems", [])
    spec_ids = {s["id"] for s in spec["systems"]}
    # Measure only off systems built before this batch.
    built = {k: v for k, v in built_positions(fan, existing).items() if k not in spec_ids}

    problems = tag_fan_map(fan, spec)
    if problems:
        raise SpecError("; ".join(problems))

    report: list[str] = []
    out_systems: dict[pathlib.Path, dict] = {}
    for s in spec["systems"]:
        doc = build_system(s, fan, built, retrieved)
        if s["id"] in existing:
            doc = merge_existing(doc, existing[s["id"]])
        out_systems[systems_dir / f"{s['id']}-system.json"] = doc
        loc = doc["location"]
        report.append(
            f"{s['id']:22} {loc['distance_ly']:7.1f} ly {loc['direction']:20} of {loc['reference']}"
        )

    nations_dir = data_dir / "nations"
    out_nations: dict[pathlib.Path, str] = {}
    declared = {n["id"]: n for n in spec.get("nations", [])}
    by_nation: dict[str, list[dict]] = {}
    for s in spec["systems"]:
        if s.get("nation"):
            by_nation.setdefault(s["nation"], []).append(s)
    for nid in sorted(set(by_nation) | set(declared)):
        path = nations_dir / f"{nid}.json"
        if path.exists():
            raw = path.read_text()
        elif nid in declared:
            raw = json.dumps(nation_doc(declared[nid], retrieved), indent=2, ensure_ascii=False)
            raw += "\n"
        else:
            raise SpecError(f"nation {nid!r} has no record and the spec declares none")
        doc = json.loads(raw)
        n_before = len(doc.get("territory", {}).get("member_systems", []))
        added = add_members(doc, by_nation.get(nid, []))
        if added:
            plain = dump_like(raw, doc)
            new_entries = doc["territory"]["member_systems"][n_before:]
            raw = plain if plain is not None else append_members_text(raw, new_entries)
        out_nations[path] = raw
        report.append(f"nation {nid}: +{added} member systems")

    try:
        out_ships, ship_report, ship_pages = author_ships.apply(
            spec, data_dir, set(existing) | spec_ids
        )
    except author_ships.ShipSpecError as e:
        raise SpecError(str(e)) from e
    report += ship_report

    attr_path = data_dir / "ATTRIBUTION.md"
    pages = [p for s in spec["systems"] for p in s["pages"]]
    pages += [p for n in spec.get("nations", []) for p in n["pages"]]
    pages += ship_pages
    pages += spec.get("extra_pages", [])
    attr, n_attr = attribution_rows(attr_path.read_text(), list(dict.fromkeys(pages)), retrieved)
    report.append(f"ATTRIBUTION.md: +{n_attr} pages")

    if not dry_run:
        for path, doc in out_systems.items():
            _dump(path, doc)
        for path, text in out_nations.items():
            path.write_text(text)
        for path, doc in out_ships.items():
            path.write_text(author_ships.dump(doc))
        fan_raw = fan_path.read_text()
        fan_path.write_text(dump_like(fan_raw, fan) or json.dumps(fan, indent=2) + "\n")
        attr_path.write_text(attr)
    return report


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="hvsim-data author", description=__doc__.split("\n")[0])
    ap.add_argument("spec", type=pathlib.Path, help="authoring spec (JSON)")
    ap.add_argument("--data", type=pathlib.Path, default=pathlib.Path("data"))
    ap.add_argument("--dry-run", action="store_true", help="report, write nothing")
    args = ap.parse_args(argv)
    try:
        report = run(json.loads(args.spec.read_text()), args.data, dry_run=args.dry_run)
    except SpecError as e:
        print(f"author: {e}")
        return 1
    print("\n".join(report))
    return 0
