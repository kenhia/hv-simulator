"""The ship half of ``hvsim-data author`` (Sprint 050): classes, ships, merchant blocks.

An authoring spec may carry, beside (or instead of) ``systems``:

- ``ship_classes``: compact class records (one nation each). Each becomes an
  ordinary ``data/ships/<nation>.json`` class in the shape the ship scribe writes,
  with ``canon``/``derived`` flags on every block, and takes the next free class
  ``code`` in its nation unless the spec names one.
- ``ships``: named ships, appended to their class's nation file with the next
  free ``hull_code`` in the class.
- ``generated``: seeded **non-canon** blocks (merchant traffic). Each block names
  a nation, a class, a ``count``, a ``seed``, two name pools and the home ports to
  spread over; the generator writes ordinary ship records, so the count can be
  raised later and the first ``count`` ships stay exactly as they were.
- ``home_defaults``: ``{nation_id: system_id}``, the home port given to any ship in
  that nation's file that has none (the existing registry, before Sprint 050).

Everything is append-only and keyed by id: re-running a spec changes nothing, and
a record already in a file (with the codes the validator now pins) is never
rewritten. Transponder codes are identities -- never renumbered.
"""

from __future__ import annotations

import json
import pathlib
import random
import re
from typing import Any

SHIP_SCHEMA_VERSION = "0.2.0"
WIKI = "https://honorverse.fandom.com/wiki/"


class ShipSpecError(ValueError):
    """The spec asks for something the registry cannot satisfy."""


def slug(text: str) -> str:
    s = text.lower().replace("'", "").replace("’", "")
    s = re.sub(r"[^a-z0-9]+", "-", s)
    return s.strip("-")


def _block(c: dict, keys: tuple[str, ...], canon_key: str) -> dict:
    """One tech block: the values present, ``canon`` and ``derived`` from the spec."""
    out: dict[str, Any] = {"canon": bool(c.get(canon_key, c.get("canon", True)))}
    src = c.get(canon_key.replace("_canon", "_source")) or c.get("source")
    if src:
        out["source"] = src
    for k in keys:
        if c.get(k) is not None:
            out[k] = c[k]
    out["derived"] = [k for k in c.get("derived", []) if k in keys]
    note = c.get(canon_key.replace("_canon", "_notes"))
    if note:
        out["notes"] = note
    return out


def class_record(c: dict, code: int, retrieved: str) -> dict:
    """A schema-shaped ship class from a compact spec entry."""
    rec: dict[str, Any] = {
        "id": c["id"],
        "name": c["name"],
        "code": code,
        "ship_type": c["ship_type"],
        "hull_classification": c.get("hull_classification"),
        "navy": c.get("navy"),
        "date_introduced_pd": c.get("date_introduced_pd"),
        "also_known_as": c.get("also_known_as", []),
        "canon": bool(c.get("canon", True)),
        "sources": c.get("sources", [c["source"]] if c.get("source") else []),
        "wiki_page": WIKI + c["page"].replace(" ", "_") if c.get("page") else None,
        "retrieved": retrieved,
    }
    if c.get("cargo_tons") is not None:
        rec["cargo_tons"] = c["cargo_tons"]
    rec["dimensions"] = _block(c, ("mass_tons", "length_m", "beam_m", "draught_m"), "dims_canon")
    rec["acceleration"] = _block(c, ("normal_g", "max_g"), "accel_canon")
    if c.get("crew_total") is not None:
        crew = _block({**c, "total": c["crew_total"]}, ("total",), "crew_canon")
        rec["crew"] = crew
    if c.get("hyper"):
        rec["hyper"] = c["hyper"]
    for k in ("lore", "notes"):
        if c.get(k):
            rec[k] = c[k]
    return rec


def ship_record(s: dict, hull_code: int) -> dict:
    rec: dict[str, Any] = {
        "id": s["id"],
        "name": s["name"],
        "prefix": s.get("prefix"),
        "hull_number": s.get("hull_number"),
        "class_id": s["class_id"],
        "hull_code": hull_code,
        "home_system_id": s["home_system_id"],
        "navy": s.get("navy"),
        "role": s.get("role"),
        "status": s.get("status", "active"),
        "fate_pd": s.get("fate_pd"),
        "canon": bool(s.get("canon", True)),
        "source": s["source"],
    }
    for k in ("lore", "notes"):
        if s.get(k):
            rec[k] = s[k]
    return rec


def generate(block: dict, reserved_names: set[str]) -> list[dict]:
    """The first ``count`` ships of a seeded non-canon block, in a stable order.

    Names are drawn ``first + second`` from the block's pools with a private RNG,
    skipping any name in ``reserved_names`` (the spec's canon ships) or already
    drawn, so ship *i* depends only on the seed, the pools and the reserved list --
    never on ``count``. Raising the count appends; it does not reshuffle.
    """
    rng = random.Random(f"{block['seed']}")
    first, second = block["pools"]["first"], block["pools"]["second"]
    if len(first) * len(second) < block["count"] * 2:
        raise ShipSpecError(f"block {block['class_id']}: name pools too small for the count")
    taken = {n.lower() for n in reserved_names}
    homes = block["homes"]
    out: list[dict] = []
    while len(out) < block["count"]:
        name = f"{rng.choice(first)} {rng.choice(second)}"
        home = homes[rng.randrange(len(homes))]
        if name.lower() in taken:
            continue
        taken.add(name.lower())
        full = f"{block['prefix']} {name}" if block.get("prefix") else name
        out.append(
            {
                "id": f"{block['id_prefix']}-{slug(name)}",
                "name": full,
                "prefix": block.get("prefix"),
                "class_id": block["class_id"],
                "home_system_id": home,
                "navy": None,
                "role": block.get("role"),
                "canon": False,
                "source": block["source"],
                "nation": block["nation"],
            }
        )
    return out


