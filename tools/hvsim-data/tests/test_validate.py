"""The hard gate: every class of error fails, naming the file and the id."""

from __future__ import annotations

import json
import pathlib
import shutil
from collections.abc import Callable

import pytest

from hvsim_data.validate import validate

DATA = pathlib.Path(__file__).resolve().parents[3] / "data"


def test_the_real_dataset_is_clean() -> None:
    assert validate(DATA) == []


@pytest.fixture
def broken(tmp_path) -> Callable[[str, Callable[[dict], None]], list[str]]:
    """Copy data/, apply one edit to one file, return the validation errors."""
    root = tmp_path / "data"
    shutil.copytree(DATA, root)

    def apply(rel: str, edit: Callable[[dict], None]) -> list[str]:
        p = root / rel
        doc = json.loads(p.read_text())
        edit(doc)
        p.write_text(json.dumps(doc))
        return validate(root)

    return apply


def _one(errors: list[str], *needles: str) -> None:
    assert len(errors) == 1, errors
    for n in needles:
        assert n in errors[0], errors[0]


def test_misspelled_key_fails(broken) -> None:
    def edit(d: dict) -> None:
        d["places"][-1]["rides_on_body"] = d["places"][-1].pop("rides_on")

    _one(broken("systems/basilisk-system.json", edit), "basilisk-system.json", "rides_on_body")


def test_misspelled_ship_key_fails(broken) -> None:
    def edit(d: dict) -> None:
        d["ships"][0]["hullcode"] = 1

    _one(broken("ships/republic-of-haven.json", edit), "republic-of-haven.json", "hullcode")


def test_bad_spectral_type_fails(broken) -> None:
    def edit(d: dict) -> None:
        d["stars"][0]["spectral_type"] = "white dwarf"

    _one(broken("systems/endicott-system.json", edit), "endicott-a", "no hyper limit")


def test_unknown_star_role_fails(broken) -> None:
    """The engine's `StarRole` knows two roles; any other must stop here, not at load."""

    def edit(d: dict) -> None:
        d["stars"][0]["role"] = "tertiary"

    _one(broken("systems/basilisk-system.json", edit), "basilisk-system.json", "tertiary")


def test_dangling_body_reference_fails(broken) -> None:
    def edit(d: dict) -> None:
        d["places"][0]["rides_on"] = "atlantis"

    _one(broken("systems/manticore-system.json", edit), "manticore-system.json", "atlantis")


def test_duplicate_hull_code_fails(broken) -> None:
    def edit(d: dict) -> None:
        a, b, *_ = (s for s in d["ships"] if s["class_id"] == "sultan")
        b["hull_code"] = a["hull_code"]

    _one(broken("ships/republic-of-haven.json", edit), "duplicate (class, hull_code)")


def test_duplicate_class_code_fails(broken) -> None:
    def edit(d: dict) -> None:
        d["classes"][1]["code"] = d["classes"][0]["code"]

    _one(broken("ships/star-kingdom-of-manticore.json", edit), "duplicate class code")


def test_duplicate_nation_code_fails(broken) -> None:
    def edit(d: dict) -> None:
        d["code"] = 1  # the Solarian League's

    _one(broken("nations/masada.json", edit), "duplicate nation code 1")


def test_unknown_class_fails(broken) -> None:
    def edit(d: dict) -> None:
        d["ships"][0]["class_id"] = "ghost"

    _one(broken("ships/silesia.json", edit), "silesia.json", "ghost")


def test_unauthored_nation_fails(broken) -> None:
    def edit(d: dict) -> None:
        d["star_nation_id"] = "free-planet-x"

    _one(broken("systems/gregor-system.json", edit), "gregor-system.json", "free-planet-x")


def test_filename_must_match_id(broken) -> None:
    def edit(d: dict) -> None:
        d["id"] = "masada-two"

    errors = broken("nations/masada.json", edit)
    assert any("masada.json" in e and "needs file" in e for e in errors), errors


def test_junction_host_must_be_built(broken) -> None:
    def edit(d: dict) -> None:
        d["junctions"][0]["host_system_id"] = "nowhere"

    _one(broken("wormholes/wormhole-network.json", edit), "not a built system")


def test_ship_home_must_be_a_built_system(broken) -> None:
    def edit(d: dict) -> None:
        d["ships"][0]["home_system_id"] = "zunker"  # a stub terminus, never built

    _one(broken("ships/silesia.json", edit), "silesia.json", "cms-starhauler", "zunker")


def test_ship_without_a_home_fails(broken) -> None:
    def edit(d: dict) -> None:
        d["ships"][0].pop("home_system_id", None)

    _one(broken("ships/silesia.json", edit), "silesia.json", "home_system_id")
