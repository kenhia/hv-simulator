"""Validate the authored dataset: the hard gate in front of every compile.

`hvsim-data validate` (part of `just check`) and `hvsim-data compile` both run
this, and both fail on any error. Every message names the file and the id.

Checks, in order:

1. **Schemas.** Every file validates against its strict schema in
   ``data/schema/`` (unknown keys are errors -- the compiler reads fields by
   name, so a misspelled key would otherwise compile to NULL).
2. **Layout.** Each file's id matches its filename; each file sits in the
   directory its ``kind`` belongs to.
3. **Uniqueness.** System, nation, class, ship, junction, terminus and link ids;
   star/body/belt/place ids within a system; nation codes; class codes within a
   nation; hull codes within a class (so every transponder is unique).
4. **References.** Body/belt/place -> star and body in the same system; a
   system's nation, a ship file's nation, a nation's successor -> an authored
   nation; a ship's class -> a class; a junction's host -> a built system;
   every star's spectral type -> a hyper limit.
5. **Attribution.** Every cited wiki page appears in ``ATTRIBUTION.md`` (CC BY-SA).
6. **Fan map.** ``placement/fan-map.json`` rows have unique names and system ids,
   name authored systems, and their ly coordinates follow from their pixels.
"""

from __future__ import annotations

import argparse
import json
import pathlib
from collections.abc import Iterable

from hvsim_data import dataset
from hvsim_data.dataset import Dataset, Doc


class DataError(ValueError):
    """The dataset is invalid; ``problems`` lists every error found."""

    def __init__(self, problems: list[str]) -> None:
        super().__init__(f"{len(problems)} data error(s): " + "; ".join(problems[:5]))
        self.problems = problems


# kind -> (directory, schema file)
KINDS = {
    "star_system": ("systems", "star-system.schema.json"),
    "star_nation": ("nations", "nation.schema.json"),
    "ship_registry": ("ships", "ship-registry.schema.json"),
    "wormhole_network": ("wormholes", "wormhole.schema.json"),
    "hyperspace_model": ("hyperspace", "hyperspace.schema.json"),
    "fan_map": ("placement", "fan-map.schema.json"),
}


def _schema_errors(ds: Dataset, schema_dir: pathlib.Path) -> list[str]:
    import jsonschema

    errors: list[str] = []
    validators = {}
    for kind, (_, fname) in KINDS.items():
        schema = json.loads((schema_dir / fname).read_text())
        jsonschema.Draft202012Validator.check_schema(schema)
        validators[kind] = jsonschema.Draft202012Validator(schema)
    for doc in ds.all_docs():
        kind = doc.data.get("kind")
        where = ds.rel(doc.path)
        if kind not in KINDS:
            errors.append(f"{where}: unknown kind {kind!r}")
            continue
        if doc.path.parent.name != KINDS[kind][0]:
            errors.append(f"{where}: kind {kind!r} belongs in {KINDS[kind][0]}/")
        for e in sorted(validators[kind].iter_errors(doc.data), key=lambda e: list(e.path)):
            at = _at(doc.data, list(e.absolute_path))
            errors.append(f"{where}{at}: {e.message}")
    return errors


def _at(data: object, path: list) -> str:
    """Render a JSON path, naming records by id where one exists ([bodies:sphinx])."""
    out = ""
    node = data
    for part in path:
        if isinstance(part, int) and isinstance(node, list):
            node = node[part]
            rid = node.get("id") if isinstance(node, dict) else None
            out += f"[{rid}]" if rid else f"[{part}]"
        else:
            node = node.get(part) if isinstance(node, dict) else None
            out += f".{part}"
    return f" at {out.lstrip('.')}" if out else ""


def _dups(items: Iterable[tuple[object, str]], what: str) -> list[str]:
    seen: dict[object, str] = {}
    errors = []
    for key, where in items:
        if key in seen:
            errors.append(f"{where}: duplicate {what} {key!r} (also {seen[key]})")
        else:
            seen[key] = where
    return errors


