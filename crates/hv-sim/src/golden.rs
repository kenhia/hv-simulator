//! The golden-state dump: hv-sim's regression snapshot (`just golden`).
//!
//! For a fixed matrix of filed routes (one-shot, repeating, hyper, wormhole,
//! multi-leg), route-finding cases, ephemeris instants and one two-ship junction
//! case, this builds a JSON document of the compiled segments and `state(T)` from
//! the **real compiled artifact**. `crates/hv-sim/tests/golden.rs` and
//! `crates/hv-universe/tests/golden.rs` hold the engine to it.
//!
//! **Provenance.** Until the cutover (Sprint 057) this file was written by the
//! Python engine (`engine/src/hvsim/golden.py`) and the Rust port was verified
//! against it. This module reproduces that document: the same matrix, the same
//! sample instants, the same field names, so every case the port matched
//! (`"parity": "exact"`) is regenerated value-for-value. The `"intended-break"`
//! cases — anything timed by a junction queue — now carry hv-sim's own live-queue
//! answer; the label is kept as the record of where the two engines differed
//! (`docs/design/rust-port-intended-differences.md`).
//!
//! Times are i64 microseconds since the Unix epoch (spec §2.1); positions and
//! velocities are SI floats.

use std::sync::Arc;

use hv_core::clock::SimClock;
use hv_core::id::{BodyRef, SystemId, Transponder};
use hv_core::segment::{Segment, SegmentData};
use hv_core::time::SimTime;
use hv_universe::Universe;
use serde_json::{Value, json};

use crate::compile::{CompiledRoute, compile_route, ship_spec};
use crate::doc::{FiledDoc, FiledRoute};
use crate::find::{RouteGraph, plan_route};
use crate::repeat;
use crate::world::{DEFAULT_WORLD_SEED, evaluate_route, route_for};
use crate::{Command, LogSink, Sim, SnapshotPolicy};

pub const GOLDEN_SCHEMA: &str = "hvsim.golden-state/v1";
pub const INTENDED_BREAK: &str =
    "junction queue depth (spec §6.6) and filing-order fairness (spec §6.2)";

/// 2026-12-01T00:00:00Z, inside the JPL 1800-2050 element span.
const EPOCH: SimTime = SimTime(1_796_083_200_000_000);
const MINUTE: i64 = 60_000_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// A fast battlecruiser and a slow freighter (different bands), by artifact id.
const NIKE: &str = "hms-nike-bc-562";
const STARHAULER: &str = "cms-starhauler";

const REPEATING_SCHEMA: &str = "hvsim.repeating-route/v1";

struct Case {
    name: &'static str,
    ship: &'static str,
    doc: Value,
    samples: i64,
}

fn leg(mode: &str, system: &str, body: Option<&str>, layover_s: f64) -> Value {
    json!({"mode": mode, "to_system": system, "to_body": body, "layover_s": layover_s})
}

fn one_shot(
    name: &'static str,
    ship: &'static str,
    origin: (&str, &str),
    legs: Vec<Value>,
    depart: SimTime,
) -> Case {
    Case {
        name,
        ship,
        doc: json!({
            "schema": "hvsim.filed-route/v1",
            "origin": {"system": origin.0, "body": origin.1},
            "depart_at": crate::iso::format(depart),
            "legs": legs,
        }),
        samples: 9,
    }
}

fn repeating(
    name: &'static str,
    ship: &'static str,
    origin: (&str, &str),
    legs: Vec<Value>,
) -> Case {
    let n = legs.len();
    let legs: Vec<Value> = legs
        .into_iter()
        .map(|mut l| {
            l.as_object_mut().unwrap().remove("layover_s");
            l
        })
        .collect();
    Case {
        name,
        ship,
        doc: json!({
            "schema": REPEATING_SCHEMA,
            "origin": {"system": origin.0, "body": origin.1},
            "start_at": crate::iso::format(EPOCH),
            "legs": legs,
            "repeat": {
                "layovers": vec![json!({"min_s": 3600.0, "max_s": 14400.0}); n],
                "cycles": null,
                "seed": 7,
                "rules": [],
            },
        }),
        samples: 13,
    }
}

