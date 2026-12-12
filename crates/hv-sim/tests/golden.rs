//! Golden-state regression: hv-sim against `crates/hv-sim/tests/golden/parity.json`.
//!
//! The file was the Python engine's dump until the cutover (Sprint 057); it is
//! now written by hv-sim itself (`hv_sim::golden`, `just golden`), and its
//! `exact` cases are still the values the Python engine produced, bit for bit.
//! Reads the compiled artifact (`build/universe.db`). **Never regenerate the
//! golden file to make a test pass** — regenerate it when an engine or data
//! change is meant to move an output, and review the diff.
//!
//! - **every planner case**: the finder's filed document (legs, origin, depart)
//!   must equal the Python planner's, field for field; a junction-free plan's
//!   arrival must match to the microsecond. A plan through a junction is an
//!   intended break on `arrival_us` only — reported, not asserted.
//! - **every `exact` route, in full**: the route is filed as a command on a
//!   [`Sim`], drained event by event to each sample instant, and every segment
//!   (all cycles of a repeating route) and every state sample is compared —
//!   times exact, floats bit-exact up to the stated tolerance.
//! - **every `intended-break` route**: its committed prefix (everything before
//!   the first junction queue, and the queue's start) is asserted, because that
//!   part is not the break; the rest is reported.

use std::path::PathBuf;
use std::sync::Arc;

use hv_core::clock::SimClock;
use hv_core::id::{BodyRef, Transponder};
use hv_core::segment::{Segment, SegmentData};
use hv_core::time::SimTime;
use hv_sim::compile::{compile_route, ship_spec};
use hv_sim::doc::{FiledDoc, FiledRoute};
use hv_sim::find::{RouteGraph, plan_route};
use hv_sim::world::{evaluate_route, route_for};
use hv_sim::{Command, LogSink, Sim, SnapshotPolicy};
use hv_universe::Universe;
use serde_json::Value;

