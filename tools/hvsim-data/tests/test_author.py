"""hvsim-data author: bulk system authoring from a spec (Sprint 049)."""

from __future__ import annotations

import json
import math
import pathlib
import shutil

import pytest

from hvsim_data import author
from hvsim_data.validate import validate

DATA = pathlib.Path(__file__).resolve().parents[3] / "data"


def _fan(*rows: dict) -> dict:
    return {"systems": [{"px": [0, 0], "confidence": "high", **r} for r in rows]}


def _copy_with_free_row(tmp_path: pathlib.Path) -> tuple[pathlib.Path, str]:
    """A copy of the real dataset plus one untagged fan-map row near Manticore."""
    data = tmp_path / "data"
    shutil.copytree(DATA, data)
    path = data / "placement" / "fan-map.json"
    fan = json.loads(path.read_text())
    fan["systems"].append(
        {
            "name": "Testrow",
            "px": [1069.28, 441.72],
            "x_ly": 60.0,
            "z_ly": 560.0,
            "confidence": "high",
        }
    )
    path.write_text(json.dumps(fan))
    return data, "Testrow"


def test_wind_names_the_nearest_compass_point() -> None:
    assert author.wind(0.0) == "galactic east"
    assert author.wind(100.0) == "galactic north"
    assert author.wind(-150.0) == "galactic south-west"
    assert author.wind(180.0) == "galactic west"


def test_fabricated_type_is_stable_and_resolvable() -> None:
    a = author.fabricated_type("jarmon")
    assert a == author.fabricated_type("jarmon")
    assert a in author.FABRICATED_TYPES
    table = json.loads((DATA / "hyperspace" / "hyperspace.json").read_text())
    blob = json.dumps(table)
    for t in author.FABRICATED_TYPES:
        assert f'"{t}"' in blob, f"{t} has no hyper-limit entry"


def test_nearest_reference_measures_off_the_closest_built_system() -> None:
    built = {"far": (100.0, 0.0), "near": (0.0, 10.0)}
    assert author.nearest_reference((0.0, 40.0), built) == ("near", 30.0, "galactic north")
    with pytest.raises(author.SpecError):
        author.nearest_reference((0.0, 0.0), {})


def test_map_placed_system_reads_distance_and_direction_off_the_map() -> None:
    fan = _fan(
        {"name": "Ref", "system_id": "ref", "x_ly": 0.0, "z_ly": 0.0},
        {"name": "Newt", "x_ly": -30.0, "z_ly": -40.0, "confidence": "low"},
    )
    spec = {
        "id": "newt",
        "name": "Newt System",
        "map_row": "Newt",
        "sources": ["HH6"],
        "pages": ["Newt System"],
        "lore": "x",
    }
    doc = author.build_system(spec, fan, {"ref": (0.0, 0.0)}, "2026-12-11")
    loc = doc["location"]
    assert (loc["reference"], loc["distance_ly"], loc["direction"]) == (
        "ref",
        50.0,
        "galactic south-west",
    )
    assert loc["canon"] is False and "low confidence" in loc["notes"]
    star = doc["stars"][0]
    assert star["spectral_type"] == author.fabricated_type("newt")
    assert "fabricated" in star["notes"]
    assert doc["wiki_pages"] == ["https://honorverse.fandom.com/wiki/Newt_System"]


def test_explicit_location_can_take_its_direction_from_the_map() -> None:
    fan = _fan(
        {"name": "Marsh", "system_id": "marsh", "x_ly": 0.0, "z_ly": 0.0},
        {"name": "Zorester", "x_ly": 30.0, "z_ly": 2.0},
    )
    spec = {
        "id": "zoraster",
        "name": "Zoraster System",
        "map_row": "Zorester",
        "sources": ["HH6"],
        "pages": ["Zoraster System"],
        "lore": "x",
        "spectral": "G4",
        "location": {
            "canon": True,
            "reference": "marsh",
            "distance_ly": 24,
            "direction_from_map": True,
            "notes": "canon 24 ly",
        },
    }
    doc = author.build_system(spec, fan, {}, "2026-12-11")
    assert doc["location"]["direction"] == "galactic east"
    assert doc["location"]["distance_ly"] == 24
    assert doc["stars"][0]["spectral_type"] == "G4"


