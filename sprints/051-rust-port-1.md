# Sprint 051 — Rust port 1: the workspace, hv-core, hv-universe

Slice 7 of program **korg:5320** (the hv-simulator re-founding), from proposal
**korg:5307**, covering work items **#5300** (workspace + hv-core) and **#5292**
(the in-memory universe artifact, built as hv-universe). It ran on kai as karc
leg `hv-simulator-823260`, under oversight. The binding inputs were the two
items' bodies and the overseer's carry-forward (comment 5529 on korg:5307).

## Goal

Start the Rust engine beside the Python one, in this repo:

- a cargo workspace;
- **hv-core**, the pure maths: time, units, frame-typed vectors, kinematics,
  Kepler, the §4 RNG and the segment model. It must also build for `wasm32`;
- **hv-universe**, which loads the read-only artifact into memory.

Both are held to the Python engine through the golden-state dump. The Python
engine is frozen: nothing under `engine/` changed.

## What shipped

**The workspace** sits at the repo root:

- `Cargo.toml` and `Cargo.lock`, with members `crates/hv-core` and
  `crates/hv-universe`; hv-sim and hv-engine are reserved names in the manifest's
  comment;
- `rust-toolchain.toml`, pinning Rust 1.98.0 with rustfmt, clippy and the
  `wasm32-unknown-unknown` target;
- `/target/`, now gitignored.

**hv-core** (`crates/hv-core`) depends only on `sha2`. It does no I/O, starts no
threads, never reads the system clock and uses no hash maps. Modules:

| module | port of | what it holds |
|---|---|---|
| `time` | spec §2.1, `golden.us` | `SimTime` / `SimDuration` (i64 µs); Julian dates; CPython's `timedelta(seconds=x)` and `timedelta * float` rounding, reproduced exactly |
| `units` | `kinematics/constants.py`, `api/units.py` | SI constants; newtypes `Gs`, `FractionC`, `Au`, `LightMinutes`, `LightYears`, `Degrees`; `accel_human`, `human_duration` |
| `vec` | `kinematics/vector.py` | `Vec3<F>` tagged `Heliocentric` or `Galactic` (zero-sized markers; arithmetic only within one frame) |
| `kinematics` | `profile.py`, `trajectory.py` | `Profile`, `solve_profile`, `Trajectory<F>`, `State<F>`, `solve_intercept` (arrival on the µs timeline) |
| `kepler` | `ephemeris/kepler.py`, `universe._kepler_offset_m`, the binary split | `solve_kepler`, `orbital_to_xyz`, `Orbit` (fixed elements, or JPL per-century rates), `BinaryOrbit` |
| `clock` | `clock/clock.py` | `SimClock`, with real time as an argument; `PD_ANCHOR`, `PD_EPOCH_YEAR`, `T_YEAR`, `to_pd`, `from_pd` |
| `rng` | `rng.py` | `draw`, `uniform_at`, `Stream` (uniform / normal / exponential / poisson) |
| `segment` | `des/model.py`, `des/segment.py` | `SegmentKind`, `Phase`, frame-typed `SegmentData`, `Segment::evaluate` (an exhaustive match), `queue_position`, `OpenEndedSegment` |

**hv-universe** (`crates/hv-universe`) uses rusqlite with bundled SQLite.

- `Universe::load(path)` checks `schema_meta` first and refuses a mismatch. It
  then reads every table once into typed records, kept in artifact order or in
  `BTreeMap`s. The loaded tables are nations, systems (stars, binary, bodies,
  places), junctions, links, bands, the transit and hyperspace models, classes
  and ships.
- Effective ship stats (`COALESCE(ovr, class)`) are computed at load.
- `body_position` places one body by walking its parent chain. The other
  accessors are `resolve_position` (stations resolve to their body),
  `body_positions`, `star_positions`, `galactic_position`, `hyper_limit_lmin`,
  `inter_system_distance`, `junction_nexus_position`, `link_between`, `band`,
  and the ship lookups by id or transponder.
- Measured on kai: the 177-system artifact loads in about 1 ms. Placing Titan
  takes **347 ns** per call, against **56.3 µs** for the Python
  `resolve_position`.