/// Same gate as hv-universe's golden test: bit-exact on kai; relative 1e-12 only
/// for a host whose libm differs in the last bit.
const REL_TOL: f64 = 1e-12;
const ABS_TOL: f64 = 1e-6;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn artifact() -> Arc<Universe> {
    let path = std::env::var_os("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("build/universe.db"));
    assert!(
        path.exists(),
        "no artifact at {}: run `just artifact`",
        path.display()
    );
    Arc::new(Universe::load(&path).expect("load the artifact"))
}

fn golden() -> Value {
    let text =
        std::fs::read_to_string(root().join("crates/hv-sim/tests/golden/parity.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The committed file is exactly what `hv_sim::golden::build` writes today, so a
/// change to any engine output — exact or intended-break — shows up as a diff to
/// review, not a silent drift.
#[test]
fn the_golden_file_is_current() {
    let u = artifact();
    let diffs = hv_sim::golden::compare(&golden(), &hv_sim::golden::build(&u));
    assert!(
        diffs.is_empty(),
        "the golden file is stale ({} differences; `just golden` and review):\n{}",
        diffs.len(),
        diffs[..diffs.len().min(40)].join("\n")
    );
}

#[derive(Default)]
struct Tally {
    floats: usize,
    bit_exact: usize,
    max_rel: f64,
    failures: Vec<String>,
}

impl Tally {
    fn float(&mut self, what: &str, expected: f64, actual: f64) {
        self.floats += 1;
        if expected.to_bits() == actual.to_bits() || expected == actual {
            self.bit_exact += 1;
            return;
        }
        let abs = (expected - actual).abs();
        let scale = expected.abs().max(actual.abs());
        self.max_rel = self.max_rel.max(abs / scale);
        if abs > (REL_TOL * scale).max(ABS_TOL) {
            self.failures
                .push(format!("{what}: expected {expected:?}, got {actual:?}"));
        }
    }

    fn vec(&mut self, what: &str, expected: &Value, actual: [f64; 3]) {
        let e = expected
            .as_array()
            .unwrap_or_else(|| panic!("{what}: not a vector"));
        for (i, axis) in ["x", "y", "z"].iter().enumerate() {
            self.float(&format!("{what}.{axis}"), e[i].as_f64().unwrap(), actual[i]);
        }
    }

    fn exact<T: PartialEq + std::fmt::Debug>(&mut self, what: &str, expected: T, actual: T) {
        if expected != actual {
            self.failures
                .push(format!("{what}: expected {expected:?}, got {actual:?}"));
        }
    }

    fn finish(self, label: &str) {
        eprintln!(
            "{label}: {} floats, {} bit-exact, max rel {:e}",
            self.floats, self.bit_exact, self.max_rel
        );
        assert!(
            self.failures.is_empty(),
            "{label}: {} mismatches:\n{}",
            self.failures.len(),
            self.failures[..self.failures.len().min(40)].join("\n")
        );
    }
}

/// A segment in the golden file's shape.
fn seg_json(s: &Segment) -> Value {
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
    serde_json::json!({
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

#[test]
fn planner_matches_the_python_engine() {
    let u = artifact();
    let graph = RouteGraph::build(&u);
    let g = golden();
    let mut t = Tally::default();
    let (mut exact, mut breaks) = (0, 0);
    for plan in g["plans"].as_array().unwrap() {
        let tp = Transponder::from(plan["ship"].as_str().unwrap());
        let from = BodyRef::new(
            plan["from"][0].as_str().unwrap(),
            plan["from"][1].as_str().unwrap(),
        );
        let to = BodyRef::new(
            plan["to"][0].as_str().unwrap(),
            plan["to"][1].as_str().unwrap(),
        );
        let filed = FiledRoute::from_json(&plan["filed"]).unwrap();
        let ship = ship_spec(&u, &tp).unwrap();
        let route = plan_route(&u, &graph, &ship, &from, &to, filed.depart_at).unwrap();
        let ours = FiledRoute {
            ship: tp.clone(),
            origin: route.origin.clone(),
            depart_at: route.depart_at,
            legs: route.legs.clone(),
        }
        .to_json();
        t.exact(
            &format!("plan {from:?}->{to:?} filed"),
            &plan["filed"],
            &ours,
        );
        let compiled = compile_route(&route, &u).expect("every plan compiles");
        if plan["parity"] == "exact" {
            exact += 1;
            t.exact(
                &format!("plan {from:?}->{to:?} arrival_us"),
                plan["arrival_us"].as_i64(),
                Some(compiled.arrival().0),
            );
        } else {
            breaks += 1;
            eprintln!(
                "intended break: plan {from:?}->{to:?} arrival_us python {} (queue resolved), \
                 rust provisional {} (zero wait: a planner preview; the live queue resolves it in flight)",
                plan["arrival_us"],
                compiled.arrival().0
            );
        }
    }
    eprintln!("plans: {exact} exact, {breaks} intended-break (legs asserted, arrival reported)");
    t.finish("plans");
}

fn u_ref(u: &Arc<Universe>) -> &Arc<Universe> {
    u
}

/// File `doc` on a frozen-clock Sim a day before it departs.
fn sim_with(u: &Arc<Universe>, doc: &Value) -> (Sim, Transponder) {
    let start = match FiledDoc::from_json(doc).unwrap() {
        FiledDoc::OneShot(r) => r.depart_at,
        FiledDoc::Repeating(r) => r.start_at,
    };
    let t0 = SimTime(start.0 - 86_400_000_000);
    let clock = SimClock {
        rate: 0.0,
        sim_epoch: t0,
        real_epoch: SimTime(0),
    };
    let mut sim = Sim::new(
        Arc::clone(u),
        hv_sim::world::DEFAULT_WORLD_SEED,
        clock,
        LogSink::Memory(Vec::new()),
        SnapshotPolicy::default(),
        SimTime(0),
    )
    .unwrap();
    sim.submit(Command::FileRoute { doc: doc.clone() }, SimTime(0))
        .unwrap();
    let ship = doc["ship"].as_str().unwrap().to_string();
    (sim, ship.into())
}

#[test]
fn exact_routes_match_in_full() {
    let u = artifact();
    let g = golden();
    let mut t = Tally::default();
    let (mut routes, mut states, mut segments) = (0, 0, 0);
    for route in g["routes"].as_array().unwrap() {
        if route["parity"] != "exact" {
            continue;
        }
        routes += 1;
        let name = route["name"].as_str().unwrap();
        let (mut sim, ship) = sim_with(&u, &route["filed"]);
        let repeating = route.get("cycle_segments").is_some();
        let mut seen_cycles: Vec<u64> = Vec::new();
        for st in route["states"].as_array().unwrap() {
            let when = SimTime(st["t_us"].as_i64().unwrap());
            sim.drain_until(when, SimTime(0)).unwrap();
            let rec = &sim.world().ships[&ship];
            let active = rec.route.as_ref().unwrap();
            // Segments: once per route (one-shot) or per cycle (repeating).
            let cycle = active.cycle.map(|c| c + 1);
            let expected_segs = match (repeating, cycle) {
                (true, Some(c)) => &route["cycle_segments"][c.to_string()],
                _ => &route["segments"],
            };
            if !seen_cycles.contains(&cycle.unwrap_or(0)) {
                seen_cycles.push(cycle.unwrap_or(0));
                let ours: Vec<Value> = active.compiled.segments.iter().map(seg_json).collect();
                segments += ours.len();
                t.exact(
                    &format!("{name} cycle {cycle:?} segments"),
                    expected_segs,
                    &Value::from(ours),
                );
            }
            let got = evaluate_route(&u, active, when, when);
            let what = format!("{name} @{}", when.0);
            t.exact(
                &format!("{what} phase"),
                st["phase"].as_str(),
                Some(got.phase.as_str()),
            );
            t.exact(
                &format!("{what} seq"),
                st["segment_seq"].as_u64(),
                got.segment_seq.map(u64::from),
            );
            t.exact(
                &format!("{what} eta"),
                st["eta_us"].as_i64(),
                got.eta.map(|e| e.0),
            );
            t.exact(
                &format!("{what} system"),
                st["system"].as_str(),
                got.system.as_ref().map(|s| s.as_str()),
            );
            t.exact(
                &format!("{what} frame"),
                st["frame"].as_str(),
                Some(got.frame.as_str()),
            );
            t.exact(&format!("{what} cycle"), st["cycle"].as_u64(), got.cycle);
            t.exact(
                &format!("{what} queue"),
                st["queue_position"].as_u64(),
                None,
            );
            t.vec(&format!("{what} position"), &st["position_m"], got.position);
            t.vec(
                &format!("{what} velocity"),
                &st["velocity_m_s"],
                got.velocity,
            );
            t.float(
                &format!("{what} accel"),
                st["acceleration_m_s2"].as_f64().unwrap(),
                got.acceleration_m_s2,
            );
            states += 1;
        }
        if repeating {
            let want: Vec<u64> = route["cycle_segments"]
                .as_object()
                .unwrap()
                .keys()
                .map(|k| k.parse().unwrap())
                .collect();
            t.exact(&format!("{name} cycles sampled"), want, seen_cycles);
        }
    }
    eprintln!(
        "exact routes: {routes} routes, {segments} segments, {states} state samples, all checked"
    );
    assert_eq!(routes, 7);
    t.finish("routes");
}

#[test]
fn intended_break_routes_share_the_committed_prefix() {
    let u = artifact();
    let g = golden();
    let mut t = Tally::default();
    for route in g["routes"].as_array().unwrap() {
        if route["parity"] == "exact" {
            continue;
        }
        let name = route["name"].as_str().unwrap();
        let doc = FiledRoute::from_json(&route["filed"]).unwrap();
        let compiled = compile_route(&route_for(&u, &doc).unwrap(), &u).unwrap();
        let q = compiled
            .first_queue()
            .expect("an intended break crosses a junction");
        let expected = route["segments"].as_array().unwrap();
        for (i, seg) in compiled.segments[..q].iter().enumerate() {
            t.exact(
                &format!("{name} committed seg {i}"),
                &expected[i],
                &seg_json(seg),
            );
        }
        t.exact(
            &format!("{name} queue start"),
            expected[q]["t_start_us"].as_i64(),
            Some(compiled.segments[q].t_start.0),
        );
        // Fly it through the live queue (phantom traffic on, no other real ship)
        // and report — not assert — the arrival against Python's (§13, slice 10
        // compares the same way).
        let (mut sim, ship) = sim_with(u_ref(&u), &route["filed"]);
        let horizon = SimTime(compiled.arrival().0 + 30 * 86_400_000_000);
        sim.drain_until(horizon, SimTime(0)).unwrap();
        let active = sim.world().ships[&ship].route.clone().unwrap();
        let rust = active.committed_end().map(|e| e.0);
        let py = route["arrival_us"].as_i64();
        let waits: Vec<f64> = active
            .transits
            .iter()
            .zip(&active.compiled.queues)
            .map(|(t, m)| (*t - active.compiled.segments[m.segment].t_start).as_secs_f64())
            .collect();
        eprintln!(
            "intended break: {name}: committed prefix ({q} segments + queue start) matches; \
             python arrival {py:?} (per-ship phantom draw), rust provisional {} (zero wait), \
             rust live {rust:?} (waits {waits:?} s); live - python = {:?} s",
            compiled.arrival().0,
            rust.zip(py).map(|(r, p)| (r - p) as f64 / 1e6)
        );
        t.exact(&format!("{name} flies to completion"), true, rust.is_some());
    }
    for case in g["fleet"].as_array().unwrap() {
        eprintln!(
            "intended break: {} — the filing-order calendar is not ported; the live queue serves in comm-range arrival order (spec §6.2)",
            case["name"]
        );
    }
    t.finish("intended-break prefixes");
}
