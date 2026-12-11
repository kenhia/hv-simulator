"""Galaxy fleet API: file a planner route (by transponder), fly it, board it."""

from __future__ import annotations

import pathlib
import sqlite3
import urllib.parse
from datetime import UTC, datetime

import pytest
from fastapi.testclient import TestClient

from hvsim.api.app import create_app
from hvsim.clock import SimClock
from hvsim.universe import CONTRACT_VERSION, ContractMismatch

DDL = pathlib.Path(__file__).resolve().parents[2] / "contracts" / "universe-artifact" / "schema.sql"

# A filed route for war-1 (transponder 1.1.1): alpha -> beta(hyper) -> gamma(wormhole) -> body.
DEPART = "1890-01-01T00:00:00+00:00"
ROUTE = {
    "schema": "hvsim.filed-route/v1",
    "ship": "1.1.1",
    "origin": {"system": "alpha", "body": "alpha:p1"},
    "depart_at": DEPART,
    "legs": [
        {"mode": "hyper", "to_system": "beta"},
        {"mode": "wormhole", "to_system": "gamma"},
        {"mode": "hyper", "to_system": "gamma", "to_body": "gamma:p1"},
    ],
}


@pytest.fixture
def artifact_path(tmp_path) -> str:
    db = tmp_path / "u.db"
    con = sqlite3.connect(db)
    con.executescript(DDL.read_text())
    con.execute("INSERT INTO schema_meta (version) VALUES (?)", (CONTRACT_VERSION,))

    def system(sid, z):
        con.execute(
            "INSERT INTO star_systems (id,name,canon,is_binary,coord_x_ly,coord_y_ly,coord_z_ly) "
            "VALUES (?,?,1,0,0,0,?)",
            (sid, sid, z),
        )
        con.execute(
            "INSERT INTO stars (id,system_id,name,role,mass_solar,hyper_limit_lmin,canon) "
            "VALUES (?,?,?,'primary',1.0,20.0,1)",
            (f"{sid}:s", sid, sid),
        )
        con.execute(
            "INSERT INTO bodies (id,system_id,parent_star_id,name,type,orbit_index,canon,"
            "orbit_determined,a_au,e,i_deg,l_deg,long_peri_deg,long_node_deg,period_days) "
            "VALUES (?,?,?,?,'planet',3,1,1,1.0,0,0,0,0,0,365.25)",
            (f"{sid}:p1", sid, f"{sid}:s", sid),
        )

    system("alpha", 0.0)
    system("beta", 40.0)
    system("gamma", 71.0)
    for order, name, mult in [(4, "Delta", 2178), (7, "Eta", 4294)]:
        con.execute(
            "INSERT INTO hyperspace_bands (band_order,name,velocity_multiplier,multiplier_canon,"
            "translation_bleed_off_pct,bleed_off_canon,unattainable,canon) "
            "VALUES (?,?,?,1,60,1,0,1)",
            (order, name, mult),
        )
    con.execute(
        "INSERT INTO hyperspace_model (id,warship_real_velocity_c,merchant_real_velocity_c,"
        "non_crash_translation_c,alpha_entry_max_velocity_c,canon) VALUES (1,0.6,0.5,0.2,0.3,1)"
    )
    con.execute(
        "INSERT INTO ship_classes (id,name,navy,hull_classification,max_g,max_hyper_band,"
        "real_cruise_velocity_c,mass_tons,code,warship,canon) "
        "VALUES ('warbird','Warbird','TSN','BC',600,7,0.6,2500000,1,1,1)"
    )
    con.execute(
        "INSERT INTO ships (id,name,class_id,hull_code,transponder,canon) "
        "VALUES ('war-1','HMS War','warbird',1,'1.1.1',1)"
    )
    con.execute(
        "INSERT INTO ships (id,name,class_id,hull_code,transponder,canon) "
        "VALUES ('war-2','HMS Two','warbird',2,'1.1.2',1)"
    )
    con.execute(
        "INSERT INTO transit_model (id,formula,coeff_a,coeff_b,buffer_normal_s,buffer_emergency_s,"
        "comm_range_ls,canon) VALUES (1,'A',0.0,0.0,300,120,2.0,0)"
    )
    # No nexus location on bj: the run-out-to-nexus (Sprint 037) is unit-tested in
    # test_route; here the queue/board tests want ships queued right at WORM_AT, so
    # a nexus-less junction (queue-in-place) keeps them time-focused.
    con.execute(
        "INSERT INTO wormhole_junctions (id,name,host_system_id,traffic_intensity,canon) "
        "VALUES ('bj','BJ','beta',3.0,1)"
    )
    con.execute(
        "INSERT INTO wormhole_links (id,junction_id,from_system_id,to_system_id,distance_ly,"
        "transit,canon) VALUES ('wl','bj','beta','gamma',31,'instant',1)"
    )
    con.execute(
        "INSERT INTO places (id,system_id,name,type,rides_on_body_id,canon) "
        "VALUES ('beta:station','beta','Beta Station','naval_station','beta:p1',1)"
    )
    con.commit()
    con.close()
    return str(db)


