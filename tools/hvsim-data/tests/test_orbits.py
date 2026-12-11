"""Orbit-derivation: Kepler helpers + the per-system fill honor anchors."""

from __future__ import annotations

import pytest

from hvsim_data.orbits import _a_from_period, _derive_system, _period_days


def test_kepler_roundtrip() -> None:
    a = _a_from_period(1.73, 1.12)  # Manticore: 1.73 T-yr around a 1.12 M_sun star
    p_days = _period_days(a, 1.12)
    assert p_days / 365.25 == pytest.approx(1.73, rel=1e-6)


def test_manticore_anchor_in_system_doc() -> None:
    doc = {
        "id": "manticore",
        "stars": [{"id": "manticore-a", "spectral_type": "G0", "mass_solar": 1.12}],
        "bodies": [
            {
                "id": "manticore",
                "type": "planet",
                "parent_star": "manticore-a",
                "orbit_index": 3,
                "orbit_anchor": {"canon": True, "period_yr": 1.73},
                "orbit": {"determined": False},
            },
            {
                "id": "sphinx",
                "type": "planet",
                "parent_star": "manticore-a",
                "orbit_index": 4,
                "orbit": {"determined": False},
            },
        ],
    }
    assert _derive_system(doc) == ["manticore", "sphinx"]
    manticore = next(b for b in doc["bodies"] if b["id"] == "manticore")
    o = manticore["orbit"]
    assert o["determined"] is True and o["canon"] is False
    assert o["period_days"] / 365.25 == pytest.approx(1.73, rel=1e-3)
    # Outer planet sits farther out than the anchor.
    sphinx = next(b for b in doc["bodies"] if b["id"] == "sphinx")
    assert sphinx["orbit"]["a_au"] > o["a_au"]


def test_fabricates_mass_when_missing() -> None:
    doc = {
        "id": "x",
        "stars": [{"id": "x-a", "spectral_type": "F6", "mass_solar": None}],
        "bodies": [
            {
                "id": "p",
                "type": "planet",
                "parent_star": "x-a",
                "orbit_index": 1,
                "orbit": {"determined": False},
            },
        ],
    }
    assert _derive_system(doc) == ["p"]
    assert doc["bodies"][0]["orbit"]["a_au"] > 0


def _planet(pid: str, idx: int | None, orbit: dict | None = None) -> dict:
    b = {"id": pid, "type": "planet", "parent_star": "s-a", "orbit_index": idx}
    if orbit is not None:
        b["orbit"] = orbit
    return b


def test_fill_only_leaves_determined_orbits_alone() -> None:
    """T3: a canon or hand-tuned orbit survives a run; only missing ones fill."""
    tuned = {"canon": True, "determined": True, "a_au": 9.99, "e": 0.0}
    doc = {
        "id": "s",
        "stars": [{"id": "s-a", "spectral_type": "G2", "mass_solar": 1.0}],
        "bodies": [_planet("a", 1, dict(tuned)), _planet("b", 2)],
    }
    assert _derive_system(doc) == ["b"]
    assert doc["bodies"][0]["orbit"] == tuned
    # A second run fills nothing (idempotent).
    assert _derive_system(doc) == []


def test_dry_run_reports_without_writing() -> None:
    doc = {
        "id": "s",
        "stars": [{"id": "s-a", "spectral_type": "G2"}],
        "bodies": [_planet("a", 1)],
    }
    assert _derive_system(doc, dry_run=True) == ["a"]
    assert "orbit" not in doc["bodies"][0]


def test_null_orbit_index_gets_distinct_orbits() -> None:
    """T4: planets with no orbit_index no longer all share index 1."""
    doc = {
        "id": "s",
        "stars": [{"id": "s-a", "spectral_type": "G2"}],
        "bodies": [_planet("x", None), _planet("y", None), _planet("z", 1)],
    }
    _derive_system(doc)
    a = {b["id"]: b["orbit"]["a_au"] for b in doc["bodies"]}
    assert len(set(a.values())) == 3
    # The authored index 1 stays innermost; unindexed planets follow in file order.
    assert a["z"] < a["x"] < a["y"]