fn cases() -> Vec<Case> {
    vec![
        one_shot(
            "sol-nspace-earth-saturn",
            NIKE,
            ("sol", "earth"),
            vec![leg("nspace", "sol", Some("saturn"), 0.0)],
            EPOCH,
        ),
        one_shot(
            "sol-nspace-titan-station-multi",
            STARHAULER,
            ("sol", "sol:earth"),
            vec![
                leg("nspace", "sol", Some("mars"), 7200.0),
                leg("nspace", "sol", Some("titan-station"), 0.0),
            ],
            EPOCH,
        ),
        one_shot(
            "manticore-nspace-sphinx-gryphon",
            STARHAULER,
            ("manticore", "manticore:sphinx"),
            vec![leg("nspace", "manticore", Some("manticore:gryphon"), 0.0)],
            EPOCH,
        ),
        one_shot(
            "hyper-sol-beowulf",
            NIKE,
            ("sol", "earth"),
            vec![leg(
                "hyper",
                "sigma-draconis",
                Some("sigma-draconis:beowulf"),
                0.0,
            )],
            EPOCH,
        ),
        one_shot(
            "hyper-multi-haven-grayson-masada",
            STARHAULER,
            ("haven", "haven:haven"),
            vec![
                leg(
                    "hyper",
                    "yeltsins-star",
                    Some("yeltsins-star:grayson"),
                    86400.0,
                ),
                leg("hyper", "endicott", Some("endicott:masada"), 0.0),
            ],
            SimTime(EPOCH.0 + 5 * HOUR),
        ),
        one_shot(
            "wormhole-canonical-sol-beowulf-manticore-grayson",
            NIKE,
            ("sol", "earth"),
            vec![
                leg("hyper", "sigma-draconis", None, 0.0),
                leg("wormhole", "manticore", None, 0.0),
                leg("hyper", "yeltsins-star", Some("yeltsins-star:grayson"), 0.0),
            ],
            EPOCH,
        ),
        one_shot(
            "wormhole-host-originating-manticore-basilisk",
            STARHAULER,
            ("manticore", "manticore:manticore"),
            vec![
                leg("wormhole", "basilisk", None, 0.0),
                leg("nspace", "basilisk", Some("basilisk:medusa"), 0.0),
            ],
            SimTime(EPOCH.0 + 17 * MINUTE),
        ),
        repeating(
            "repeating-sol-earth-mars",
            STARHAULER,
            ("sol", "earth"),
            vec![
                leg("nspace", "sol", Some("mars"), 0.0),
                leg("nspace", "sol", Some("earth"), 0.0),
            ],
        ),
        repeating(
            "repeating-hyper-manticore-grayson",
            NIKE,
            ("manticore", "manticore:manticore"),
            vec![
                leg("hyper", "yeltsins-star", Some("yeltsins-star:grayson"), 0.0),
                leg("hyper", "manticore", Some("manticore:manticore"), 0.0),
            ],
        ),
    ]
}

/// Route-finding cases: (ship, origin system, origin body, dest system, dest body).
const PLANS: [(&str, &str, &str, &str, &str); 4] = [
    (
        NIKE,
        "sol",
        "earth",
        "yeltsins-star",
        "yeltsins-star:grayson",
    ),
    (STARHAULER, "sol", "earth", "basilisk", "basilisk:medusa"),
    (
        NIKE,
        "haven",
        "haven:haven",
        "new-berlin",
        "new-berlin:potsdam",
    ),
    (
        STARHAULER,
        "erewhon",
        "erewhon:erewhon",
        "trevors-star",
        "trevors-star:san-martin",
    ),
];

const EPHEMERIS_SYSTEMS: [&str; 4] = ["sol", "manticore", "gregor", "sigma-draconis"];
const SOL_BODIES: [&str; 10] = [
    "mercury",
    "venus",
    "earth",
    "mars",
    "jupiter",
    "saturn",
    "uranus",
    "neptune",
    "titan",
    "titan-station",
];

fn ephemeris_times() -> [SimTime; 3] {
    [
        EPOCH,
        SimTime(EPOCH.0 + 100 * DAY + 3 * HOUR),
        SimTime(EPOCH.0 + 3650 * DAY),
    ]
}

