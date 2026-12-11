"""The golden-state dump — the port-parity harness (korg #5282, spec §13 slice 3).

For a fixed matrix of filed routes (one-shot, repeating, hyper, wormhole,
multi-leg) and sample instants, write the compiled segments and ``state(T)`` from
the **real compiled artifact** to a JSON golden file. The Python test suite asserts
the engine still reproduces it (``tests/test_golden.py``), and a second engine
(the Rust port) is verified by comparing against the same file.

Times are **i64 microseconds since the Unix epoch** (spec §2.1), so they compare
exactly. Positions and velocities are SI floats and compare with a tolerance.

Every case carries ``parity``:

- ``"exact"`` — kinematics, ephemeris, routing and junction-free routes. A second
  engine must reproduce these.
- ``"intended-break"`` — anything whose timing depends on a junction queue. The
  event-model engine replaces both the per-ship phantom draw (spec §6.6, queue
  depth) and the filing-order reservation calendar (spec §6.2, fairness), so these
  are recorded for information and a difference there is not a regression.

Regenerate after any change to ``data/`` or the engine's physics::

    just golden
"""

from __future__ import annotations

import json
import math
import os
import sys
from dataclasses import dataclass
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Any

from hvsim.kinematics import Vec3
from hvsim.route import (
    REPEATING_ROUTE_SCHEMA,
    CompiledRoute,
    compile_route,
    compiled_at,
    plan_route,
    resolve_fleet,
    simulation_for_route,
    to_filed,
)
from hvsim.universe import Universe, body_positions, resolve_position

GOLDEN_SCHEMA = "hvsim.golden-state/v1"
EPOCH = datetime(2026, 12, 1, tzinfo=UTC)  # inside the JPL 1800-2050 element span
INTENDED_BREAK = "junction queue depth (spec §6.6) and filing-order fairness (spec §6.2)"

# Ships by artifact id: a fast battlecruiser and a slow freighter (different bands).
NIKE = "hms-nike-bc-562"
STARHAULER = "cms-starhauler"


def us(when: datetime) -> int:
    """Microseconds since the Unix epoch (spec §2.1), exact for an aware datetime."""
    delta = when - datetime(1970, 1, 1, tzinfo=UTC)
    return (delta.days * 86400 + delta.seconds) * 1_000_000 + delta.microseconds


def _vec(v: Vec3 | None) -> list[float] | None:
    return None if v is None else [v.x, v.y, v.z]


def _leg(mode: str, system: str, body: str | None, layover_s: float = 0.0) -> dict:
    return {"mode": mode, "to_system": system, "to_body": body, "layover_s": layover_s}


@dataclass(frozen=True)
class Case:
    name: str
    ship: str  # artifact ship id
    doc: dict  # the filed document, ship resolved to a transponder at build time
    samples: int = 9  # evenly spaced state samples across the route (inclusive ends)


def _one_shot(
    name: str, ship: str, origin: tuple[str, str], legs: list[dict], depart: datetime
) -> Case:
    doc = {
        "schema": "hvsim.filed-route/v1",
        "origin": {"system": origin[0], "body": origin[1]},
        "depart_at": depart.isoformat(),
        "legs": legs,
    }
    return Case(name, ship, doc)


def _repeating(name: str, ship: str, origin: tuple[str, str], legs: list[dict]) -> Case:
    doc = {
        "schema": REPEATING_ROUTE_SCHEMA,
        "origin": {"system": origin[0], "body": origin[1]},
        "start_at": EPOCH.isoformat(),
        "legs": [{k: v for k, v in lg.items() if k != "layover_s"} for lg in legs],
        "repeat": {
            "layovers": [{"min_s": 3600.0, "max_s": 14400.0} for _ in legs],
            "cycles": None,
            "seed": 7,
            "rules": [],
        },
    }
    return Case(name, ship, doc, samples=13)


