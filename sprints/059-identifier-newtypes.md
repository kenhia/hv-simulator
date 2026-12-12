# Sprint 059 — Identifier newtypes

This is a slice of program **korg:5320**, run from proposal **korg:5372**. The
proposal covers one work item, **#5368**: items K6 and K7 of the "Rust isn't
Python" review (`docs/reviews/2026-12-11-rust-isnt-python.md`). Ken approved
doing it before automation (korg:5319), so that automation is written against
typed ids. The sprint ran on kai as karc leg `hv-simulator-d573b7`, under
oversight.

## Goal

Before this sprint, every identifier in the five crates was a `String`, so a
system id could be passed where a junction id was wanted and nothing would
notice. Give each kind of id its own type, plus an internal `BodyRef` for the
`(system, body)` pairs.

The limits were the same as sprint 058's:

- No stored format changes. The pre-058 fixture and a copy of the live
  database must still restart verified.
- The previous binary (`e1d447d`) must open what the new one writes.
- `contracts/`, `api.gen.ts` and the golden file stay byte-identical.
- hv-wasm parity holds.
- Refusal messages and metric names do not change.

## Decisions

- **One module, `hv_core::id`**, holding `SystemId`, `BodyId`, `JunctionId`,
  `Transponder` and `BodyRef`. It lives in hv-core because segments carry
  system and body ids, and every other crate depends on hv-core.
- **Each id wraps an `Arc<str>`.** The many places that own an id (segments,
  compiled routes, event bodies, the indexes) now share one allocation per id;
  sprint 058's clone pass predicted this. `Ord`, `Eq` and `Hash` are the
  string's, so every `BTreeMap` iterates in the same order as before. Each id
  implements `Borrow<str>`, so a map keyed by an id can still be looked up
  with a `&str`.
- **They serialise as the bare string.** Serialize and Deserialize are written
  by hand: write a string, read a string. So every log row, snapshot, filed
  document and feed message keeps its bytes. `Debug` is the string's own
  `Debug` and `Display` is the string. Refusal messages that format an id with
  `{:?}` (for example `no ship with transponder "…"`) therefore read letter for
  letter as before.
- **There is no `Deref<Target = str>`.** A `&SystemId` does not coerce to
  `&str`. So a function that still takes `&str` for an id cannot be handed a
  typed id by accident: the call site has to write `.as_str()`.
- **Construction refuses nothing.** The brief asked for validation where an id
  enters the system. An id is a name, and today a name is validated by looking
  it up: in the universe for a system, body or junction, and in the universe
  or the world for a transponder. Those lookups run where they ran before and
  refuse with the same frozen words, which are logged and compared on replay.
  A syntactic check at construction could only refuse something the lookup
  already refuses, earlier and in new words. That would break the
  letter-identical rule on replay for any refused filing in a log.
  - What each type refuses, then: nothing at construction.
    - A malformed transponder (`1.2`, `abc`) is still refused by the same
      lookup with the same message: `no ship with transponder "abc"` at filing,
      and 404 `no active route for "abc"` on `/fleet/{tp}/…`.
    - An unknown system, body or junction is refused as before.
  - The id types also enter at the **HTTP path parameters**: `/systems/{id}`,
    `/junctions/{id}/queue` and `/fleet/{tp}/…` deserialise straight into them.
  - They also enter at **artifact load** (`opt_id`/`id` column readers) and at
    **log replay** (serde).
  - **Audit of the live data** (a read-only copy, kubsdb:4667, probed from kai,
    2026-12-11 22:23 PST):
    - 2,060 log rows hold 18 distinct transponders, every one a canonical
      `nation.class.hull`, and 10 junction ids.
    - The filed documents name 8 systems and 21 bodies.
    - None of these ids is empty or malformed.
  - So nothing accepted today would be refused even by a strict check. That
    leaves the door open: a strict `Transponder::parse` at the HTTP boundary is
    possible later. It would be a wording decision, not a data one.