/// A segment in the golden file's shape.
pub fn segment_json(s: &Segment) -> Value {
    let (system, body, from_system, to_system, junction, band) = match &s.data {
        SegmentData::Transit { system, .. } => (Some(system), None, None, None, None, None),
        SegmentData::Layover { system, body } => (Some(system), Some(body), None, None, None, None),
        SegmentData::HyperCruise {
            from_system,
            to_system,
            band,
            ..
        } => (
            None,
            None,
            Some(from_system),
            Some(to_system),
            None,
            Some(&band.name),
        ),
        SegmentData::WormholeQueue {
            from_system,
            to_system,
            junction,
            ..
        } => (
            None,
            None,
            Some(from_system),
            Some(to_system),
            junction.as_ref(),
            None,
        ),
        SegmentData::WormholeTransit {
            from_system,
            to_system,
        } => (None, None, Some(from_system), Some(to_system), None, None),
    };
    json!({
        "seq": s.seq,
        "kind": s.kind().as_str(),
        "t_start_us": s.t_start.0,
        "t_end_us": s.t_end.map(|t| t.0),
        "system": system,
        "body": body,
        "from_system": from_system,
        "to_system": to_system,
        "junction": junction,
        "band": band,
    })
}

fn segments_json(c: &CompiledRoute) -> Value {
    Value::from(c.segments.iter().map(segment_json).collect::<Vec<_>>())
}

/// `span * i / n` in microseconds, rounded half to even — Python's
/// `timedelta * int / int`, which picked the matrix's sample instants.
fn fraction(span: i64, i: i64, n: i64) -> i64 {
    let num = i128::from(span) * i128::from(i);
    let d = i128::from(n);
    let (q, r) = (num.div_euclid(d), num.rem_euclid(d));
    let up = match (2 * r).cmp(&d) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Equal => q % 2 != 0,
        std::cmp::Ordering::Less => false,
    };
    (q + i128::from(up)) as i64
}

fn transponder(u: &Universe, ship_id: &str) -> Transponder {
    u.ship(ship_id)
        .and_then(|s| s.transponder.clone())
        .unwrap_or_else(|| panic!("golden: no ship {ship_id:?} in the artifact"))
}

/// A frozen-clock world, a day before `start`, with phantom traffic on.
fn world(u: &Arc<Universe>, start: SimTime) -> Sim {
    let clock = SimClock {
        rate: 0.0,
        sim_epoch: SimTime(start.0 - DAY),
        real_epoch: SimTime(0),
    };
    Sim::new(
        Arc::clone(u),
        DEFAULT_WORLD_SEED,
        clock,
        LogSink::Memory(Vec::new()),
        SnapshotPolicy::default(),
        SimTime(0),
    )
    .expect("a fresh in-memory world")
}

fn file(sim: &mut Sim, doc: &Value) {
    sim.submit(Command::FileRoute { doc: doc.clone() }, SimTime(0))
        .unwrap_or_else(|e| panic!("golden: filing {doc}: {e}"));
}