@pytest.fixture
def client(artifact_path: str, tmp_path) -> TestClient:
    db = tmp_path / "api.db"
    return TestClient(
        create_app(database_url=f"sqlite:///{db}", universe_db=artifact_path, dev_clock=False)
    )


def test_file_route_and_state(client: TestClient) -> None:
    r = client.post("/fleet/routes", json=ROUTE)
    assert r.status_code == 201, r.text
    body = r.json()
    assert body["transponder"] == "1.1.1"
    assert [s["kind"] for s in body["segments"]] == [
        "transit",
        "hyper_cruise",
        "wormhole_queue",
        "wormhole_transit",
        "transit",
        "hyper_cruise",
        "transit",
    ]
    # State long after departure -> arrived in the destination system.
    st = client.get("/fleet/1.1.1/state").json()
    assert st["phase"] == "arrived"
    assert st["system"] == "gamma"
    assert st["transponder"] == "1.1.1"
    # A mid-trip sample reports the galactic-frame interstellar leg.
    mid = client.get("/fleet/1.1.1/state", params={"at": "1890-01-03T00:00:00+00:00"}).json()
    assert mid["phase"] in ("transit", "hyper_cruise", "wormhole_transit")


def test_fleet_board(client: TestClient) -> None:
    client.post("/fleet/routes", json=ROUTE)
    fleet = client.get("/fleet").json()
    assert len(fleet["ships"]) == 1
    assert fleet["ships"][0]["transponder"] == "1.1.1"
    assert fleet["ships"][0]["ship"] == "HMS War"


def test_unknown_transponder_404(client: TestClient) -> None:
    bad = {**ROUTE, "ship": "9.9.9"}
    assert client.post("/fleet/routes", json=bad).status_code == 404


def test_at_origin_guard(client: TestClient, artifact_path: str, tmp_path) -> None:
    client.post("/fleet/routes", json=ROUTE)  # arrives at gamma (depart 1890)
    # Re-file from alpha while the ship is at gamma -> rejected (not at origin).
    assert client.post("/fleet/routes", json=ROUTE).status_code == 409
    # Dev mode bypasses the guard.
    dev = TestClient(
        create_app(
            database_url=f"sqlite:///{tmp_path / 'dev.db'}",
            universe_db=artifact_path,
            dev_clock=True,
        )
    )
    dev.post("/fleet/routes", json=ROUTE)
    assert dev.post("/fleet/routes", json=ROUTE).status_code == 201


def test_abort_route(client: TestClient) -> None:
    client.post("/fleet/routes", json=ROUTE)
    assert client.delete("/fleet/1.1.1/route").status_code == 200
    assert client.get("/fleet/1.1.1/state").status_code == 404


def test_routes_need_artifact(tmp_path) -> None:
    # No universe_db configured -> galaxy routes unavailable (503); /health still up.
    bare = TestClient(create_app(database_url=f"sqlite:///{tmp_path / 'bare.db'}"))
    assert bare.post("/fleet/routes", json=ROUTE).status_code == 503
    assert bare.get("/health").status_code == 200


# --- Sprint 020: deployed queue board + junction queue endpoint ---------------

