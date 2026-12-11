//! Keplerian orbit propagation — a port of `hvsim.ephemeris.kepler` and of the
//! orbit half of `hvsim.universe` (`_kepler_offset_m`, the binary split).
//!
//! The algorithm is JPL's approximate-positions note
//! (<https://ssd.jpl.nasa.gov/planets/approx_pos.html>). Every expression is
//! written in the same order as the Python so the results agree bit for bit on
//! the same libm.

use crate::time::{DAYS_PER_CENTURY, SimTime};
use crate::units::{AU_M, Degrees};
use crate::vec::{Heliocentric, Vec3};

/// Solve `M = E - e*sin(E)` for the eccentric anomaly `E` (radians), by Newton.
pub fn solve_kepler(mean_anomaly: f64, e: f64) -> f64 {
    let mut e_anom = if e < 0.8 {
        mean_anomaly
    } else {
        core::f64::consts::PI
    };
    for _ in 0..64 {
        let delta = (e_anom - e * e_anom.sin() - mean_anomaly) / (1.0 - e * e_anom.cos());
        e_anom -= delta;
        if delta.abs() < 1e-13 {
            break;
        }
    }
    e_anom
}

/// Cartesian position from Keplerian elements (angles in radians); output in the
/// unit of `a`.
pub fn orbital_to_xyz(
    a: f64,
    e: f64,
    incl: f64,
    arg_peri: f64,
    node: f64,
    mean_anom: f64,
) -> [f64; 3] {
    let e_anom = solve_kepler(mean_anom, e);
    let x_orb = a * (e_anom.cos() - e);
    let y_orb = a * (1.0 - e * e).sqrt() * e_anom.sin();

    let (cw, sw) = (arg_peri.cos(), arg_peri.sin());
    let (co, so) = (node.cos(), node.sin());
    let (ci, si) = (incl.cos(), incl.sin());

    let x = (cw * co - sw * so * ci) * x_orb + (-sw * co - cw * so * ci) * y_orb;
    let y = (cw * so + sw * co * ci) * x_orb + (-sw * so + cw * co * ci) * y_orb;
    let z = (sw * si) * x_orb + (cw * si) * y_orb;
    [x, y, z]
}

/// Python's `x % 360.0` (floored modulo: the result takes the divisor's sign).
fn py_mod(x: f64, m: f64) -> f64 {
    let r = x % m;
    if r == 0.0 {
        0.0_f64.copysign(m)
    } else if (r < 0.0) != (m < 0.0) {
        r + m
    } else {
        r
    }
}

/// Wrap a mean anomaly in degrees into `[-180, 180)` and convert to radians.
fn wrapped_mean_anomaly(mean_long: f64, long_peri: f64) -> f64 {
    Degrees(py_mod(mean_long - long_peri + 180.0, 360.0) - 180.0).to_radians()
}

/// JPL per-century rates for the elements (Sol's planets, contract v0.7.0).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rates {
    pub a_au_cy: f64,
    pub e_cy: f64,
    pub i_deg_cy: f64,
    /// The mean motion: degrees of mean longitude per century.
    pub l_deg_cy: f64,
    pub long_peri_deg_cy: f64,
    pub long_node_deg_cy: f64,
}

/// A body's orbit about its primary, as the artifact stores it.
///
/// Missing elements are zero, as the Python reads them (`x or 0.0`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Orbit {
    pub a_au: f64,
    pub e: f64,
    pub i_deg: f64,
    pub l_deg: f64,
    pub long_peri_deg: f64,
    pub long_node_deg: f64,
    /// Ignored when `rates` is set; 0 means a body that does not move.
    pub period_days: f64,
    /// `Some` -> JPL propagation; `None` -> fixed elements at `360 / period_days`.
    pub rates: Option<Rates>,
}

