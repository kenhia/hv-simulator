"""Compile the real dataset to a temp artifact and check structure."""

from __future__ import annotations

import pathlib
import sqlite3

import pytest

from hvsim_data.compile import compile_universe

ROOT = pathlib.Path(__file__).resolve().parents[3]
DATA = ROOT / "data"
DDL = ROOT / "contracts" / "universe-artifact" / "schema.sql"


def test_compiles_catalog(tmp_path) -> None:
    out = tmp_path / "u.db"
    counts = compile_universe(DATA, DDL, out)
    assert counts["star_systems"] >= 4
    assert counts["bodies"] >= 20
    assert counts["ship_classes"] >= 1

    con = sqlite3.connect(out)
    # Ids are system-namespaced (no Sol/Manticore "titan" collision).
    bid = con.execute("SELECT id FROM bodies WHERE name='Manticore'").fetchone()[0]
    assert bid == "manticore:manticore"
    # Foreign keys hold (stubbed where referents are unbuilt).
    assert con.execute("PRAGMA foreign_key_check").fetchall() == []
    # Hyperspace band model (Weber chart) compiled: Theta multiplier 5000.
    theta = con.execute(
        "SELECT velocity_multiplier FROM hyperspace_bands WHERE name='Theta'"
    ).fetchone()[0]
    assert theta == 5000
    assert con.execute("SELECT count(*) FROM hyperspace_model").fetchone()[0] == 1
    # Every class got a max_hyper_band; warships cruise 0.6c, merchants 0.5c.
    assert (
        con.execute("SELECT count(*) FROM ship_classes WHERE max_hyper_band IS NULL").fetchone()[0]
        == 0
    )
    # Every ship resolves to a class (NOT NULL class_id holds).
    assert con.execute("SELECT count(*) FROM ships WHERE class_id IS NULL").fetchone()[0] == 0
    # Transponders: every ship has one, all distinct; flavored nation codes.
    n_ships = con.execute("SELECT count(*) FROM ships").fetchone()[0]
    assert (
        con.execute("SELECT count(*) FROM ships WHERE transponder IS NOT NULL").fetchone()[0]
        == n_ships
    )
    assert con.execute("SELECT count(DISTINCT transponder) FROM ships").fetchone()[0] == n_ships
    # Every ship has a home port, and it is a built system (Sprint 050).
    assert (
        con.execute(
            "SELECT count(*) FROM ships s JOIN star_systems y ON y.id = s.home_system_id "
            "WHERE y.id IN (SELECT system_id FROM stars)"
        ).fetchone()[0]
        == n_ships
    )
    assert con.execute("SELECT code FROM nations WHERE id='solarian-league'").fetchone()[0] == 1
    assert con.execute("SELECT count(*) FROM nations WHERE code IS NULL").fetchone()[0] == 0
    # Junction nexus location (Sprint 037): Manticore's is canon (7 light-hours =
    # 420 lmin); every junction gets a fabricated bearing (never NULL).
    mant = con.execute(
        "SELECT nexus_dist_lmin, nexus_bearing_deg "
        "FROM wormhole_junctions WHERE id='manticore-junction'"
    ).fetchone()
    assert mant[0] == 420.0 and mant[1] is not None
    assert (
        con.execute(
            "SELECT count(*) FROM wormhole_junctions WHERE nexus_bearing_deg IS NULL"
        ).fetchone()[0]
        == 0
    )
    con.close()


def test_built_systems_point_at_authored_nations(tmp_path) -> None:
    """Every built system's nation is a real `nations/` record, never a stub (#66).

    A compiler stub is `(id, name=id)` with no government; the scribe authors the
    system's linked nation alongside the system so this never regresses.
    """
    out = tmp_path / "u.db"
    compile_universe(DATA, DDL, out)
    con = sqlite3.connect(out)
    stubbed = con.execute(
        "SELECT s.id, n.id FROM star_systems s JOIN nations n ON n.id = s.star_nation_id "
        "WHERE n.name = n.id AND n.government IS NULL"
    ).fetchall()
    assert stubbed == []
    # The last three stubs are now authored, with their canon names.
    names = dict(con.execute("SELECT id, name FROM nations").fetchall())
    assert names["masada"] == "Masada"
    assert names["silesia"] == "Silesian Confederacy"
    assert names["star-empire-of-manticore"] == "Star Empire of Manticore"
    con.close()


