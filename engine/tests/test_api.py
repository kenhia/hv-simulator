"""API basics against the real artifact: health, clock, the root redirect, /metrics.

Sprint 044 removed the Phase 1 Sol-only endpoints (``/ships``, ``/bodies``, the
legacy map at ``/``). The canonical Earth -> Titan Station -> Earth run is now an
ordinary galaxy route filed by transponder, and ``/metrics`` covers the galaxy fleet.
"""

from __future__ import annotations

from datetime import UTC, datetime

import pytest
from fastapi.testclient import TestClient

from hvsim.api.app import create_app
from hvsim.clock import SimClock
from hvsim.golden import default_artifact

DEPART = datetime(2026, 1, 1, tzinfo=UTC)
STARHAULER = "555.1.1"  # cms-starhauler in the real artifact
CANONICAL = {
    "ship": STARHAULER,
    "origin": {"system": "sol", "body": "earth"},
    "depart_at": "2026-01-01T00:00:00Z",
    "legs": [
        {"mode": "nspace", "to_system": "sol", "to_body": "titan-station", "layover_s": 21600},
        {"mode": "nspace", "to_system": "sol", "to_body": "earth"},
    ],
}


@pytest.fixture
def make_client(tmp_path, real_universe):
    """Factory for a TestClient over a temp SQLite db, the real artifact, a frozen clock."""

    def _make(*, dev_clock: bool = False, clock: SimClock | None = None):
        c = clock or SimClock(rate=0.0, sim_epoch=DEPART)  # rate 0 -> now() == DEPART
        app = create_app(
            f"sqlite:///{tmp_path / 't.db'}",
            clock=c,
            dev_clock=dev_clock,
            universe_db=default_artifact(),
        )
        return TestClient(app)

    return _make


@pytest.fixture
def client(make_client):
    return make_client()


def _file_canonical(client: TestClient) -> dict:
    r = client.post("/fleet/routes", json=CANONICAL)
    assert r.status_code == 201, r.text
    return r.json()


def test_health(client: TestClient) -> None:
    assert client.get("/health").json() == {"status": "ok"}


def test_root_redirects_to_the_galaxy_app(client: TestClient) -> None:
    r = client.get("/", follow_redirects=False)
    assert r.status_code in (302, 307)
    assert r.headers["location"] == "/ui/"


@pytest.mark.parametrize("path", ["/ships", "/bodies", "/bodies/earth/state"])
def test_phase_one_endpoints_are_gone(client: TestClient, path: str) -> None:
    assert client.get(path).status_code == 404


def test_canonical_run_is_an_ordinary_galaxy_route(client: TestClient) -> None:
    route = _file_canonical(client)
    kinds = [s["kind"] for s in route["segments"]]
    assert kinds == ["transit", "layover", "transit"]
    st = client.get(f"/fleet/{STARHAULER}/state", params={"at": "2026-01-01T06:45:00Z"})
    assert st.json()["phase"] == "transit"
    assert st.json()["system"] == "sol"


def test_sol_bodies_come_from_the_artifact(client: TestClient) -> None:
    bodies = {b["id"]: b for b in client.get("/systems/sol/bodies").json()}
    assert {"sol:earth", "sol:saturn", "sol:titan"} <= set(bodies)
    assert bodies["sol:earth"]["parent_star_id"] == "sol:sol"
    places = {p["id"]: p for p in client.get("/systems/sol/places").json()}
    assert places["sol:titan-station"]["rides_on_body_id"] == "sol:titan"
    detail = client.get("/systems/sol").json()
    assert detail["primary_hyper_limit_lmin"] == 21.12  # Weber's G2 entry
    assert detail["coordinates"] == {"x_ly": 0.0, "y_ly": 0.0, "z_ly": 0.0}


# --- clock ----------------------------------------------------------------------


def test_clock_get_always_works(client: TestClient) -> None:
    body = client.get("/clock").json()
    assert body["rate"] == 0.0
    assert body["dev_controls_enabled"] is False


def test_put_clock_gated_off_by_default(client: TestClient) -> None:
    assert client.put("/clock", json={"rate": 10.0}).status_code == 403


def test_put_clock_jump_moves_state(make_client) -> None:
    client = make_client(dev_clock=True)
    _file_canonical(client)
    # No ?at= -> uses the clock. Jump it to mid-transit and re-query.
    assert client.put("/clock", json={"jump_to": "2026-01-01T06:45:00Z"}).status_code == 200
    assert client.get(f"/fleet/{STARHAULER}/state").json()["phase"] == "transit"
    client.put("/clock", json={"jump_to": "2026-01-05T00:00:00Z"})
    assert client.get(f"/fleet/{STARHAULER}/state").json()["phase"] == "arrived"


def test_put_clock_rate_zero_pauses(make_client) -> None:
    # rate 0 is accepted (frozen clock) — the dev scrubber's pause (Sprint 025).
    client = make_client(dev_clock=True)
    client.put("/clock", json={"jump_to": "2026-01-01T00:00:00Z"})
    assert client.put("/clock", json={"rate": 0}).status_code == 200
    assert client.get("/clock").json()["now"] == client.get("/clock").json()["now"]


# --- metrics (galaxy fleet, Sprint 044) -------------------------------------------


def test_metrics_endpoint_exposes_the_galaxy_fleet(client: TestClient) -> None:
    _file_canonical(client)
    r = client.get("/metrics")
    assert r.status_code == 200
    assert r.headers["content-type"].startswith("text/plain")
    body = r.text
    for name in (
        "hvsim_ship_speed_fraction_c",
        "hvsim_ship_percent_complete",
        "hvsim_ship_distance_to_destination_km",
        "hvsim_ship_eta_seconds",
        "hvsim_ship_info",
        "hvsim_ships",
        "hvsim_bodies_total",
        "hvsim_clock_rate",
        "hvsim_junction_queue_depth",
    ):
        assert name in body
    assert f'ship_id="{STARHAULER}"' in body
    for phase in ("hyper_cruise", "queued"):
        assert f'hvsim_ships{{phase="{phase}"}}' in body


def test_metrics_reflects_transit_speed(make_client) -> None:
    clock = SimClock(rate=0.0, sim_epoch=datetime(2026, 1, 1, 6, 45, tzinfo=UTC))
    client = make_client(clock=clock)
    _file_canonical(client)
    lines = [
        ln
        for ln in client.get("/metrics").text.splitlines()
        if ln.startswith("hvsim_ship_speed_fraction_c{")
    ]
    assert lines, "no speed series emitted"
    assert any(float(ln.rsplit(" ", 1)[1]) > 0.05 for ln in lines)


def test_segment_kind_enum_is_the_engines_own() -> None:
    """The contract's SegmentKind enum is SEGMENT_KINDS, not a second copy that drifts."""
    from typing import get_args

    from hvsim.api.schemas import SegmentKind
    from hvsim.des import SEGMENT_KINDS

    assert set(get_args(SegmentKind)) == set(SEGMENT_KINDS)


def test_checked_in_openapi_contract_is_current() -> None:
    """engine/openapi.json is the frozen Python engine's own contract (the API's
    source moved to the Rust service in slice 11); the Python API must not drift."""
    from hvsim.api.openapi import CONTRACT, render

    assert CONTRACT.read_text() == render(), "stale contract: run `just openapi`"
