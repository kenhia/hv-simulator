"""Keplerian orbit propagation — the reusable math under the body registry.

Pure functions, no service or network. ``_orbital_to_xyz`` turns a set of
Keplerian elements + a solved mean anomaly into Cartesian coordinates (in the
same length unit as the semi-major axis); it places planets around stars and
moons around planets for every system in the artifact.

Algorithm per the JPL approximate-positions note
(https://ssd.jpl.nasa.gov/planets/approx_pos.html). Times are treated as UTC;
TDB-UTC (~69 s in 2026) is ~1e-5 AU, negligible here.
"""

from __future__ import annotations

import math
from datetime import UTC, datetime

# 1 astronomical unit in metres (IAU 2012 definition).
AU_M = 1.495978707e11

_J2000_JD = 2451545.0
_DAYS_PER_CENTURY = 36525.0
_UNIX_EPOCH_JD = 2440587.5


def julian_date(when: datetime) -> float:
    """Julian Date for an instant (naive datetimes are assumed to be UTC)."""
    if when.tzinfo is None:
        when = when.replace(tzinfo=UTC)
    return when.timestamp() / 86400.0 + _UNIX_EPOCH_JD


def days_since_j2000(when: datetime) -> float:
    return julian_date(when) - _J2000_JD


def centuries_since_j2000(when: datetime) -> float:
    return days_since_j2000(when) / _DAYS_PER_CENTURY


def _solve_kepler(mean_anomaly: float, e: float) -> float:
    """Solve M = E - e·sin E for the eccentric anomaly E (radians) via Newton."""
    e_anom = mean_anomaly if e < 0.8 else math.pi
    for _ in range(64):
        delta = (e_anom - e * math.sin(e_anom) - mean_anomaly) / (1.0 - e * math.cos(e_anom))
        e_anom -= delta
        if abs(delta) < 1e-13:
            break
    return e_anom


def _orbital_to_xyz(
    a: float,
    e: float,
    incl: float,
    arg_peri: float,
    node: float,
    mean_anom: float,
) -> tuple[float, float, float]:
    """Cartesian position from Keplerian elements (radians; output in units of ``a``)."""
    e_anom = _solve_kepler(mean_anom, e)
    x_orb = a * (math.cos(e_anom) - e)
    y_orb = a * math.sqrt(1.0 - e * e) * math.sin(e_anom)

    cw, sw = math.cos(arg_peri), math.sin(arg_peri)
    co, so = math.cos(node), math.sin(node)
    ci, si = math.cos(incl), math.sin(incl)

    x = (cw * co - sw * so * ci) * x_orb + (-sw * co - cw * so * ci) * y_orb
    y = (cw * so + sw * co * ci) * x_orb + (-sw * so + cw * co * ci) * y_orb
    z = (sw * si) * x_orb + (cw * si) * y_orb
    return (x, y, z)
