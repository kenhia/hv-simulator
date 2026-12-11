//! Physical constants and human-unit newtypes.
//!
//! The engine computes in SI `f64` (m, s, m/s, m/s²) throughout, as the Python
//! engine does. Human units — g, fractions of c, AU, light-minutes, light-years,
//! degrees — appear only in data and at the API boundary, and each is a newtype
//! here so a value in g can never be passed where m/s² is meant. Converting is
//! always explicit: `Gs(250.0).to_m_s2()`.

/// Speed of light, m/s (exact by definition).
pub const SPEED_OF_LIGHT: f64 = 299_792_458.0;
/// Standard gravity, m/s².
pub const STANDARD_GRAVITY: f64 = 9.806_65;
/// One astronomical unit, metres (IAU 2012).
pub const AU_M: f64 = 1.495_978_707e11;
/// One light-minute, metres (the artifact's value, not 60·c).
pub const LMIN_M: f64 = 1.798_754_748e10;
/// One light-year, metres.
pub const LY_M: f64 = 9.460_730_472_580_8e15;
/// Metres per kilometre.
pub const KM_M: f64 = 1.0e3;

macro_rules! unit {
    ($(#[$doc:meta])* $name:ident, $to:ident, $si:expr) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Default)]
        pub struct $name(pub f64);

        impl $name {
            /// The value in SI.
            pub fn $to(self) -> f64 {
                self.0 * $si
            }
        }
    };
}

unit!(
    /// An acceleration in standard g.
    Gs, to_m_s2, STANDARD_GRAVITY
);
unit!(
    /// A speed as a fraction of c.
    FractionC, to_m_s, SPEED_OF_LIGHT
);
unit!(
    /// A length in astronomical units.
    Au, to_m, AU_M
);
unit!(
    /// A length in light-minutes.
    LightMinutes, to_m, LMIN_M
);
unit!(
    /// A length in light-years.
    LightYears, to_m, LY_M
);

/// An angle in degrees.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Default)]
pub struct Degrees(pub f64);

impl Degrees {
    /// Radians, as Python's `math.radians` computes them (`x * (pi / 180)`).
    pub fn to_radians(self) -> f64 {
        self.0 * (core::f64::consts::PI / 180.0)
    }
}

/// An acceleration at the API boundary (`api/units.py` `accel_out`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AccelHuman {
    pub m_s2: f64,
    pub km_s2: f64,
    pub g: f64,
}

pub fn accel_human(m_s2: f64) -> AccelHuman {
    AccelHuman {
        m_s2,
        km_s2: m_s2 / KM_M,
        g: m_s2 / STANDARD_GRAVITY,
    }
}

/// A duration like `1d 9h 31m` (or `6h 0m`, `45s`) — `api/units.py` `human_duration`.
///
/// Rounds to whole seconds half to even, as Python's `round()` does.
pub fn human_duration(seconds: f64) -> String {
    let total = crate::time::round_half_even(seconds) as i64;
    if total < 60 {
        return format!("{total}s");
    }
    let days = total.div_euclid(86_400);
    let rem = total.rem_euclid(86_400);
    let hours = rem / 3_600;
    let minutes = (rem % 3_600) / 60;
    let mut out = String::new();
    if days != 0 {
        out.push_str(&format!("{days}d "));
    }
    if days != 0 || hours != 0 {
        out.push_str(&format!("{hours}h "));
    }
    out.push_str(&format!("{minutes}m"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions() {
        assert_eq!(Gs(1.0).to_m_s2(), STANDARD_GRAVITY);
        assert_eq!(FractionC(0.5).to_m_s(), 0.5 * SPEED_OF_LIGHT);
        assert_eq!(Degrees(180.0).to_radians(), core::f64::consts::PI);
        assert_eq!(accel_human(STANDARD_GRAVITY).g, 1.0);
    }

    #[test]
    fn human_duration_matches_python() {
        assert_eq!(human_duration(45.0), "45s");
        assert_eq!(human_duration(21_600.0), "6h 0m");
        assert_eq!(human_duration(120_660.0), "1d 9h 31m");
        assert_eq!(human_duration(86_400.0), "1d 0h 0m");
        assert_eq!(human_duration(59.5), "1m"); // round(59.5) == 60
    }
}
