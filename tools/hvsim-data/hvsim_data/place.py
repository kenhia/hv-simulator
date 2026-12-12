"""Choose each system's placement knobs: the fan map as a soft bearing guide, plus
the out-of-plane height (Sprint 046, korg #5288).

The frame (`hvsim-data frame`) places a system from its reference by canon
distance + compass direction, deflected within the bearing arc by
``location.bearing_offset_deg`` and lifted off the plane by
``location.y_offset_ly``. This command *chooses* those two numbers and freezes
them into ``data/systems/*.json``; the frame only reads them.

Placement rule (Ken, 2026-12-10), in priority order: canon first; where canon
conflicts, the reading that fits best; small tweaks so nothing sits on a 90 deg
grid; the digitised fan map (``data/placement/fan-map.json``) as a *soft* guide.
So the map only picks the deflection *inside* the canon direction's arc
([3, 22.5] deg either side). When the map's bearing falls outside that arc the
canon direction wins, the offset is clamped to the arc's edge and the clash is
reported. Distances always come from the data, never from the map.

Fill-only by default, like ``hvsim-data orbits``: a system that already has a
value keeps it. ``--refresh`` re-derives map offsets (``bearing_source:
fan-map`` or none) but never touches one an author chose (``bearing_source:
hand``), and never re-draws a frozen Y.

``--suggest NAME --reference REF`` is the expand-galaxy helper: for a system on
the map but not yet in the data, it prints the map's distance, nearest compass
word and in-arc offset from a reference, as a starting point for the scribe.
"""

from __future__ import annotations

import argparse
import json
import math
import pathlib

from hvsim_data.dataset import write_json_like
from hvsim_data.frame import (
    _ARC_MAX_DEG,
    _ARC_MIN_DEG,
    _direction_unit,
    y_draw_existing,
    y_draw_new,
)

FAN_MAP = pathlib.Path("placement") / "fan-map.json"

# The fan map's own scale is ~6% long: it draws Manticore ~546 ly from Sol, canon
# says 512. Scaled by canon/map, the canon anchors land on their dots (Manticore 0,
# Matapan 3, Lynx 7, Basilisk 1 ly off), so the *scaled* map is the placement target
# (Sprint 053 re-fit, docs/placement-source-of-truth.md).
SCALE_ANCHOR = "manticore"
SCALE_ANCHOR_LY = 512.0


def map_scale(fan: dict[str, tuple[float, float]]) -> float:
    """canon Sol-Manticore / the map's; 1.0 when the map has no Manticore row."""
    pos = fan.get(SCALE_ANCHOR)
    return SCALE_ANCHOR_LY / math.hypot(*pos) if pos else 1.0


def map_target(fan: dict[str, tuple[float, float]], key: str) -> tuple[float, float]:
    """Where the scaled map puts ``key`` in the frame (x_ly, z_ly)."""
    k = map_scale(fan)
    x, z = fan[key]
    return (x * k, z * k)


# 8-wind compass, angle CCW from +X (east) in the X-Z plane (+Z north).
_WINDS = {
    0: "galactic east",
    45: "galactic north-east",
    90: "galactic north",
    135: "galactic north-west",
    180: "galactic west",
    225: "galactic south-west",
    270: "galactic south",
    315: "galactic south-east",
}


def load_fan_map(data_dir: pathlib.Path) -> dict[str, tuple[float, float]]:
    """Map position (x_ly, z_ly) keyed by system id where the row names one, and
    by lower-cased map name for every row."""
    path = data_dir / FAN_MAP
    if not path.exists():
        return {}
    out: dict[str, tuple[float, float]] = {}
    for row in json.loads(path.read_text())["systems"]:
        pos = (float(row["x_ly"]), float(row["z_ly"]))
        out[row["name"].lower()] = pos
        if sid := row.get("system_id"):
            out[sid] = pos
    return out


def framed_positions(docs) -> dict[str, tuple[float, float]]:
    """Framed (x_ly, z_ly) of every system document that has coordinates."""
    out: dict[str, tuple[float, float]] = {}
    for d in docs:
        if c := d.get("coordinates"):
            out[d["id"]] = (float(c["x_ly"]), float(c["z_ly"]))
    return out


def _wrap(deg: float) -> float:
    """Angle in (-180, 180]."""
    d = math.fmod(deg + 180.0, 360.0)
    return (d + 360.0 if d <= 0.0 else d) - 180.0


def bearing_deg(frm: tuple[float, float], to: tuple[float, float]) -> float:
    """In-plane bearing from ``frm`` to ``to``: degrees CCW from east (+Z north)."""
    return math.degrees(math.atan2(to[1] - frm[1], to[0] - frm[0]))


def direction_deg(direction: str) -> float:
    """The compass direction's own bearing, same convention as :func:`bearing_deg`."""
    x, _y, z = _direction_unit(direction)
    return math.degrees(math.atan2(z, x))


def in_arc_offset(map_bearing: float, direction: str) -> tuple[float, bool]:
    """The deflection from ``direction`` toward ``map_bearing``, held inside the
    bearing arc: magnitude in [3, 22.5] deg, sign kept (+CCW, the frame's sense).

    Returns ``(offset_deg, clamped)``; ``clamped`` is true when the map wanted
    more than the arc allows -- the canon direction won.
    """
    delta = _wrap(map_bearing - direction_deg(direction))
    sign = -1.0 if delta < 0 else 1.0
    mag = abs(delta)
    return round(sign * min(max(mag, _ARC_MIN_DEG), _ARC_MAX_DEG), 1), mag > _ARC_MAX_DEG