WORM_AT = "1890-01-01T00:00:00+00:00"


def _file_wormhole(client: TestClient, transponder: str, depart: str = WORM_AT) -> None:
    """File a bare beta -> gamma junction hop (arrival == depart, so queues interleave)."""
    r = client.post(
        "/fleet/routes",
        json={
            "schema": "hvsim.filed-route/v1",
            "ship": transponder,
            "origin": {"system": "beta", "body": "beta:p1"},
            "depart_at": depart,
            "legs": [{"mode": "wormhole", "to_system": "gamma"}],
        },
    )
    assert r.status_code == 201, r.text


def _q(when: str) -> str:
    return urllib.parse.quote(when)


def test_fleet_board_interleaves_queue(client: TestClient) -> None:
    _file_wormhole(client, "1.1.1")
    _file_wormhole(client, "1.1.2")
    ships = {s["transponder"]: s for s in client.get(f"/fleet?at={_q(WORM_AT)}").json()["ships"]}
    a, b = ships["1.1.1"], ships["1.1.2"]
    assert a["phase"] == b["phase"] == "queued"
    # Real-ship interleaving: B (higher transponder) sits strictly behind A.
    assert a["queue_position"] is not None and b["queue_position"] > a["queue_position"]


def test_a_later_filing_does_not_move_an_earlier_ships_eta(client: TestClient) -> None:
    # #67: 1.1.2 files first, departing (and so arriving at the junction) 5 minutes
    # after 1.1.1, which files second. The newcomer must not push the earlier
    # filer's slot — the ETA it was quoted at filing time still holds.
    _file_wormhole(client, "1.1.2", depart="1890-01-01T00:05:00+00:00")
    quoted = client.get("/fleet/1.1.2/route").json()["arrival"]
    _file_wormhole(client, "1.1.1")
    assert client.get("/fleet/1.1.2/route").json()["arrival"] == quoted
    # The later filer is the one that gives way (it queues behind, despite arriving
    # first), so the fold really did contend for the slot.
    queued_at = max(
        next(
            sg["t_start"]
            for sg in client.get(f"/fleet/{tp}/route").json()["segments"]
            if sg["kind"] == "wormhole_queue"
        )
        for tp in ("1.1.1", "1.1.2")
    )
    ships = {s["transponder"]: s for s in client.get(f"/fleet?at={_q(queued_at)}").json()["ships"]}
    assert ships["1.1.1"]["queue_position"] > ships["1.1.2"]["queue_position"]


def test_junction_queue_endpoint(client: TestClient) -> None:
    _file_wormhole(client, "1.1.1")
    _file_wormhole(client, "1.1.2")
    q = client.get(f"/junctions/bj/queue?at={_q(WORM_AT)}").json()
    assert q["junction_id"] == "bj" and q["traffic_intensity"] == 3.0
    entries = q["entries"]
    # Positions are 1..N, front-first, with non-decreasing transit ETAs.
    assert [e["position"] for e in entries] == list(range(1, len(entries) + 1))
    etas = [e["transit_eta"] for e in entries]
    assert etas == sorted(etas)
    # Both real ships appear (by transponder), plus phantom (null) traffic ahead.
    tps = [e["transponder"] for e in entries]
    assert "1.1.1" in tps and "1.1.2" in tps
    assert None in tps  # phantom traffic


def test_junction_queue_unknown_404(client: TestClient) -> None:
    assert client.get("/junctions/nope/queue").status_code == 404


def test_junction_queue_metrics(artifact_path: str, tmp_path) -> None:
    dev = TestClient(
        create_app(
            database_url=f"sqlite:///{tmp_path / 'm.db'}",
            universe_db=artifact_path,
            dev_clock=True,
        )
    )
    _file_wormhole(dev, "1.1.1")
    _file_wormhole(dev, "1.1.2")
    dev.put("/clock", json={"jump_to": WORM_AT})  # freeze "now" inside the queue window
    metrics = dev.get("/metrics").text
    prefix = 'hvsim_junction_queue_depth{junction="bj"}'
    line = next(ln for ln in metrics.splitlines() if ln.startswith(prefix))
    assert float(line.rsplit(" ", 1)[1]) == 2.0  # both real ships queued now