def _bodies(system: dict) -> Iterable[dict]:
    for b in system.get("bodies", []):
        yield b
        yield from (m for m in b.get("moons", []) if m.get("named") is not False)


def _structure_errors(ds: Dataset) -> list[str]:
    from hvsim_data.compile import hyper_limit_for

    errors: list[str] = []
    rel = ds.rel

    # --- layout: id <-> filename
    for d in ds.systems:
        if d.name != f"{d.data.get('id')}-system.json":
            errors.append(f"{rel(d.path)}: id {d.data.get('id')!r} needs file <id>-system.json")
    for d in ds.nations:
        if d.name != f"{d.data.get('id')}.json":
            errors.append(f"{rel(d.path)}: id {d.data.get('id')!r} needs file <id>.json")
    for d in ds.ship_files:
        if d.name != f"{d.data.get('nation_id')}.json":
            errors.append(f"{rel(d.path)}: nation_id {d.data.get('nation_id')!r} needs <id>.json")

    # --- the catalog, keyed
    systems = {d.data["id"]: d for d in ds.systems}
    nations = {d.data["id"]: d for d in ds.nations}
    classes: dict[str, tuple[Doc, dict]] = {}
    ships: list[tuple[Doc, dict]] = []
    for d in ds.ship_files:
        classes.update({c["id"]: (d, c) for c in d.data.get("classes", [])})
        ships += [(d, s) for s in d.data.get("ships", [])]

    errors += _dups(((d.data["id"], rel(d.path)) for d in ds.systems), "system id")
    errors += _dups(((d.data["id"], rel(d.path)) for d in ds.nations), "nation id")
    errors += _dups(((d.data["code"], rel(d.path)) for d in ds.nations), "nation code")
    errors += _dups(((d.data["nation_id"], rel(d.path)) for d in ds.ship_files), "ship file nation")
    errors += _dups(
        (
            (c["id"], f"{rel(d.path)} class {c['id']}")
            for d in ds.ship_files
            for c in d.data.get("classes", [])
        ),
        "class id",
    )
    errors += _dups(((s["id"], f"{rel(d.path)} ship {s['id']}") for d, s in ships), "ship id")
    for d in ds.ship_files:
        errors += _dups(
            ((c["code"], f"{rel(d.path)} class {c['id']}") for c in d.data.get("classes", [])),
            "class code within the nation",
        )
    errors += _dups(
        (
            ((s["class_id"], s["hull_code"]), f"{rel(d.path)} ship {s['id']}")
            for d, s in ships
            if s.get("class_id") and s.get("hull_code") is not None
        ),
        "(class, hull_code)",
    )

    # --- per system
    limits = {}
    if ds.hyperspace is not None:
        limits = (ds.hyperspace.data.get("hyper_limit") or {}).get("by_spectral_class") or {}
    for d in systems.values():
        sys_ = d.data
        where = rel(d.path)
        star_ids = {s["id"] for s in sys_.get("stars", [])}
        body_ids = {b["id"] for b in _bodies(sys_)}
        errors += _dups(((s["id"], where) for s in sys_.get("stars", [])), "star id")
        errors += _dups(
            ((x["id"], where) for x in [*_bodies(sys_), *sys_.get("belts", [])]),
            "body/belt id",
        )
        errors += _dups(((p["id"], where) for p in sys_.get("places", [])), "place id")
        if (nid := sys_.get("star_nation_id")) and nid not in nations:
            errors.append(
                f"{where}: star_nation_id {nid!r} has no nations/{nid}.json "
                "(author it with the system -- honorverse-system-scribe step 5)"
            )
        for star in sys_.get("stars", []):
            try:
                hyper_limit_for(star["spectral_type"], limits, where=f"{where} star {star['id']}")
            except ValueError as e:
                errors.append(str(e))
        for b in sys_.get("bodies", []):
            if b.get("parent_star") not in star_ids:
                errors.append(
                    f"{where} body {b['id']}: parent_star {b.get('parent_star')!r} is not a star"
                )
        for belt in sys_.get("belts", []):
            if belt.get("parent_star") not in star_ids:
                errors.append(f"{where} belt {belt['id']}: parent_star is not a star here")
            if belt.get("after_body") and belt["after_body"] not in body_ids:
                errors.append(f"{where} belt {belt['id']}: after_body is not a body here")
        for p in sys_.get("places", []):
            if p.get("rides_on") and p["rides_on"] not in body_ids:
                errors.append(f"{where} place {p['id']}: rides_on {p['rides_on']!r} is not a body")
            if p.get("parent_star") and p["parent_star"] not in star_ids:
                errors.append(f"{where} place {p['id']}: parent_star is not a star here")

    # --- nations
    for d in nations.values():
        if (succ := d.data.get("succeeded_by")) and succ not in nations:
            errors.append(f"{rel(d.path)}: succeeded_by {succ!r} is not an authored nation")

    # --- ships
    for d in ds.ship_files:
        if (nid := d.data.get("nation_id")) not in nations:
            errors.append(f"{rel(d.path)}: nation_id {nid!r} has no nations/{nid}.json")
    for d, s in ships:
        where = f"{rel(d.path)} ship {s['id']}"
        cid = s.get("class_id")
        if cid and cid not in classes:
            errors.append(f"{where}: class_id {cid!r} is not a ship class")
        if (home := s.get("home_system_id")) and home not in systems:
            errors.append(f"{where}: home_system_id {home!r} is not a built system")
        if cid and s.get("hull_code") is None:
            errors.append(f"{where}: hull_code is required for a ship with a class")
        if cid in classes and classes[cid][0].data["nation_id"] != d.data["nation_id"]:
            errors.append(
                f"{where}: class {cid!r} belongs to {classes[cid][0].data['nation_id']!r}; "
                "a ship lives in its class's nation file"
            )

    # --- wormholes
    if ds.wormholes is not None:
        net = ds.wormholes.data
        where = rel(ds.wormholes.path)
        errors += _dups(((j["id"], where) for j in net.get("junctions", [])), "junction id")
        errors += _dups(
            ((t["id"], where) for j in net.get("junctions", []) for t in j.get("termini", [])),
            "terminus id",
        )
        errors += _dups(((lk["id"], where) for lk in dataset.wormhole_links(net)), "link id")
        for j in net.get("junctions", []):
            if j.get("host_system_id") not in systems:
                errors.append(
                    f"{where} junction {j['id']}: host_system_id {j.get('host_system_id')!r} "
                    "is not a built system"
                )
            if sum(1 for t in j.get("termini", []) if t.get("is_nexus")) != 1:
                errors.append(f"{where} junction {j['id']}: needs exactly one is_nexus terminus")

    # --- fan map (Sprint 046): names and system ids unique, ids authored, and
    # every row's ly coordinates still follow from its pixels at the stated scale
    if ds.fan_map is not None:
        fm = ds.fan_map.data
        where = rel(ds.fan_map.path)
        rows = fm.get("systems", [])
        errors += _dups(((r["name"], where) for r in rows), "fan-map name")
        errors += _dups(
            ((r["system_id"], where) for r in rows if "system_id" in r), "fan-map system_id"
        )
        k = fm["scale"]["grid_ly"] / fm["scale"]["grid_px"]
        ox, oy = fm["origin_px"]
        for r in rows:
            if (sid := r.get("system_id")) is not None and sid not in systems:
                errors.append(f"{where} {r['name']}: system_id {sid!r} is not a built system")
            x, z = (r["px"][0] - ox) * k, -(r["px"][1] - oy) * k
            if abs(x - r["x_ly"]) > 0.06 or abs(z - r["z_ly"]) > 0.06:
                errors.append(
                    f"{where} {r['name']}: x_ly/z_ly ({r['x_ly']}, {r['z_ly']}) do not follow "
                    f"from px at the stated scale (expected {x:.1f}, {z:.1f})"
                )
    return errors