def test_merge_existing_keeps_pipeline_fields() -> None:
    new = {"location": {"reference": "a"}, "bodies": [{"id": "p"}]}
    old = {
        "location": {
            "reference": "a",
            "bearing_offset_deg": 4.0,
            "bearing_source": "fan-map",
            "y_offset_ly": 9.0,
        },
        "coordinates": {"x_ly": 1},
        "bodies": [{"id": "p", "orbit": {"a_au": 1}}],
    }
    out = author.merge_existing(new, old)
    assert out["location"]["y_offset_ly"] == 9.0
    assert out["coordinates"] == {"x_ly": 1}
    assert out["bodies"][0]["orbit"] == {"a_au": 1}
    assert out["location"]["bearing_offset_deg"] == 4.0


def test_merge_existing_drops_an_offset_whose_reference_moved() -> None:
    new = {"location": {"reference": "b", "direction": "north"}, "bodies": []}
    old = {
        "location": {
            "reference": "a",
            "direction": "north",
            "bearing_offset_deg": 4.0,
            "bearing_source": "fan-map",
            "y_offset_ly": 9.0,
        }
    }
    loc = author.merge_existing(new, old)["location"]
    assert "bearing_offset_deg" not in loc and "bearing_source" not in loc
    assert loc["y_offset_ly"] == 9.0


def test_tag_fan_map_tags_rows_and_notes_unmatched() -> None:
    fan = _fan({"name": "A", "x_ly": 0, "z_ly": 0}, {"name": "B", "x_ly": 1, "z_ly": 1})
    spec = {"systems": [{"id": "a", "map_row": "A"}], "unmatched": [{"row": "B", "reason": "r"}]}
    assert author.tag_fan_map(fan, spec) == []
    assert fan["systems"][0]["system_id"] == "a"
    assert fan["systems"][1]["notes"] == "r"
    # a row tagged as something else is refused, not overwritten
    clash = {"systems": [{"id": "z", "map_row": "A"}]}
    assert author.tag_fan_map(fan, clash)


def test_add_members_is_idempotent_and_marks_the_capital() -> None:
    nation = {"capital_system_id": "c", "territory": {"member_systems": []}}
    systems = [
        {"id": "c", "name": "C System", "sources": ["HH1"]},
        {"id": "d", "name": "D System", "sources": ["HH2", "HH3", "HH4"]},
    ]
    assert author.add_members(nation, systems) == 2
    assert author.add_members(nation, systems) == 0
    roles = {
        m["system_id"]: (m["role"], m["source"]) for m in nation["territory"]["member_systems"]
    }
    assert roles == {"c": ("capital", "HH1"), "d": ("member", "HH2, HH3")}


def test_attribution_rows_extend_the_source_table_not_the_file() -> None:
    text = (
        "## Source pages used\n\n| Date | Page | URL |\n|---|---|---|\n"
        f"| d | Old | {author.WIKI}Old |\n\n## Legend\n| `HH` | x |\n"
    )
    out, n = author.attribution_rows(text, ["Old", "New Page"], "2026-12-11")
    assert n == 1
    lines = out.split("\n")
    assert lines[5] == f"| 2026-12-11 | New Page | {author.WIKI}New_Page |"
    assert out.endswith("| `HH` | x |\n")


