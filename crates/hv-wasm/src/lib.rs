//! hv-core for the browser (slice 11): the segment evaluator the UI's feed
//! client calls every frame.
//!
//! The feed (`GET /feed`) carries each ship's segments with their closed-form
//! parameters. The UI picks the segment that covers sim-now and hands its
//! parameters here; this crate rebuilds hv-core's own [`Segment`] and calls
//! [`Segment::evaluate`] — the same code the engine runs — so a position drawn
//! in the browser is the engine's, bit for bit. The browser never originates a
//! value that must match the server; it only evaluates what the feed sent.
//!
//! No wasm-bindgen: the module exports a C ABI over one `f64` buffer, which
//! keeps it small and needs no generated glue. The JavaScript side (ui
//! `src/lib/hvcore.ts`) writes [`IN`] floats per segment, calls `hv_eval(n)` and
//! reads [`OUT`] floats back per segment, starting right after the `n` inputs.
//!
//! Input record (`f64` × [`IN`]):
//!
//! | index | field |
//! |---|---|
//! | 0 | kind: 0 transit, 1 layover, 2 hyper cruise, 3 wormhole queue, 4 wormhole transit |
//! | 1 | `t_start_us` (an integer, exact in an `f64` for any sim date) |
//! | 2 | `when_us`, the instant to evaluate at |
//! | 3–5 | trajectory `origin` (transit, hyper) or queue `nexus` |
//! | 6–8 | trajectory `direction` |
//! | 9–14 | profile: `distance`, `accel`, `v_max`, `v_peak`, `t_accel`, `t_coast` |
//! | 15 | band `velocity_multiplier` (hyper cruise) |
//! | 16 | 1 if the queue has a nexus (else the ship holds at the star centre) |
//!
//! Output record (`f64` × [`OUT`]): phase (the index into [`PHASES`]),
//! position `x y z` (m), velocity `x y z` (m/s), felt acceleration (m/s²). A
//! layover's position is `0 0 0`: its anchor is a body, which the UI places from
//! the server's own body positions.

use std::cell::RefCell;

use hv_core::clock::SimClock;
use hv_core::id::{BodyId, SystemId};
use hv_core::kinematics::{Profile, Trajectory};
use hv_core::segment::{Band, Phase, Placed, Segment, SegmentData};
use hv_core::time::SimTime;
use hv_core::vec::{Frame, Vec3};

/// Floats per input record.
pub const IN: usize = 17;
/// Floats per output record.
pub const OUT: usize = 8;
/// The ABI this module speaks; the UI refuses a module with another.
pub const ABI: u32 = 1;

/// Output phase codes, in order.
pub const PHASES: [Phase; 7] = [
    Phase::Predeparture,
    Phase::Transit,
    Phase::Layover,
    Phase::HyperCruise,
    Phase::Queued,
    Phase::WormholeTransit,
    Phase::Arrived,
];

fn phase_code(p: Phase) -> f64 {
    PHASES.iter().position(|q| *q == p).unwrap_or(0) as f64
}

fn vec3<F: Frame>(r: &[f64], at: usize) -> Vec3<F> {
    Vec3::new(r[at], r[at + 1], r[at + 2])
}

fn trajectory<F: Frame>(r: &[f64]) -> Trajectory<F> {
    Trajectory {
        origin: vec3(r, 3),
        direction: vec3(r, 6),
        profile: Profile {
            distance: r[9],
            accel: r[10],
            v_max: r[11],
            v_peak: r[12],
            t_accel: r[13],
            t_coast: r[14],
        },
    }
}

/// The segment an input record describes. System and body names do not take
/// part in the maths, so they are left empty (a shared id, no allocation).
pub fn segment(r: &[f64]) -> Segment {
    let data = match r[0] as u32 {
        0 => SegmentData::Transit {
            system: SystemId::empty(),
            trajectory: trajectory(r),
        },
        1 => SegmentData::Layover {
            system: SystemId::empty(),
            body: BodyId::empty(),
        },
        2 => SegmentData::HyperCruise {
            from_system: SystemId::empty(),
            to_system: SystemId::empty(),
            trajectory: trajectory(r),
            band: Band {
                band_order: 0,
                name: String::new(),
                velocity_multiplier: r[15],
            },
        },
        3 => SegmentData::WormholeQueue {
            from_system: SystemId::empty(),
            to_system: SystemId::empty(),
            junction: None,
            nexus: (r[16] != 0.0).then(|| vec3(r, 3)),
            queue_ahead: None,
        },
        _ => SegmentData::WormholeTransit {
            from_system: SystemId::empty(),
            to_system: SystemId::empty(),
        },
    };
    Segment {
        seq: 0,
        t_start: SimTime(r[1] as i64),
        t_end: None,
        data,
    }
}

/// Evaluate one input record into one output record.
pub fn evaluate(r: &[f64], out: &mut [f64]) {
    let ev = segment(r).evaluate(SimTime(r[2] as i64), |_, _, _| Vec3::ZERO);
    let (p, v) = match ev.placed {
        Placed::Heliocentric {
            position, velocity, ..
        } => (position.to_array(), velocity.to_array()),
        Placed::Galactic { position, velocity } => (position.to_array(), velocity.to_array()),
    };
    out[0] = phase_code(ev.phase);
    out[1..4].copy_from_slice(&p);
    out[4..7].copy_from_slice(&v);
    out[7] = ev.acceleration_m_s2;
}