# --- Sprint 022: system detail + places (the system-zoom data) ----------------


def test_system_detail(client: TestClient) -> None:
    d = client.get("/systems/beta").json()
    assert d["id"] == "beta" and d["is_binary"] is False
    assert [s["hyper_limit_lmin"] for s in d["stars"]] == [20.0]
    assert d["primary_hyper_limit_lmin"] == 20.0
    assert d["primary_hyper_limit_au"] > 0  # the ring radius the system view draws
    # A single star sits at the system origin (the map draws it there). Binaries get
    # mass-ratio offsets (covered in test_universe); here just the single-star case.
    assert d["stars"][0]["position"]["au"] == {"x": 0.0, "y": 0.0, "z": 0.0}
    assert client.get("/systems/nope").status_code == 404


def test_system_places(client: TestClient) -> None:
    pl = client.get("/systems/beta/places").json()
    assert [p["id"] for p in pl] == ["beta:station"]
    p = pl[0]
    assert p["rides_on_body_id"] == "beta:p1"
    assert p["position"] is not None  # rides on a body -> co-located with it
    assert client.get("/systems/nope/places").status_code == 404


# --- Sprint 023: route segments for the Ship Timeline -------------------------


def test_fleet_route_segments(client: TestClient) -> None:
    client.post("/fleet/routes", json=ROUTE)
    r = client.get("/fleet/1.1.1/route")
    assert r.status_code == 200, r.text
    body = r.json()
    assert body["transponder"] == "1.1.1"
    kinds = [s["kind"] for s in body["segments"]]
    assert "hyper_cruise" in kinds and "wormhole_queue" in kinds
    assert client.get("/fleet/9.9.9/route").status_code == 404


# --- Sprint 026: POST /plan (preview a route, not filed) ----------------------


def test_plan_single_destination(client: TestClient) -> None:
    r = client.post(
        "/plan",
        json={
            "ship": "1.1.1",
            "origin": {"system": "alpha", "body": "alpha:p1"},
            "waypoints": [{"system": "gamma", "body": "gamma:p1"}],
        },
    )
    assert r.status_code == 200, r.text
    body = r.json()
    assert body["route"]["transponder"] == "1.1.1"
    assert body["route"]["status"] == "planned"
    assert len(body["route"]["segments"]) > 0
    # The returned filed doc commits cleanly to /fleet/routes.
    assert client.post("/fleet/routes", json=body["filed"]).status_code == 201


def test_plan_multi_waypoint_with_layover(client: TestClient) -> None:
    r = client.post(
        "/plan",
        json={
            "ship": "1.1.1",
            "origin": {"system": "alpha", "body": "alpha:p1"},
            "waypoints": [
                {"system": "beta", "body": "beta:p1", "layover_s": 7200},
                {"system": "gamma", "body": "gamma:p1"},
            ],
        },
    )
    assert r.status_code == 200, r.text
    legs = r.json()["filed"]["legs"]
    # Visits beta then gamma; the beta-reaching leg carries the 2 h layover.
    assert any(lg["layover_s"] == 7200 for lg in legs)
    assert legs[-1]["to_body"] == "gamma:p1"


def test_plan_errors(client: TestClient) -> None:
    base = {"origin": {"system": "alpha", "body": "alpha:p1"}}
    assert (
        client.post(
            "/plan", json={**base, "ship": "9.9.9", "waypoints": [{"system": "gamma", "body": "g"}]}
        ).status_code
        == 404
    )
    assert (
        client.post(
            "/plan",
            json={**base, "ship": "1.1.1", "waypoints": [{"system": "nowhere", "body": "x"}]},
        ).status_code
        == 422
    )


# --- Sprint 027: ship catalog (the Flight Planner's picker) -------------------


