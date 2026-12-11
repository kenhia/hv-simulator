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
    # schema_meta version recorded.
    assert con.execute("SELECT version FROM schema_meta").fetchone()[0] == "0.5.0"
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


def test_transponder_modified_and_validation(tmp_path) -> None:
    """_assign_transponders derives modified from ovr_* and rejects missing codes."""
    import pytest

    from hvsim_data.compile import _assign_transponders

    con = sqlite3.connect(tmp_path / "t.db")
    con.executescript(DDL.read_text())
    con.execute("INSERT INTO nations (id,name,canon) VALUES ('n','N',1)")
    con.execute(
        "INSERT INTO ship_classes (id,name,affiliation_nation_id,canon) VALUES ('c','C','n',1)"
    )
    con.execute("INSERT INTO ships (id,name,class_id,canon) VALUES ('s1','S1','c',1)")
    con.execute("INSERT INTO ships (id,name,class_id,ovr_max_g,canon) VALUES ('s2','S2','c',999,1)")
    codes = {"nations": {"n": 42}, "classes": {"c": 3}}
    _assign_transponders(con, codes)
    rows = dict(con.execute("SELECT id, transponder FROM ships").fetchall())
    assert rows["s1"] == "42.3.1" and rows["s2"] == "42.3.2"
    mods = dict(con.execute("SELECT id, modified FROM ships").fetchall())
    assert mods["s1"] == 0 and mods["s2"] == 1  # s2 has an override

    # A nation without a registered code is a build error.
    con.execute("INSERT INTO nations (id,name,canon) VALUES ('m','M',1)")
    with pytest.raises(ValueError, match="no transponder code"):
        _assign_transponders(con, codes)
    con.close()


def test_singleton_class_for_classless_ship(tmp_path) -> None:
    """A ship filed without a class gets an auto-created singleton class."""

    from hvsim_data.compile import _load_ship_classes, _load_ships

    con = sqlite3.connect(tmp_path / "s.db")
    con.executescript(DDL.read_text())
    _load_ship_classes(con, {"classes": []})
    _load_ships(con, {"ships": [{"id": "lone-ship", "name": "Lone Ship"}]})
    row = con.execute("SELECT class_id FROM ships WHERE id='lone-ship'").fetchone()
    assert row[0] == "lone-ship-class"
    cls = con.execute(
        "SELECT name, singleton FROM ship_classes WHERE id='lone-ship-class'"
    ).fetchone()
    assert cls == ("Lone Ship class", 1)
    con.close()


def test_unknown_class_is_rejected(tmp_path) -> None:
    import pytest

    from hvsim_data.compile import _load_ship_classes, _load_ships

    con = sqlite3.connect(tmp_path / "x.db")
    con.executescript(DDL.read_text())
    _load_ship_classes(con, {"classes": []})
    with pytest.raises(ValueError, match="unknown class"):
        _load_ships(con, {"ships": [{"id": "s1", "name": "S1", "class_id": "ghost"}]})
    con.close()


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
    # Erewhon is authored 250 ly from Manticore; from Sol it is much further.
    erewhon = dict((r[0], r[1]) for r in rows)["erewhon"]
    authored = json.loads((DATA / "systems" / "erewhon-system.json").read_text())
    assert authored["location"]["distance_ly"] == 250
    assert erewhon > 400  # ~460 ly: Manticore is 512 ly out, Erewhon 250 ly east of it
    con.close()