def _hyper() -> dict:
    return {
        "reference_cruise_c": {"warship": 0.6, "merchant": 0.5},
        "class_defaults": {
            "max_band": {
                "warship": 6,
                "warship_by_hull_prefix": {"BC": 7},
                "merchant": 4,
                "liner": 5,
            }
        },
    }


def test_transponders_and_modified_bit(tmp_path) -> None:
    """Codes are read off the records; modified derives from ovr_*."""
    from hvsim_data.compile import _assign_transponders

    con = sqlite3.connect(tmp_path / "t.db")
    con.executescript(DDL.read_text())
    con.execute("INSERT INTO nations (id,name,code,canon) VALUES ('n','N',42,1)")
    con.execute(
        "INSERT INTO ship_classes (id,name,affiliation_nation_id,code,canon) "
        "VALUES ('c','C','n',3,1)"
    )
    con.execute("INSERT INTO ships (id,name,class_id,hull_code,canon) VALUES ('s1','S1','c',1,1)")
    con.execute(
        "INSERT INTO ships (id,name,class_id,hull_code,ovr_max_g,canon) "
        "VALUES ('s2','S2','c',2,999,1)"
    )
    _assign_transponders(con)
    rows = dict(con.execute("SELECT id, transponder FROM ships").fetchall())
    assert rows == {"s1": "42.3.1", "s2": "42.3.2"}
    mods = dict(con.execute("SELECT id, modified FROM ships").fetchall())
    assert mods == {"s1": 0, "s2": 1}  # s2 has an override
    con.close()


def test_singleton_class_for_classless_ship(tmp_path) -> None:
    """A ship filed without a class gets an auto-created singleton class."""
    from hvsim_data.compile import _assign_transponders, _load_ships

    con = sqlite3.connect(tmp_path / "s.db")
    con.executescript(DDL.read_text())
    con.execute("INSERT INTO nations (id,name,code,canon) VALUES ('n','N',42,1)")
    _load_ships(con, [{"id": "lone-ship", "name": "Lone Ship", "canon": False}], "n", _hyper())
    _assign_transponders(con)
    assert con.execute("SELECT class_id, transponder FROM ships").fetchone() == (
        "lone-ship-class",
        "42.900.1",
    )
    cls = con.execute(
        "SELECT name, singleton, warship, max_hyper_band, real_cruise_velocity_c "
        "FROM ship_classes WHERE id='lone-ship-class'"
    ).fetchone()
    assert cls == ("Lone Ship class", 1, 0, 4, 0.5)
    con.close()


def test_class_defaults_come_from_data(tmp_path) -> None:
    """Band/cruise defaults and the warship rule: hyperspace.json, not literals."""
    from hvsim_data.compile import _load_ship_classes

    con = sqlite3.connect(tmp_path / "c.db")
    con.executescript(DDL.read_text())
    con.execute("INSERT INTO nations (id,name,code,canon) VALUES ('n','N',42,1)")
    classes = [
        {
            "id": "bc",
            "name": "BC",
            "code": 1,
            "ship_type": "battlecruiser",
            "navy": "N Navy",
            "hull_classification": "BC",
            "canon": True,
        },
        {
            "id": "ca",
            "name": "CA",
            "code": 2,
            "ship_type": "heavy cruiser",
            "navy": "N Navy",
            "hull_classification": "CA",
            "canon": True,
        },
        {"id": "liner", "name": "L", "code": 3, "ship_type": "passenger liner", "canon": True},
        {"id": "hauler", "name": "H", "code": 4, "ship_type": "freighter", "canon": True},
        # A navy without a hull classification is not a warship (the one rule).
        {
            "id": "aux",
            "name": "A",
            "code": 5,
            "ship_type": "tender",
            "navy": "N Navy",
            "canon": True,
        },
    ]
    _load_ship_classes(con, classes, "n", _hyper())
    got = {
        r[0]: r[1:]
        for r in con.execute(
            "SELECT id, warship, max_hyper_band, real_cruise_velocity_c, affiliation_nation_id "
            "FROM ship_classes"
        )
    }
    assert got == {
        "bc": (1, 7, 0.6, "n"),
        "ca": (1, 6, 0.6, "n"),
        "liner": (0, 5, 0.5, "n"),
        "hauler": (0, 4, 0.5, "n"),
        "aux": (0, 4, 0.5, "n"),
    }
    con.close()