def _attribution_errors(ds: Dataset) -> list[str]:
    """Every cited wiki page is listed in ATTRIBUTION.md (exact URL match: a
    substring test would let `.../wiki/Haven` hide behind `.../wiki/Haven_System`)."""
    listed = {
        cell.strip()
        for line in (ds.root / "ATTRIBUTION.md").read_text().splitlines()
        if line.startswith("|")
        for cell in line.strip("|").split("|")
        if cell.strip().startswith("http")
    }
    return [
        f"{ds.rel(path)} cites {url} but ATTRIBUTION.md does not list it "
        "(add a `| <retrieved> | <page> | <url> |` row)"
        for path, url in cited_wiki_pages(ds)
        if url not in listed
    ]


def cited_wiki_pages(ds: Dataset) -> list[tuple[pathlib.Path, str]]:
    """Every (file, url) cited via a `wiki_page` / `wiki_pages` key, at any depth."""
    found: list[tuple[pathlib.Path, str]] = []

    def walk(path: pathlib.Path, node: object) -> None:
        if isinstance(node, dict):
            for key, val in node.items():
                if key == "wiki_page" and isinstance(val, str):
                    found.append((path, val))
                elif key == "wiki_pages" and isinstance(val, list):
                    found.extend((path, u) for u in val if isinstance(u, str))
                else:
                    walk(path, val)
        elif isinstance(node, list):
            for item in node:
                walk(path, item)

    for doc in ds.all_docs():
        walk(doc.path, doc.data)
    return found