/// Sim-now from the feed's clock (`epoch_wall_us`, `epoch_sim_us`, `rate`) at
/// the wall instant `wall_us`: hv-core's [`SimClock::now`], so the browser's
/// clock rounds exactly as the engine's does.
pub fn clock_now(epoch_wall_us: f64, epoch_sim_us: f64, rate: f64, wall_us: f64) -> f64 {
    let clock = SimClock {
        rate,
        sim_epoch: SimTime(epoch_sim_us as i64),
        real_epoch: SimTime(epoch_wall_us as i64),
    };
    clock.now(SimTime(wall_us as i64)).0 as f64
}

thread_local! {
    static BUF: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
}

/// The ABI version ([`ABI`]).
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn hv_abi() -> u32 {
    ABI
}

/// Size the shared buffer to hold `n` records (inputs and outputs) and return its
/// address. Inputs start there; [`hv_eval`] says where its outputs go. The
/// address changes when the buffer grows, and wasm memory may grow with it:
/// re-take both after a call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn hv_buffer(n: u32) -> *mut f64 {
    BUF.with(|b| {
        let mut b = b.borrow_mut();
        let len = n as usize * (IN + OUT);
        if b.len() < len {
            b.resize(len, 0.0);
        }
        b.as_mut_ptr()
    })
}

/// Evaluate `n` records: the `n * IN` input floats at the buffer's start, into
/// the `n * OUT` output floats that follow them (at `n * IN`, not at the
/// buffer's capacity).
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn hv_eval(n: u32) {
    BUF.with(|b| {
        let mut b = b.borrow_mut();
        let n = (n as usize).min(b.len() / (IN + OUT));
        let (input, output) = b.split_at_mut(n * IN);
        for (r, o) in input.chunks_exact(IN).zip(output.chunks_exact_mut(OUT)) {
            evaluate(r, o);
        }
    });
}

/// [`clock_now`], exported.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn hv_clock_now(
    epoch_wall_us: f64,
    epoch_sim_us: f64,
    rate: f64,
    wall_us: f64,
) -> f64 {
    clock_now(epoch_wall_us, epoch_sim_us, rate, wall_us)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hv_core::vec::Heliocentric;

    fn transit_record(when_us: f64) -> [f64; IN] {
        let mut r = [0.0; IN];
        r[0] = 0.0;
        r[1] = 1_797_019_301_968_154.0;
        r[2] = when_us;
        r[3..6].copy_from_slice(&[-119848659287.40494, 212676348193.1775, 7395821850.125725]);
        r[6..9].copy_from_slice(&[
            0.9064693828210454,
            -0.4197744701164041,
            -0.04585468620026883,
        ]);
        r[9..15].copy_from_slice(&[
            161481471277.66675,
            2059.3965,
            179875474.79999998,
            18236073.50182811,
            8855.057052795863,
            0.0,
        ]);
        r
    }

    #[test]
    fn a_transit_matches_hv_core_bit_for_bit() {
        let when = 1_797_019_301_968_154.0 + 3_600_000_000.0;
        let r = transit_record(when);
        let mut out = [0.0; OUT];
        evaluate(&r, &mut out);
        let t = Trajectory::<Heliocentric> {
            origin: Vec3::new(r[3], r[4], r[5]),
            direction: Vec3::new(r[6], r[7], r[8]),
            profile: Profile {
                distance: r[9],
                accel: r[10],
                v_max: r[11],
                v_peak: r[12],
                t_accel: r[13],
                t_coast: r[14],
            },
        };
        let st = t.state(3600.0);
        assert_eq!(out[0], 1.0, "transit");
        assert_eq!(&out[1..4], &st.position.to_array());
        assert_eq!(&out[4..7], &st.velocity.to_array());
        assert_eq!(out[7], st.acceleration.norm());
    }

    #[test]
    fn a_queue_holds_at_its_nexus_or_the_star() {
        let mut r = [0.0; IN];
        r[0] = 3.0;
        r[3..6].copy_from_slice(&[1.0, 2.0, 3.0]);
        let mut out = [0.0; OUT];
        evaluate(&r, &mut out);
        assert_eq!(PHASES[out[0] as usize], Phase::Queued);
        assert_eq!(
            &out[1..4],
            &[0.0, 0.0, 0.0],
            "no nexus flag: the star centre"
        );
        r[16] = 1.0;
        evaluate(&r, &mut out);
        assert_eq!(&out[1..4], &[1.0, 2.0, 3.0]);
    }

    #[test]
    fn the_buffer_round_trips() {
        let ptr = hv_buffer(2);
        assert!(!ptr.is_null());
        BUF.with(|b| {
            let mut b = b.borrow_mut();
            let rec = transit_record(1_797_019_301_968_154.0);
            b[..IN].copy_from_slice(&rec);
            b[IN] = 4.0; // a wormhole transit
        });
        hv_eval(2);
        BUF.with(|b| {
            let b = b.borrow();
            let out = &b[2 * IN..];
            assert_eq!(PHASES[out[0] as usize], Phase::Transit);
            assert_eq!(PHASES[out[OUT] as usize], Phase::WormholeTransit);
        });
    }

    #[test]
    fn the_clock_is_hv_cores() {
        let c = SimClock {
            rate: 3.5,
            sim_epoch: SimTime(1_700_000_000_000_001),
            real_epoch: SimTime(1_797_000_000_000_000),
        };
        let wall = SimTime(1_797_000_123_456_789);
        assert_eq!(
            clock_now(
                1_797_000_000_000_000.0,
                1_700_000_000_000_001.0,
                3.5,
                wall.0 as f64
            ),
            c.now(wall).0 as f64
        );
    }
}