def test_ship_catalog(client: TestClient) -> None:
    by = {s["transponder"]: s for s in client.get("/fleet/ships").json()}
    assert "1.1.1" in by and "1.1.2" in by
    assert by["1.1.1"]["military"] is True  # warbird is a warship (ship_classes.warship)
    assert by["1.1.1"]["under_way"] is False and by["1.1.1"]["location_body"] is None  # idle
    # File a 1890 route; long after departure the ship has ARRIVED -> at rest at the
    # final body, NOT under way (the bug: a stale "active" row read as under way).
    client.post("/fleet/routes", json=ROUTE)
    after = {s["transponder"]: s for s in client.get("/fleet/ships").json()}
    assert after["1.1.1"]["under_way"] is False
    assert after["1.1.1"]["location_body"] == "gamma:p1"  # current navigable point


def test_ship_catalog_under_way(artifact_path: str, tmp_path) -> None:
    dev = TestClient(
        create_app(
            database_url=f"sqlite:///{tmp_path / 'm.db'}", universe_db=artifact_path, dev_clock=True
        )
    )
    dev.post("/fleet/routes", json=ROUTE)
    dev.put("/clock", json={"jump_to": "1890-01-03T00:00:00Z"})  # mid-flight
    by = {s["transponder"]: s for s in dev.get("/fleet/ships").json()}
    assert by["1.1.1"]["under_way"] is True
    assert by["1.1.1"]["location_body"] is None


# --- Repeating routes over HTTP (Sprint 039, #59) -------------------------------


@pytest.fixture
def loop_client(artifact_path: str, tmp_path) -> TestClient:
    """A client whose sim clock sits at the routes' 1890 epoch.

    Repeating routes are walked from their start to *now*, so a fixture clock
    parked in 2026 would make every query walk four millennia of cycles. Real
    deployments file from the current instant; the tests should too.
    """
    db = tmp_path / "api.db"
    return TestClient(
        create_app(
            database_url=f"sqlite:///{db}",
            universe_db=artifact_path,
            dev_clock=False,
            clock=SimClock(sim_epoch=datetime(1890, 1, 1, tzinfo=UTC)),
        )
    )


# A courier loop: alpha:p1 -> beta:p1 (hyper) -> home again, layovers 1-4 h.
LOOP = {
    "ship": "1.1.1",
    "origin": {"system": "alpha", "body": "alpha:p1"},
    "depart_at": DEPART,
    "legs": [
        {"mode": "hyper", "to_system": "beta", "to_body": "beta:p1"},
        {"mode": "hyper", "to_system": "alpha", "to_body": "alpha:p1"},
    ],
    "repeat": {"layovers": [{"min_s": 3600, "max_s": 14400}, {"min_s": 7200, "max_s": 21600}]},
}


def test_file_a_repeating_route(loop_client: TestClient) -> None:
    r = loop_client.post("/fleet/routes", json=LOOP)
    assert r.status_code == 201, r.text
    body = r.json()
    assert body["cycle"] == 1 and body["cycles"] is None  # cycle 1 of forever
    assert body["segments"][-1]["kind"] == "layover"  # ends holding at the origin


def test_a_repeating_ship_never_arrives(loop_client: TestClient) -> None:
    loop_client.post("/fleet/routes", json=LOOP)
    first = loop_client.get("/fleet/1.1.1/route").json()
    # Sample well past the first cycle: the ship is on a later cycle, still flying.
    later = loop_client.get(f"/fleet/1.1.1/state?at={_q(first['arrival'])}").json()
    assert later["phase"] != "arrived"
    assert later["cycle"] > 1


def test_repeating_state_is_stable_when_requeried(loop_client: TestClient) -> None:
    loop_client.post("/fleet/routes", json=LOOP)
    at = "1890-01-20T00:00:00+00:00"
    a = loop_client.get(f"/fleet/1.1.1/state?at={_q(at)}").json()
    b = loop_client.get(f"/fleet/1.1.1/state?at={_q(at)}").json()
    assert a == b  # analytic, not stateful — the whole point


def test_the_board_shows_the_cycle(loop_client: TestClient) -> None:
    loop_client.post("/fleet/routes", json=LOOP)
    at = "1890-01-20T00:00:00+00:00"
    entry = loop_client.get(f"/fleet?at={_q(at)}").json()["ships"][0]
    assert entry["cycle"] >= 1 and entry["cycles"] is None


