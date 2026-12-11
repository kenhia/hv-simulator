"""Emit the engine's OpenAPI contract from the app itself (#5290).

``contracts/engine-openapi.json`` is **generated**, never hand-edited: it is
whatever FastAPI derives from the routes and the pydantic models in
:mod:`hvsim.api.schemas`. The UI's types (``ui/src/lib/api.gen.ts``) are in turn
generated from that file, so the API shape has exactly one source.

``hvsim-openapi`` rewrites the file; ``hvsim-openapi --check`` fails when the
checked-in copy differs from what the app would emit, which is how the gate
catches an engine change that was not carried through to the contract.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

CONTRACT = Path(__file__).resolve().parents[4] / "contracts" / "engine-openapi.json"


def spec() -> dict:
    """The OpenAPI document for the engine as it stands, independent of the host.

    Built with an in-memory database and no universe artifact: neither changes the
    routes or models, and leaving them out keeps the output identical everywhere.
    """
    from .app import create_app

    saved = os.environ.pop("HVSIM_UNIVERSE_DB", None)
    try:
        return create_app(database_url="sqlite://", dev_clock=False).openapi()
    finally:
        if saved is not None:
            os.environ["HVSIM_UNIVERSE_DB"] = saved


def render() -> str:
    return json.dumps(spec(), indent=2, ensure_ascii=False) + "\n"


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--check", action="store_true", help="fail if the contract file is stale")
    ap.add_argument("--out", type=Path, default=CONTRACT)
    args = ap.parse_args(argv)

    text = render()
    if args.check:
        current = args.out.read_text() if args.out.exists() else ""
        if current != text:
            print(
                f"{args.out} is stale: the engine's API changed. Run `just openapi` and "
                "commit the result (it regenerates the UI types too).",
                file=sys.stderr,
            )
            return 1
        print(f"  engine OpenAPI: {args.out.name} matches the app")
        return 0
    args.out.write_text(text)
    print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