def nearest_wind(bearing: float) -> str:
    key = min(_WINDS, key=lambda a: abs(_wrap(bearing - a)))
    return _WINDS[key]


def plan(
    systems: dict[str, dict],
    fan: dict[str, tuple[float, float]],
    *,
    refresh: bool,
    y_spread: str,
    framed: dict[str, tuple[float, float]] | None = None,
) -> tuple[dict[str, dict], list[str]]:
    """Work out the knob changes. Pure: ``systems`` maps id -> location block.

    The map bearing is measured from where the reference *is* (``framed``: id ->
    framed (x_ly, z_ly)) to where the scaled map puts the system. Measuring between
    two map dots instead is how whole groups drifted: a reference that sits off its
    own dot carries every system measured from it off too (Sprint 053). A reference
    with no framed position falls back to its map dot.

    Returns ``({id: {field: value}}, [report lines])``.
    """
    framed = framed or {}
    draw = y_draw_existing if y_spread == "existing" else y_draw_new
    changes: dict[str, dict] = {}
    report: list[str] = []
    for sid, loc in sorted(systems.items()):
        if sid == "sol" or not loc:
            continue
        upd: dict = {}
        ref = (loc.get("reference") or "sol").lower()
        source = loc.get("bearing_source")
        may_set = loc.get("bearing_offset_deg") is None or (refresh and source in (None, "fan-map"))
        if may_set and sid in fan and (ref in framed or ref in fan) and loc.get("direction"):
            origin = framed[ref] if ref in framed else map_target(fan, ref)
            mb = bearing_deg(origin, map_target(fan, sid))
            off, clamped = in_arc_offset(mb, loc["direction"])
            if loc.get("bearing_offset_deg") != off or source != "fan-map":
                upd["bearing_offset_deg"] = off
                upd["bearing_source"] = "fan-map"
            note = (
                f"  CLASH: map bearing {mb:.1f} deg is outside the {loc['direction']!r} arc; "
                "canon direction kept, offset clamped"
                if clamped
                else ""
            )
            report.append(f"{sid:18} bearing {off:+6.1f} deg (map {mb:6.1f}) from {ref}{note}")
        elif sid not in fan:
            report.append(f"{sid:18} not on the fan map; bearing left as authored")
        if loc.get("y_offset_ly") is None:
            upd["y_offset_ly"] = draw(sid)
            report.append(f"{sid:18} y_offset_ly {upd['y_offset_ly']:+.2f} ly ({y_spread} spread)")
        if upd:
            changes[sid] = upd
    return changes, report


def suggest(
    fan: dict[str, tuple[float, float]],
    name: str,
    reference: str,
    framed: dict[str, tuple[float, float]] | None = None,
) -> str:
    """A starting location for ``name``: from where ``reference`` is framed (its map
    dot if it is not built) to where the scaled map puts ``name``."""
    framed = framed or {}
    key, ref = name.lower(), reference.lower()
    if key not in fan:
        raise KeyError(f"{key!r} is not on the fan map")
    if ref not in framed and ref not in fan:
        raise KeyError(f"{ref!r} is neither built nor on the fan map")
    origin = framed[ref] if ref in framed else map_target(fan, ref)
    target = map_target(fan, key)
    mb = bearing_deg(origin, target)
    wind = nearest_wind(mb)
    off, _ = in_arc_offset(mb, wind)
    dist = math.dist(origin, target)
    return (
        f"{name} from {reference} on the scaled fan map: ~{dist:.0f} ly, bearing {mb:.1f} deg\n"
        f'  location: "reference": "{ref}", "direction": "{wind}", '
        f'"bearing_offset_deg": {off}, "bearing_source": "fan-map"\n'
        "  (map distance is a prior only: use a canon distance when one exists)"
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="hvsim-data place")
    parser.add_argument("--data", required=True, help="path to the data/ directory")
    parser.add_argument("--check", action="store_true", help="write nothing; exit 1 if any change")
    parser.add_argument(
        "--refresh", action="store_true", help="re-derive map offsets (never `hand` ones)"
    )
    parser.add_argument(
        "--y-spread",
        choices=("new", "existing"),
        default="new",
        help="Y draw for systems with none: new (sd 35, +/-100; default) or existing (+/-10)",
    )
    parser.add_argument("--suggest", metavar="NAME", help="print a starting location for NAME")
    parser.add_argument("--reference", default="sol", help="reference system for --suggest")
    args = parser.parse_args(argv)

    data_dir = pathlib.Path(args.data)
    fan = load_fan_map(data_dir)
    docs = {p: json.loads(p.read_text()) for p in sorted((data_dir / "systems").glob("*.json"))}
    framed = framed_positions(docs.values())
    if args.suggest:
        try:
            print(suggest(fan, args.suggest, args.reference, framed))
        except KeyError as e:
            print(f"place: {e.args[0]}")
            return 1
        return 0

    locs = {d["id"]: (d.get("location") or {}) for d in docs.values()}
    changes, report = plan(locs, fan, refresh=args.refresh, y_spread=args.y_spread, framed=framed)
    for line in report:
        print(f"  {line}")
    if args.check:
        if changes:
            print(f"place FAILED: {len(changes)} system(s) would change: {', '.join(changes)}")
            return 1
        print("place OK")
        return 0
    for path, doc in docs.items():
        if upd := changes.get(doc["id"]):
            doc["location"].update(upd)
            write_json_like(path, doc)
    print(f"placed knobs for {len(changes)} system(s)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
