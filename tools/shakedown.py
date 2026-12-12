#!/usr/bin/env python3
"""Galaxy shakedown over HTTP: plan + file a fleet, watch the board advance.

Asks a running engine to plan a few multi-leg routes (`POST /plan`), files each
plan it returns (`POST /fleet/routes`), then prints the fleet board across a
sweep of sim times (`GET /fleet?at=`). A pure HTTP client: the engine plans,
times and flies everything. Works against a local instance or the deployed host.

    python3 tools/shakedown.py [base_url]

Re-filing clears each ship's existing route first. With the dev clock
(HVSIM_DEV_CLOCK=1) it also speeds the clock up; in production that is refused
and the board sweep looks ahead with `?at=` instead.
"""

from __future__ import annotations

import json
import sys
import urllib.error
import urllib.request
from datetime import datetime, timedelta
from urllib.parse import quote

# (transponder, from_system, from_body, to_system, to_body)
FLEET = [
    ("347.5.3", "sol", "earth", "yeltsins-star", "yeltsins-star:grayson"),  # HMS Nike
    ("555.1.1", "sol", "earth", "manticore", "manticore:manticore"),  # CMS Starhauler
    # GNS Raoul Courvosier II
    ("213.2.1", "yeltsins-star", "yeltsins-star:grayson", "basilisk", "basilisk:medusa"),
    # HMS Reliant
    ("347.6.3", "manticore", "manticore:manticore", "trevors-star", "trevors-star:san-martin"),
    # RMMS Athena
    ("347.1.2", "manticore", "manticore:manticore", "sigma-draconis", "sigma-draconis:beowulf"),
]


def _req(method: str, url: str, body: dict | None = None) -> dict:
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Content-Type", "application/json")
    with urllib.request.urlopen(req) as resp:  # noqa: S310 - operator-supplied base_url
        return json.loads(resp.read())


def main(argv: list[str] | None = None) -> int:
    args = argv if argv is not None else sys.argv[1:]
    base = args[0].rstrip("/") if args else "http://localhost:4667"

    print(f"== Filing {len(FLEET)} routes at {base} ==")
    for tp, fs, fb, ts, tb in FLEET:
        # Clear any prior route first so a re-run isn't blocked by the at-origin
        # guard (a mid-flight ship is not at the new route's origin -> 409).
        try:
            _req("DELETE", f"{base}/fleet/{tp}/route")
        except urllib.error.HTTPError as e:
            if e.code != 404:
                raise
        planned = _req(
            "POST",
            f"{base}/plan",
            {
                "ship": tp,
                "origin": {"system": fs, "body": fb},
                "waypoints": [{"system": ts, "body": tb, "layover_s": 0.0}],
            },
        )
        out = _req("POST", f"{base}/fleet/routes", planned["filed"])
        legs = " -> ".join(s["kind"] for s in out["segments"])
        print(f"  {out['transponder']:>10s}  {out['total_duration_human']:>10s}  [{legs}]")

    # Best-effort: in dev mode, speed the clock up so a plain GET /fleet advances
    # visibly. In production PUT /clock is refused and the sweep below uses ?at=.
    try:
        _req("PUT", f"{base}/clock", {"rate": 2000})
    except urllib.error.HTTPError as e:
        print(f"  (clock control unavailable: {e.code} — using ?at= sweep)")

    now = datetime.fromisoformat(_req("GET", f"{base}/clock")["now"].replace("Z", "+00:00"))
    print("\n== Fleet board (sim-time sweep) ==")
    for days in (0, 2, 6, 15, 40):
        when = (now + timedelta(days=days)).isoformat()
        fleet = _req("GET", f"{base}/fleet?at={quote(when)}")
        print(f"\n  T+{days:>3}d:")
        for s in fleet["ships"]:
            loc = s["system"] or "(interstellar)"
            pct = f"{(s['percent_complete'] or 0) * 100:5.1f}%"
            print(f"    {s['transponder']:>10s} {s['ship']:24s} {s['phase']:16s} {loc:16s} {pct}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