def test_a_finite_loop_ends_arrived_at_its_origin(loop_client: TestClient) -> None:
    r = loop_client.post("/fleet/routes", json={**LOOP, "repeat": {**LOOP["repeat"], "cycles": 2}})
    assert r.status_code == 201, r.text
    st = loop_client.get(f"/fleet/1.1.1/state?at={_q('1900-01-01T00:00:00+00:00')}").json()
    assert st["phase"] == "arrived"
    assert st["cycle"] == 2 and st["cycles"] == 2
    assert st["system"] == "alpha"


def test_a_one_shot_route_reports_no_cycle(loop_client: TestClient) -> None:
    loop_client.post("/fleet/routes", json=ROUTE)
    st = loop_client.get("/fleet/1.1.1/state").json()
    assert st["cycle"] is None and st["cycles"] is None


def test_a_loop_must_return_to_its_origin(loop_client: TestClient) -> None:
    bad = {**LOOP, "legs": LOOP["legs"][:1]}  # ends at beta:p1
    r = loop_client.post("/fleet/routes", json=bad)
    assert r.status_code == 422
    assert "return to its origin" in r.json()["detail"]


# --- Sprint 040: the memoized fleet resolve (#476) ----------------------------


def _spy_on_compiles(monkeypatch) -> list:
    """Record every route compile the API performs from here on."""
    import hvsim.api.app as app_mod

    seen: list = []
    real = app_mod.compiled_at

    def counting(doc, u, when):
        seen.append(doc["ship"])
        return real(doc, u, when)

    monkeypatch.setattr(app_mod, "compiled_at", counting)
    return seen


def test_polling_the_board_reuses_one_resolve(client: TestClient, monkeypatch) -> None:
    """A dashboard polling every 5s must not recompile the fleet every request."""
    client.post("/fleet/routes", json=ROUTE)
    client.get("/fleet")  # warm the memo
    compiles = _spy_on_compiles(monkeypatch)
    for _ in range(3):
        assert len(client.get("/fleet").json()["ships"]) == 1
    assert client.get("/fleet/1.1.1/state").status_code == 200
    assert compiles == []  # every one of those was served from the memo


def test_filing_a_route_invalidates_the_memo(client: TestClient, monkeypatch) -> None:
    client.post("/fleet/routes", json=ROUTE)
    client.get("/fleet")  # warm
    _file_wormhole(client, "1.1.2")  # the active route-set has changed
    compiles = _spy_on_compiles(monkeypatch)
    assert len(client.get("/fleet").json()["ships"]) == 2
    assert sorted(compiles) == ["1.1.1", "1.1.2"]  # recompiled, not served stale
    compiles.clear()
    client.get("/fleet")
    assert compiles == []  # ...and the new route-set is memoized in its turn


def test_aborting_a_route_invalidates_the_memo(client: TestClient) -> None:
    client.post("/fleet/routes", json=ROUTE)
    assert len(client.get("/fleet").json()["ships"]) == 1  # warm
    assert client.delete("/fleet/1.1.1/route").status_code == 200
    assert client.get("/fleet").json()["ships"] == []  # a stale memo would still show it


def test_the_memo_does_not_outlive_a_repeating_cycle(client: TestClient) -> None:
    """The bound that makes the memo correct: a cycle boundary must not be crossed.

    Without a validity window the first query's compilation would be reused
    forever, and the board would report cycle 1 for the rest of the ship's life.
    """
    r = client.post(
        "/fleet/routes",
        json={
            "schema": "hvsim.filed-route/v1",
            "ship": "1.1.1",
            "origin": {"system": "alpha", "body": "alpha:p1"},
            "depart_at": DEPART,
            "legs": [
                {"mode": "hyper", "to_system": "beta", "to_body": "beta:p1"},
                {"mode": "hyper", "to_system": "alpha", "to_body": "alpha:p1"},
            ],
            "repeat": {"layovers": [{"min_s": 3600, "max_s": 7200}] * 2, "seed": 7},
        },
    )
    assert r.status_code == 201, r.text
    at_start = client.get("/fleet/1.1.1/state", params={"at": DEPART}).json()
    assert at_start["cycle"] == 1
    later = datetime(1890, 3, 1, tzinfo=UTC)  # many round trips downstream
    at_later = client.get("/fleet/1.1.1/state", params={"at": later.isoformat()}).json()
    assert at_later["cycle"] > 1