CASES: list[Case] = [
    _one_shot(
        "sol-nspace-earth-saturn",
        NIKE,
        ("sol", "earth"),
        [_leg("nspace", "sol", "saturn")],
        EPOCH,
    ),
    _one_shot(
        "sol-nspace-titan-station-multi",
        STARHAULER,
        ("sol", "sol:earth"),
        [_leg("nspace", "sol", "mars", 7200.0), _leg("nspace", "sol", "titan-station")],
        EPOCH,
    ),
    _one_shot(
        "manticore-nspace-sphinx-gryphon",
        STARHAULER,
        ("manticore", "manticore:sphinx"),
        [_leg("nspace", "manticore", "manticore:gryphon")],
        EPOCH,
    ),
    _one_shot(
        "hyper-sol-beowulf",
        NIKE,
        ("sol", "earth"),
        [_leg("hyper", "sigma-draconis", "sigma-draconis:beowulf")],
        EPOCH,
    ),
    _one_shot(
        "hyper-multi-haven-grayson-masada",
        STARHAULER,
        ("haven", "haven:haven"),
        [
            _leg("hyper", "yeltsins-star", "yeltsins-star:grayson", 86400.0),
            _leg("hyper", "endicott", "endicott:masada"),
        ],
        EPOCH + timedelta(hours=5),
    ),
    _one_shot(
        "wormhole-canonical-sol-beowulf-manticore-grayson",
        NIKE,
        ("sol", "earth"),
        [
            _leg("hyper", "sigma-draconis", None),
            _leg("wormhole", "manticore", None),
            _leg("hyper", "yeltsins-star", "yeltsins-star:grayson"),
        ],
        EPOCH,
    ),
    _one_shot(
        "wormhole-host-originating-manticore-basilisk",
        STARHAULER,
        ("manticore", "manticore:manticore"),
        [_leg("wormhole", "basilisk", None), _leg("nspace", "basilisk", "basilisk:medusa")],
        EPOCH + timedelta(minutes=17),
    ),
    _repeating(
        "repeating-sol-earth-mars",
        STARHAULER,
        ("sol", "earth"),
        [_leg("nspace", "sol", "mars"), _leg("nspace", "sol", "earth")],
    ),
    _repeating(
        "repeating-hyper-manticore-grayson",
        NIKE,
        ("manticore", "manticore:manticore"),
        [
            _leg("hyper", "yeltsins-star", "yeltsins-star:grayson"),
            _leg("hyper", "manticore", "manticore:manticore"),
        ],
    ),
]

# Route-finding parity: (ship, origin system, origin body, dest system, dest body).
PLANS: list[tuple[str, str, str, str, str]] = [
    (NIKE, "sol", "earth", "yeltsins-star", "yeltsins-star:grayson"),
    (STARHAULER, "sol", "earth", "basilisk", "basilisk:medusa"),
    (NIKE, "haven", "haven:haven", "new-berlin", "new-berlin:potsdam"),
    (STARHAULER, "erewhon", "erewhon:erewhon", "trevors-star", "trevors-star:san-martin"),
]

# Ephemeris parity: every placeable body in these systems at these instants.
EPHEMERIS_SYSTEMS = ["sol", "manticore", "gregor", "sigma-draconis"]
EPHEMERIS_TIMES = [EPOCH, EPOCH + timedelta(days=100, hours=3), EPOCH + timedelta(days=3650)]
SOL_BODIES = [
    "mercury",
    "venus",
    "earth",
    "mars",
    "jupiter",
    "saturn",
    "uranus",
    "neptune",
    "titan",
    "titan-station",
]


def _segment(s: Any) -> dict:
    return {
        "seq": s.seq,
        "kind": s.kind,
        "t_start_us": us(s.t_start),
        "t_end_us": None if s.t_end is None else us(s.t_end),
        "system": s.system,
        "body": s.body,
        "from_system": s.from_system,
        "to_system": s.to_system,
        "junction": s.junction,
        "band": None if s.band is None else s.band.get("name"),
    }


