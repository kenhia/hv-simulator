"""Coordinate-frame: direction parsing + reference-chain placement."""

from __future__ import annotations

import math

import pytest

from hvsim_data.frame import (
    _ARC_MAX_DEG,
    _ARC_MIN_DEG,
    FrameError,
    _deflection_rad,
    _direction_unit,
    _jitter_rad,
    solve_frame,
    y_draw_existing,
    y_draw_new,
)


def test_direction_unit() -> None:
    assert _direction_unit("galactic north") == (0.0, 0.0, 1.0)
    x, _y, z = _direction_unit("galactic north-east")
    assert x > 0 and z > 0
    assert math.isclose(math.sqrt(x * x + z * z), 1.0, abs_tol=1e-9)  # unit


def test_reference_chain_placement() -> None:
    systems = {
        "manticore": {"distance_ly": 512, "direction": "galactic north", "reference": "Sol"},
        "yeltsins-star": {
            "distance_ly": 31,
            "direction": "galactic north-east",
            "reference": "manticore",
        },
    }
    pos = solve_frame(systems)
    # Bearing-arc jitter rotates the direction in-plane but preserves the canon
    # distance: Manticore is still 512 ly from Sol (no longer pinned to the +Z axis).
    mx, my, mz = pos["manticore"]
    assert math.isclose(math.sqrt(mx * mx + my * my + mz * mz), 512.0, abs_tol=1e-6)
    assert my != 0.0  # off the plane since Sprint 046 (hash draw: no y_offset_ly here)
    # Yeltsin's is placed off Manticore; ~31 ly from it (matches canon).
    yx, yy, yz = pos["yeltsins-star"]
    d = math.sqrt((yx - mx) ** 2 + (yy - my) ** 2 + (yz - mz) ** 2)
    assert math.isclose(d, 31.0, abs_tol=1e-6)


def test_jitter_is_deterministic_and_floored() -> None:
    # Stable across calls/processes (sha256-based, not salted hash()).
    assert _jitter_rad("manticore") == _jitter_rad("manticore")
    assert _jitter_rad("manticore") != _jitter_rad("basilisk")
    # Magnitude always in [3 deg, 22.5 deg]: varied, but never ~on the cardinal.
    lo, hi = math.radians(_ARC_MIN_DEG), math.radians(_ARC_MAX_DEG)
    for sid in (
        "sol",
        "manticore",
        "basilisk",
        "sigma-draconis",
        "trevors-star",
        "haven",
        "gregor",
    ):
        assert lo <= abs(_jitter_rad(sid)) <= hi


def test_stored_offset_overrides_hash_with_additive_nudge() -> None:
    # An explicit bearing_offset_deg (the random-at-incorporation pick) is used
    # verbatim; bearing_nudge_deg adds on top. Both +CCW degrees.
    assert _deflection_rad("haven", {"bearing_offset_deg": 12}) == pytest.approx(math.radians(12))
    assert _deflection_rad(
        "haven", {"bearing_offset_deg": 12, "bearing_nudge_deg": 3}
    ) == pytest.approx(math.radians(15))
    # No stored offset -> the floored hash fallback.
    assert _deflection_rad("haven", {}) == _jitter_rad("haven")


def test_pure_north_systems_are_spread_off_axis() -> None:
    # Two pure-"north" systems would both land at X=0 without the arc; the jitter
    # gives each its own X so the galaxy map isn't a vertical column.
    systems = {
        "a": {"distance_ly": 500, "direction": "galactic north", "reference": "Sol"},
        "b": {"distance_ly": 500, "direction": "galactic north", "reference": "Sol"},
    }
    pos = solve_frame(systems)
    assert pos["a"][0] != 0.0 and pos["b"][0] != 0.0  # both off the +Z axis
    assert pos["a"][0] != pos["b"][0]  # and distinct from each other
    # Re-running yields identical coordinates (determinism).
    assert solve_frame(systems) == pos