def test_contract_version_has_one_home(tmp_path) -> None:
    """schema_meta.version is read from the DDL's first line, nowhere else."""
    from hvsim_data.compile import contract_version

    v = contract_version(DDL)
    out = tmp_path / "u.db"
    compile_universe(DATA, DDL, out)
    con = sqlite3.connect(out)
    assert con.execute("SELECT version FROM schema_meta").fetchone()[0] == v
    con.close()


def test_stub_systems_are_not_canon(tmp_path) -> None:
    out = tmp_path / "u.db"
    compile_universe(DATA, DDL, out)
    con = sqlite3.connect(out)
    stubs = con.execute(
        "SELECT id, canon FROM star_systems WHERE id NOT IN (SELECT system_id FROM stars) "
        "AND id != 'sol'"
    ).fetchall()
    assert stubs and all(canon == 0 for _, canon in stubs)
    con.close()


def test_wormhole_links_derive_from_termini(tmp_path) -> None:
    out = tmp_path / "u.db"
    compile_universe(DATA, DDL, out)
    con = sqlite3.connect(out)
    row = con.execute(
        "SELECT junction_id, from_system_id, to_system_id, to_terminus_name, distance_ly "
        "FROM wormhole_links WHERE id='wl-manticore-beowulf'"
    ).fetchone()
    assert row == ("manticore-junction", "manticore", "sigma-draconis", "beowulf-terminus", 475)
    # The authored non-wormhole edges are still there.
    assert con.execute(
        "SELECT junction_id FROM wormhole_links WHERE id='hl-sol-sigma-draconis'"
    ).fetchone() == (None,)
    con.close()


def test_a_failed_compile_writes_nothing(tmp_path) -> None:
    import shutil

    from hvsim_data.validate import DataError

    bad = tmp_path / "data"
    shutil.copytree(DATA, bad)
    (bad / "nations" / "masada.json").unlink()  # Endicott now names a missing nation
    out = tmp_path / "u.db"
    with pytest.raises(DataError) as exc:
        compile_universe(bad, DDL, out)
    assert any("endicott-system.json" in p and "masada" in p for p in exc.value.problems)
    assert not out.exists()


HL = {
    "O": 49.6,
    "B": 33.42,
    "A": 28.75,
    "F0": 26.42,
    "G2": 21.12,
    "M0": 13.2,
    "M2": 12.32,
    "Red Giant": 5.64,
}


def test_hyper_limit_lookup() -> None:
    """T2: full spectral types resolve to their own subclass, O/B/A interpolate."""
    import pytest

    from hvsim_data.compile import hyper_limit_for

    assert hyper_limit_for("G2", HL) == 21.12
    assert hyper_limit_for("G2V", HL) == 21.12
    assert hyper_limit_for("M2V", HL) == 12.32  # was M0 (13.2) via the old fallback
    assert hyper_limit_for("Red Giant", HL) == 5.64
    assert hyper_limit_for("B", HL) == 33.42
    assert hyper_limit_for("B5", HL) == pytest.approx(33.42 + (28.75 - 33.42) * 0.5)
    assert hyper_limit_for("A0", HL) == 28.75
    for bad in ("G", "X9", "white dwarf"):
        with pytest.raises(ValueError, match="no hyper limit"):
            hyper_limit_for(bad, HL, where="s:a")


def test_distance_ly_is_from_sol(tmp_path) -> None:
    """T1: star_systems.distance_ly is |coords|, not the authored reference distance."""
    import json
    import math

    out = tmp_path / "u.db"
    compile_universe(DATA, DDL, out)
    con = sqlite3.connect(out)
    rows = con.execute(
        "SELECT id, distance_ly, coord_x_ly, coord_y_ly, coord_z_ly FROM star_systems "
        "WHERE coord_x_ly IS NOT NULL AND id != 'sol'"
    ).fetchall()
    assert rows
    for sid, d, x, y, z in rows:
        assert d == pytest.approx(math.sqrt(x * x + y * y + z * z), abs=1e-2), sid
    # Erewhon is authored ~365 ly from Manticore (the Sprint 053 re-fit); the
    # artifact's distance_ly is from Sol, a different number.
    erewhon = dict((r[0], r[1]) for r in rows)["erewhon"]
    authored = json.loads((DATA / "systems" / "erewhon-system.json").read_text())
    assert authored["location"]["reference"] == "manticore"
    assert erewhon == pytest.approx(math.dist((0, 0, 0), (389.4, -6.2, 398.2)), abs=1.0)
    assert abs(erewhon - authored["location"]["distance_ly"]) > 100
    con.close()