fn route_case(u: &Arc<Universe>, case: &Case) -> Value {
    let tp = transponder(u, case.ship);
    let mut doc = case.doc.clone();
    doc["ship"] = Value::from(tp.as_str());
    let parsed = FiledDoc::from_json(&doc).expect("a matrix document parses");
    let (start, first_route) = match &parsed {
        FiledDoc::OneShot(r) => (r.depart_at, r.clone()),
        FiledDoc::Repeating(rep) => (rep.start_at, repeat::cycle_route(rep, 0, rep.start_at)),
    };
    let repeating = matches!(parsed, FiledDoc::Repeating(_));
    let first = compile_route(&route_for(u, &first_route).unwrap(), u).unwrap();
    let crosses = first.first_queue().is_some();

    // The span to sample. A junction route's arrival is the live queue's answer,
    // so fly it once to find it.
    let (depart, arrival) = if crosses {
        let mut sim = world(u, start);
        file(&mut sim, &doc);
        sim.drain_until(SimTime(first.arrival().0 + 30 * DAY), SimTime(0))
            .unwrap();
        let active = sim.world().ships[&tp].route.clone().unwrap();
        let end = active
            .committed_end()
            .expect("a junction route flies to completion within 30 days");
        (first.depart_at, end)
    } else {
        (first.depart_at, first.arrival())
    };
    let span = (arrival.0 - depart.0) * if repeating { 3 } else { 1 };
    let lead = 30 * MINUTE;
    let mut times = vec![SimTime(start.0 - lead)];
    for i in 0..case.samples {
        times.push(SimTime(start.0 + fraction(span, i, case.samples - 1)));
    }
    times.push(SimTime(start.0 + span + lead));

    let mut sim = world(u, start);
    file(&mut sim, &doc);
    let mut states = Vec::new();
    let mut cycles = serde_json::Map::new();
    for when in &times {
        sim.drain_until(*when, SimTime(0)).unwrap();
        let active = sim.world().ships[&tp].route.as_ref().unwrap();
        if let Some(c) = active.cycle {
            cycles
                .entry((c + 1).to_string())
                .or_insert_with(|| segments_json(&active.compiled));
        }
        let st = evaluate_route(u, active, *when, *when);
        states.push(json!({
            "t_us": when.0,
            "phase": st.phase.as_str(),
            "segment_seq": st.segment_seq,
            "system": st.system,
            "frame": st.frame,
            "eta_us": st.eta.map(|e| e.0),
            "queue_position": sim.queue_position(&tp).map(|(_, p)| p),
            "position_m": st.position,
            "velocity_m_s": st.velocity,
            "acceleration_m_s2": st.acceleration_m_s2,
            "cycle": st.cycle,
        }));
    }
    // The route as flown: a one-shot route's final shape (queue waits resolved),
    // a repeating route's first cycle.
    let segments = if repeating {
        segments_json(&first)
    } else {
        segments_json(&sim.world().ships[&tp].route.as_ref().unwrap().compiled)
    };

    let mut out = json!({
        "name": case.name,
        "parity": if crosses { "intended-break" } else { "exact" },
        "filed": doc,
        "depart_us": depart.0,
        "arrival_us": arrival.0,
        "final_system": first.final_system,
        "final_body": first.final_body,
        "segments": segments,
        "states": states,
    });
    if crosses {
        out["intended_break"] = Value::from(INTENDED_BREAK);
    }
    if repeating {
        out["cycle_segments"] = Value::Object(cycles);
    }
    out
}

/// Two real ships through the Manticore Junction, filed three minutes apart.
fn fairness(u: &Arc<Universe>) -> Value {
    let mut sim = world(u, EPOCH);
    let mut ships = Vec::new();
    for (ship, depart) in [(NIKE, EPOCH), (STARHAULER, SimTime(EPOCH.0 + 3 * MINUTE))] {
        let tp = transponder(u, ship);
        let doc = json!({
            "schema": "hvsim.filed-route/v1",
            "ship": tp,
            "origin": {"system": "manticore", "body": "manticore:manticore"},
            "depart_at": crate::iso::format(depart),
            "legs": [leg("wormhole", "basilisk", None, 0.0)],
        });
        file(&mut sim, &doc);
        ships.push(tp);
    }
    sim.drain_until(SimTime(EPOCH.0 + 30 * DAY), SimTime(0))
        .unwrap();
    json!({
        "name": "fleet-fairness-manticore-junction",
        "parity": "intended-break",
        "intended_break": INTENDED_BREAK,
        "ships": ships.iter().map(|tp| json!({
            "transponder": tp,
            "segments": segments_json(&sim.world().ships[tp].route.as_ref().unwrap().compiled),
        })).collect::<Vec<_>>(),
    })
}