def test_run_writes_a_dataset_that_validates(tmp_path: pathlib.Path) -> None:
    """End to end on a copy of the real dataset: a map-placed system, a new
    nation, a member appended to an existing nation; then the strict gate."""
    data, row = _copy_with_free_row(tmp_path)
    spec = {
        "retrieved": "2026-12-11",
        "nations": [
            {
                "id": "test-nation",
                "name": "Test Nation",
                "short_name": "Test",
                "code": 998,
                "color": "#123456",
                "capital_system_id": "test-one",
                "source": "HH1",
                "pages": ["Test Nation"],
                "lore": "x",
            }
        ],
        "systems": [
            {
                "id": "test-one",
                "name": "Test One System",
                "map_row": row,
                "nation": "test-nation",
                "sources": ["HH1"],
                "pages": ["Test One System"],
                "lore": "x",
                "bodies": [{"id": "test-one-prime", "name": "Prime", "lore": "y"}],
            }
        ],
    }
    report = author.run(spec, data)
    assert any(r.startswith("test-one") for r in report)
    doc = json.loads((data / "systems" / "test-one-system.json").read_text())
    assert doc["bodies"][0]["parent_star"] == "test-one-a"
    nation = json.loads((data / "nations" / "test-nation.json").read_text())
    assert nation["territory"]["member_systems"][0]["role"] == "capital"
    tagged = json.loads((data / "placement" / "fan-map.json").read_text())
    assert any(r.get("system_id") == "test-one" for r in tagged["systems"])
    assert "Test_One_System" in (data / "ATTRIBUTION.md").read_text()
    assert validate(data) == []
    # idempotent: a second run changes nothing
    before = (data / "systems" / "test-one-system.json").read_text()
    author.run(spec, data)
    assert (data / "systems" / "test-one-system.json").read_text() == before


def test_run_refuses_a_nation_with_no_record(tmp_path: pathlib.Path) -> None:
    data, row = _copy_with_free_row(tmp_path)
    spec = {
        "retrieved": "2026-12-11",
        "systems": [
            {
                "id": "x-sys",
                "name": "X System",
                "map_row": row,
                "nation": "no-such-nation",
                "sources": ["HH1"],
                "pages": ["X"],
                "lore": "x",
            }
        ],
    }
    with pytest.raises(author.SpecError):
        author.run(spec, data)


def test_map_from_measures_off_a_named_reference_not_the_nearest() -> None:
    fan = _fan(
        {"name": "Near", "system_id": "near", "x_ly": 0.0, "z_ly": 0.0},
        {"name": "Hub", "system_id": "hub", "x_ly": 0.0, "z_ly": 100.0},
        {"name": "Newt", "x_ly": 0.0, "z_ly": 10.0},
    )
    built = {"near": (0.0, 0.0), "hub": (0.0, 100.0)}
    spec = {
        "id": "newt",
        "name": "Newt System",
        "map_row": "Newt",
        "sources": ["HH1"],
        "pages": ["Newt System"],
        "lore": "x",
        "location": {"map_from": "hub", "why": "the sector canon relates it to"},
    }
    loc = author.build_system(spec, fan, built, "2026-12-11")["location"]
    assert (loc["reference"], loc["distance_ly"], loc["direction"]) == (
        "hub",
        90.0,
        "galactic south",
    )
    assert "the sector canon relates it to" in loc["notes"]
    spec["location"] = {"map_from": "nowhere", "why": "x"}
    with pytest.raises(author.SpecError):
        author.build_system(spec, fan, built, "2026-12-11")


def test_append_members_text_keeps_a_hand_layout() -> None:
    raw = (
        '{\n  "id": "n",\n  "lore": {"x": "a ] bracket \\" quote"},\n'
        '  "territory": {\n    "member_systems": [\n'
        '      {"system_id": "a", "name": "A"}\n    ]\n  }\n}\n'
    )
    out = author.append_members_text(raw, [{"system_id": "b", "name": "B"}])
    assert out == raw.replace(
        '{"system_id": "a", "name": "A"}\n',
        '{"system_id": "a", "name": "A"},\n      {"system_id": "b", "name": "B"}\n',
    )
    assert [m["system_id"] for m in json.loads(out)["territory"]["member_systems"]] == ["a", "b"]
    empty = '{\n  "territory": {\n    "member_systems": []\n  }\n}\n'
    got = json.loads(author.append_members_text(empty, [{"system_id": "c"}]))
    assert got["territory"]["member_systems"] == [{"system_id": "c"}]


