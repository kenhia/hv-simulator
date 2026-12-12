# Sprint 058 — "Rust isn't Python" review

This is slice 10.5 of program **korg:5320**. It runs from proposal **korg:5353**,
which covers one work item, **#5349**. It ran on kai as karc leg
`hv-simulator-ae9028`, under oversight (comments 5559 and 5569 are binding).

## Goal

Read the five crates for constructs that exist only because the engine was
ported from Python. Sort each into idiomatic, Python-shaped but harmless, or
awkward for Rust. Fix the awkward set or file each with the decision it needs.
Write the sort up, with the inverse list (where Rust mirrors Python on purpose).

The limits: the deployed engine has a live event log, so the database on
kubsdb must still restart; the HTTP contract, the feed, the artifact contract
and hv-wasm's bit-exactness do not change; committed-draw schemes are proposed,
not landed. Ken's priority is structure over arithmetic.

## Decisions

- **Proof before change.** The first commit (`cf6b24e`) is a database written
  by the unchanged engine at `02a03f3`, plus the tests that read it. The
  refactor then had to keep those tests green. The fixture is 434 KB and holds
  every event kind the engine writes.
- **Retype without changing a byte.** Stored names are kept with serde renames,
  tuples with `from`/`into` shims. The compat test checks every pre-058 payload
  and snapshot round-trips through the new types identically.
- **Refusal messages are frozen.** A rejected filing's reason is logged and
  compared on replay, so the new error enums print the old strings letter for
  letter. A test pins them; it was also run against the pre-change code.
- **The filed document stays JSON where it is the logged input.** Everywhere
  else it is the parsed type.
- **Anything that moves a number or a stored value is a proposal**, even where
  the Rust form is plainly better (K1-K7 in the report).

## What shipped

- `docs/reviews/2026-12-11-rust-isnt-python.md`: the report. 12 idiomatic, 8
  awkward (all fixed), 13 harmless (left, with reasons), 7 that need a decision
  (K1-K7), and the inverse list.
- `54ccea9`: the eight fixes. Event results are types (`hv_sim::result`), not
  `json!` dicts; routes and templates are held parsed; string errors are enums;
  bare microseconds are `SimTime`; the frame is `FrameKind`; tuples are structs;
  `StarRole` and `Link::is_wormhole`; meters keyed by `EventKind`.
- One-line reasons in the code where a Python shape stays (`time.rs`,
  `repeat.rs`, `doc.rs`, `compile.rs`, `vec.rs`, the `float_roundtrip` feature).
- `crates/hv-sim/tests/compat.rs` and the `pre-058.db` fixture.

Three side effects worth knowing: `route-check` refuses a malformed log row,
an unknown star role fails the artifact load, and `/metrics` lists event kinds
in enum order.

## Verification

- `just check` green.
- Golden file and `contracts/` unchanged. No number moved.
- Fixture restart: snapshot at log_seq 398, 621 rows replayed and verified.
- A read-only copy of the live database (kubsdb:4667, probed from kai)
  restarts under the new code: snapshot 1542, 142 rows replayed and verified;
  `route-check` passes 18 routes against contract 0.10.0.

## Repaired in passing

- `crates/hv-engine/tests/route_check.rs` forged a partial log row that no
  engine writes. It now forges a whole one.

## Follow-ups

The seven proposals each need a decision; the report gives a recommendation
for each. They are filed in korg as three items:

- **#5366**: K1, K2, K5 (the rounding rule, the layover draw, float order).
- **#5367**: K3, K4 (a strict `v2` document reader; refusing zero ship stats).
- **#5368**: K6, K7 (identifier newtypes and `BodyRef`; a sprint of its own).

## Overseer round 2

The overseer's review of handoff korg:5369 asked for three things in this
change.

- **The clone pass**, which the first round skipped. 285 sites read; 6
  constructs fixed (a key clone per event in `pop_due`, the cloned key list in
  `unschedule`, the whole pending queue cloned for a snapshot, three `String`s
  per relaxed edge in the finder, a cloned route in `submit`, `String`s built
  to compare in the at-origin guard); 4 harmless and 8 kinds of honest
  ownership left, listed in the report.
- **The rollback test**, which the first round only reasoned. Run on a copy of
  the live database: the `02a03f3` binary restores from a snapshot the new code
  wrote (three repeating templates in it) and replays a new-written tail,
  18 ships. Recorded in `docs/deploying.md`.
- **The star role in `validate-data`.** It did not refuse an unknown role (the
  schema took any string). The star-system schema now allows `primary` and
  `secondary` only, with a test that failed first.

Deploy is now planned at ship, from `main`, so the service runs this refactor
on its own.


## Shipped

PR #65, squash-merged as `e1d447d`. The first CI run failed: the pre-058
fixture database had never been committed, because `.gitignore`'s `*.db` rule
excluded it, and the local gate passed on the untracked file. It is committed
now (`f702478` on the branch) with an exception for `crates/*/tests/fixtures/*.db`,
and CI passed on the rerun.

## Deployed

`just deploy` from merged `main`, as the overseer directed, so the service
runs this refactor on its own. Probes ran from kai.

- **2026-12-12 05:28 UTC** (21:28 PST 12-11): `hv-engine:e1d447d9e1d9` is live
  on kubsdb:4667, replacing `0e10572ccb20`.
  - Deploy gate, run by the new build on the live database: route-check passed
    18 routes against contract 0.10.0 (snapshot at log_seq 1542 + 267 rows
    after).
  - The old container stopped cleanly and wrote a snapshot at log_seq 1809.
    The new one **restored from snapshot 1809 and replayed 0 rows**. So this
    restart read a snapshot written by the pre-058 build and had no tail to
    replay. The verified replay of live rows under the new code was shown on
    copies of this database before the ship (142 rows), not by this restart.
- **Verified live:**
  - `/health` reads `ok`, `catching_up: false`, `backlog: 0`.
  - `/fleet` has 18 ships, the same as before the deploy.
  - The container runs the new image with 0 restarts; `/ui/` answers 200;
    `/metrics` serves `hvsim_ships` by phase.
- **Rollback target:** `just rollback 0e10572ccb20`. The database goes back as
  is (`docs/deploying.md`).