**The gate.** `just rust` runs these steps, and `just check` runs it straight
after `just artifact`:

- `cargo fmt --check`;
- clippy with `-D warnings` on native and, for hv-core, on wasm32;
- `cargo test`;
- `cargo build -p hv-core --target wasm32-unknown-unknown`.

All cargo steps run with `--locked`. CI installs the pinned toolchain and caches
cargo with `Swatinem/rust-cache@v2`.

## Parity

`crates/hv-universe/tests/golden.rs` reads `engine/tests/golden/parity.json`
together with the real artifact. The golden file was **not** regenerated. A
fresh Python dump on kai is byte-identical to the committed one.

| golden section | checked | result |
|---|---|---|
| ephemeris (12 cases: Sol, Manticore, Gregor, Sigma Draconis × 3 instants) | all 270 floats; identical placed-body sets | **bit-exact** |
| exact one-shot n-space routes (Earth→Saturn, Earth→Mars→Titan Station, Sphinx→Gryphon) | each transit re-solved by intercept; every state sample | **t_end to the µs; bit-exact** |
| exact repeating n-space route (Earth↔Mars) | each cycle's transits re-solved; samples | **µs; bit-exact** |
| hyper cruises of every exact route (3 routes) | trajectory rebuilt from the artifact and effective stats; duration; samples inside | **µs; bit-exact** |
| predeparture / layover / arrived samples of every exact route | body position at the instant | **bit-exact** |

In total, 83 state samples and 581 route floats are checked. **Two samples are
deferred to slice 8.** They fall inside the run-out or approach transits of hyper
legs, whose geometry is route-compiler work. The layover lengths of the
repeating routes are taken from the golden file, not derived: the seeded
schedule is also slice 8's. Junction cases are `intended-break` and are not
checked.

**Tolerance.** The test fails beyond **relative 1e-12** (absolute 1e-6 m near
zero), and today nothing differs at all. The gate is not zero only so that a
host whose libm differs in the last bit can still pass. It is 1000× tighter than
the Python harness's 1e-9. `GOLDEN_SHOW_ULPS=1` prints any value that is not
bit-exact.

**RNG.** Every pinned vector of `engine/tests/test_rng.py` passes bit for bit,
including the Box-Muller normal with `ln(1-u1)`.

## Decisions

- **Workspace at the repo root, crates under `crates/`.** `cargo` works from
  anywhere in the repo, and treecat can later depend on
  `hv-core = { git = …, rev = … }` without a path prefix.
- **SI `f64` internally; newtypes for human units only.** Every Python formula
  works in SI, and keeping it that way is what makes bit-exact parity possible.
  The newtypes (`Gs(250.0).to_m_s2()`) are where a unit mix-up could happen: at
  data and API edges. SI newtypes for metres and seconds everywhere would have
  cost a rewrite of every expression, for no parity gain.
- **Frames as zero-sized type tags, `Vec3<Heliocentric>` and `Vec3<Galactic>`.**
  A heliocentric vector can no longer be added to a galactic one. `reframe()` is
  the one explicit escape hatch, and nothing uses it.
- **CPython's rounding is reproduced, not approximated.** Arrival instants come
  from `timedelta(seconds=float)`, which rounds the sub-microsecond leftover half
  to even **on the accumulated total**, not on the leftover alone. Matching that
  is what makes `t_end` agree to the microsecond. `timedelta * float` (`from_pd`)
  is the exact rational multiply, done in `i128`.
- **`serde_json` with `float_roundtrip`.** Its default float parser is off by an
  ulp on about 9% of the golden values (76 of 851). That was the whole gap between "within
  2e-16" and "bit-exact": the engine maths already agreed.
- **The parent-chain walk places a moon whose row precedes its parent's.**
  Python's row-order loop skipped such a moon. The artifact has none today (the
  golden body sets are identical), and a synthetic test pins the new behaviour.
- **`inter_system_distance` returns the unrounded distance.** Python rounds the
  frame distance to 3 places inside the universe layer; display rounding belongs
  at the API boundary (slice 10).
- **The PD anchor** is `hv_core::clock::PD_ANCHOR`, its only home in the Rust
  engine. Which instant should be 1890 PD is still open with Ken; this port
  carries today's value (2026-01-01T00:00Z) and does not decide it.