fn plans(u: &Arc<Universe>) -> Vec<Value> {
    let graph = RouteGraph::build(u);
    PLANS
        .iter()
        .map(|(ship, osys, obody, dsys, dbody)| {
            let tp = transponder(u, ship);
            let spec = ship_spec(u, &tp).unwrap();
            let (from, to) = (BodyRef::new(*osys, *obody), BodyRef::new(*dsys, *dbody));
            let route = plan_route(u, &graph, &spec, &from, &to, EPOCH)
                .unwrap_or_else(|e| panic!("golden: plan {osys}->{dsys}: {e}"));
            // Every plan must compile: a finder that routes through an unplaced
            // system produces a plan the compiler then rejects.
            let compiled = compile_route(&route, u).expect("every plan compiles");
            let crosses = compiled.first_queue().is_some();
            let filed = FiledRoute {
                ship: tp.clone(),
                origin: route.origin.clone(),
                depart_at: route.depart_at,
                legs: route.legs.clone(),
            }
            .to_json();
            let mut entry = json!({
                "ship": tp,
                "from": [osys, obody],
                "to": [dsys, dbody],
                "parity": if crosses { "intended-break" } else { "exact" },
                "filed": filed,
                // A plan is a preview: through a junction this is the
                // zero-wait provisional arrival the live queue then resolves.
                "arrival_us": compiled.arrival().0,
            });
            if crosses {
                entry["intended_break"] = Value::from(format!("arrival_us only: {INTENDED_BREAK}"));
            }
            entry
        })
        .collect()
}

fn ephemeris(u: &Universe) -> Vec<Value> {
    let mut out = Vec::new();
    for when in ephemeris_times() {
        for system in EPHEMERIS_SYSTEMS {
            let bodies: serde_json::Map<String, Value> = if system == "sol" {
                SOL_BODIES
                    .iter()
                    .map(|b| {
                        let p = u.resolve_position(&BodyRef::new("sol", *b), when);
                        ((*b).to_string(), json!(p.map(|p| p.to_array())))
                    })
                    .collect()
            } else {
                u.body_positions(&SystemId::from(system), when)
                    .into_iter()
                    .map(|(k, p)| (k.to_string(), json!(p.to_array())))
                    .collect()
            };
            out.push(json!({
                "t_us": when.0,
                "system": system,
                "parity": "exact",
                "bodies": bodies,
            }));
        }
    }
    out
}

/// The whole golden document for artifact `u`.
pub fn build(u: &Arc<Universe>) -> Value {
    json!({
        "schema": GOLDEN_SCHEMA,
        "contract": u.contract,
        "time_unit": "microseconds since 1970-01-01T00:00:00Z (spec §2.1)",
        "length_unit": "metres; velocity m/s; acceleration m/s^2",
        "intended_breaks": INTENDED_BREAK,
        "ephemeris": ephemeris(u),
        "plans": plans(u),
        "routes": cases().iter().map(|c| route_case(u, c)).collect::<Vec<_>>(),
        "fleet": [fairness(u)],
    })
}

/// Every difference between two golden documents, as `path: why` lines.
/// Integers and strings compare exactly; floats within `rel 1e-12` / `abs 1e-6`
/// (bit-exact on the reference host; the slack is for a libm that differs in the
/// last bit).
pub fn compare(expected: &Value, actual: &Value) -> Vec<String> {
    let mut out = Vec::new();
    diff(expected, actual, "$", &mut out);
    out
}

fn diff(e: &Value, a: &Value, path: &str, out: &mut Vec<String>) {
    match (e, a) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                match (x.get(k), y.get(k)) {
                    (Some(ev), Some(av)) => diff(ev, av, &format!("{path}.{k}"), out),
                    (Some(_), None) => out.push(format!("{path}.{k}: missing")),
                    (None, _) => out.push(format!("{path}.{k}: unexpected")),
                }
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                out.push(format!("{path}: length {} != {}", x.len(), y.len()));
                return;
            }
            for (i, (ev, av)) in x.iter().zip(y).enumerate() {
                diff(ev, av, &format!("{path}[{i}]"), out);
            }
        }
        (Value::Number(x), Value::Number(y)) if x.is_f64() || y.is_f64() => {
            let (p, q) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            let tol = (1e-12 * p.abs().max(q.abs())).max(1e-6);
            if p != q && (p - q).abs() > tol {
                out.push(format!("{path}: {p:?} != {q:?}"));
            }
        }
        _ if e == a => {}
        _ => out.push(format!("{path}: {e} != {a}")),
    }
}
