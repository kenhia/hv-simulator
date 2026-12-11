"""`hvsim-data <command>` — one entry point for the dataset tools."""

from __future__ import annotations

import sys

from hvsim_data import author, frame, orbits, place, summary, validate
from hvsim_data import compile as compile_mod

COMMANDS = {
    "author": (author.main, "write system/nation files from an authoring spec (bulk loads)"),
    "validate": (validate.main, "check schemas, references and uniqueness (exit 1 on error)"),
    "orbits": (orbits.main, "fill fabricated planet orbits where none are determined"),
    "place": (place.main, "choose bearing offsets (fan-map guide) and out-of-plane Y"),
    "frame": (frame.main, "place systems in the Sol-origin galactic frame"),
    "compile": (compile_mod.main, "validate, then compile data/ into the SQLite artifact"),
    "summary": (summary.main, "markdown snapshot of a compiled artifact"),
}


def _usage() -> str:
    lines = ["usage: hvsim-data <command> [args]", "", "commands:"]
    lines += [f"  {name:9} {desc}" for name, (_, desc) in COMMANDS.items()]
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if not args or args[0] in ("-h", "--help") or args[0] not in COMMANDS:
        print(_usage(), file=sys.stderr if args and args[0] not in ("-h", "--help") else sys.stdout)
        return 0 if args and args[0] in ("-h", "--help") else 2
    fn, _ = COMMANDS[args[0]]
    return fn(args[1:])


if __name__ == "__main__":
    raise SystemExit(main())