- **Bridges** load as ordinary junction rows. The artifact has no class column,
  so a bridge gets a junction's queue.

## Notes for later slices

- **wasm32 and libm.** hv-core builds for wasm32. Its trig, `ln` and `exp`
  there come from Rust's bundled libm rather than glibc, so an RNG `normal` or a
  body position computed in the browser may differ from the server's in the last
  bit. The integer draws, `uniform` and all time arithmetic are exact on every
  target. That is fine for rendering. If the UI ever has to reproduce
  server-side draws bit for bit, it needs a decision: either both sides use the
  `libm` crate, or the UI consumes the server's values.
- **Left for slice 8 (hv-sim):**
  - route compilation, including the hyper run-out/approach geometry, the nexus
    run-out and the queue segments;
  - repeating-route expansion (the layover schedule and cycle windows);
  - route finding (#5292's route-graph half, carried to #5301 as comment 5534);
  - the event queue and log.

  The segment model it builds on is here.
- **Not ported, deliberately:** Phase 1 (gone since Sprint 044), `belts`
  (nothing in the engine reads them), and the `where-is` CLI.

## Verification

- `just check`: green. That covers the artifact, `just rust`, engine pytest (196),
  ty, ruff, hvsim-data (76), nav-planner (6), validate-data, the orbits/frame
  checks, contracts and the UI (70).
- `cargo test --workspace`: hv-core 26 unit tests; hv-universe 4 unit, 7
  artifact and 2 golden-parity tests.
- `cargo build -p hv-core --target wasm32-unknown-unknown`: **passes**, and is
  part of the gate.
- Cold `just rust` (after `cargo clean`) takes 16 s on kai's 32 cores, mostly
  compiling the bundled SQLite. Warm, it takes about 0.3 s.
- CI before: 51–63 s for the last six runs of `check.yml`. The after time is
  measured on this sprint's PR.

## Overseer rulings (korg:5307 comment 5536)

The four flags raised at the clearance request were ruled on before the ship:

1. **The moon ordering fix is accepted.** It is now entry 3 of the new
   `docs/design/rust-port-intended-differences.md`, the list that slice 10's
   shadow comparison reads.
2. **The unrounded distance is accepted.** Rounding moves to the API boundary
   in korg:5317. It is entry 4 of the same list.
3. **The wasm32 last-bit difference is accepted for rendering.** The rule it
   sets: the client never originates a draw or a committed value. Carried to
   korg:5318.
4. **CI:** the workflow change's first run is on the PR, and its time is
   reported there.

## Repaired in passing

- **The deploy's Docker build context would have carried the Rust `target/`
  directory (337 MB) and the crates.** `just deploy` builds with the repo root as
  its context. Added `target`, `crates` and the cargo manifests to
  `.dockerignore`. The proof is the deploy build itself.

## Follow-ups

None filed. The open questions are already owned elsewhere: the PD anchor is
with Ken, and the slice-8 work is on #5301.

## CI time

`check.yml` took 51–63 s for the last six runs before this sprint.

- **PR #58, cold cache:** 2m01s. Of that, `just check` took 89 s and installing
  the pinned toolchain 11 s.
- **PR #58 re-run, warm cache:** 82 s. Of that, `just check` took 53 s and the
  toolchain install 13 s.
- **`main` after the merge (8647412):** 94 s, passed.

The Rust gate adds about 25 s to a warm run. Roughly half of that is the
toolchain download, which includes the wasm32 std.

## Deployed

On 2026-12-11 at 23:26 UTC, `just deploy` from merged `main` (8647412) put
`kubsdb.encke-wahoo.ts.net:5000/hvsim:8647412b60e6` on kubsdb. The container's
revision label reads 8647412b60e68f3ab6c340ddf2a3026765fb4e9e.

The deployed service is still the Python engine, and nothing in `engine/`
changed, so this deploy was a behavioural no-op. That was checked against a
capture taken before it:

- `/health` ok;
- `/fleet` 18 entries, before and after;
- `/systems` 177, before and after;
- `/ui/` 200.

The Docker build context was 292 kB, confirming that the new `.dockerignore`
lines keep `target/` and `crates/` out of the image.
