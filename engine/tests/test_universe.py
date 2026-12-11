"""Universe artifact loading + binary-aware placement.

Self-contained: builds a tiny artifact from the contract DDL and inserts a
binary system (Manticore-like) and a single-star system, then checks the
ephemeris places stars and planets sensibly. No dependency on the compiler tool.
"""

from __future__ import annotations

import pathlib
import sqlite3
import threading
from datetime import UTC, datetime

import pytest

from hvsim.universe import (
    AU_M,
    CONTRACT_VERSION,
    LMIN_M,
    Universe,
    body_positions,
    inter_system_distance,
    resolve_position,
    star_positions,
)

DDL = pathlib.Path(__file__).resolve().parents[2] / "contracts" / "universe-artifact" / "schema.sql"
WHEN = datetime(2026, 1, 1, tzinfo=UTC)


@pytest.fixture
def artifact_path(tmp_path) -> str:
    db = tmp_path / "u.db"
    con = sqlite3.connect(db)
    con.executescript(DDL.read_text())
    con.execute("INSERT INTO schema_meta (version) VALUES (?)", (CONTRACT_VERSION,))

    def add_system(sid: str, name: str, binary: int) -> None:
        con.execute(
            "INSERT INTO star_systems (id,name,canon,is_binary) VALUES (?,?,1,?)",
            (sid, name, binary),
        )

    def add_star(sid: str, system: str, role: str, mass: float) -> None:
        con.execute(
            "INSERT INTO stars (id,system_id,name,role,mass_solar,canon) VALUES (?,?,?,?,?,1)",
            (sid, system, sid, role, mass),
        )

    def add_planet(sid: str, system: str, star: str, a_au: float, period: float) -> None:
        con.execute(
            "INSERT INTO bodies (id,system_id,parent_star_id,name,type,orbit_index,canon,"
            "orbit_determined,a_au,e,i_deg,l_deg,long_peri_deg,long_node_deg,period_days) "
            "VALUES (?,?,?,?,'planet',3,1,1,?,0.0,0,0,0,0,?)",
            (sid, system, star, sid, a_au, period),
        )

    # Binary system (Manticore numbers) + a planet around the primary.
    add_system("manticore", "Manticore", 1)
    con.execute(
        "INSERT INTO binaries (system_id,eccentricity,barycenter_a_lmin,barycenter_b_lmin,"
        "separation_periastron_lmin,separation_apastron_lmin,canon) VALUES (?,?,?,?,?,?,1)",
        ("manticore", 0.12, 333, 406, 650, 827),
    )
    add_star("manticore:a", "manticore", "primary", 1.12)
    add_star("manticore:b", "manticore", "secondary", 0.92)
    add_planet("manticore:manticore", "manticore", "manticore:a", 1.5, 632)

    # Single-star system + a planet.
    add_system("yeltsin", "Yeltsin", 0)
    add_star("yeltsin:s", "yeltsin", "primary", 1.3)
    add_planet("yeltsin:grayson", "yeltsin", "yeltsin:s", 1.62, 650)

    # Sol: an ordinary system at the frame origin (Sprint 044), a JPL-style planet
    # (elements + per-century rates) and a station riding it.
    add_system("sol", "Sol", 0)
    add_star("sol:sol", "sol", "primary", 1.0)
    con.execute(
        "INSERT INTO bodies (id,system_id,parent_star_id,name,type,orbit_index,canon,"
        "orbit_determined,a_au,e,i_deg,l_deg,long_peri_deg,long_node_deg,period_days,"
        "a_au_cy,e_cy,i_deg_cy,l_deg_cy,long_peri_deg_cy,long_node_deg_cy) "
        "VALUES ('sol:saturn','sol','sol:sol','Saturn','planet',6,1,1,"
        "9.53667594,0.05386179,2.48599187,49.95424423,92.59887831,113.66242448,NULL,"
        "-0.00125060,-0.00050991,0.00193609,1222.49362201,-0.41897216,-0.28867794)"
    )
    con.execute(
        "INSERT INTO places (id,system_id,name,type,rides_on_body_id,canon) "
        "VALUES ('sol:ring-station','sol','Ring Station','orbital_station','sol:saturn',0)"
    )
    con.execute("UPDATE star_systems SET coord_x_ly=0,coord_y_ly=0,coord_z_ly=0 WHERE id='sol'")

    # Galactic-frame coordinates + a wormhole junction/link.
    con.execute(
        "UPDATE star_systems SET coord_x_ly=0,coord_y_ly=0,coord_z_ly=512 WHERE id='manticore'"
    )
    con.execute(
        "UPDATE star_systems SET coord_x_ly=21.9,coord_y_ly=0,coord_z_ly=533.9 WHERE id='yeltsin'"
    )
    con.execute(
        "INSERT INTO wormhole_junctions (id,name,host_system_id,nexus_dist_lmin,"
        "nexus_bearing_deg,canon) VALUES (?,?,?,?,?,1)",
        ("mj", "Manticore Junction", "manticore", 420.0, 90.0),
    )
    con.execute(
        "INSERT INTO wormhole_links (id,junction_id,from_system_id,to_system_id,distance_ly,"
        "transit,canon) VALUES (?,?,?,?,?,?,1)",
        ("wl", "mj", "manticore", "yeltsin", 99, "instant"),
    )

    con.commit()
    con.close()
    return str(db)


@pytest.fixture
def universe(artifact_path: str) -> Universe:
    return Universe.open(artifact_path)