def _new_file(nation_id: str, retrieved: str) -> dict:
    return {
        "schema_version": SHIP_SCHEMA_VERSION,
        "kind": "ship_registry",
        "nation_id": nation_id,
        "retrieved": retrieved,
        "classes": [],
        "ships": [],
    }


def apply(
    spec: dict, data_dir: pathlib.Path, built: set[str]
) -> tuple[dict[pathlib.Path, dict], list[str], list[str]]:
    """Apply the ship parts of ``spec``. Returns (files to write, report, wiki pages)."""
    retrieved = spec["retrieved"]
    ships_dir = data_dir / "ships"
    docs: dict[str, dict] = {}
    paths: dict[str, pathlib.Path] = {}
    for p in sorted(ships_dir.glob("*.json")):
        d = json.loads(p.read_text())
        docs[d["nation_id"]] = d
        paths[d["nation_id"]] = p
    nations = {p.stem for p in (data_dir / "nations").glob("*.json")}

    def doc_for(nid: str) -> dict:
        if nid not in nations:
            raise ShipSpecError(f"nation {nid!r} has no nations/{nid}.json")
        if nid not in docs:
            docs[nid] = _new_file(nid, retrieved)
            paths[nid] = ships_dir / f"{nid}.json"
        return docs[nid]

    class_nation = {c["id"]: nid for nid, d in docs.items() for c in d["classes"]}
    ship_ids = {s["id"] for d in docs.values() for s in d["ships"]}
    touched: set[str] = set()
    report: list[str] = []
    pages: list[str] = []
    before = {nid: len(d["ships"]) for nid, d in docs.items()}

    # 1. Home ports for the registry that predates them.
    for nid, home in spec.get("home_defaults", {}).items():
        if home not in built:
            raise ShipSpecError(f"home_defaults {nid}: {home!r} is not a built system")
        n = 0
        for s in doc_for(nid)["ships"]:
            if not s.get("home_system_id"):
                s["home_system_id"] = home
                n += 1
        if n:
            touched.add(nid)
            report.append(f"{nid}: home port {home} on {n} existing ships")

    # 2. Classes.
    for c in spec.get("ship_classes", []):
        nid = c["nation"]
        if c["id"] in class_nation:
            if class_nation[c["id"]] != nid:
                raise ShipSpecError(f"class {c['id']!r} already belongs to {class_nation[c['id']]}")
            continue
        d = doc_for(nid)
        used = {x["code"] for x in d["classes"]}
        code = c.get("code") or max(used, default=0) + 1
        if code in used:
            raise ShipSpecError(f"class {c['id']!r}: code {code} is taken in {nid}")
        d["classes"].append(class_record(c, code, retrieved))
        class_nation[c["id"]] = nid
        touched.add(nid)
        if c.get("page"):
            pages.append(c["page"])
        report.append(f"{nid}: class {c['id']} (code {code})")

    # 3. Named ships, then the generated blocks.
    reserved = {s["name"] for s in spec.get("ships", [])}
    reserved |= {s["name"] for d in docs.values() for s in d["ships"] if s.get("canon", True)}
    todo = list(spec.get("ships", []))
    for block in spec.get("generated", []):
        for h in block["homes"]:
            if h not in built:
                raise ShipSpecError(f"block {block['class_id']}: home {h!r} is not a built system")
        todo += generate(block, reserved)
    added: dict[str, int] = {}
    for s in todo:
        if s["id"] in ship_ids:
            continue
        cid = s["class_id"]
        if cid not in class_nation:
            raise ShipSpecError(f"ship {s['id']!r}: class {cid!r} is not authored")
        nid = class_nation[cid]
        if s.get("nation", nid) != nid:
            raise ShipSpecError(f"ship {s['id']!r}: class {cid!r} belongs to {nid}")
        home = s.get("home_system_id") or spec.get("home_defaults", {}).get(nid)
        if home not in built:
            raise ShipSpecError(f"ship {s['id']!r}: home {home!r} is not a built system")
        d = doc_for(nid)
        hull = max((x["hull_code"] for x in d["ships"] if x.get("class_id") == cid), default=0)
        d["ships"].append(ship_record({**s, "home_system_id": home}, hull + 1))
        ship_ids.add(s["id"])
        touched.add(nid)
        added[nid] = added.get(nid, 0) + 1
        if s.get("page"):
            pages.append(s["page"])
    for nid in sorted(added):
        report.append(
            f"{nid}: +{added[nid]} ships ({before.get(nid, 0)} -> {len(docs[nid]['ships'])})"
        )

    return {paths[nid]: docs[nid] for nid in sorted(touched)}, report, pages


def dump(doc: dict) -> str:
    """The ship files' own layout (two-space indent, UTF-8 kept)."""
    return json.dumps(doc, indent=2, ensure_ascii=False) + "\n"