def test_dump_like_matches_a_plain_dump_and_refuses_a_hand_layout() -> None:
    plain = json.dumps({"a": [1, 2]}, indent=2) + "\n"
    assert (
        author.dump_like(plain, {"a": [1, 2, 3]}) == json.dumps({"a": [1, 2, 3]}, indent=2) + "\n"
    )
    assert author.dump_like('{"a": [1, 2]}\n', {"a": [1]}) is None


def test_unmatched_reason_is_appended_to_an_existing_note() -> None:
    fan = _fan({"name": "B", "x_ly": 1, "z_ly": 1, "notes": "label position"})
    spec = {"systems": [], "unmatched": [{"row": "B", "reason": "No match."}]}
    assert author.tag_fan_map(fan, spec) == []
    assert fan["systems"][0]["notes"] == "label position. No match."
    author.tag_fan_map(fan, spec)  # idempotent
    assert fan["systems"][0]["notes"] == "label position. No match."


# --- ships (Sprint 050) ----------------------------------------------------

from hvsim_data import author_ships  # noqa: E402


def _ship_spec(**extra: object) -> dict:
    spec: dict = {
        "kind": "authoring_spec",
        "id": "t",
        "retrieved": "2026-12-11",
        "ship_classes": [
            {
                "nation": "republic-of-candor",
                "id": "test-hauler",
                "name": "Test Hauler class",
                "ship_type": "freighter",
                "canon": False,
                "source": "ours",
                "mass_tons": 5000000,
                "max_g": 200.0,
                "normal_g": 160.0,
                "derived": ["mass_tons", "max_g", "normal_g"],
                "accel_canon": False,
                "dims_canon": False,
            }
        ],
        "ships": [
            {
                "id": "cns-named",
                "name": "CNS Named",
                "prefix": "CNS",
                "class_id": "test-hauler",
                "home_system_id": "candor",
                "canon": True,
                "source": "HH9",
            }
        ],
        "generated": [
            {
                "nation": "republic-of-candor",
                "class_id": "test-hauler",
                "id_prefix": "can",
                "count": 5,
                "seed": 7,
                "source": "non-canon generated (test)",
                "homes": ["candor"],
                "pools": {
                    "first": ["Red", "Blue", "Green", "Grey", "Black"],
                    "second": ["Fox", "Owl", "Elk", "Hare"],
                },
            }
        ],
    }
    spec.update(extra)
    return spec


def test_generate_is_a_prefix_stable_sequence() -> None:
    block = _ship_spec()["generated"][0]
    five = author_ships.generate(block, set())
    three = author_ships.generate({**block, "count": 3}, set())
    assert [s["id"] for s in five[:3]] == [s["id"] for s in three]
    assert len({s["name"] for s in five}) == 5
    assert all(s["canon"] is False and s["navy"] is None for s in five)


def test_generate_skips_reserved_names() -> None:
    block = _ship_spec()["generated"][0]
    first = author_ships.generate({**block, "count": 1}, set())[0]["name"]
    again = author_ships.generate({**block, "count": 1}, {first})[0]["name"]
    assert again != first


def test_run_writes_ships_that_validate_and_is_idempotent(tmp_path: pathlib.Path) -> None:
    data = tmp_path / "data"
    shutil.copytree(DATA, data)
    author.run(_ship_spec(), data)
    doc = json.loads((data / "ships" / "republic-of-candor.json").read_text())
    assert [c["id"] for c in doc["classes"]] == ["test-hauler"]
    assert doc["classes"][0]["code"] == 1
    assert [s["hull_code"] for s in doc["ships"]] == [1, 2, 3, 4, 5, 6]
    assert all(s["home_system_id"] == "candor" for s in doc["ships"])
    assert validate(data) == []
    snapshot = {p.name: p.read_text() for p in (data / "ships").glob("*.json")}
    author.run(_ship_spec(), data)
    assert {p.name: p.read_text() for p in (data / "ships").glob("*.json")} == snapshot


