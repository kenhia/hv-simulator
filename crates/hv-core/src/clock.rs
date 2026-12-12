//! `SimClock` and the Post-Diaspora calendar — a port of `hvsim.clock`.
//!
//! The clock maps real time onto sim time: `sim_epoch + (real_now - real_epoch) *
//! rate`. hv-core never reads the system clock, so **real time is an argument**:
//! the service (hv-engine) reads the wall clock once and passes it in. Production
//! runs at rate 1.0; dev and tests change the rate or jump.
//!
//! The PD calendar labels the timeline without moving it: [`PD_ANCHOR`] is
//! [`PD_EPOCH_YEAR`] PD, and every Terran year (365.25 days) after it is one more
//! PD year. The anchor is a constant — neither a restart nor a jump moves it (the
//! Python engine's E7 bug, fixed in Sprint 044, was anchoring it to process start).

use crate::time::{SimDuration, SimTime};

/// One Terran year (365.25 days) — the unit PD years count in.
pub const T_YEAR: SimDuration = SimDuration(31_557_600_000_000);

/// The absolute instant labelled [`PD_EPOCH_YEAR`]: 2026-01-01T00:00:00Z.
///
/// **The one place this anchor lives in the Rust engine.** Ken decided on
/// 2026-12-11 (korg #5347) that this instant is 1905 PD (it was 1890 PD before
/// Sprint 053); change it here and nowhere else.
pub const PD_ANCHOR: SimTime = SimTime(1_767_225_600_000_000);

/// The PD year [`PD_ANCHOR`] represents.
pub const PD_EPOCH_YEAR: f64 = 1905.0;

/// Maps real time to sim time.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SimClock {
    pub rate: f64,
    pub sim_epoch: SimTime,
    pub real_epoch: SimTime,
}

impl SimClock {
    /// A real-time clock (rate 1, sim time equal to real time) started at `real_now`.
    pub fn real_time(real_now: SimTime) -> Self {
        Self {
            rate: 1.0,
            sim_epoch: real_now,
            real_epoch: real_now,
        }
    }

    /// Sim time at the real instant `real_now`.
    pub fn now(&self, real_now: SimTime) -> SimTime {
        let elapsed = (real_now - self.real_epoch).as_secs_f64();
        self.sim_epoch + SimDuration::from_secs_f64(elapsed * self.rate)
    }

    fn reanchor(&mut self, sim_time: SimTime, real_now: SimTime) {
        self.sim_epoch = sim_time;
        self.real_epoch = real_now;
    }

    /// Change the rate, keeping sim time continuous. Rate 0 freezes the clock.
    pub fn set_rate(&mut self, rate: f64, real_now: SimTime) {
        let t = self.now(real_now);
        self.reanchor(t, real_now);
        self.rate = rate;
    }

    /// Jump to an absolute sim instant (dev/test).
    pub fn jump_to(&mut self, sim_time: SimTime, real_now: SimTime) {
        self.reanchor(sim_time, real_now);
    }

    /// Jump forward (or back) by `delta` (dev/test).
    pub fn advance(&mut self, delta: SimDuration, real_now: SimTime) {
        let t = self.now(real_now) + delta;
        self.reanchor(t, real_now);
    }
}

/// The PD year of a sim instant.
pub fn to_pd(when: SimTime) -> f64 {
    PD_EPOCH_YEAR + (when - PD_ANCHOR).micros() as f64 / T_YEAR.micros() as f64
}

/// The sim instant of a PD year (inverse of [`to_pd`], rounded to the microsecond
/// half to even, as Python's `timedelta * float`).
pub fn from_pd(pd_year: f64) -> SimTime {
    PD_ANCHOR + T_YEAR.mul_f64(pd_year - PD_EPOCH_YEAR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_anchor_is_1905() {
        assert_eq!(to_pd(PD_ANCHOR), 1905.0);
        assert_eq!(to_pd(PD_ANCHOR + T_YEAR), 1906.0);
        assert_eq!(
            from_pd(1905.5),
            PD_ANCHOR + SimDuration(T_YEAR.micros() / 2)
        );
        // Pinned against the Python engine: the float PD year does not round-trip
        // to the microsecond, there or here.
        let t = SimTime(1_796_083_200_000_000);
        assert_eq!(to_pd(t), 1905.914442162902);
        assert_eq!(from_pd(to_pd(t)).micros(), 1_796_083_199_999_999);
    }

    #[test]
    fn clock_runs_freezes_and_jumps() {
        let t0 = SimTime(1_000_000_000_000);
        let mut c = SimClock::real_time(t0);
        let one_h = SimDuration::from_secs(3600);
        assert_eq!(c.now(t0 + one_h), t0 + one_h);
        c.set_rate(0.0, t0 + one_h);
        assert_eq!(c.now(t0 + one_h + one_h), t0 + one_h);
        c.set_rate(60.0, t0 + one_h + one_h);
        assert_eq!(
            c.now(t0 + one_h + one_h + SimDuration::from_secs(60)),
            t0 + one_h + one_h
        );
        c.jump_to(SimTime(0), t0);
        assert_eq!(c.now(t0), SimTime(0));
        c.advance(one_h, t0);
        assert_eq!(c.now(t0), SimTime(0) + one_h);
    }
}