- **`BodyRef` stays internal (K7, as the review recommended).** Code passes a
  `BodyRef`; the stored and wire shapes keep their flat fields.
  - `Route.origin`, `FiledRoute.origin`, `RepeatingDoc.origin` and
    `Waypoint.at` are `BodyRef`s.
  - `CompiledRoute` is serialised, so it keeps `origin_system`/`origin_body`
    and `final_system`/`final_body` as typed flat fields. Its `origin()` and
    `final_ref()` accessors build the `BodyRef`.
  - The filed documents write `origin` flat, as filed.
  - `SegmentData::Layover` keeps its flat `system`/`body` (serialised).
- **Wire types stay `String`.** The HTTP response types are where a typed value
  becomes the contract's string (review, harmless item 6). Keeping them
  `String` makes the OpenAPI document byte-identical by construction, rather
  than relying on a hand-written `JsonSchema` impl producing exactly the
  string schema.
- **Ids that stay `String`, on purpose:**
  - ship slugs, class, nation and star ids — the review named four kinds, and
    none of these has a mix-up in the code today;
  - `TieKey`'s string, which mixes transponders, junction ids and `""` (review,
    harmless item 1);
  - `LogRow`'s columns (it is the SQLite row);
  - metric labels.
- **`empty()`** stands in for `String::new()`, in hv-wasm (names take no part
  in the maths) and in the two places the port fills a missing name with
  `""`. It is `Arc<str>::default()`, which std shares, so it does not allocate.
  The wasm module went from 49,333 to 49,806 bytes.

## What shipped

- `crates/hv-core/src/id.rs`: the four ids, `BodyRef`, and their tests: a
  transponder round trip, `Debug`/`Display` equal to the string's, ordering
  equal to the string's, and serialisation as a bare string, including an
  escaped one.
- **hv-universe.**
  - Records carry typed ids: `System.id`, `Body.id`, `Place.id`,
    `Junction.id`/`host_system_id`, `Link.*_system_id`/`junction_id`,
    `Ship.transponder`/`home_system_id`, `Nation.capital_system_id`.
  - Lookups take them.
  - `body_position` and `resolve_position` take a `&BodyRef`.
  - `qualify_body` returns a `BodyId`.
  - `parse_transponder`/`format_transponder` became `Transponder::parts` /
    `Transponder::format`.
- **hv-sim.**
  - The compiler, finder, documents, events, results, junction state, world
    and `Sim` API are typed: `World.ships: BTreeMap<Transponder, _>` and
    `junctions: BTreeMap<JunctionId, _>`.
  - `CompileError::Unplaceable` holds a `BodyRef`. It prints the same
    `system/body: …` text.
  - `plan_route` takes `&BodyRef`s, which retires harmless item 4.
- **hv-engine.**
  - Path parameters are typed.
  - Engine reads take typed ids.
  - `navigable` returns typed refs.
  - The at-origin guard compares typed ids with the wire strings, and its
    conflict message is unchanged.
- **hv-wasm**: `SystemId::empty()`/`BodyId::empty()` for the nameless records.
- Docs:
  - the review marks K6 and K7 landed;
  - `docs/deploying.md` records this sprint's rollback test.

## What automation gets (korg:5319)

Policy code will be written against these signatures, and the compiler now
rejects the mix-ups that a `&str` allowed:

- `Universe::system`, `galactic_position`, `hyper_limit_lmin`,
  `inter_system_distance`, `link_between` and `body_positions` take
  `&SystemId`. A junction id or a transponder no longer type-checks there.
- `Universe::junction`, `junction_nexus_position`, `Sim::junction`, the
  junction streams and every junction event take `&JunctionId`. They cannot be
  handed the junction's host system, which is the likeliest slip, since a
  junction and its host share a name stem (`manticore` / `manticore-junction`).
- `Sim::state_at`, `queue_position`, `Command::AbortRoute`, `ship_spec`,
  `effective_ship_by_transponder` and `TieKey::ship` take a `Transponder`. They
  cannot be handed a ship slug (`hms-nike-bc-562`), which is what the
  artifact's `ship(id)` takes.
