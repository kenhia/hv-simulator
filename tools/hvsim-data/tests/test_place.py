"""hvsim-data place: the fan map as a soft bearing guide + the Y draw (Sprint 046)."""

from __future__ import annotations

import json
import math
import pathlib
import shutil

import pytest

from hvsim_data import place
from hvsim_data.frame import solve_frame, y_draw_existing, y_draw_new
from hvsim_data.validate import validate

DATA = pathlib.Path(__file__).resolve().parents[3] / "data"


def test_in_arc_offset_follows_the_map_inside_the_arc() -> None:
    # Map says 85 deg (just east of north); direction north (90) -> -5 deg.
    assert place.in_arc_offset(85.0, "galactic north") == (-5.0, False)
    # Map 1 deg off the cardinal -> floored at 3 deg, same side.
    assert place.in_arc_offset(91.0, "north") == (3.0, False)


def test_in_arc_offset_clamps_when_the_map_disagrees_with_canon() -> None:
    # Map nearly due east, canon says north-east: canon wins, offset at the edge.
    off, clamped = place.in_arc_offset(6.0, "galactic north-east")
    assert (off, clamped) == (-22.5, True)


def test_in_arc_offset_wraps_across_west() -> None:
    # West is 180 deg; -165 deg is 15 deg south of west -> +15 (CCW).
    assert place.in_arc_offset(-165.0, "galactic west") == (15.0, False)


def test_offset_matches_the_frame_rotation_sense() -> None:
    """The offset `place` picks, fed to the frame, lands on the map's bearing."""
    fan = {"sol": (0.0, 0.0), "x": (40.0, 500.0)}  # ~85.4 deg
    locs = {"x": {"reference": "sol", "distance_ly": 512, "direction": "north"}}
    changes, _ = place.plan(locs, fan, refresh=False, y_spread="existing")
    locs["x"].update(changes["x"])
    x, _y, z = solve_frame(locs)["x"]
    assert math.degrees(math.atan2(z, x)) == pytest.approx(
        place.bearing_deg(*fan.values()), abs=0.1
    )


def test_plan_is_fill_only_and_respects_hand() -> None:
    fan = {"sol": (0.0, 0.0), "a": (40.0, 500.0), "b": (-40.0, 500.0)}
    locs = {
        "a": {"reference": "sol", "direction": "north", "bearing_offset_deg": 12, "y_offset_ly": 1},
        "b": {
            "reference": "sol",
            "direction": "north",
            "bearing_offset_deg": 12,
            "bearing_source": "hand",
            "y_offset_ly": 1,
        },
    }
    assert place.plan(locs, fan, refresh=False, y_spread="new")[0] == {}
    changes, _ = place.plan(locs, fan, refresh=True, y_spread="new")
    assert set(changes) == {"a"}  # refresh re-derives a, never the hand-chosen b
    assert changes["a"]["bearing_source"] == "fan-map"


def test_plan_draws_y_once_with_the_chosen_spread() -> None:
    locs = {"off-map": {"reference": "sol", "direction": "north", "distance_ly": 100}}
    new, _ = place.plan(locs, {}, refresh=False, y_spread="new")
    old, _ = place.plan(locs, {}, refresh=False, y_spread="existing")
    assert new["off-map"] == {"y_offset_ly": y_draw_new("off-map")}
    assert old["off-map"] == {"y_offset_ly": y_draw_existing("off-map")}


def test_suggest_from_the_real_map() -> None:
    fan = place.load_fan_map(DATA)
    text = place.suggest(fan, "Asgard", "manticore")
    assert "galactic west" in text or "galactic south-west" in text


PRE_046 = {
    "all-the-vibes",
    "basilisk",
    "durandel",
    "endicott",
    "erewhon",
    "gregor",
    "haven",
    "manticore",
    "new-berlin",
    "sigma-draconis",
    "sol",
    "trevors-star",
    "yeltsins-star",
}


def test_committed_data_is_placed_and_stable() -> None:
    """The checked-in systems all carry frozen knobs: `place --check` is clean,
    the twelve pre-046 systems (and Sol) sit within +/-10 ly of the plane, every
    later one within the +/-100 ly truncation, and Manticore is
    still 512 ly from Sol."""
    assert place.main(["--data", str(DATA), "--check"]) == 0
    for p in (DATA / "systems").glob("*.json"):
        doc = json.loads(p.read_text())
        limit = 10.0 if doc["id"] in PRE_046 else 100.0  # later systems: sd 35, truncated
        assert abs(doc["coordinates"]["y_ly"]) <= limit, doc["id"]
    m = json.loads((DATA / "systems" / "manticore-system.json").read_text())["coordinates"]
    assert math.dist((m["x_ly"], m["y_ly"], m["z_ly"]), (0, 0, 0)) == pytest.approx(512, abs=0.01)


def test_fan_map_rows_must_match_their_pixels(tmp_path: pathlib.Path) -> None:
    data = tmp_path / "data"
    shutil.copytree(DATA, data)
    fm_path = data / "placement" / "fan-map.json"
    fm = json.loads(fm_path.read_text())
    fm["systems"][2]["x_ly"] += 5
    fm["systems"].append(dict(fm["systems"][0]))  # duplicate name + system_id
    fm["systems"][3]["system_id"] = "atlantis"
    fm_path.write_text(json.dumps(fm))
    text = " ".join(validate(data))
    assert "do not follow from px" in text
    assert "fan-map name" in text
    assert "'atlantis' is not a built system" in text