impl Orbit {
    /// The body's position relative to its primary at `when`, in metres.
    pub fn offset_m(&self, when: SimTime) -> Vec3<Heliocentric> {
        let [x, y, z] = match self.rates {
            Some(r) => {
                let t = when.days_since_j2000() / DAYS_PER_CENTURY;
                let a = self.a_au + r.a_au_cy * t;
                let e = self.e + r.e_cy * t;
                let incl = Degrees(self.i_deg + r.i_deg_cy * t).to_radians();
                let node_deg = self.long_node_deg + r.long_node_deg_cy * t;
                let node = Degrees(node_deg).to_radians();
                let long_peri = self.long_peri_deg + r.long_peri_deg_cy * t;
                let arg_peri = Degrees(long_peri).to_radians() - node;
                let mean_long = self.l_deg + r.l_deg_cy * t;
                let mean_anom = wrapped_mean_anomaly(mean_long, long_peri);
                orbital_to_xyz(a, e, incl, arg_peri, node, mean_anom)
            }
            None => {
                let n = if self.period_days != 0.0 {
                    360.0 / self.period_days
                } else {
                    0.0
                };
                let mean_long = self.l_deg + n * when.days_since_j2000();
                let long_peri = self.long_peri_deg;
                let mean_anom = wrapped_mean_anomaly(mean_long, long_peri);
                let node = Degrees(self.long_node_deg).to_radians();
                let arg_peri = Degrees(long_peri).to_radians() - node;
                orbital_to_xyz(
                    self.a_au,
                    self.e,
                    Degrees(self.i_deg).to_radians(),
                    arg_peri,
                    node,
                    mean_anom,
                )
            }
        };
        Vec3::new(x * AU_M, y * AU_M, z * AU_M)
    }
}

/// A binary pair's relative orbit, as the artifact stores it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BinaryOrbit {
    /// Semi-major axis of the relative orbit (A to B), metres.
    pub separation_m: f64,
    pub eccentricity: f64,
    pub mass_a_solar: f64,
    pub mass_b_solar: f64,
    /// `None` -> derived from Kepler's third law.
    pub period_days: Option<f64>,
}

impl BinaryOrbit {
    /// `(primary, secondary)` positions about the barycenter at `when`, metres.
    pub fn positions(&self, when: SimTime) -> (Vec3<Heliocentric>, Vec3<Heliocentric>) {
        let m_a = self.mass_a_solar;
        let m_b = self.mass_b_solar;
        let m_tot = m_a + m_b;
        let a_sep_au = self.separation_m / AU_M;
        let period_days = match self.period_days {
            Some(p) if p != 0.0 => p,
            _ => 365.25 * (a_sep_au.powf(3.0) / m_tot).sqrt(),
        };
        let mean_anom =
            Degrees(py_mod(360.0 / period_days * when.days_since_j2000(), 360.0)).to_radians();
        let [rx, ry, rz] = orbital_to_xyz(
            self.separation_m,
            self.eccentricity,
            0.0,
            0.0,
            0.0,
            mean_anom,
        );
        (
            Vec3::new(-rx * m_b / m_tot, -ry * m_b / m_tot, -rz * m_b / m_tot),
            Vec3::new(rx * m_a / m_tot, ry * m_a / m_tot, rz * m_a / m_tot),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kepler_circular_is_identity() {
        assert_eq!(solve_kepler(1.234, 0.0), 1.234);
    }

    #[test]
    fn kepler_satisfies_the_equation() {
        for &(m, e) in &[(0.3, 0.2), (2.9, 0.85), (-1.0, 0.5)] {
            let big_e = solve_kepler(m, e);
            assert!((big_e - e * big_e.sin() - m).abs() < 1e-12);
        }
    }

    #[test]
    fn py_mod_matches_python() {
        assert_eq!(py_mod(-10.0, 360.0), 350.0);
        assert_eq!(py_mod(370.0, 360.0), 10.0);
        assert!(py_mod(-360.0, 360.0).is_sign_positive());
    }

    #[test]
    fn a_still_body_sits_at_its_elements() {
        let o = Orbit {
            a_au: 1.0,
            ..Default::default()
        };
        let p = o.offset_m(SimTime(0));
        assert!((p.norm() - AU_M).abs() < 1e-3);
    }
}
