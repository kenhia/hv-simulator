//! The live junction queue (spec §6): one strict-FIFO queue per junction, entered
//! at comm-range arrival, served one transit per interval, with junction-owned
//! phantom traffic in the same queue.
//!
//! This module is the junction's state and its arithmetic; the events that move
//! it (`comm_arrival`, `phantom_arrival`, `transit_start`, `junction_free`) are
//! applied in [`crate::world`]. Everything here is a pure function of world state
//! and the artifact.

use hv_core::id::{JunctionId, Transponder};
use hv_core::rng::Stream;
use hv_core::time::{SimDuration, SimTime};
use hv_core::units::SPEED_OF_LIGHT;
use hv_universe::{TransitModel, Universe};
use serde::{Deserialize, Serialize};

/// A transiting hull with no mass on record (`hvsim.queue.DEFAULT_SHIP_MASS_T`).
pub const DEFAULT_SHIP_MASS_T: f64 = 3.0e6;
/// Phantom masses are lognormal around a freighter (§6.6, today's parameters).
pub const PHANTOM_MASS_MEDIAN_T: f64 = 3.0e6;
pub const PHANTOM_MASS_SIGMA: f64 = 0.6;

/// Who holds a place in a queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Entrant {
    /// A real ship, by transponder.
    Ship { transponder: Transponder },
    /// The junction's `n`-th background ship (0-based).
    Phantom { n: u64 },
}

impl Entrant {
    /// The spec's spelling (§3): a transponder, or `phantom:<n>`.
    pub fn label(&self) -> String {
        match self {
            Self::Ship { transponder } => transponder.to_string(),
            Self::Phantom { n } => format!("phantom:{n}"),
        }
    }

    /// The entrant a label names: `phantom:<n>`, else a transponder.
    pub fn from_label(label: &str) -> Self {
        match label.strip_prefix("phantom:").and_then(|n| n.parse().ok()) {
            Some(n) => Self::Phantom { n },
            None => Self::Ship {
                transponder: label.into(),
            },
        }
    }

    pub fn ship(&self) -> Option<&Transponder> {
        match self {
            Self::Ship { transponder } => Some(transponder),
            Self::Phantom { .. } => None,
        }
    }
}

/// One place in a junction's queue (§3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueueEntry {
    pub entrant: Entrant,
    pub mass_t: f64,
    /// When it entered the queue (comm-range arrival, or the phantom's arrival).
    #[serde(rename = "arrived_us")]
    pub arrived: SimTime,
    /// When it can transit: a real ship once its run-out has ended (at the
    /// nexus), a phantom on arrival (§6.4).
    #[serde(rename = "ready_us")]
    pub ready: SimTime,
    /// Reserved (§7.2): a military priority claim. Always false until built.
    pub priority: bool,
}

/// A junction's world state (§3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JunctionState {
    /// Voids scheduled junction events when it moves (§2.5). Only the reserved
    /// `clear` order moves it.
    pub junction_gen: u64,
    /// Strict arrival order; the head is next to transit.
    pub queue: Vec<QueueEntry>,
    /// End of the interval after the last transit (§6.3), once one has happened.
    #[serde(rename = "busy_until_us")]
    pub busy_until: Option<SimTime>,
    /// Reserved (§7.3): always false until junction orders are built.
    pub paused: bool,
    /// Draws made from this junction's stream (§4).
    pub rng_draws: u64,
    /// Phantoms generated so far (the next one's `n`).
    pub phantoms: u64,
    /// The pending `phantom_arrival`, if the process runs here.
    #[serde(rename = "next_phantom_us")]
    pub next_phantom: Option<SimTime>,
    /// `seq` of the one pending `transit_start` for the current head, so a
    /// superseded one (its head left the queue) is recognised as stale (§2.5).
    pub pending_transit: Option<u64>,
    /// Transits served (real and phantom), for the meters.
    pub transits: u64,
}

impl JunctionState {
    pub fn new() -> Self {
        Self {
            junction_gen: 0,
            queue: Vec::new(),
            busy_until: None,
            paused: false,
            rng_draws: 0,
            phantoms: 0,
            next_phantom: None,
            pending_transit: None,
            transits: 0,
        }
    }

    /// 1-based position of `ship` in the queue.
    pub fn position_of(&self, ship: &Transponder) -> Option<usize> {
        self.queue
            .iter()
            .position(|e| e.entrant.ship() == Some(ship))
            .map(|i| i + 1)
    }

    /// When the head may transit (§6.4): the junction free and the head ready.
    pub fn serve_at(&self) -> Option<SimTime> {
        let head = self.queue.first()?;
        Some(
            self.busy_until
                .map_or(head.ready, |busy| busy.max(head.ready)),
        )
    }
}

impl Default for JunctionState {
    fn default() -> Self {
        Self::new()
    }
}

/// The transit model's numbers the queue uses (§6.3), with the Python engine's
/// zero fallbacks for an artifact that has none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Service {
    pub coeff_a: f64,
    pub coeff_b: f64,
    pub buffer_s: f64,
    pub comm_range_m: f64,
}

impl Service {
    pub fn of(u: &Universe) -> Self {
        match &u.transit_model {
            Some(TransitModel {
                coeff_a,
                coeff_b,
                buffer_normal_s,
                comm_range_ls,
                ..
            }) => Self {
                coeff_a: *coeff_a,
                coeff_b: *coeff_b,
                buffer_s: *buffer_normal_s,
                comm_range_m: comm_range_ls * SPEED_OF_LIGHT,
            },
            None => Self {
                coeff_a: 0.0,
                coeff_b: 0.0,
                buffer_s: 0.0,
                comm_range_m: 0.0,
            },
        }
    }

