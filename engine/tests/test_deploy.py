"""Deploy-path guards (#5289): a missing artifact fails startup; the route check."""

from __future__ import annotations

import json
import sqlite3
from datetime import UTC, datetime

import pytest

from hvsim.api.app import create_app
from hvsim.api.routecheck import check, main
from hvsim.golden import default_artifact
from hvsim.universe import Universe

NOW = datetime(2026, 12, 1, tzinfo=UTC)


def _db(tmp_path, *docs: dict) -> str:
    path = tmp_path / "live.db"
    con = sqlite3.connect(path)
    con.execute(
        "CREATE TABLE routes (id TEXT PRIMARY KEY, transponder TEXT, status TEXT, "
        "filed_json TEXT, depart_at TEXT, created_at TEXT)"
    )
    for i, doc in enumerate(docs):
        con.execute(
            "INSERT INTO routes VALUES (?,?,?,?,?,?)",
            (f"r{i}", doc["ship"], "active", json.dumps(doc), "x", "x"),
        )
    con.commit()
    con.close()
    return str(path)


def _doc(body: str) -> dict:
    return {
        "schema": "hvsim.filed-route/v1",
        "ship": "555.1.1",
        "origin": {"system": "sol", "body": "earth"},
        "depart_at": NOW.isoformat(),
        "legs": [{"mode": "nspace", "to_system": "sol", "to_body": body, "layover_s": 0}],
    }


def test_a_configured_but_missing_artifact_refuses_to_start(tmp_path) -> None:
    with pytest.raises(FileNotFoundError, match="HVSIM_UNIVERSE_DB"):
        create_app(f"sqlite:///{tmp_path / 'a.db'}", universe_db=str(tmp_path / "gone.db"))


def test_route_check_passes_compilable_routes(tmp_path, real_universe: Universe) -> None:
    failures, warnings = check(_db(tmp_path, _doc("mars")), real_universe, NOW)
    assert failures == [] and warnings == []


def test_route_check_reports_warnings_and_failures(tmp_path, real_universe: Universe) -> None:
    broken = {**_doc("mars"), "legs": [{"mode": "wormhole", "to_system": "haven"}]}
    db = _db(tmp_path, _doc("vulcan"), {**broken, "ship": "347.5.3"})
    failures, warnings = check(db, real_universe, NOW)
    assert len(failures) == 1 and failures[0].startswith("347.5.3")
    assert any("sol/vulcan" in w for w in warnings)


def test_route_check_cli_exit_codes(tmp_path) -> None:
    good = _db(tmp_path, _doc("mars"))
    assert main(["--db", f"sqlite:///{good}", "--universe", default_artifact()]) == 0
    assert (
        main(["--db", f"sqlite:///{tmp_path / 'none.db'}", "--universe", default_artifact()]) == 0
    )
    assert main(["--db", f"sqlite:///{good}", "--universe", str(tmp_path / "x.db")]) == 2


def test_remote_up_runs_the_gate_the_way_the_image_runs_the_app() -> None:
    """The venv's console scripts are not on the image's PATH; CMD reaches them
    through ``uv run``. A bare ``hvsim-route-check`` failed the first v0.7.0 deploy."""
    from pathlib import Path

    root = Path(__file__).resolve().parents[2]
    remote_up = (root / "deploy" / "remote-up.sh").read_text()
    dockerfile = (root / "engine" / "Dockerfile").read_text()
    assert 'CMD ["uv", "run", "--no-dev"' in dockerfile
    assert "uv run -q --no-dev hvsim-route-check" in remote_up
