"""Read the authored dataset under ``data/`` into one in-memory view.

Validation and compilation both start here, so they can never disagree about
which files make up the dataset. Each record keeps the path it came from, so an
error can name the file as well as the id.

Layout (Sprint 042):

- ``systems/<id>-system.json``   one star system each (kind ``star_system``)
- ``nations/<id>.json``          one nation each (kind ``star_nation``): name,
  transponder ``code``, display ``short_name`` and map ``color``
- ``ships/<nation-id>.json``     one nation's ship classes and ships
  (kind ``ship_registry``); class ``code`` and ship ``hull_code`` live on the
  records, so a ship's transponder is read off the files that define it
- ``wormholes/wormhole-network.json``  junctions + their termini; wormhole links
  are derived from the termini (the ``links`` array holds only non-wormhole
  edges such as a hyper leg)
- ``hyperspace/hyperspace.json``  bands, hyper limits, class defaults
- ``placement/fan-map.json``      digitised fan-map positions (kind ``fan_map``):
  the soft bearing guide ``hvsim-data place`` reads (Sprint 046)
"""

from __future__ import annotations

import json
import pathlib
from dataclasses import dataclass, field


@dataclass(frozen=True)
class Doc:
    path: pathlib.Path
    data: dict

    @property
    def name(self) -> str:
        return self.path.name


@dataclass
class Dataset:
    root: pathlib.Path
    systems: list[Doc] = field(default_factory=list)
    nations: list[Doc] = field(default_factory=list)
    ship_files: list[Doc] = field(default_factory=list)
    wormholes: Doc | None = None
    hyperspace: Doc | None = None
    fan_map: Doc | None = None
    #: files that are not valid JSON: (path, message)
    unreadable: list[tuple[pathlib.Path, str]] = field(default_factory=list)

    def rel(self, path: pathlib.Path) -> str:
        try:
            return str(path.relative_to(self.root))
        except ValueError:
            return str(path)

    def all_docs(self) -> list[Doc]:
        docs = [*self.systems, *self.nations, *self.ship_files]
        docs += [d for d in (self.wormholes, self.hyperspace, self.fan_map) if d is not None]
        return docs


def _read(ds: Dataset, path: pathlib.Path) -> Doc | None:
    try:
        return Doc(path, json.loads(path.read_text()))
    except json.JSONDecodeError as e:
        ds.unreadable.append((path, f"not valid JSON: {e}"))
        return None


def load(data_dir: pathlib.Path) -> Dataset:
    ds = Dataset(root=data_dir)
    for sub, bucket in (
        ("systems", ds.systems),
        ("nations", ds.nations),
        ("ships", ds.ship_files),
    ):
        for p in sorted((data_dir / sub).glob("*.json")):
            if (doc := _read(ds, p)) is not None:
                bucket.append(doc)
    if (p := data_dir / "wormholes" / "wormhole-network.json").exists():
        ds.wormholes = _read(ds, p)
    if (p := data_dir / "hyperspace" / "hyperspace.json").exists():
        ds.hyperspace = _read(ds, p)
    if (p := data_dir / "placement" / "fan-map.json").exists():
        ds.fan_map = _read(ds, p)
    return ds


def wormhole_links(network: dict) -> list[dict]:
    """Every link edge: one per non-nexus terminus, then the authored non-wormhole
    ``links`` (hyper legs, transfers).

    A wormhole link runs nexus host system -> terminus system. Its id is
    ``wl-<host>-<terminus slug>`` -- from the terminus, not its system, so the id
    holds when a terminus's unidentified system is later authored.
    """
    out: list[dict] = []
    for j in network.get("junctions", []):
        host = j.get("host_system_id")
        for t in j.get("termini", []):
            if t.get("is_nexus"):
                continue
            slug = t["id"].removesuffix("-terminus")
            out.append(
                {
                    "id": f"wl-{host}-{slug}",
                    "junction_id": j["id"],
                    "from_system_id": host,
                    "to_system_id": t.get("leads_to_system_id"),
                    "to_terminus_name": t["id"],
                    "distance_ly": t.get("distance_ly"),
                    "transit": "instant",
                    "canon": bool(t.get("canon")),
                }
            )
    for link in network.get("links", []):
        eps = link.get("endpoints") or []
        to = eps[1] if len(eps) > 1 else {}
        out.append(
            {
                "id": link["id"],
                "junction_id": link.get("via_junction"),
                "from_system_id": eps[0].get("system_id") if eps else None,
                "to_system_id": to.get("system_id"),
                "to_terminus_name": to.get("terminus") or to.get("label"),
                "distance_ly": link.get("distance_ly"),
                "transit": link.get("transit"),
                "canon": bool(link.get("canon")),
            }
        )
    return out


def write_json_like(path: pathlib.Path, doc: dict) -> None:
    """Rewrite ``path`` with ``doc`` in the file's own escaping style.

    The dataset mixes two plain indent-2 styles: the hand-scribed files escape
    non-ASCII (``\\u2013``) and ``hvsim-data author`` writes raw UTF-8. A tool that
    rewrites a file to fill one field must not flip every other line, so keep
    whichever ``ensure_ascii`` setting reproduces the file as it is on disk
    (raw UTF-8 for a new or hand-laid-out file).
    """
    ascii_ = False
    if path.exists():
        raw = path.read_text()
        before = json.loads(raw)
        ascii_ = json.dumps(before, indent=2, ensure_ascii=True) + "\n" == raw and (
            json.dumps(before, indent=2, ensure_ascii=False) + "\n" != raw
        )
    path.write_text(json.dumps(doc, indent=2, ensure_ascii=ascii_) + "\n")
