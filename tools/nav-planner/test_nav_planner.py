"""nav-planner: an HTTP client of the engine's POST /plan.

The route-finder's behaviour (wormhole vs hyper, speed classes, unreachable
targets) is tested where it lives, in hv-sim (`crates/hv-sim`). Here: the
request matches the contract, and the CLI prints and writes what the engine said.
"""

from __future__ import annotations

import json
import pathlib
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer

import pytest

from nav_planner import main, plan_request

ROOT = pathlib.Path(__file__).resolve().parents[2]
CONTRACT = json.loads((ROOT / "contracts" / "engine-openapi.json").read_text())

FILED = {
    "schema": "hvsim.filed-route/v1",
    "ship": "347.5.3",
    "origin": {"system": "sol", "body": "earth"},
    "depart_at": "2026-12-12T00:00:00+00:00",
    "legs": [
        {"mode": "hyper", "to_system": "sigma-draconis", "to_body": None, "layover_s": 0.0},
        {"mode": "wormhole", "to_system": "manticore", "to_body": None, "layover_s": 0.0},
    ],
}
ROUTE = {
    "arrival": "2026-12-20T00:00:00+00:00",
    "total_duration_seconds": 8 * 86400.0,
    "warnings": [],
}


@pytest.fixture
def engine():
    """A stand-in engine that records each request and answers /plan."""
    seen: list[dict] = []

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self) -> None:  # noqa: N802 - http.server's name
            n = int(self.headers["Content-Length"])
            seen.append({"path": self.path, "body": json.loads(self.rfile.read(n))})
            if seen[-1]["body"]["ship"] == "9.9.9":
                self.send_response(404)
                self.end_headers()
                self.wfile.write(b'{"detail":"no ship with transponder \\"9.9.9\\""}')
                return
            payload = json.dumps({"filed": FILED, "route": ROUTE}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(payload)

        def log_message(self, *args) -> None:
            pass

    srv = HTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    yield f"http://127.0.0.1:{srv.server_port}", seen
    srv.shutdown()


def test_request_matches_the_contract() -> None:
    schemas = CONTRACT["components"]["schemas"]
    want = schemas["PlanRequest"]
    body = plan_request("347.5.3", ("sol", "earth"), ("manticore", "manticore:manticore"))
    assert set(want["required"]) <= set(body)
    assert set(body) <= set(want["properties"])
    wp = schemas["PlanWaypoint"]
    assert set(wp["required"]) <= set(body["waypoints"][0]) <= set(wp["properties"])
    assert "/plan" in CONTRACT["paths"]


def test_cli_prints_and_writes_the_engines_plan(engine, tmp_path, capsys) -> None:
    url, seen = engine
    out = tmp_path / "filed.json"
    rc = main(
        [
            "--url",
            url,
            "--ship",
            "347.5.3",
            "--from-system",
            "sol",
            "--from-body",
            "earth",
            "--to-system",
            "manticore",
            "--to-body",
            "manticore:manticore",
            "--out",
            str(out),
        ]
    )
    assert rc == 0
    assert seen[0]["path"] == "/plan"
    assert seen[0]["body"]["waypoints"] == [
        {"system": "manticore", "body": "manticore:manticore", "layover_s": 0.0}
    ]
    assert seen[0]["body"]["depart_at"] is None  # the engine's now
    printed = capsys.readouterr().out
    assert "wormhole  -> manticore" in printed
    assert "ETA: 8.00 d" in printed
    assert json.loads(out.read_text()) == FILED


def test_an_engine_refusal_is_reported(engine) -> None:
    url, _ = engine
    with pytest.raises(SystemExit, match="404"):
        main(
            [
                "--url",
                url,
                "--ship",
                "9.9.9",
                "--from-system",
                "sol",
                "--from-body",
                "earth",
                "--to-system",
                "sol",
                "--to-body",
                "mars",
            ]
        )
