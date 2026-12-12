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


# --- Sprint 053: the scaled map, measured from where the reference is framed ---


def test_map_scale_puts_manticore_at_its_canon_distance() -> None:
    fan = {"manticore": (30.0, 546.0)}
    k = place.map_scale(fan)
    assert math.hypot(*place.map_target(fan, "manticore")) == pytest.approx(512.0)
    assert place.map_scale({}) == 1.0 and k < 1.0


def test_plan_measures_from_the_framed_reference_to_the_scaled_dot() -> None:
    # The reference's map dot is 100 ly west of where it is framed. Dot to dot the
    # new system is due north of it; from the framed reference it is north-west.
    fan = {"ref": (-100.0, 0.0), "new": (-100.0, 100.0)}
    locs = {"new": {"reference": "ref", "distance_ly": 100, "direction": "north"}}
    dot, _ = place.plan(dict(locs), fan, refresh=False, y_spread="existing")
    framed, _ = place.plan(
        dict(locs), fan, refresh=False, y_spread="existing", framed={"ref": (0.0, 0.0)}
    )
    assert dot["new"]["bearing_offset_deg"] == 3.0  # map says due north: the floor
    assert framed["new"]["bearing_offset_deg"] == 22.5  # map says 135 deg: clamped


def test_refresh_never_touches_a_refit_bearing() -> None:
    fan = {"sol": (0.0, 0.0), "a": (40.0, 500.0)}
    locs = {
        "a": {
            "reference": "sol",
            "direction": "north",
            "bearing_offset_deg": -9.0,
            "bearing_source": "refit",
            "y_offset_ly": 1,
        }
    }
    assert place.plan(locs, fan, refresh=True, y_spread="new")[0] == {}


def test_committed_refit_lands_the_drifted_roots_on_the_scaled_map() -> None:
    """The Sprint 053 re-fit: the group roots whose drift was ours sit on their
    scaled-map dots, and the canon distances they hang off still hold."""
    fan = place.load_fan_map(DATA)
    docs = {(d := json.loads(p.read_text()))["id"]: d for p in (DATA / "systems").glob("*.json")}
    pos = {k: d["coordinates"] for k, d in docs.items()}

    def off(sid: str) -> float:
        c = pos[sid]
        return math.dist((c["x_ly"], c["z_ly"]), place.map_target(fan, sid))

    for sid in ("erewhon", "maya", "congo", "kay", "asgard"):
        assert off(sid) < 2.0, sid
    assert docs["erewhon"]["location"]["canon"] is False  # 250 ly was ours, not canon

    def dist(a: str, b: str) -> float:
        ca, cb = pos[a], pos[b]
        return math.dist((ca["x_ly"], ca["y_ly"], ca["z_ly"]), (cb["x_ly"], cb["y_ly"], cb["z_ly"]))

    assert dist("asgard", "durandel") == pytest.approx(332, abs=0.01)
    assert dist("barnett", "haven") == pytest.approx(127, abs=0.01)
    assert dist("celebrant", "tillerman") == pytest.approx(400, abs=0.01)
    assert dist("new-tuscany", "meyers") == pytest.approx(360, abs=0.01)
