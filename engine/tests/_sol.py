"""Sol body positions from the real compiled artifact, for module-level test helpers.

Sol's JPL elements live in the universe artifact since Sprint 044; tests that need
a real moving planet read it from there (``build/universe.db``, built by
``just artifact``). Fixtures cannot be called at module level, hence this helper.
"""

from __future__ import annotations

from datetime import datetime
from functools import cache
from pathlib import Path

import pytest

from hvsim.golden import default_artifact
from hvsim.kinematics import Vec3
from hvsim.universe import Universe, resolve_position

SOL_PLANETS = ("mercury", "venus", "earth", "mars", "jupiter", "saturn", "uranus", "neptune")


@cache
def _universe() -> Universe:
    path = Path(default_artifact())
    if not path.exists():
        pytest.fail(f"no compiled artifact at {path}: run `just artifact` (part of `just check`)")
    return Universe.open(str(path))


def sol_position(body: str, when: datetime) -> Vec3:
    """Heliocentric ecliptic-J2000 position (m) of a Sol body; raises on an unknown one."""
    p = resolve_position(_universe(), "sol", body, when)
    if p is None:
        raise ValueError(f"unknown body {body!r}")
    return p
