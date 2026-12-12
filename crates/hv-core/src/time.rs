//! Sim time: an `i64` count of microseconds since 1970-01-01T00:00:00Z (spec §2.1).
//!
//! UTC, no leap seconds. Python's `datetime` carries microseconds too, so the
//! parity harness compares times exactly. Floats never order anything: an `f64`
//! duration enters the timeline only through [`SimDuration::from_secs_f64`], which
//! rounds exactly the way CPython's `timedelta(seconds=x)` does.

use core::ops::{Add, AddAssign, Sub};

/// Microseconds in one second.
pub const US_PER_S: i64 = 1_000_000;

/// The Julian Date of the Unix epoch.
const UNIX_EPOCH_JD: f64 = 2_440_587.5;
/// The Julian Date of J2000.0.
const J2000_JD: f64 = 2_451_545.0;
/// Days in a Julian century.
pub const DAYS_PER_CENTURY: f64 = 36_525.0;

/// An absolute instant: microseconds since the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SimTime(pub i64);

/// A signed span of sim time, in microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SimDuration(pub i64);

impl SimTime {
    pub const UNIX_EPOCH: SimTime = SimTime(0);

    /// Microseconds since the Unix epoch.
    pub const fn micros(self) -> i64 {
        self.0
    }

    /// Seconds since the Unix epoch, as Python's `datetime.timestamp()` gives them
    /// (the integer microsecond count divided by 10^6, correctly rounded).
    pub fn unix_seconds(self) -> f64 {
        self.0 as f64 / US_PER_S as f64
    }

    /// The Julian Date of this instant (`hvsim.ephemeris.kepler.julian_date`).
    pub fn julian_date(self) -> f64 {
        self.unix_seconds() / 86_400.0 + UNIX_EPOCH_JD
    }

    /// Days since J2000.0 (`days_since_j2000`).
    pub fn days_since_j2000(self) -> f64 {
        self.julian_date() - J2000_JD
    }

    /// Julian centuries since J2000.0.
    pub fn centuries_since_j2000(self) -> f64 {
        self.days_since_j2000() / DAYS_PER_CENTURY
    }
}

impl SimDuration {
    pub const ZERO: SimDuration = SimDuration(0);

    pub const fn from_secs(s: i64) -> Self {
        SimDuration(s * US_PER_S)
    }

    pub const fn micros(self) -> i64 {
        self.0
    }

    /// The span in seconds, as Python's `timedelta.total_seconds()` gives it.
    pub fn as_secs_f64(self) -> f64 {
        self.0 as f64 / US_PER_S as f64
    }

    /// A float number of seconds, rounded to the microsecond **exactly as CPython's
    /// `timedelta(seconds=x)` does**: the integer part is taken whole, the fraction
    /// is scaled by 10^6 and split again, and only the final sub-microsecond
    /// leftover is rounded, half to even.
    ///
    /// This is what made an arrival time computed here equal, to the microsecond,
    /// the one the Python engine wrote into the golden dump.
    ///
    /// Kept after the cutover: this is the rule every stored segment time was
    /// rounded by, and a restart re-derives those times and compares. Changing it
    /// needs a log migration (`docs/reviews/2026-12-11-rust-isnt-python.md`, K1).
    pub fn from_secs_f64(secs: f64) -> Self {
        assert!(secs.is_finite(), "duration must be finite, got {secs}");
        let int_s = secs.trunc();
        let frac_s = secs - int_s;
        let mut us = (int_s as i64) * US_PER_S;
        let scaled = frac_s * US_PER_S as f64;
        let int_us = scaled.trunc();
        us += int_us as i64;
        let leftover = scaled - int_us;
        if leftover != 0.0 {
            // CPython: round, and on an exact half round the *total* to even.
            let mut whole = leftover.round();
            if (whole - leftover).abs() == 0.5 {
                let is_odd = (us & 1) as f64;
                whole = 2.0 * ((leftover + is_odd) * 0.5).round() - is_odd;
            }
            us += whole as i64;
        }
        SimDuration(us)
    }

    /// `self * factor`, rounded to the microsecond half to even — CPython's
    /// `timedelta * float`, which multiplies by the float's exact rational value.
    pub fn mul_f64(self, factor: f64) -> Self {
        let (num, den_shift) = exact_ratio(factor);
        let prod = self.0 as i128 * num;
        SimDuration(divide_nearest_pow2(prod, den_shift) as i64)
    }
}