def test_concurrent_access_is_threadsafe(universe: Universe) -> None:
    """Per-thread connections: concurrent reads never error or interleave-corrupt.

    Regression for the shared-connection race (one sqlite3.Connection used across
    FastAPI's threadpool returned wrong/empty rows -> intermittent 500s / empty
    Flight Planner). Each thread must get its own connection and consistent results.
    """
    errors: list[Exception] = []
    con_ids: dict[str, int] = {}
    barrier = threading.Barrier(8)

    def work() -> None:
        try:
            barrier.wait()  # maximise overlap
            for _ in range(40):
                assert len(universe.systems()) >= 1
                assert universe.system("manticore") is not None
                assert len(universe.stars("manticore")) == 2
            con_ids[threading.current_thread().name] = id(universe.con)
        except Exception as e:  # noqa: BLE001 - record for the assertion below
            errors.append(e)

    threads = [threading.Thread(target=work, name=f"t{i}") for i in range(8)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()

    assert not errors, errors
    # Distinct threads got distinct connections (the fix), not one shared object.
    assert len(set(con_ids.values())) == len(con_ids) == 8


def test_binary_separation_in_canon_range(universe: Universe) -> None:
    sp = star_positions(universe, "manticore", WHEN)
    ra = sp["manticore:a"].norm()
    rb = sp["manticore:b"].norm()
    sep_lmin = (sp["manticore:a"] - sp["manticore:b"]).norm() / LMIN_M
    assert 650.0 <= sep_lmin <= 827.0
    # Phase-independent invariants: stars are collinear through the barycenter
    # (the parts sum to the separation) and split by inverse mass ratio.
    assert (ra + rb) / LMIN_M == pytest.approx(sep_lmin, rel=1e-9)
    assert ra / rb == pytest.approx(0.92 / 1.12, rel=1e-6)


def test_planet_orbits_its_star(universe: Universe) -> None:
    sp = star_positions(universe, "manticore", WHEN)
    bp = body_positions(universe, "manticore", WHEN)
    dist_au = (bp["manticore:manticore"] - sp["manticore:a"]).norm() / AU_M
    assert dist_au == pytest.approx(1.5, abs=1e-6)  # e=0 -> exactly a


def test_single_star_planet(universe: Universe) -> None:
    bp = body_positions(universe, "yeltsin", WHEN)
    assert bp["yeltsin:grayson"].norm() / AU_M == pytest.approx(1.62, abs=1e-6)


def test_resolver_and_determinism(universe: Universe) -> None:
    a = resolve_position(universe, "manticore", "manticore:manticore", WHEN)
    b = resolve_position(universe, "manticore", "manticore:manticore", WHEN)
    assert a == b and a is not None
    # Sol is an ordinary artifact system (Sprint 044). Filed routes and the UI have
    # long sent Sol bodies bare; a bare id is qualified by the system it is read in.
    saturn = resolve_position(universe, "sol", "sol:saturn", WHEN)
    assert saturn is not None
    assert resolve_position(universe, "sol", "saturn", WHEN) == saturn
    assert 9.0 < saturn.norm() / AU_M < 10.1  # JPL elements + rates, propagated
    # A place riding a body resolves to that body.
    assert resolve_position(universe, "sol", "ring-station", WHEN) == saturn
    assert resolve_position(universe, "sol", "pluto", WHEN) is None
    assert resolve_position(None, "sol", "saturn", WHEN) is None


def test_junction_nexus_position(universe: Universe) -> None:
    # 420 lmin at bearing 90 deg -> along +Y in the host system frame, Z ~ 0.
    p = universe.junction_nexus_position("mj")
    assert p is not None
    assert p.norm() == pytest.approx(420.0 * LMIN_M, rel=1e-9)
    assert p.y == pytest.approx(420.0 * LMIN_M, rel=1e-9)
    assert p.x == pytest.approx(0.0, abs=1.0) and p.z == 0.0
    # Unknown junction (or one with no nexus distance) -> None.
    assert universe.junction_nexus_position("nope") is None


def test_inter_system_distance(universe: Universe) -> None:
    # Directly wormhole-linked -> canon span.
    canon = inter_system_distance(universe, "manticore", "yeltsin")
    assert canon["method"] == "wormhole-canon"
    assert canon["distance_ly"] == 99
    # Not linked -> frame Euclidean (Sol is the origin).
    frame = inter_system_distance(universe, "sol", "manticore")
    assert frame["method"] == "frame"
    assert frame["distance_ly"] == pytest.approx(512.0, abs=0.1)


def test_systems_endpoints(artifact_path: str) -> None:
    from fastapi.testclient import TestClient

    from hvsim.api.app import create_app

    client = TestClient(create_app(database_url="sqlite://", universe_db=artifact_path))
    systems = client.get("/systems").json()
    assert {"manticore", "yeltsin"} <= {s["id"] for s in systems}
    assert next(s for s in systems if s["id"] == "manticore")["coordinates"]["z_ly"] == 512
    bodies = client.get("/systems/manticore/bodies").json()
    assert any(b["id"] == "manticore:manticore" for b in bodies)
    assert client.get("/systems/nope/bodies").status_code == 404
    assert len(client.get("/wormholes").json()) == 1
    junctions = client.get("/junctions").json()
    assert len(junctions) == 1
    # The nexus in-system point is exposed (km+AU) for the UI marker + queued ships.
    nexus = junctions[0]["nexus_position"]
    assert nexus is not None and nexus["au"]["y"] > 0
    dist = client.get("/systems/manticore/distance/yeltsin").json()
    assert dist["distance_ly"] == 99 and dist["method"] == "wormhole-canon"