    /// Nexus destabilisation for `mass_t` tons: `A sqrt(M) + B M^2`.
    pub fn tau(&self, mass_t: f64) -> f64 {
        let m = mass_t.max(0.0);
        self.coeff_a * m.sqrt() + self.coeff_b * m * m
    }

    /// Seconds the junction is unusable after a transit: `max(tau(M), buffer)`.
    pub fn interval_s(&self, mass_t: f64) -> f64 {
        self.tau(mass_t).max(self.buffer_s)
    }

    pub fn interval(&self, mass_t: f64) -> SimDuration {
        SimDuration::from_secs_f64(self.interval_s(mass_t))
    }

    /// The phantom arrival rate (per second) that gives mean depth `l` under
    /// M/D/1 with service `s = buffer_normal_s` (§6.6):
    /// `rho = -L + sqrt(L^2 + 2L)`, `lambda = rho / s`. Zero for `l <= 0`.
    pub fn phantom_rate(&self, l: f64) -> f64 {
        if l <= 0.0 || self.buffer_s <= 0.0 {
            return 0.0;
        }
        let rho = -l + (l * l + 2.0 * l).sqrt();
        rho / self.buffer_s
    }
}

/// The stream a junction's draws come from (§4).
pub fn stream_name(junction_id: &JunctionId) -> String {
    format!("junction:{junction_id}")
}

/// A junction's stream, positioned at its counter.
pub fn stream(world_seed: u64, junction_id: &JunctionId, n: u64) -> Stream {
    Stream::at(stream_name(junction_id), world_seed, n)
}

/// One phantom mass (lognormal, two draws).
pub fn phantom_mass(s: &mut Stream) -> f64 {
    PHANTOM_MASS_MEDIAN_T * s.normal(0.0, PHANTOM_MASS_SIGMA).exp()
}

/// The gap to the next phantom at rate `lambda` (exponential, one draw).
pub fn phantom_gap(s: &mut Stream, lambda: f64) -> SimDuration {
    SimDuration::from_secs_f64(s.exponential() / lambda)
}

/// The forecast transit instant at `j` for a ship ready at `ready` (§5.3), as of
/// `as_of`: the queue as it stands is served from `as_of` — each entry ahead (every
/// entry, or only those ahead of `ship` when it is already queued here) transits
/// when the junction is free **and** it is ready, then holds the junction for its
/// interval — and the ship transits at the next free instant, or at `ready` if
/// later. No phantom arrivals are projected. A paused junction forecasts as if it
/// resumed now (reserved; never paused yet).
///
/// This is the spec's `busy_until + sum(interval)` with each entry's readiness
/// honoured (as built, §16): a real ship ahead still on its run-out holds the
/// junction idle until it reaches the nexus (§6.4), and the plain sum would
/// forecast everyone behind it early.
pub fn forecast_transit(
    j: &JunctionState,
    svc: &Service,
    ship: &Transponder,
    ready: SimTime,
    as_of: SimTime,
) -> SimTime {
    let mut free = j.busy_until.map_or(as_of, |busy| busy.max(as_of));
    for e in &j.queue {
        if e.entrant.ship() == Some(ship) {
            break;
        }
        free = free.max(e.ready) + svc.interval(e.mass_t);
    }
    free.max(ready)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svc() -> Service {
        Service {
            coeff_a: 0.01684,
            coeff_b: 6.9e-13,
            buffer_s: 300.0,
            comm_range_m: 2.0 * SPEED_OF_LIGHT,
        }
    }

    #[test]
    fn interval_is_the_buffer_for_ordinary_hulls() {
        let s = svc();
        assert_eq!(s.interval_s(3.0e6), 300.0);
        // tau reaches the buffer only near 1.82e7 t (spec §6.6).
        assert!(s.tau(1.7e7) < 300.0 && s.tau(1.9e7) > 300.0);
    }

    #[test]
    fn phantom_rate_follows_m_d_1() {
        let s = svc();
        let rho = s.phantom_rate(3.0) * 300.0;
        assert!((rho - 0.872_983).abs() < 1e-6, "{rho}");
        // L = rho^2 / (2 (1 - rho)) round-trips.
        for l in [0.5, 1.0, 3.0, 6.0] {
            let rho = s.phantom_rate(l) * 300.0;
            assert!((rho * rho / (2.0 * (1.0 - rho)) - l).abs() < 1e-9);
        }
        assert_eq!(s.phantom_rate(0.0), 0.0);
    }

    #[test]
    fn forecast_counts_only_what_is_ahead() {
        let s = svc();
        let mut j = JunctionState::new();
        j.busy_until = Some(SimTime(100_000_000));
        for (i, who) in ["a", "b", "c"].iter().enumerate() {
            j.queue.push(QueueEntry {
                entrant: Entrant::Ship {
                    transponder: (*who).into(),
                },
                mass_t: 3.0e6,
                arrived: SimTime(i as i64),
                ready: SimTime(0),
                priority: false,
            });
        }
        let at = SimTime(0);
        // b has a ahead: the rest of the interval (100 s) + one interval.
        assert_eq!(
            forecast_transit(&j, &s, &"b".into(), SimTime(0), at),
            SimTime(400_000_000)
        );
        // An outsider counts all three.
        assert_eq!(
            forecast_transit(&j, &s, &"x".into(), SimTime(0), at),
            SimTime(1_000_000_000)
        );
        // Ready later than the drain: ready wins.
        assert_eq!(
            forecast_transit(&j, &s, &"a".into(), SimTime(500_000_000), at),
            SimTime(500_000_000)
        );
        // A head not yet at the nexus holds everyone behind it (§6.4).
        j.queue[0].ready = SimTime(2_000_000_000);
        assert_eq!(
            forecast_transit(&j, &s, &"b".into(), SimTime(0), at),
            SimTime(2_300_000_000)
        );
    }
}