def test_intercardinal_words() -> None:
    """T5: 'northwest' and 'Galactic Northwest' parse; they used to mean north."""
    nw = _direction_unit("Galactic Northwest")
    assert nw == _direction_unit("galactic north-west")
    assert nw[0] < 0 and nw[2] > 0
    se = _direction_unit("southeast")
    assert se[0] > 0 and se[2] < 0


@pytest.mark.parametrize("bad", ["spinward", "", "north south"])
def test_unrecognised_direction_is_an_error(bad: str) -> None:
    with pytest.raises(ValueError):
        _direction_unit(bad)


def test_unplaceable_systems_fail_loudly() -> None:
    """T6: no location, a bad direction, or an unresolved reference all fail --
    nothing is parked at Sol and nothing keeps stale coordinates."""
    systems = {
        "ok": {"distance_ly": 10, "direction": "north", "reference": "Sol"},
        "lost": {},
        "orphan": {"distance_ly": 10, "direction": "north", "reference": "nowhere"},
        "spun": {"distance_ly": 10, "direction": "spinward", "reference": "ok"},
    }
    with pytest.raises(FrameError) as exc:
        solve_frame(systems)
    text = " ".join(exc.value.problems)
    assert "lost" in text and "orphan" in text and "spun" in text
    assert "ok:" not in text


# --- out-of-plane Y (Sprint 046, korg #5288) -------------------------------------


def _dist(a: tuple[float, float, float], b: tuple[float, float, float]) -> float:
    return math.dist(a, b)


def test_y_offset_keeps_canon_distance() -> None:
    """A frozen y_offset_ly lifts the system; the distance to its reference holds."""
    systems = {
        "manticore": {
            "distance_ly": 512,
            "direction": "galactic north",
            "reference": "Sol",
            "y_offset_ly": 9.5,
        },
        "yeltsins-star": {
            "distance_ly": 31,
            "direction": "galactic north-east",
            "reference": "manticore",
            "y_offset_ly": -5.0,
        },
    }
    pos = solve_frame(systems)
    assert pos["manticore"][1] == pytest.approx(9.5)
    assert _dist(pos["manticore"], (0.0, 0.0, 0.0)) == pytest.approx(512.0)
    assert pos["yeltsins-star"][1] == pytest.approx(-5.0)  # gap 14.5 <= 31/2
    assert _dist(pos["yeltsins-star"], pos["manticore"]) == pytest.approx(31.0)


def test_y_gap_is_capped_at_half_the_distance() -> None:
    """A close pair cannot collapse in-plane: |dy| <= d/2, distance still exact."""
    systems = {
        "near": {"distance_ly": 20, "direction": "east", "reference": "Sol", "y_offset_ly": 90.0},
    }
    pos = solve_frame(systems)
    assert pos["near"][1] == pytest.approx(10.0)
    assert _dist(pos["near"], (0.0, 0.0, 0.0)) == pytest.approx(20.0)
    assert math.hypot(pos["near"][0], pos["near"][2]) == pytest.approx(math.sqrt(300.0))


def test_sol_stays_on_the_plane() -> None:
    assert solve_frame({})["sol"] == (0.0, 0.0, 0.0)


def test_y_draws_are_stable_and_bounded() -> None:
    ids = [f"sys-{i}" for i in range(400)]
    narrow = [y_draw_existing(i) for i in ids]
    wide = [y_draw_new(i) for i in ids]
    assert all(-10.0 <= y <= 10.0 for y in narrow)
    assert all(-100.0 <= y <= 100.0 for y in wide)
    # A bell, not a flat band: most within one sd (35), some well beyond it.
    assert 0.55 < sum(abs(y) <= 35.0 for y in wide) / len(wide) < 0.80
    assert any(abs(y) > 60.0 for y in wide)
    # Stable across calls/processes (sha256, not hash()).
    assert y_draw_new("haven") == y_draw_new("haven")
    assert y_draw_existing("haven") != y_draw_existing("manticore")
