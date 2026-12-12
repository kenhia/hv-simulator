"""nav-plan — a command-line client of the engine's route-finder.

The finder lives in the engine (`hv-sim`'s `find`, served as `POST /plan`); this
tool asks a running service for a plan and prints it, optionally writing the
filed-route JSON (`hvsim.filed-route/v1`) to commit later with `POST
/fleet/routes`. It holds no routing logic and reads no artifact: the engine is
the only place a route is found or timed.

    nav-plan --url http://localhost:4667 --ship 347.5.3 \\
        --from-system sol --from-body earth \\
        --to-system yeltsins-star --to-body yeltsins-star:grayson
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import urllib.error
import urllib.request

__all__ = ["main", "plan", "plan_request"]

DEFAULT_URL = "http://localhost:4667"


def plan_request(
    ship: str,
    origin: tuple[str, str],
    destination: tuple[str, str],
    depart_at: str | None = None,
) -> dict:
    """The `POST /plan` body (`PlanRequest` in contracts/engine-openapi.json)."""
    return {
        "ship": ship,
        "origin": {"system": origin[0], "body": origin[1]},
        "waypoints": [{"system": destination[0], "body": destination[1], "layover_s": 0.0}],
        "depart_at": depart_at,
    }


def plan(base: str, body: dict, timeout: float = 30.0) -> dict:
    """`POST {base}/plan`; returns `{filed, route}`. Raises `SystemExit` with the
    engine's message on a 4xx/5xx."""
    req = urllib.request.Request(
        base.rstrip("/") + "/plan",
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:  # noqa: S310 - operator-supplied URL
            return json.loads(resp.read())
    except urllib.error.HTTPError as e:
        detail = e.read().decode(errors="replace")[:500]
        raise SystemExit(f"nav-plan: the engine refused the plan ({e.code}): {detail}") from e


def _fmt_dur(seconds: float) -> str:
    days = seconds / 86400.0
    return f"{days:.2f} d" if days >= 1.0 else f"{seconds / 3600.0:.2f} h"


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="nav-plan", description="Plan a route with a running engine.")
    p.add_argument(
        "--url",
        default=os.environ.get("HVSIM_URL", DEFAULT_URL),
        help=f"engine base URL (default $HVSIM_URL or {DEFAULT_URL})",
    )
    p.add_argument("--ship", required=True, help="the ship's transponder, e.g. 347.5.3")
    p.add_argument("--from-system", required=True)
    p.add_argument("--from-body", required=True)
    p.add_argument("--to-system", required=True)
    p.add_argument("--to-body", required=True)
    p.add_argument("--depart", help="ISO-8601 departure (default: the engine's now)")
    p.add_argument("--out", help="write the filed-route JSON here")
    args = p.parse_args(argv)

    body = plan_request(
        args.ship,
        (args.from_system, args.from_body),
        (args.to_system, args.to_body),
        args.depart,
    )
    out = plan(args.url, body)
    filed, route = out["filed"], out["route"]
    print(f"Plan for {args.ship}: {args.from_system} -> {args.to_system}")
    for leg in filed["legs"]:
        target = leg.get("to_body") or leg["to_system"]
        print(f"  {leg['mode']:9s} -> {target}")
    eta = _fmt_dur(route["total_duration_seconds"])
    print(f"  legs: {len(filed['legs'])}  ETA: {eta}  (arrive {route['arrival']})")
    for w in route.get("warnings") or []:
        print(f"  warning: {w}")
    if args.out:
        with open(args.out, "w") as fh:
            json.dump(filed, fh, indent=2)
        print(f"  filed route -> {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
