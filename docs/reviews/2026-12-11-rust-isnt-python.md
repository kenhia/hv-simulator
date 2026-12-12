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

Clones were sorted separately ([below](#clones-standing-in-for-borrowed-data)):
6 constructs fixed, 4 harmless and left, 8 kinds of honest ownership.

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
event kinds in enum order, not alphabetical. The star role is also refused
earlier now: the star-system schema allows only `primary` and `secondary`, so
`hvsim-data validate` stops it before an artifact is built (it accepted any
string before).

## Python-shaped but harmless (13): left

1. `TieKey(u64, String, u64)` is a tuple struct. It serialises as an array in
   every log row.
2. `EventKind::as_str` beside the serde names. One is the metric label, the
   other the log column; they are tested equal.
3. `queue_position -> Option<(&str, usize)>`, `navigable`'s pair,
   `parse_transponder`'s triple, `inter_system_distance`'s pair. Each has one
   or two callers that destructure at once. (Sprint 059 typed their ids:
   `Option<(&JunctionId, usize)>`, and the triple is `Transponder::parts`.)
4. `plan_route(from: (&str, &str), to: (&str, &str))`. The pair is a body
   reference; see K7. (Sprint 059: it takes two `&BodyRef`s.)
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

## Clones standing in for borrowed data

A pass over every `.clone()`, `.to_owned()`, `.to_string()`, `.cloned()` and
`String::from` in the five crates: 285 sites before, 270 after. hv-wasm has
none. The question at each was whether the copy is there because something
owns the data, or because Python passed objects around freely.

**Fixed (6 constructs, 15 sites).** No result, stored format or number changes.

1. `World::pop_due` cloned the head's sort key (it holds a `String`) to look
   at it, then removed it by key: one clone per event. It peeks, then
   `pop_first`.
2. `World::unschedule` collected a `Vec` of cloned keys to remove afterwards.
   It is one `retain`.
3. Writing a snapshot cloned every pending key and event body into a `Vec` to
   serialise it. It serialises from borrows; the bytes are the same.
4. The route finder's Dijkstra built three `String`s for every relaxed edge
   (`dist`, `prev`, the heap). The search borrows node names from the graph;
   only the returned hops own theirs. Tie order is unchanged (`&str` orders as
   `String` does).
5. `Sim::submit` cloned the whole filed route to validate it. It borrows.
6. The at-origin guard built two `String`s to compare with the ship's
   location, and `navigable` returned owned strings for it. Both borrow.

**Python-shaped but harmless (4), left.**

1. `route_for` copies a document's origin and legs into a `Route` on every
   compile. `Route` could borrow, but it is once per compile and K6/K7 would
   rewrite the same lines.
2. `route-check` clones each ship's filed document out of the snapshot world.
   A gate that runs once per deploy.
3. The golden generator and the dev traffic generator clone freely. Neither
   runs in the service's event path.
4. `map_err(|e| X(e.to_string()))` into `SimError::Rejected` and
   `ApiError::Unprocessable` (27 sites). A source error would be the Rust
   shape, but the string is the thing logged or served.

**Honest ownership (8 kinds), left.**

1. Segments and compiled routes own their system and body names; they are
   serialised and outlive the document they came from.
2. Event bodies, tie keys and results own their strings; they go to the log.
3. Wire types own their strings (about 70 sites in `engine.rs`); a response is
   built under the lock and serialised after it.
4. Feed messages are owned; they are broadcast to every subscriber.
5. hv-universe's indexes key by an owned id beside the record.
6. `by_seq` keeps its own copy of a sort key; it is a second index.
7. Replay clones a row's input (`apply` consumes it and the row is compared
   afterwards) and the base world (a failed verified replay falls back to
   migration from it).
8. Config and contract strings copied once at start.

K6 would change the picture for 1, 2 and 5: an id newtype over `Arc<str>` makes
those copies a reference count. (Sprint 059 landed it: those copies are now
reference counts.)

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
  **Landed in Sprint 059** (korg #5368, proposal #5372), before automation:
  `hv_core::id`, used across all five crates. See
  `sprints/059-identifier-newtypes.md`.
- **K7. Flat `origin_system` / `origin_body` pairs** and `(&str, &str)`
  arguments. A `BodyRef { system, body }` would replace both, but the flat
  fields are in the serialised `CompiledRoute` and the HTTP contract.
  *Decision: do it internally only (with K6), or change the contract.*
  **Landed internally in Sprint 059**: `BodyRef` is what code passes; the
  stored, wire and feed shapes keep their flat fields.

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

**Going back was tested too.** On a copy of the live database, the new binary
ran, stopped on SIGTERM (writing a snapshot at log_seq 1777 that holds the
three live repeating templates in canonical form), ran again and was killed
with a 3-row tail. The binary built from `02a03f3` then started on that
database: restored from snapshot 1777, replayed the 3 rows verified, `/health`
ok, 18 ships; and restarted again from its own snapshot. So a rollback to the
pre-058 build needs nothing special (`docs/deploying.md`).
