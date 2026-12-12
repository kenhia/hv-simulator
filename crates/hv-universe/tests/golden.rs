//! Golden-state regression: hv-core + hv-universe against
//! `crates/hv-sim/tests/golden/parity.json`.
//!
//! The file was the Python engine's dump until the cutover (Sprint 057) and is
//! now written by hv-sim (`just golden`); its `exact` cases are still the Python
//! engine's values. Reads the real compiled artifact (`build/universe.db`, from
//! `just artifact`). **Never regenerate the golden file to make this pass**: a
//! difference here is a regression until shown otherwise.
//!
//! What this slice can reproduce, and checks:
//!
//! - **every ephemeris case** — all placeable bodies in Sol, Manticore, Gregor
//!   and Sigma Draconis at three instants;
//! - **every exact route built only from n-space legs** (one-shot and repeating):
//!   each transit is re-solved with the moving-target intercept and must end on
//!   the same microsecond; every state sample is re-evaluated;
//! - **every hyper cruise of every exact route**: the galactic trajectory is
//!   rebuilt from the artifact and the ship's effective stats, its duration must
//!   match to the microsecond, and every sample inside it is re-evaluated;
//! - predeparture, layover and arrived samples of every exact route (a body
//!   position at an instant).
//!
//! The rest — the run-out / approach transits of hyper legs, repeating-route
//! layovers, the planner, and every segment and state sample in full — is the
//! route compiler's, and is checked by `crates/hv-sim/tests/golden.rs`; the two
//! state samples this file reports as deferred are among those.

use std::path::PathBuf;

use hv_core::id::{BodyId, BodyRef, SystemId, Transponder};
use hv_core::kinematics::{INTERCEPT_MAX_ITER, INTERCEPT_TOL_S, Trajectory, solve_intercept};
use hv_core::segment::{Band, Evaluated, Placed, Segment, SegmentData};
use hv_core::time::SimTime;
use hv_core::units::{FractionC, Gs, SPEED_OF_LIGHT};
use hv_core::vec::{Frame, Heliocentric, Vec3};
use hv_universe::Universe;
use serde_json::Value;

/// Float tolerance. Measured on kai (2026-12-11): every float is **bit-exact**
/// against the Python engine (same glibc libm, same operation order, and
/// serde_json's `float_roundtrip` so the JSON parse itself is correctly rounded).
/// The gate is relative 1e-12 rather than 0 only so a host whose libm differs in
/// the last bit does not fail: it is 1000x tighter than the Python harness's own
/// `rel 1e-9` and still catches anything that is not rounding noise.
/// `GOLDEN_SHOW_ULPS=1` prints every value that is not bit-exact.
const REL_TOL: f64 = 1e-12;
const ABS_TOL: f64 = 1e-6;