/// Round to the nearest integer, ties to even (CPython's `round()` on a float).
pub fn round_half_even(x: f64) -> f64 {
    let r = x.round();
    if (r - x).abs() == 0.5 {
        2.0 * (x / 2.0).round()
    } else {
        r
    }
}

/// A finite `f64` as `num / 2^shift` exactly (`float.as_integer_ratio`, with the
/// denominator kept as a power of two). Values too small to matter for a sim-time
/// multiplier (|x| < 2^-60) are flushed to zero rather than overflowing `i128`.
fn exact_ratio(x: f64) -> (i128, u32) {
    assert!(x.is_finite(), "factor must be finite, got {x}");
    if x == 0.0 {
        return (0, 0);
    }
    let bits = x.to_bits();
    let sign: i128 = if bits >> 63 == 1 { -1 } else { 1 };
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let frac = (bits & ((1u64 << 52) - 1)) as i128;
    let (mant, e) = if exp == 0 {
        (frac, -1074)
    } else {
        (frac | (1i128 << 52), exp - 1075)
    };
    if e >= 0 {
        assert!(e < 60, "factor {x} too large for a sim-time multiplier");
        (sign * (mant << e), 0)
    } else if -e > 112 {
        (0, 0)
    } else {
        (sign * mant, (-e) as u32)
    }
}

/// `n / 2^shift` rounded to nearest, ties to even.
fn divide_nearest_pow2(n: i128, shift: u32) -> i128 {
    if shift == 0 {
        return n;
    }
    let d = 1i128 << shift;
    let q = n.div_euclid(d);
    let r = n.rem_euclid(d);
    let twice = 2 * r;
    if twice > d || (twice == d && q % 2 != 0) {
        q + 1
    } else {
        q
    }
}

impl Add<SimDuration> for SimTime {
    type Output = SimTime;
    fn add(self, rhs: SimDuration) -> SimTime {
        SimTime(self.0 + rhs.0)
    }
}

impl AddAssign<SimDuration> for SimTime {
    fn add_assign(&mut self, rhs: SimDuration) {
        self.0 += rhs.0;
    }
}

impl Sub<SimDuration> for SimTime {
    type Output = SimTime;
    fn sub(self, rhs: SimDuration) -> SimTime {
        SimTime(self.0 - rhs.0)
    }
}

impl Sub for SimTime {
    type Output = SimDuration;
    fn sub(self, rhs: SimTime) -> SimDuration {
        SimDuration(self.0 - rhs.0)
    }
}

impl Add for SimDuration {
    type Output = SimDuration;
    fn add(self, rhs: SimDuration) -> SimDuration {
        SimDuration(self.0 + rhs.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_secs_rounds_like_timedelta() {
        // Values checked against CPython: timedelta(seconds=x) // timedelta(microseconds=1)
        assert_eq!(SimDuration::from_secs_f64(1.0).0, 1_000_000);
        assert_eq!(SimDuration::from_secs_f64(0.5e-6).0, 0); // half -> even (0)
        assert_eq!(SimDuration::from_secs_f64(1.5e-6).0, 2); // 1.5 -> 2
        assert_eq!(SimDuration::from_secs_f64(2.5e-6).0, 2); // 2.5 -> 2
        assert_eq!(SimDuration::from_secs_f64(1.0000025).0, 1_000_002); // total parity
        assert_eq!(SimDuration::from_secs_f64(-2.5e-6).0, -2);
        assert_eq!(SimDuration::from_secs_f64(-1.25).0, -1_250_000);
        assert_eq!(SimDuration::from_secs_f64(28371.155303).0, 28_371_155_303);
    }

    #[test]
    fn mul_f64_is_exact_half_even() {
        let year = SimDuration(31_557_600_000_000);
        assert_eq!(year.mul_f64(1.0), year);
        assert_eq!(year.mul_f64(0.5).0, 15_778_800_000_000);
        assert_eq!(SimDuration(3).mul_f64(0.5).0, 2); // 1.5 -> 2
        assert_eq!(SimDuration(5).mul_f64(0.5).0, 2); // 2.5 -> 2
        assert_eq!(SimDuration(-5).mul_f64(0.5).0, -2);
    }

    #[test]
    fn julian_date_of_j2000() {
        // 2000-01-01T12:00:00Z
        let j2000 = SimTime(946_728_000 * US_PER_S);
        assert_eq!(j2000.days_since_j2000(), 0.0);
    }
}