def validate_dataset(ds: Dataset, schema_dir: pathlib.Path) -> None:
    """Raise :class:`DataError` listing every problem; return quietly if clean."""
    errors = [f"{ds.rel(p)}: {msg}" for p, msg in ds.unreadable]
    if ds.hyperspace is None:
        errors.append("hyperspace/hyperspace.json is missing")
    errors += _schema_errors(ds, schema_dir)
    if not errors:  # structural checks assume schema-valid records
        errors += _structure_errors(ds)
    errors += _attribution_errors(ds)
    if errors:
        raise DataError(errors)


def unplaced_bodies(ds: Dataset) -> list[str]:
    """Warnings, not errors: bodies with no determined orbit.

    The engine cannot place them, so a route filed to one flies to its star's
    centre and says so on the compiled route (Sprint 044, E6). Fill the orbit
    (``hvsim-data orbits`` for planets, by hand for moons) to fix it.
    """
    out = []
    for doc in ds.systems:
        sid = doc.data.get("id")
        for b in _bodies(doc.data):
            if not (b.get("orbit") or {}).get("determined"):
                out.append(f"{ds.rel(doc.path)}: {sid}:{b.get('id')} has no determined orbit")
    return out


def validate(data_dir: pathlib.Path) -> list[str]:
    """Convenience: every error for ``data_dir`` (empty list = clean)."""
    try:
        validate_dataset(dataset.load(data_dir), data_dir / "schema")
    except DataError as e:
        return e.problems
    return []


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="hvsim-data validate")
    parser.add_argument("--data", default="data", help="path to the data/ directory")
    args = parser.parse_args(argv)
    data_dir = pathlib.Path(args.data)
    errors = validate(data_dir)
    if not errors:
        warnings = unplaced_bodies(dataset.load(data_dir))
        if warnings:
            print(f"warning: {len(warnings)} body/bodies cannot be placed (routes there fly to")
            print("         the star centre and carry a warning):")
            for w in warnings:
                print(f"  - {w}")
    if errors:
        print(f"data validation FAILED ({len(errors)} error(s)):")
        for e in errors:
            print(f"  - {e}")
        return 1
    print("data OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