# --- Sprint 042: contract guard + nations ------------------------------------


def test_contract_version_matches_the_ddl() -> None:
    """The engine's constant is pinned to the DDL's first line (the version's home)."""
    first = DDL.read_text().splitlines()[0]
    assert f"CONTRACT v{CONTRACT_VERSION}" in first


def test_service_refuses_a_mismatched_artifact(artifact_path, tmp_path) -> None:
    con = sqlite3.connect(artifact_path)
    con.execute("UPDATE schema_meta SET version='0.0.1'")
    con.commit()
    con.close()
    with pytest.raises(ContractMismatch, match="0.0.1"):
        create_app(database_url=f"sqlite:///{tmp_path / 'x.db'}", universe_db=artifact_path)


def test_nations_endpoint(artifact_path, tmp_path) -> None:
    con = sqlite3.connect(artifact_path)
    con.execute(
        "INSERT INTO nations (id,name,short_name,code,color,canon) "
        "VALUES ('star-kingdom','Star Kingdom','SK',347,'#ff6b6b',1)"
    )
    con.execute("INSERT INTO nations (id,name,code,canon) VALUES ('nameless','Nameless',9,1)")
    con.commit()
    con.close()
    c = TestClient(
        create_app(database_url=f"sqlite:///{tmp_path / 'n.db'}", universe_db=artifact_path)
    )
    got = {n["code"]: n for n in c.get("/nations").json()}
    assert got[347] == {
        "id": "star-kingdom",
        "code": 347,
        "name": "Star Kingdom",
        "short_name": "SK",
        "color": "#ff6b6b",
    }
    assert got[9]["short_name"] == "Nameless" and got[9]["color"] is None
    bare = TestClient(create_app(database_url=f"sqlite:///{tmp_path / 'bare.db'}"))
    assert bare.get("/nations").json() == []


# --- Sprint 044: engine bugs from the 2026-12-10 review (#5283) -------------------


@pytest.fixture
def dev_client(artifact_path: str, tmp_path) -> TestClient:
    """Dev mode: the at-origin guard is off, so a ship can be re-filed at will."""
    db = tmp_path / "api.db"
    return TestClient(
        create_app(database_url=f"sqlite:///{db}", universe_db=artifact_path, dev_clock=True)
    )


def test_route_endpoint_agrees_with_state_under_contention(client: TestClient) -> None:
    """E1: /route came from an isolated resolve, so with two real ships at one
    junction its times disagreed with /state's ETA. It now reads the fleet resolve."""
    _file_wormhole(client, "1.1.1")
    _file_wormhole(client, "1.1.2")
    for tp in ("1.1.1", "1.1.2"):
        route = client.get(f"/fleet/{tp}/route", params={"at": WORM_AT}).json()
        state = client.get(f"/fleet/{tp}/state", params={"at": WORM_AT}).json()
        assert route["arrival"] == state["eta"]
        queue = next(sg for sg in route["segments"] if sg["kind"] == "wormhole_queue")
        assert queue["t_end"] > queue["t_start"] or tp == "1.1.1"


def test_route_endpoint_takes_at_for_a_repeating_route(loop_client: TestClient) -> None:
    """E1: /route took no ``at``, so a time-scrub always showed the current cycle."""
    assert loop_client.post("/fleet/routes", json=LOOP).status_code == 201
    first = loop_client.get("/fleet/1.1.1/route", params={"at": DEPART}).json()
    later_at = "1890-03-01T00:00:00+00:00"
    later = loop_client.get("/fleet/1.1.1/route", params={"at": later_at}).json()
    assert first["cycle"] == 1
    assert later["cycle"] > 1
    assert later["depart_at"] > first["depart_at"]