def _state(st: Any) -> dict:
    return {
        "t_us": us(st.when),
        "phase": st.phase,
        "segment_seq": st.segment_seq,
        "system": st.system,
        "frame": st.frame,
        "eta_us": None if st.eta is None else us(st.eta),
        "queue_position": st.queue_position,
        "position_m": _vec(st.position),
        "velocity_m_s": _vec(st.velocity),
        "acceleration_m_s2": st.acceleration_m_s2,
    }


def _has_junction(compiled: CompiledRoute) -> bool:
    return any(s.kind == "wormhole_queue" for s in compiled.segments)


def _resolved(compiled: CompiledRoute, u: Universe, key: str) -> CompiledRoute:
    return resolve_fleet([(compiled, key)], u)[0]


def _case(u: Universe, case: Case) -> dict:
    tp = u.transponder(case.ship)
    if tp is None:
        raise ValueError(f"unknown ship {case.ship!r}")
    doc = {**case.doc, "ship": tp}
    repeating = doc["schema"] == REPEATING_ROUTE_SCHEMA
    start = datetime.fromisoformat(doc.get("start_at") or doc["depart_at"])

    first = _resolved(compiled_at(doc, u, start).compiled, u, tp)
    if repeating:
        # Sample three cycles' worth: the span of cycle 0, three times over.
        span = (first.arrival - first.depart_at) * 3
    else:
        span = first.arrival - first.depart_at
    lead = timedelta(minutes=30)  # one predeparture sample before, one arrived after
    times = [start - lead] + [start + span * i / (case.samples - 1) for i in range(case.samples)]
    times.append(start + span + lead)

    states, cycles_seen, crosses = [], {}, _has_junction(first)
    for when in times:
        active = compiled_at(doc, u, when)
        compiled = _resolved(active.compiled, u, tp)
        crosses = crosses or _has_junction(compiled)
        if active.cycle is not None:
            cycles_seen.setdefault(active.cycle, [_segment(s) for s in compiled.segments])
        st = simulation_for_route(compiled, u).state(when)
        states.append({**_state(st), "cycle": active.cycle})

    out: dict[str, Any] = {
        "name": case.name,
        "parity": "intended-break" if crosses else "exact",
        "filed": doc,
        "depart_us": us(first.depart_at),
        "arrival_us": us(first.arrival),
        "final_system": first.final_system,
        "final_body": first.final_body,
        "segments": [_segment(s) for s in first.segments],
        "states": states,
    }
    if crosses:
        out["intended_break"] = INTENDED_BREAK
    if repeating:
        out["cycle_segments"] = {str(k): v for k, v in sorted(cycles_seen.items())}
    return out


def _fairness(u: Universe) -> dict:
    """Two real ships through the Manticore Junction, filed in a fixed order.

    Records how the reservation calendar interleaves them. An intended break: the
    event-model engine orders by comm-range arrival (spec §6.2), not by filing.
    """
    legs = [_leg("wormhole", "basilisk", None)]
    docs = [
        (NIKE, EPOCH),
        (STARHAULER, EPOCH + timedelta(minutes=3)),
    ]
    items, filed_at = [], {}
    for i, (ship, depart) in enumerate(docs):
        tp = u.transponder(ship) or ship
        doc = {
            "schema": "hvsim.filed-route/v1",
            "ship": tp,
            "origin": {"system": "manticore", "body": "manticore:manticore"},
            "depart_at": depart.isoformat(),
            "legs": legs,
        }
        items.append((compiled_at(doc, u, depart).compiled, tp))
        filed_at[tp] = EPOCH + timedelta(seconds=i)
    resolved = resolve_fleet(items, u, filed_at=filed_at)
    return {
        "name": "fleet-fairness-manticore-junction",
        "parity": "intended-break",
        "intended_break": INTENDED_BREAK,
        "ships": [
            {"transponder": key, "segments": [_segment(s) for s in c.segments]}
            for c, (_, key) in zip(resolved, items, strict=True)
        ],
    }


