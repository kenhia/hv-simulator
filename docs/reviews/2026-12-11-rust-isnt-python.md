# "Rust isn't Python" review (2026-12-11)

Sprint 058, korg #5349 (proposal #5353, program #5320 slice 10.5). The engine was
ported from Python in Sprints 051-057. This review reads `hv-core`,
`hv-universe`, `hv-sim`, `hv-engine` and `hv-wasm` for constructs that exist only
because of where the code came from, and sorts each one three ways. The priority
was structure (missing types, strings standing in for enums, JSON standing in
for structs, sentinels, loose tuples), not arithmetic.

Two limits shaped what could land. The deployed engine has a live event log, so
no stored format and no replayed result may change without a migration. The HTTP
contract, the feed and the artifact contract do not change either.

| Sort | Count | What happened |
|---|---|---|
| Idiomatic already | 12 | nothing |
| Awkward for Rust | 8 | all fixed in commit `54ccea9` |
| Python-shaped, harmless | 13 | left, each with its reason below |
| Python-shaped, needs a decision | 7 | left, proposed below (K1-K7), filed in korg |

No number moved: the golden file is unchanged. No stored format changed (see
[Proof](#proof-the-live-database-still-opens)).

## Idiomatic already (12)

1. Frame-typed `Vec3<Heliocentric | Galactic>`: mixing frames does not compile.
2. Unit newtypes and `SimTime` / `SimDuration` (i64 microseconds) in hv-core.
3. `SegmentData`, `EventBody` and `EventKind` are closed enums matched exhaustively.
4. Typed errors where the port wrote them fresh: `KinematicsError`, `FindError`,
   `SimError`, `LoadError`, `ApplyError`.
5. `BTreeMap` wherever iteration order reaches a result or the log.
6. hv-universe loads the artifact once into typed records, not row dicts.
7. `LogSink` is an enum (none / SQLite), not a nullable handle.
8. The event queue's ordering is a derived `Ord` on `SortKey`.
9. hv-wasm is a C ABI over one f64 buffer; nothing Python-shaped crosses it.
10. The filed document stays `serde_json::Value` in `EventBody::RouteFiled`,
    `ShipRecord.doc` and `Command::FileRoute`. That is the logged command input,
    kept verbatim so a replay reads exactly what was filed.
11. `WorldConfig` is a struct of knobs passed in, not module globals.
12. The OpenAPI document is generated from the Rust wire types.

## Awkward for Rust, fixed (8)

Each names the Python-shaped construct it removes.

1. **Event results were dicts.** Every `apply_*` returned a `json!({...})` that
   the feed, route-check and replay read back by key. They are types in
   `hv_sim::result` (`EventResult` and one struct per kind; `Noop` is an enum),
   and `Applied` carries a `LogPayload`.
2. **A parsed route kept as JSON with `Null` for "none".** `ActiveRoute.doc` was a
   `Value` re-parsed on every recompile, and a repeating policy's template was a
   `Value` re-parsed every cycle. They are `Option<FiledRoute>` and `RepeatingDoc`.
3. **Errors that were strings.** `DocError(String)`, `IsoError(String)`,
   `CompileError::Band(String)`, `Result<_, String>` in `world.rs` and
   `Engine::start`, and 21 `map_err(|e| e.to_string())` in `main.rs`. They are
   enums (`RouteError`, `StartError`, variants on the others). The messages are
   the same letter for letter, because a refusal's reason is logged.
4. **Bare `i64` microseconds** in world and junction state (`ready_us`,
   `busy_until_us`, `transits`, `SortKey.t_us`, ...) are `SimTime`, under the
   same serialised names.
5. **A frame held as a string.** `ShipState.frame` was `&'static str` compared
   with `"galactic"`, and `FrameKind::from_name` existed to turn it back. It is
   `FrameKind`; `from_name` is gone.
6. **Loose tuples.** `held: Option<(i64, Hold)>` is `Held`; a hop's
   `(Mode, String)` is `Hop`; route-check's `(Value, u64, i64)` is `Filed`; the
   filing closure's 5-tuple is `Filing`; `(ready, transit)` is `QueueForecast`.
   `Hold` positions are frame-typed `Vec3`, not `[f64; 3]`.
7. **Strings compared where an enum belongs.** `Star.role == "primary"` is
   `StarRole`; `link.transit == "instant"` is `Link::is_wormhole()`.
8. **Maps keyed by a kind's name.** The meters' `by_kind` and `apply_seconds`
   are keyed by `EventKind`; the histogram's buckets are a fixed array.
Three visible side effects, none a behaviour change for a running engine:
`route-check` now refuses a malformed log row instead of skipping its missing
keys; an artifact with an unknown star role fails to load; `/metrics` lists
event kinds in enum order, not alphabetical.

## Python-shaped but harmless (13): left

1. `TieKey(u64, String, u64)` is a tuple struct. It serialises as an array in
   every log row.
2. `EventKind::as_str` beside the serde names. One is the metric label, the
   other the log column; they are tested equal.
3. `queue_position -> Option<(&str, usize)>`, `navigable`'s pair,
   `parse_transponder`'s triple, `inter_system_distance`'s pair. Each has one
   or two callers that destructure at once.
4. `plan_route(from: (&str, &str), to: (&str, &str))`. The pair is a body
   reference; see K7.
5. `solve_intercept`'s positional `tol` and `max_iter`. Two callers, both pass
   the constants.
6. Wire types carry `*_us: i64` and `status: &'static str`. That is the HTTP
   contract, and the boundary is where a typed value becomes a number.
7. `LogRow` has string columns. It is the SQLite row, parsed into `LogPayload`
   one step later.
8. `ApiError` variants carry a message string. The body is `{"detail": "..."}`
   and the message is the whole content.
9. `engine.rs` and `dev.rs` build a filed document with `json!`. The document
   is the command format, and the one parser validates it.
10. `iso.rs` prints Python's `isoformat` shape. It is the API's time format.
11. `human_duration` and `round_half_even` are hand-written. They produce the
    strings the UI shows; no crate gives the same text.
12. The module layout (`compile`, `find`, `repeat`, `doc`) mirrors Python's
    files. It also matches who owns what, so a move would be for its own sake.
13. `serde_json`'s `float_roundtrip` feature was added for Python parity. It is
    now what makes a logged f64 parse back to the same bits on replay.

## Python-shaped, needs a decision (7): proposed, not landed

K1-K5 are marked in the code with their K number. Filed as korg #5366 (K1, K2,
K5), #5367 (K3, K4) and #5368 (K6, K7).

- **K1. CPython `timedelta` rounding in `SimDuration::from_secs_f64`**
  (`hv-core/src/time.rs`). Rust would state one rule (round half to even on the
  product) and drop the two-step split. It moves stored microsecond values, so a
  restart under a crash tail would fail verification. *Decision: is a log
  migration worth one cleaner function? Recommendation: no, keep it.*
- **K2. The repeating-route layover draw** is `sha256("{seed}|{cycle}|{stop}")`
  (`hv-sim/src/repeat.rs`), a second draw scheme beside the spec §4 stream.
  Moving it to §4 changes every live repeating route's future layovers.
  *Decision: accept that one-time shift, version the scheme per route, or keep
  two schemes. Recommendation: keep; version it if a third draw ever appears.*
- **K3. The filed-document reader is hand-written and lenient**
  (`hv-sim/src/doc.rs`; also `FiledLegIn.mode: String` at the HTTP boundary).
  A `#[derive(Deserialize)]` with enums would refuse documents the current one
  accepts (missing `layover_s`, `max_s: 0`, extra keys), and some of those are in
  the log. *Decision: a `v2` schema with a strict reader, or keep `v1` lenient
  for good.*
- **K4. Zero means "missing"** for `max_g`, the hyper band and the cruise
  velocity in `ShipSpec` (`hv-sim/src/compile.rs`), as Python's `x or default`
  did. The Rust shape is `Option` plus a validator that refuses zero in the
  data. *Decision: belongs to the data contract (`hvsim-data validate`), since
  it changes which records are legal.*
- **K5. Float operation order** in `vec`, `kepler` and `kinematics`, including
  `powf(2.0)` and `powf(3.0)`. `mul_add`, `hypot` and `x * x` read better and
  move last bits. *Decision: a deliberate golden regeneration plus a log
  migration, for no functional gain. Recommendation: no.*
- **K6. Identifiers are `String` everywhere** (transponder, system, junction,
  body). Newtypes (`Transponder`, `SystemId`, `JunctionId`, `BodyId`) would stop
  one being passed for another. It serialises the same, so it is safe, but it
  touches every crate and most signatures. *Decision: priority. It is a sprint
  of its own; worth doing before the engine gains more callers.*
- **K7. Flat `origin_system` / `origin_body` pairs** and `(&str, &str)`
  arguments. A `BodyRef { system, body }` would replace both, but the flat
  fields are in the serialised `CompiledRoute` and the HTTP contract.
  *Decision: do it internally only (with K6), or change the contract.*

## The inverse list: where Rust mirrors Python on purpose

These look like leftovers and are load-bearing. Each stays until someone decides
otherwise with the cost in view.

| What | Why it stays |
|---|---|
| `timedelta` rounding (K1) | every stored segment time was rounded by it |
| sha256 layover formula (K2) | live repeating routes are a function of it |
| §4 RNG test vectors | the spec's generator; phantom arrivals replay from it |
| float operation order (K5) | pins the golden file and every logged result |
| ISO time strings | the API's time format |
| lenient document parsing (K3) | `v1` documents already in the log |
| zero-as-missing defaults (K4) | decides which routes compile today |
| metric names | the Prometheus target and Grafana dashboard read them |
| `{"detail": ...}` error body | the HTTP contract |
| refusal message wording | a rejected filing's reason is logged and compared on replay |
| snapshot and log JSON shapes | the deployed database |

## Proof the live database still opens

- **A database written by the pre-review engine** is committed as a fixture
  (`crates/hv-sim/tests/fixtures/pre-058.db`, built at `02a03f3` by the generator
  beside it): 1,019 log rows covering every event kind, two snapshots, a 621-row
  tail. `crates/hv-sim/tests/compat.rs` reads every payload and both snapshots
  through the new types and writes them back identical, then restarts on it:
  snapshot at log_seq 398, 621 rows replayed and verified.
- **A copy of the live database** (kubsdb:4667, `hv-engine:0e10572ccb20`, copied
  read-only, probed from kai) restarts under the new code: snapshot at log_seq
  1542, 142 rows replayed and verified. `hv-engine route-check` on it: 18 active
  routes OK against contract 0.10.0. The same test can be pointed at any
  database with `HVSIM_COMPAT_DB`.
- The golden file and `contracts/` are byte-identical; hv-wasm's parity test
  passes.

Going back is safe too: a snapshot written by the new code stores a repeating
template in canonical form, which the previous binary's reader accepts. That
direction was reasoned from the reader, not tested.