def test_a_route_that_cannot_compile_degrades_only_its_ship(dev_client, monkeypatch) -> None:
    """E3: one CycleWalkTooLong (a long-lived shuttle) used to 500 every fleet endpoint."""
    client = dev_client
    import hvsim.api.app as app_mod
    from hvsim.route.repeat import CycleWalkTooLong

    assert client.post("/fleet/routes", json=ROUTE).status_code == 201
    _file_wormhole(client, "1.1.2")
    real = app_mod.compiled_at

    def flaky(doc, u, when):
        if doc["ship"] == "1.1.2":
            raise CycleWalkTooLong("10001 cycles")
        return real(doc, u, when)

    monkeypatch.setattr(app_mod, "compiled_at", flaky)
    client.app.state.fleet_resolve = None  # drop the memo so the fold re-runs

    board = client.get("/fleet")
    assert board.status_code == 200
    assert [s["transponder"] for s in board.json()["ships"]] == ["1.1.1"]
    assert client.get("/fleet/1.1.1/state").status_code == 200
    bad = client.get("/fleet/1.1.2/state")
    assert bad.status_code == 422 and "CycleWalkTooLong" in bad.json()["detail"]
    assert client.get("/metrics").status_code == 200
    # ... and re-filing the broken ship is not blocked by its broken route.
    monkeypatch.setattr(app_mod, "compiled_at", real)
    client.app.state.fleet_resolve = None
    _file_wormhole(client, "1.1.2")
    assert client.get("/fleet/1.1.2/state").status_code == 200


def test_one_active_route_per_ship_is_enforced(dev_client: TestClient, tmp_path) -> None:
    """E5: check-then-insert with no constraint let two filings both stay active."""
    import sqlalchemy

    client = dev_client
    assert client.post("/fleet/routes", json=ROUTE).status_code == 201
    assert client.post("/fleet/routes", json=ROUTE).status_code == 201  # supersedes
    engine = sqlalchemy.create_engine(f"sqlite:///{tmp_path / 'api.db'}")
    with engine.begin() as con:
        statuses = sorted(r[0] for r in con.execute(sqlalchemy.text("SELECT status FROM routes")))
        assert statuses == ["active", "superseded"]
        with pytest.raises(sqlalchemy.exc.IntegrityError):
            con.execute(
                sqlalchemy.text(
                    "INSERT INTO routes (id,transponder,status,filed_json,depart_at,created_at) "
                    "VALUES ('x','1.1.1','active','{}','1890-01-01','1890-01-01')"
                )
            )


def test_init_db_repairs_duplicate_active_routes(tmp_path) -> None:
    """E5: a database the old race left with two active rows gets the index anyway;
    the older row is superseded, as a sequential re-file would have done."""
    import sqlalchemy

    from hvsim.api.db import init_db, make_engine

    url = f"sqlite:///{tmp_path / 'old.db'}"
    engine = make_engine(url)
    with engine.begin() as con:
        con.execute(
            sqlalchemy.text(
                "CREATE TABLE routes (id VARCHAR PRIMARY KEY, transponder VARCHAR, "
                "status VARCHAR, filed_json VARCHAR, depart_at DATETIME, created_at DATETIME)"
            )
        )
        for rid, created in (("old", "1890-01-01 00:00:00"), ("new", "1890-01-02 00:00:00")):
            con.execute(
                sqlalchemy.text("INSERT INTO routes VALUES (:id,'1.1.1','active','{}',:c,:c)"),
                {"id": rid, "c": created},
            )
    init_db(engine)
    with engine.begin() as con:
        rows = dict(con.execute(sqlalchemy.text("SELECT id, status FROM routes")).all())
    assert rows == {"old": "superseded", "new": "active"}


def test_missing_data_is_a_warning_on_the_route(dev_client: TestClient) -> None:
    """E6: a body with no placeable position silently became the star centre."""
    client = dev_client
    doc = {**ROUTE, "legs": [{"mode": "hyper", "to_system": "beta", "to_body": "beta:nowhere"}]}
    r = client.post("/fleet/routes", json=doc)
    assert r.status_code == 201, r.text
    warnings = r.json()["warnings"]
    assert any("beta/beta:nowhere" in w and "star centre" in w for w in warnings)
    ok = client.post("/fleet/routes", json=ROUTE).json()
    assert ok["warnings"] == []