- `resolve_position`, `body_position`, `plan_route`, `plan_route_multi` and
  `Waypoint` take `BodyRef`s.
  - A body can no longer be passed without its system, or with another
    system's.
  - The two arguments of the old `(&str, &str)` pair can no longer be swapped.
- `World.ships`, `World.junctions` and `queue_position`'s answer are keyed by
  type. So a policy walking the fleet gets a `&Transponder` it can pass on as
  it is.

## Verification

- `just rust` green: fmt, clippy `-D warnings` (including wasm32), every test,
  and hv-core's wasm32 build.
- `just ui-check` green. It rebuilds hv-wasm and runs the UI tests, including
  the hv-wasm parity test (77 tests).
- `just contracts` green.
  - `contracts/engine-openapi.json` and `ui/src/lib/api.gen.ts` are unchanged.
  - The universe artifact contract is untouched.
- `just golden` regenerated `crates/hv-sim/tests/golden/parity.json`
  byte-identical (git shows no diff).
- `crates/hv-sim/tests/compat.rs` is unchanged and passes on the pre-058
  fixture.
- **A copy of the live database** (kubsdb:4667, `hv-engine:e1d447d9e1d9`,
  copied read-only through a `busybox` container on the volume, probed from
  kai):
  - It restarts under the new code with a verified replay: snapshot at log_seq
    1809, 251 rows replayed and verified (`HVSIM_COMPAT_DB`).
  - `hv-engine route-check` (new build) passes all 18 active routes against
    contract 0.10.0 (snapshot 1809 + 251 rows).
- **Rollback, run, not reasoned.** On a second copy of the live database:
  1. The new build served it (18 ships, `/health` ok) and stopped on SIGTERM,
     writing a snapshot at log_seq 2060.
  2. It restarted from that snapshot, and was killed with SIGKILL after 45 s,
     leaving a 7-row tail.
  3. The `e1d447d` build then started on that database. It restored from
     snapshot 2060, replayed the 7 rows with no migration, and served
     `/health` ok with 18 ships.
  4. It stopped cleanly, wrote its own snapshot at 2067, and restarted from it.

## Repaired in passing

Nothing.

## Follow-ups

- **Strict transponder syntax at the HTTP boundary.** This is optional, and
  the live data allows it.
  - It would refuse `abc` with a syntax message instead of today's lookup
    message.
  - That is a wording change to a refusal that can be logged, so it is a
    decision, not a repair.
  - It is listed here, not filed. Raise it if automation wants it.

## Deployed

`just deploy` from merged `main` (`a94108e`), as the overseer cleared it.
Probes ran from kai.

- **2026-12-12 06:33 UTC** (22:33 PST 12-11): `hv-engine:a94108e03ef5` is live
  on kubsdb:4667, replacing `e1d447d9e1d9`.
  - Deploy gate, run by the new build on the live database: route-check passed
    18 routes against contract 0.10.0 (snapshot at log_seq 2087 + 28 rows
    after).
  - The old container stopped cleanly and wrote a snapshot at log_seq 2115.
    The new one **restored from snapshot 2115 and replayed 0 rows**: a
    snapshot written by the 058 build, read by this one. A replay of live rows
    under the new code was shown on copies before the ship (251 rows), and the
    reverse direction by the rollback test (`docs/deploying.md`).
- **Verified live:**
  - `/health` reads `ok`, `catching_up: false`, `backlog: 0`.
  - `/fleet` has the same 18 ships in the same phases as before the deploy.
  - The container runs the new image with 0 restarts, and `/ui/` answers 200.
  - Typed path parameters answer as before: `/systems/sol`,
    `/junctions/manticore-junction/queue` and `/fleet/1.1.1/state` return 200.
    `/fleet/9.9.9/state` and `/systems/nope` return 404, and the first reads
    `no active route for "9.9.9"`, the same wording as before.
- **Rollback target:** `just rollback e1d447d9e1d9`. The database goes back as
  is, and the rollback was tested on a copy before the ship.
