"""`hvsim-route-check` — does every active route still compile against this artifact?

Stored routes are recompiled on every read against whatever artifact the image
ships, so a renamed body or a moved system changes or breaks routes already in
flight. ``deploy/remote-up.sh`` runs this inside the **new** image, against the
**live** database volume, before it swaps containers: a route that no longer
compiles stops the deploy instead of degrading in production (Sprint 044, #5289).

Exit status 0 when every active route compiles (warnings are printed, not fatal),
1 when any does not, 2 on a usage error. Read-only: it never writes the database.
"""

from __future__ import annotations

import argparse
import json
import os
import sqlite3
import sys
from datetime import UTC, datetime
from pathlib import Path

from hvsim.route import compiled_at
from hvsim.route.repeat import CycleWalkTooLong
from hvsim.universe import Universe


def _sqlite_path(url: str) -> str:
    prefix = "sqlite:///"
    if not url.startswith(prefix):
        raise ValueError(f"only sqlite URLs are supported, got {url!r}")
    return url[len(prefix) :]


def check(db_path: str, universe: Universe, when: datetime) -> tuple[list[str], list[str]]:
    """``(failures, warnings)`` for every active route in ``db_path`` at ``when``."""
    if not Path(db_path).exists():
        return [], []  # first deploy: nothing filed yet
    con = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    try:
        tables = {r[0] for r in con.execute("SELECT name FROM sqlite_master WHERE type='table'")}
        if "routes" not in tables:
            return [], []
        rows = con.execute(
            "SELECT id, transponder, filed_json FROM routes WHERE status = 'active'"
        ).fetchall()
    finally:
        con.close()
    failures, warnings = [], []
    for route_id, transponder, filed in rows:
        try:
            active = compiled_at(json.loads(filed), universe, when)
        except (CycleWalkTooLong, ValueError, KeyError) as e:
            failures.append(f"{transponder} (route {route_id}): {type(e).__name__}: {e}")
            continue
        warnings += [f"{transponder}: {w}" for w in active.compiled.warnings]
    return failures, warnings


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="hvsim-route-check", description=__doc__.split("\n")[0])
    parser.add_argument("--db", default=os.environ.get("HVSIM_DB", "sqlite:///hvsim.db"))
    parser.add_argument("--universe", default=os.environ.get("HVSIM_UNIVERSE_DB"))
    args = parser.parse_args(argv)
    if not args.universe or not Path(args.universe).exists():
        print(f"no universe artifact at {args.universe!r}", file=sys.stderr)
        return 2
    universe = Universe.open(args.universe)
    universe.check_contract()
    failures, warnings = check(_sqlite_path(args.db), universe, datetime.now(UTC))
    for w in warnings:
        print(f"warning: {w}")
    if failures:
        print(f"{len(failures)} active route(s) do not compile against this artifact:")
        for f in failures:
            print(f"  - {f}")
        return 1
    print("active routes OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
