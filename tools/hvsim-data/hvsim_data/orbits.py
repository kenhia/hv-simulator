"""Fill first-pass Keplerian orbits for Honorverse system bodies.

Canon fixes planet *order* but almost no *geometry*, so we fabricate plausible
in-system orbits (all `canon: false`, `determined: true`) so the engine can place
bodies. Where canon gives an anchor -- a planet's `orbit_anchor` in the system
file, e.g. Manticore's 1.73 T-year period or Grayson's 13.5 light-minutes -- the
star's other planets are spaced geometrically from it.

**Fill-only.** A planet whose orbit is already `determined` is never touched:
canon orbits and hand-tuned ones survive every run (T3). Only a planet with no
orbit, or one marked `determined: false`, is filled. `--check` reports what a
run *would* fill and exits 1 if anything is missing, so the gate can catch a
system that was authored without its orbits being derived.

Planets only this pass (moons stay undetermined). Deterministic.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import pathlib

from hvsim_data.dataset import write_json_like

AU_M = 1.495978707e11
LMIN_M = 1.798754748e10

# Fabricated main-sequence mass (M_sun) by spectral class, for stars canon leaves
# without a mass. Coarse; flagged via the orbit canon=false downstream.
_CLASS_MASS = {"O": 16, "B": 4, "A": 1.7, "F": 1.3, "G": 1.0, "K": 0.75, "M": 0.4}

_RATIO = 1.6  # geometric spacing between successive planet orbits (Titius-Bode-ish)
_BASE_INNER_AU = 0.4  # innermost-planet fallback when a star's set has no anchor


def _star_mass(star: dict) -> float:
    if star.get("mass_solar"):
        return float(star["mass_solar"])
    cls = (star.get("spectral_type") or "G")[0].upper()
    return _CLASS_MASS.get(cls, 1.0)


def _a_from_period(period_yr: float, mass_solar: float) -> float:
    return (mass_solar * period_yr * period_yr) ** (1.0 / 3.0)


def _period_days(a_au: float, mass_solar: float) -> float:
    return 365.25 * math.sqrt(a_au**3 / mass_solar)


def _anchor_a_au(anchor: dict, mass_solar: float) -> float:
    """Semi-major axis (AU) from a body's `orbit_anchor` (period_yr or a_lmin)."""
    if anchor.get("period_yr") is not None:
        return _a_from_period(float(anchor["period_yr"]), mass_solar)
    if anchor.get("a_lmin") is not None:
        return float(anchor["a_lmin"]) * LMIN_M / AU_M
    raise ValueError(f"orbit_anchor needs period_yr or a_lmin, got {anchor!r}")


def _needs_orbit(body: dict) -> bool:
    return not (body.get("orbit") or {}).get("determined")


def _indices(planets: list[dict]) -> dict[str, int]:
    """Orbit index per planet id. An authored `orbit_index` wins; a planet without
    one takes the next free index after the authored ones, in file order -- never
    a shared index 1 (T4)."""
    explicit = [p["orbit_index"] for p in planets if p.get("orbit_index") is not None]
    nxt = max(explicit, default=0) + 1
    out: dict[str, int] = {}
    for p in planets:
        if p.get("orbit_index") is not None:
            out[p["id"]] = int(p["orbit_index"])
        else:
            out[p["id"]] = nxt
            nxt += 1
    return out


def _derive_system(doc: dict, *, dry_run: bool = False) -> list[str]:
    """Fill missing planet orbits in one system doc. Returns the ids filled (or,
    with ``dry_run``, the ids that would be)."""
    sys_id = doc["id"]
    stars = {s["id"]: s for s in doc.get("stars", [])}
    filled: list[str] = []

    by_star: dict[str, list[dict]] = {}
    for body in doc.get("bodies", []):
        if body.get("type") == "planet":
            by_star.setdefault(body.get("parent_star", ""), []).append(body)

    for star_id, planets in by_star.items():
        idx = _indices(planets)
        mass = _star_mass(stars.get(star_id, {}))

        # Establish the a-scale: anchor if this star's set has one, else fallback.
        anchor_idx = anchor_a = None
        for p in planets:
            if p.get("orbit_anchor"):
                anchor_idx = idx[p["id"]]
                anchor_a = _anchor_a_au(p["orbit_anchor"], mass)
                break

        for p in planets:
            if not _needs_orbit(p):
                continue
            filled.append(p["id"])
            if dry_run:
                continue
            i = idx[p["id"]]
            if anchor_a is not None and anchor_idx is not None:
                a_au = anchor_a * (_RATIO ** (i - anchor_idx))
            else:
                a_au = _BASE_INNER_AU * (_RATIO ** (i - 1))

            # Deterministic, gently varied non-circular/inclined placement + phase.
            e = round(0.01 + 0.005 * (i % 4), 4)
            i_deg = round(0.4 * (i % 5), 3)
            long_node = float((i * 53) % 360)
            long_peri = float((i * 97) % 360)
            seed = hashlib.md5(f"{sys_id}:{p['id']}".encode()).hexdigest()  # stable phase
            l_deg = float(int(seed, 16) % 360)

            p["orbit"] = {
                "canon": False,
                "determined": True,
                "a_au": round(a_au, 6),
                "e": e,
                "i_deg": i_deg,
                "L_deg": round(l_deg, 3),
                "long_peri_deg": long_peri,
                "long_node_deg": long_node,
                "period_days": round(_period_days(a_au, mass), 3),
                "notes": (
                    "Fabricated by orbit-derive (canon:false): "
                    + (
                        "anchored on canon distance/period; "
                        if p.get("orbit_anchor")
                        else "geometric spacing; "
                    )
                    + f"star mass {mass} M_sun"
                    + (
                        ""
                        if stars.get(star_id, {}).get("mass_solar")
                        else " (mass fabricated from spectral class)"
                    )
                    + "."
                ),
            }
    return filled


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="hvsim-data orbits")
    parser.add_argument("--data", required=True, help="path to the data/ directory")
    parser.add_argument(
        "--check",
        action="store_true",
        help="write nothing; exit 1 if any planet still lacks a determined orbit",
    )
    args = parser.parse_args(argv)

    systems_dir = pathlib.Path(args.data) / "systems"
    total = 0
    for path in sorted(systems_dir.glob("*.json")):
        doc = json.loads(path.read_text())
        ids = _derive_system(doc, dry_run=args.check)
        if not ids:
            continue
        total += len(ids)
        if args.check:
            print(f"  {path.name}: no determined orbit for {', '.join(ids)}")
        else:
            write_json_like(path, doc)
            print(f"  {path.name}: filled {', '.join(ids)}")
    if args.check:
        if total:
            print(f"orbits FAILED: {total} planet(s) need `just derive-orbits`")
            return 1
        print("orbits OK")
        return 0
    print(f"filled {total} planet orbit(s); determined orbits left untouched")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