/// The route compiler's defaults (`hvsim.route.plan`), for ships without stats.
const DEFAULT_MAX_G: f64 = 200.0;
const DEFAULT_MAX_BAND: i64 = 4;
const DEFAULT_CRUISE_VELOCITY_C: f64 = 0.5;
const NSPACE_CAP_C: f64 = 0.6;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn artifact() -> Universe {
    let path = std::env::var_os("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("build/universe.db"));
    assert!(
        path.exists(),
        "no compiled artifact at {}: run `just artifact` (part of `just check`)",
        path.display()
    );
    Universe::load(&path).expect("load the artifact")
}

fn golden() -> Value {
    let text = std::fs::read_to_string(root().join("crates/hv-sim/tests/golden/parity.json"))
        .expect("read crates/hv-sim/tests/golden/parity.json");
    serde_json::from_str(&text).expect("parse the golden file")
}

/// Tallies every float compared, so the test can state the tolerance it needed.
#[derive(Default)]
struct Tally {
    compared: usize,
    bit_exact: usize,
    max_rel: f64,
    max_abs: f64,
    failures: Vec<String>,
}

impl Tally {
    fn float(&mut self, what: &str, expected: f64, actual: f64) {
        self.compared += 1;
        if expected.to_bits() == actual.to_bits() || expected == actual {
            self.bit_exact += 1;
            return;
        }
        let abs = (expected - actual).abs();
        if std::env::var_os("GOLDEN_SHOW_ULPS").is_some() {
            eprintln!("ulp: {what}: {expected:?} vs {actual:?}");
        }
        let rel = abs / expected.abs().max(actual.abs());
        self.max_abs = self.max_abs.max(abs);
        self.max_rel = self.max_rel.max(rel);
        if abs > (REL_TOL * expected.abs().max(actual.abs())).max(ABS_TOL) {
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
            "{label}: {} floats, {} bit-exact, max rel {:e}, max abs {:e}",
            self.compared, self.bit_exact, self.max_rel, self.max_abs
        );
        assert!(
            self.failures.is_empty(),
            "{label}: {} mismatches:\n{}",
            self.failures.len(),
            self.failures[..self.failures.len().min(40)].join("\n")
        );
    }
}

fn t(v: &Value) -> SimTime {
    SimTime(v.as_i64().expect("an i64 microsecond time"))
}

fn s(v: &Value) -> Option<&str> {
    v.as_str()
}

#[test]
fn ephemeris_matches_the_python_engine() {
    let u = artifact();
    let g = golden();
    let mut tally = Tally::default();
    for case in g["ephemeris"].as_array().unwrap() {
        assert_eq!(case["parity"], "exact");
        let when = t(&case["t_us"]);
        let system = s(&case["system"]).unwrap();
        let expected = case["bodies"].as_object().unwrap();
        if system == "sol" {
            // The golden lists named Sol bodies resolved through resolve_position.
            for (body, pos) in expected {
                let got = u.resolve_position(&BodyRef::new("sol", body.as_str()), when);
                match (pos.is_null(), got) {
                    (true, None) => {}
                    (false, Some(p)) => {
                        tally.vec(&format!("{system}/{body}@{}", when.0), pos, p.to_array())
                    }
                    _ => tally
                        .failures
                        .push(format!("{system}/{body}: placeability differs")),
                }
            }
        } else {
            let got = u.body_positions(&system.into(), when);
            let want: Vec<&str> = expected.keys().map(String::as_str).collect();
            let have: Vec<&str> = got.keys().map(BodyId::as_str).collect();
            tally.exact(&format!("{system} placed bodies"), want, have);
            for (body, pos) in expected {
                if let Some(p) = got.get(body.as_str()) {
                    tally.vec(&format!("{system}/{body}@{}", when.0), pos, p.to_array());
                }
            }
        }
    }
    tally.finish("ephemeris");
}

/// The engine-relevant stats of the ship a filed route names.
struct ShipStats {
    accel: f64,
    v_cap: f64,
    hyper_accel: f64,
    hyper_vcap: f64,
    band: Band,
}

fn ship_stats(u: &Universe, transponder: &str) -> ShipStats {
    let eff = u
        .effective_ship_by_transponder(&Transponder::from(transponder))
        .unwrap_or_else(|| panic!("no ship {transponder}"));
    let accel = Gs(eff.max_g.filter(|g| *g != 0.0).unwrap_or(DEFAULT_MAX_G)).to_m_s2();
    let band_order = eff
        .max_hyper_band
        .filter(|b| *b != 0)
        .unwrap_or(DEFAULT_MAX_BAND);
    let real_v = eff
        .real_cruise_velocity_c
        .filter(|v| *v != 0.0)
        .unwrap_or(DEFAULT_CRUISE_VELOCITY_C);
    let band = u.band(band_order).expect("the ship's band");
    let mult = band.velocity_multiplier.expect("a band multiplier");
    ShipStats {
        accel,
        v_cap: FractionC(NSPACE_CAP_C).to_m_s(),
        hyper_accel: accel * mult,
        hyper_vcap: real_v * SPEED_OF_LIGHT * mult,
        band: Band {
            band_order,
            name: band.name.clone(),
            velocity_multiplier: mult,
        },
    }
}

/// Rebuilt segments of one list, by `seq`.
type Rebuilt = Vec<(u32, Segment)>;

/// Rebuild the segments of one segment list that this slice can rebuild.
///
/// `legs` are the filed legs (for a repeating route, one cycle's template);
/// `origin` the route's origin body. Returns `(seq, Segment)` for each rebuilt one.
fn rebuild(
    u: &Universe,
    ship: &ShipStats,
    segments: &[Value],
    legs: &[Value],
    origin: (&str, &str),
    tally: &mut Tally,
    label: &str,
) -> Rebuilt {
    let all_nspace = legs.iter().all(|l| l["mode"] == "nspace");
    let mut out = Vec::new();
    let mut at_body = origin.1.to_string();
    let mut transit_n = 0usize;
    for seg in segments {
        let seq = seg["seq"].as_u64().unwrap() as u32;
        let t_start = t(&seg["t_start_us"]);
        let t_end = t(&seg["t_end_us"]);
        let what = format!("{label} seg {seq}");
        match s(&seg["kind"]).unwrap() {
            "transit" if all_nspace => {
                let system = SystemId::from(s(&seg["system"]).unwrap());
                let leg = &legs[transit_n % legs.len()];
                transit_n += 1;
                let target = BodyRef::new(system.clone(), s(&leg["to_body"]).unwrap());
                let start = u
                    .resolve_position(&BodyRef::new(system.clone(), at_body.as_str()), t_start)
                    .unwrap_or_else(|| panic!("{what}: {at_body} unplaced"));
                let ic = solve_intercept(
                    start,
                    |w| u.resolve_position(&target, w).unwrap_or(Vec3::ZERO),
                    t_start,
                    ship.accel,
                    ship.v_cap,
                    INTERCEPT_TOL_S,
                    INTERCEPT_MAX_ITER,
                )
                .expect("intercept converges");
                tally.exact(&format!("{what} t_end_us"), t_end, ic.arrival);
                at_body = target.body.to_string();
                out.push((
                    seq,
                    Segment {
                        seq,
                        t_start,
                        t_end: Some(ic.arrival),
                        data: SegmentData::Transit {
                            system,
                            trajectory: ic.trajectory,
                        },
                    },
                ));
            }
            "hyper_cruise" => {
                let from = SystemId::from(s(&seg["from_system"]).unwrap());
                let to = SystemId::from(s(&seg["to_system"]).unwrap());
                tally.exact(
                    &format!("{what} band"),
                    s(&seg["band"]),
                    Some(ship.band.name.as_str()),
                );
                let traj = Trajectory::between(
                    u.galactic_position(&from).expect("placed origin"),
                    u.galactic_position(&to).expect("placed destination"),
                    ship.hyper_accel,
                    ship.hyper_vcap,
                )
                .unwrap();
                tally.exact(
                    &format!("{what} duration_us"),
                    t_end,
                    t_start + traj.sim_duration(),
                );
                out.push((
                    seq,
                    Segment {
                        seq,
                        t_start,
                        t_end: Some(t_end),
                        data: SegmentData::HyperCruise {
                            from_system: from,
                            to_system: to,
                            trajectory: traj,
                            band: ship.band.clone(),
                        },
                    },
                ));
            }
            "layover" => out.push((
                seq,
                Segment {
                    seq,
                    t_start,
                    t_end: Some(t_end),
                    data: SegmentData::Layover {
                        system: s(&seg["system"]).unwrap().into(),
                        body: s(&seg["body"]).unwrap().into(),
                    },
                },
            )),
            _ => {}
        }
    }
    out
}

fn check_placed<F: Frame>(
    tally: &mut Tally,
    what: &str,
    state: &Value,
    pos: Vec3<F>,
    vel: Vec3<F>,
) {
    tally.vec(
        &format!("{what} position"),
        &state["position_m"],
        pos.to_array(),
    );
    tally.vec(
        &format!("{what} velocity"),
        &state["velocity_m_s"],
        vel.to_array(),
    );
}

#[test]
fn exact_routes_match_the_python_engine() {
    let u = artifact();
    let g = golden();
    let mut tally = Tally::default();
    let (mut checked, mut deferred) = (0usize, 0usize);

    for route in g["routes"].as_array().unwrap() {
        if route["parity"] != "exact" {
            continue;
        }
        let name = s(&route["name"]).unwrap();
        let filed = &route["filed"];
        let ship = ship_stats(&u, s(&filed["ship"]).unwrap());
        let origin = (
            s(&filed["origin"]["system"]).unwrap(),
            s(&filed["origin"]["body"]).unwrap(),
        );
        let legs = filed["legs"].as_array().unwrap();

        // Segment lists: one for a one-shot route, one per cycle for a repeating one.
        let lists: Vec<(Option<i64>, &Vec<Value>)> = match route.get("cycle_segments") {
            Some(cycles) => cycles
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (Some(k.parse().unwrap()), v.as_array().unwrap()))
                .collect(),
            None => vec![(None, route["segments"].as_array().unwrap())],
        };
        let rebuilt: Vec<(Option<i64>, Rebuilt)> = lists
            .iter()
            .map(|(cycle, segs)| {
                let label = format!("{name} cycle {cycle:?}");
                (
                    *cycle,
                    rebuild(&u, &ship, segs, legs, origin, &mut tally, &label),
                )
            })
            .collect();

        for state in route["states"].as_array().unwrap() {
            let when = t(&state["t_us"]);
            let what = format!("{name} @{}", when.0);
            let phase = s(&state["phase"]).unwrap();
            let system = s(&state["system"]);
            match phase {
                "predeparture" | "arrived" => {
                    let (sys, body) = if phase == "predeparture" {
                        origin
                    } else {
                        (
                            s(&route["final_system"]).unwrap(),
                            s(&route["final_body"]).unwrap(),
                        )
                    };
                    let p = u
                        .resolve_position(&BodyRef::new(sys, body), when)
                        .expect("placed body");
                    check_placed::<Heliocentric>(&mut tally, &what, state, p, Vec3::ZERO);
                    tally.float(
                        &format!("{what} accel"),
                        state["acceleration_m_s2"].as_f64().unwrap(),
                        0.0,
                    );
                    checked += 1;
                }
                _ => {
                    let seq = state["segment_seq"].as_u64().unwrap() as u32;
                    let cycle = state["cycle"].as_i64();
                    let seg = rebuilt
                        .iter()
                        .find(|(c, _)| *c == cycle)
                        .and_then(|(_, segs)| segs.iter().find(|(q, _)| *q == seq));
                    let Some((_, seg)) = seg else {
                        deferred += 1;
                        continue;
                    };
                    let Evaluated {
                        placed,
                        phase: got_phase,
                        acceleration_m_s2,
                    } = seg.evaluate(when, |sys, body, w| {
                        u.resolve_position(&BodyRef::new(sys.clone(), body.clone()), w)
                            .unwrap_or(Vec3::ZERO)
                    });
                    tally.exact(&format!("{what} phase"), phase, got_phase.as_str());
                    tally.exact(
                        &format!("{what} eta_us"),
                        state["eta_us"].as_i64(),
                        seg.t_end.map(|e| e.0),
                    );
                    match placed {
                        Placed::Heliocentric {
                            system: sys,
                            position,
                            velocity,
                        } => {
                            tally.exact(
                                &format!("{what} frame"),
                                s(&state["frame"]),
                                Some("heliocentric"),
                            );
                            tally.exact(&format!("{what} system"), system, Some(sys.as_str()));
                            check_placed(&mut tally, &what, state, position, velocity);
                        }
                        Placed::Galactic { position, velocity } => {
                            tally.exact(
                                &format!("{what} frame"),
                                s(&state["frame"]),
                                Some("galactic"),
                            );
                            check_placed(&mut tally, &what, state, position, velocity);
                        }
                    }
                    tally.float(
                        &format!("{what} accel"),
                        state["acceleration_m_s2"].as_f64().unwrap(),
                        acceleration_m_s2,
                    );
                    checked += 1;
                }
            }
        }
    }
    eprintln!("routes: {checked} state samples checked, {deferred} left to hv-sim's golden test");
    assert!(checked > 0);
    tally.finish("routes");
}