def test_raising_a_block_count_appends_only(tmp_path: pathlib.Path) -> None:
    data = tmp_path / "data"
    shutil.copytree(DATA, data)
    author.run(_ship_spec(), data)
    before = json.loads((data / "ships" / "republic-of-candor.json").read_text())["ships"]
    spec = _ship_spec()
    spec["generated"][0]["count"] = 8
    author.run(spec, data)
    after = json.loads((data / "ships" / "republic-of-candor.json").read_text())["ships"]
    assert after[: len(before)] == before
    assert len(after) == len(before) + 3


def test_home_defaults_fill_only_missing_homes(tmp_path: pathlib.Path) -> None:
    data = tmp_path / "data"
    shutil.copytree(DATA, data)
    path = data / "ships" / "silesia.json"
    doc = json.loads(path.read_text())
    keep = doc["ships"][0]["home_system_id"]
    doc["ships"].append({**doc["ships"][0], "id": "x-no-home", "hull_code": 99})
    del doc["ships"][-1]["home_system_id"]
    path.write_text(json.dumps(doc))
    author.run({"retrieved": "2026-12-11", "home_defaults": {"silesia": "telmach"}}, data)
    ships = {s["id"]: s for s in json.loads(path.read_text())["ships"]}
    assert ships["cms-starhauler"]["home_system_id"] == keep
    assert ships["x-no-home"]["home_system_id"] == "telmach"


def test_a_ship_homed_in_a_stub_is_refused(tmp_path: pathlib.Path) -> None:
    data = tmp_path / "data"
    shutil.copytree(DATA, data)
    spec = _ship_spec()
    spec["ships"][0]["home_system_id"] = "zunker"
    with pytest.raises(author.SpecError, match="zunker"):
        author.run(spec, data)


def test_map_placed_system_is_measured_from_the_framed_reference() -> None:
    """Sprint 053: from where the reference is framed to the scaled map dot."""
    fan = _fan(
        {"name": "Manticore", "system_id": "manticore", "x_ly": 0.0, "z_ly": 1024.0},
        {"name": "Ref", "system_id": "ref", "x_ly": 0.0, "z_ly": 0.0},
        {"name": "Newt", "x_ly": 0.0, "z_ly": 100.0},
    )
    spec = {
        "id": "newt",
        "name": "Newt System",
        "map_row": "Newt",
        "sources": ["HH6"],
        "pages": ["Newt System"],
        "lore": "x",
    }
    # The map is drawn at twice canon scale; Ref is framed 30 ly east of its dot.
    loc = author.build_system(spec, fan, {"ref": (30.0, 0.0)}, "2026-12-11")["location"]
    assert loc["reference"] == "ref"
    assert loc["distance_ly"] == pytest.approx(math.hypot(30.0, 50.0), abs=0.1)
    assert loc["direction"] == "galactic north-west"
    assert "scaled fan map" in loc["notes"]


def test_merge_existing_keeps_a_refit_location_whole() -> None:
    new = {
        "location": {"reference": "elsewhere", "distance_ly": 9, "direction": "north"},
        "bodies": [],
    }
    old_loc = {
        "reference": "ref",
        "distance_ly": 50,
        "direction": "south",
        "bearing_offset_deg": 7.0,
        "bearing_source": "refit",
        "y_offset_ly": 2.0,
        "notes": "Re-fit (Sprint 053)",
    }
    out = author.merge_existing(new, {"location": old_loc, "bodies": []})
    assert out["location"] == old_loc
