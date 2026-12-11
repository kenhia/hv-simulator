"""Fabricate a galactic coordinate frame for the built systems.

Canon gives only qualitative bearings ("512 ly to the galactic north of Sol"),
never absolute coordinates. We define a frame -- **Sol at the origin, +Z galactic
north, +X galactic east** -- and place each system from its
``location`` (distance_ly + direction + reference), resolving reference chains
(Sol -> Manticore -> ...). All `canon:false`; deterministic; first-pass and
hand-tunable later. Writes a `coordinates` block into `data/systems/*.json`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import pathlib

# Galactic compass -> unit axis. +Z north, +X east (Y reserved for future use).
_AXIS = {
    "north": (0.0, 0.0, 1.0),
    "south": (0.0, 0.0, -1.0),
    "east": (1.0, 0.0, 0.0),
    "west": (-1.0, 0.0, 0.0),
}

# Artistic license (canon:false): canon gives only a coarse compass bearing, so we
# treat each cardinal as a wedge and spread systems within it. "Galactic north" =
# anywhere in the NW-NE arc about due north. Without this every pure-cardinal
# system lands on one axis (X=0 for north) and the galaxy map renders as a vertical
# column. The offset is a pure in-plane (X-Z) rotation, so canon distance is
# preserved and Y stays reserved (~0).
#
# The deflection magnitude is bounded to [_ARC_MIN, _ARC_MAX]: a >=3 deg floor so no
# system ever sits ~on the cardinal (looks unplaced), capped at 22.5 deg (half the
# 90 deg NW-NE wedge). Per Ken's #79 note: vary it per system and never repeat a
# constant angle (a fixed repeated offset looks as unnatural as all-90 deg). A new
# system stores its chosen deflection (`location.bearing_offset_deg`, random at
# incorporation, then frozen for stable coords); absent that, a stable per-id hash
# is the fallback (still varied + floored, reproducible across runs).
_ARC_MIN_DEG = 3.0
_ARC_MAX_DEG = 22.5


def _jitter_rad(system_id: str) -> float:
    """Fallback in-plane bearing deflection for a system with no stored offset.

    Stable hash of the id (not Python's per-process-salted ``hash()``) -> a signed
    magnitude in [3 deg, 22.5 deg], so it is varied per system, never ~on-axis, and
    reproducible across runs. Independent hash slices drive sign and magnitude.
    """
    h = int(hashlib.sha256(system_id.encode()).hexdigest()[:16], 16)
    mag_frac = (h & 0xFFFFFFFF) / 0xFFFFFFFF  # [0, 1]
    sign = -1.0 if (h >> 32) & 1 else 1.0
    mag = _ARC_MIN_DEG + mag_frac * (_ARC_MAX_DEG - _ARC_MIN_DEG)
    return math.radians(sign * mag)


def _deflection_rad(system_id: str, loc: dict) -> float:
    """The system's in-plane deflection: a stored ``bearing_offset_deg`` (the random-
    at-incorporation pick, frozen in data) if present, else the floored hash; plus an
    optional additive ``bearing_nudge_deg`` hand-tune. Both canon:false, +CCW."""
    base = loc.get("bearing_offset_deg")
    theta = math.radians(float(base)) if base is not None else _jitter_rad(system_id)
    return theta + math.radians(float(loc.get("bearing_nudge_deg") or 0.0))


def _rotate_in_plane(unit: tuple[float, float, float], theta: float) -> tuple[float, float, float]:
    """Rotate a unit vector by ``theta`` in the galactic plane (about the Y axis)."""
    x, y, z = unit
    c, s = math.cos(theta), math.sin(theta)
    return (x * c - z * s, y, x * s + z * c)


# Words a direction may carry that name no axis ("galactic north-east").
_NOISE = {"galactic", "of", "the", "to", "and"}
# Single-word intercardinals ("Galactic Northwest" is how the wormhole data writes it).
_COMPOUND = {
    "northeast": ("north", "east"),
    "northwest": ("north", "west"),
    "southeast": ("south", "east"),
    "southwest": ("south", "west"),
}


class FrameError(ValueError):
    """The frame could not be solved; ``problems`` names every offending system."""

    def __init__(self, problems: list[str]) -> None:
        super().__init__("; ".join(problems))
        self.problems = problems


def _direction_unit(direction: str) -> tuple[float, float, float]:
    """Sum the compass tokens in a direction string and normalise.

    An unrecognised word ("spinward") or a direction that cancels out is an error,
    not a silent default to north (T5).
    """
    x = y = z = 0.0
    for token in direction.replace("-", " ").replace("_", " ").lower().split():
        if token in _NOISE:
            continue
        for word in _COMPOUND.get(token, (token,)):
            if word not in _AXIS:
                raise ValueError(f"unrecognised direction word {token!r} in {direction!r}")
            ax, ay, az = _AXIS[word]
            x, y, z = x + ax, y + ay, z + az
    mag = math.sqrt(x * x + y * y + z * z)
    if mag == 0.0:
        raise ValueError(f"direction {direction!r} names no bearing")
    return (x / mag, y / mag, z / mag)


def solve_frame(systems: dict[str, dict]) -> dict[str, tuple[float, float, float]]:
    """Resolve each system's XYZ (ly) from distance+direction+reference chains.

    Raises :class:`FrameError` naming every system that cannot be placed: no
    ``location``, no distance, a bad direction, or a reference that never
    resolves. Nothing is defaulted to Sol (T6).
    """
    positions: dict[str, tuple[float, float, float]] = {"sol": (0.0, 0.0, 0.0)}
    problems: list[str] = []
    pending: dict[str, dict] = {}
    for sid, loc in systems.items():
        if not loc:
            problems.append(f"{sid}: no location (distance_ly + direction + reference)")
        elif loc.get("distance_ly") is None:
            problems.append(f"{sid}: location has no distance_ly")
        else:
            pending[sid] = loc
    # Fixed-point: place a system once its reference is placed.
    progress = True
    while pending and progress:
        progress = False
        for sid, loc in list(pending.items()):
            ref = (loc.get("reference") or "Sol").lower()
            if ref not in positions:
                continue
            del pending[sid]
            progress = True
            # Deflect the placement about its reference within the bearing arc
            # (stored per-system offset or floored hash, + optional nudge); see
            # _deflection_rad. A pure in-plane rotation, so canon distance holds.
            try:
                unit = _direction_unit(loc.get("direction") or "")
            except ValueError as e:
                problems.append(f"{sid}: {e}")
                continue
            ux, uy, uz = _rotate_in_plane(unit, _deflection_rad(sid, loc))
            dist = float(loc["distance_ly"])
            rx, ry, rz = positions[ref]
            positions[sid] = (rx + ux * dist, ry + uy * dist, rz + uz * dist)
    for sid, loc in pending.items():
        problems.append(f"{sid}: reference {loc.get('reference')!r} is not a placeable system")
    if problems:
        raise FrameError(problems)
    return positions


def _coordinates(pos: tuple[float, float, float], ref: str) -> dict:
    return {
        "canon": False,
        "frame": "sol-galactic-north",
        "x_ly": round(pos[0], 3),
        "y_ly": round(pos[1], 3),
        "z_ly": round(pos[2], 3),
        "notes": (
            "Fabricated (canon:false) from canon distance+bearing relative to "
            f"{ref}; Sol origin, +Z galactic north, +X galactic east."
        ),
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="hvsim-data frame")
    parser.add_argument("--data", required=True, help="path to the data/ directory")
    parser.add_argument(
        "--check",
        action="store_true",
        help="write nothing; exit 1 if any stored coordinates are missing or stale",
    )
    args = parser.parse_args(argv)

    systems_dir = pathlib.Path(args.data) / "systems"
    docs = {p: json.loads(p.read_text()) for p in sorted(systems_dir.glob("*.json"))}
    locs = {doc["id"]: (doc.get("location") or {}) for doc in docs.values()}

    try:
        positions = solve_frame(locs)
    except FrameError as e:
        print(f"frame FAILED ({len(e.problems)} system(s) cannot be placed):")
        for p in e.problems:
            print(f"  - {p}")
        return 1

    stale: list[str] = []
    for path, doc in docs.items():
        pos = positions[doc["id"]]
        ref = (doc.get("location") or {}).get("reference") or "Sol"
        coords = _coordinates(pos, ref)
        if doc.get("coordinates") == coords:
            continue
        stale.append(doc["id"])
        if not args.check:
            doc["coordinates"] = coords
            path.write_text(json.dumps(doc, indent=2) + "\n")
            print(f"  {doc['id']:24} ({pos[0]:+.1f}, {pos[1]:+.1f}, {pos[2]:+.1f}) ly")
    if args.check:
        if stale:
            print(f"frame FAILED: stale coordinates for {', '.join(stale)} (run `just frame`)")
            return 1
        print("frame OK")
        return 0
    print(f"placed {len(positions) - 1} systems in the Sol-galactic frame ({len(stale)} updated)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