def _plans(u: Universe) -> list[dict]:
    out = []
    for ship, osys, obody, dsys, dbody in PLANS:
        route = plan_route(u, ship, osys, obody, dsys, dbody, EPOCH)
        tp = u.transponder(ship) or ship
        # Every plan must compile -- a finder that routes through an unplaced
        # system produces a plan the compiler then rejects.
        compiled = _resolved(compile_route(route, u), u, tp)
        crosses = _has_junction(compiled)
        entry = {
            "ship": tp,
            "from": [osys, obody],
            "to": [dsys, dbody],
            "parity": "intended-break" if crosses else "exact",
            "filed": to_filed(route, tp),
            "arrival_us": us(compiled.arrival),
        }
        if crosses:
            # The legs are routing (exact); only the arrival carries the queue.
            entry["intended_break"] = "arrival_us only: " + INTENDED_BREAK
        out.append(entry)
    return out


def _ephemeris(u: Universe) -> list[dict]:
    out = []
    for when in EPHEMERIS_TIMES:
        for system in EPHEMERIS_SYSTEMS:
            if system == "sol":
                bodies = {b: resolve_position(u, "sol", b, when) for b in SOL_BODIES}
            else:
                bodies = dict(body_positions(u, system, when))
            out.append(
                {
                    "t_us": us(when),
                    "system": system,
                    "parity": "exact",
                    "bodies": {k: _vec(v) for k, v in sorted(bodies.items())},
                }
            )
    return out


def build(u: Universe) -> dict:
    """The whole golden document for artifact ``u``."""
    return {
        "schema": GOLDEN_SCHEMA,
        "contract": u.contract_version(),
        "time_unit": "microseconds since 1970-01-01T00:00:00Z (spec §2.1)",
        "length_unit": "metres; velocity m/s; acceleration m/s^2",
        "intended_breaks": INTENDED_BREAK,
        "ephemeris": _ephemeris(u),
        "plans": _plans(u),
        "routes": [_case(u, c) for c in CASES],
        "fleet": [_fairness(u)],
    }


def default_artifact() -> str:
    return os.environ.get("HVSIM_UNIVERSE_DB") or str(
        Path(__file__).resolve().parents[3] / "build" / "universe.db"
    )


def default_golden() -> Path:
    return Path(__file__).resolve().parents[2] / "tests" / "golden" / "parity.json"


def compare(expected: Any, actual: Any, path: str = "$") -> list[str]:
    """Every difference between two golden documents, as ``path: why`` lines.

    Integers (microsecond times, counts) and strings compare exactly; floats
    (SI positions, velocities) with ``rel 1e-9`` / ``abs 1e-6``.
    """
    if isinstance(expected, dict) and isinstance(actual, dict):
        out = []
        for k in sorted(set(expected) | set(actual)):
            if k not in actual:
                out.append(f"{path}.{k}: missing")
            elif k not in expected:
                out.append(f"{path}.{k}: unexpected")
            else:
                out += compare(expected[k], actual[k], f"{path}.{k}")
        return out
    if isinstance(expected, list) and isinstance(actual, list):
        if len(expected) != len(actual):
            return [f"{path}: length {len(expected)} != {len(actual)}"]
        out = []
        for i, (e, a) in enumerate(zip(expected, actual, strict=True)):
            out += compare(e, a, f"{path}[{i}]")
        return out
    if isinstance(expected, float) or isinstance(actual, float):
        if (
            isinstance(expected, (int, float))
            and isinstance(actual, (int, float))
            and not isinstance(expected, bool)
            and math.isclose(expected, actual, rel_tol=1e-9, abs_tol=1e-6)
        ):
            return []
        return [f"{path}: {expected!r} != {actual!r}"]
    return [] if expected == actual else [f"{path}: {expected!r} != {actual!r}"]


def main(argv: list[str] | None = None) -> int:
    """``golden-dump [artifact] [out]`` — regenerate the golden file."""
    args = argv if argv is not None else sys.argv[1:]
    db = args[0] if args else default_artifact()
    out = Path(args[1]) if len(args) > 1 else default_golden()
    doc = build(Universe.open(db))
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(doc, indent=1, sort_keys=True) + "\n")
    print(f"wrote {out} ({len(doc['routes'])} routes, {len(doc['ephemeris'])} ephemeris rows)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
