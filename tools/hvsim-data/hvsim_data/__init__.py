"""Honorverse dataset tooling (one package, several subcommands).

`data/` JSON is the source of truth. These tools validate it, fill the
fabricated parts (orbits, galactic coordinates), and compile it into the
read-only SQLite universe artifact the engine loads
(`contracts/universe-artifact/schema.sql`). Run `hvsim-data --help`.
"""
