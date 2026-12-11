//! Closed-form trajectory maths: the 1-D flip-and-burn profile, straight-chord
//! trajectories in a frame, and the moving-target intercept.
//!
//! A port of `hvsim.kinematics` (`profile.py`, `trajectory.py`). Two profile
//! shapes:
//!
//! - **brachistochrone** — accelerate to the midpoint, flip, decelerate; used when
//!   the peak speed `sqrt(a*d)` stays under the cap (always, in-system);
//! - **accel–coast–decel** — accelerate to `v_max`, coast, decelerate.
//!
//! Everything is evaluated analytically at an elapsed time: no integration, no
//! loop, no drift.

use crate::time::{SimDuration, SimTime};
use crate::vec::{Frame, Vec3};

/// Why a kinematics solve was refused.
#[derive(Clone, Debug, PartialEq)]
pub enum KinematicsError {
    NegativeDistance(f64),
    NonPositiveLimits { accel: f64, v_max: f64 },
    InterceptDiverged { max_iter: u32 },
}

impl core::fmt::Display for KinematicsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NegativeDistance(d) => write!(f, "distance must be non-negative, got {d}"),
            Self::NonPositiveLimits { accel, v_max } => {
                write!(f, "accel and v_max must be positive, got {accel}, {v_max}")
            }
            Self::InterceptDiverged { max_iter } => {
                write!(f, "intercept did not converge in {max_iter} iterations")
            }
        }
    }
}

impl std::error::Error for KinematicsError {}

/// A solved 1-D trip. Seconds, metres, m/s, m/s².
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Profile {
    pub distance: f64,
    pub accel: f64,
    pub v_max: f64,
    /// Speed reached at the flip, or held during the coast.
    pub v_peak: f64,
    /// Duration of the accel phase (equal to the decel phase).
    pub t_accel: f64,
    /// Duration of the coast (0 for a brachistochrone).
    pub t_coast: f64,
}

/// `(distance travelled, speed, signed acceleration)` along the profile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfileState {
    pub distance: f64,
    pub speed: f64,
    /// `+accel` speeding up, `0` coasting, `-accel` slowing down.
    pub accel: f64,
}

impl Profile {
    pub fn t_total(&self) -> f64 {
        2.0 * self.t_accel + self.t_coast
    }

    pub fn coasts(&self) -> bool {
        self.t_coast > 0.0
    }

    /// The state at elapsed `t` seconds, clamped to `[0, t_total]`.
    pub fn state(&self, t: f64) -> ProfileState {
        let t = t.max(0.0).min(self.t_total());
        let a = self.accel;
        let d_accel = 0.5 * a * self.t_accel * self.t_accel;

        if t <= self.t_accel {
            return ProfileState {
                distance: 0.5 * a * t * t,
                speed: a * t,
                accel: a,
            };
        }
        let t_in = t - self.t_accel;
        if t_in <= self.t_coast {
            return ProfileState {
                distance: d_accel + self.v_peak * t_in,
                speed: self.v_peak,
                accel: 0.0,
            };
        }
        let t_dec = t_in - self.t_coast;
        let d_coast = self.v_peak * self.t_coast;
        ProfileState {
            distance: d_accel + d_coast + self.v_peak * t_dec - 0.5 * a * t_dec * t_dec,
            speed: self.v_peak - a * t_dec,
            accel: -a,
        }
    }
}

/// Solve the fastest flip-and-burn profile over `distance` metres.
pub fn solve_profile(distance: f64, accel: f64, v_max: f64) -> Result<Profile, KinematicsError> {
    if distance < 0.0 {
        return Err(KinematicsError::NegativeDistance(distance));
    }
    if accel <= 0.0 || v_max <= 0.0 {
        return Err(KinematicsError::NonPositiveLimits { accel, v_max });
    }
    if distance == 0.0 {
        return Ok(Profile {
            distance: 0.0,
            accel,
            v_max,
            v_peak: 0.0,
            t_accel: 0.0,
            t_coast: 0.0,
        });
    }
    let v_brach = (accel * distance).sqrt();
    if v_brach <= v_max {
        return Ok(Profile {
            distance,
            accel,
            v_max,
            v_peak: v_brach,
            t_accel: v_brach / accel,
            t_coast: 0.0,
        });
    }
    // The brachistochrone peak would breach the cap: insert a coast at v_max.
    let t_accel = v_max / accel;
    let d_ramp = v_max * v_max / (2.0 * accel);
    let t_coast = (distance - 2.0 * d_ramp) / v_max;
    Ok(Profile {
        distance,
        accel,
        v_max,
        v_peak: v_max,
        t_accel,
        t_coast,
    })
}

/// Kinematic state at an instant, in frame `F` (m, m/s, m/s²).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State<F: Frame> {
    pub position: Vec3<F>,
    pub velocity: Vec3<F>,
    pub acceleration: Vec3<F>,
}

/// A flip-and-burn run along the straight chord from `origin` along `direction`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(bound = ""))]
pub struct Trajectory<F: Frame> {
    pub origin: Vec3<F>,
    /// Unit vector (zero for a zero-length trip).
    pub direction: Vec3<F>,
    pub profile: Profile,
}

impl<F: Frame> Trajectory<F> {
    pub fn between(
        start: Vec3<F>,
        end: Vec3<F>,
        accel: f64,
        v_max: f64,
    ) -> Result<Self, KinematicsError> {
        let delta = end - start;
        let dist = delta.norm();
        let direction = if dist > 0.0 {
            delta.unit().unwrap_or(Vec3::ZERO)
        } else {
            Vec3::ZERO
        };
        Ok(Self {
            origin: start,
            direction,
            profile: solve_profile(dist, accel, v_max)?,
        })
    }

    /// Duration in seconds.
    pub fn duration(&self) -> f64 {
        self.profile.t_total()
    }

    /// Duration on the sim timeline (CPython `timedelta(seconds=...)` rounding).
    pub fn sim_duration(&self) -> SimDuration {
        SimDuration::from_secs_f64(self.duration())
    }

    /// State at elapsed `t` seconds.
    pub fn state(&self, t: f64) -> State<F> {
        let s = self.profile.state(t);
        State {
            position: self.origin + self.direction * s.distance,
            velocity: self.direction * s.speed,
            acceleration: self.direction * s.accel,
        }
    }
}

/// The result of a moving-target solve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Intercept<F: Frame> {
    pub trajectory: Trajectory<F>,
    pub arrival: SimTime,
    pub iterations: u32,
}

/// The defaults the Python engine uses: converge to 1 ms, give up after 32 tries.
pub const INTERCEPT_TOL_S: f64 = 1e-3;
pub const INTERCEPT_MAX_ITER: u32 = 32;

/// Solve when and where to meet a moving target.
///
/// `target_at(when)` gives the target's position at any instant. Estimate the trip
/// to where the target is now, move the target to that arrival, re-solve — until
/// the trip time moves by no more than `tol_s`. Arrival instants are rounded onto
/// the microsecond timeline exactly as the Python engine rounds them.
pub fn solve_intercept<F: Frame>(
    start: Vec3<F>,
    mut target_at: impl FnMut(SimTime) -> Vec3<F>,
    depart: SimTime,
    accel: f64,
    v_max: f64,
    tol_s: f64,
    max_iter: u32,
) -> Result<Intercept<F>, KinematicsError> {
    let mut t_trip = Trajectory::between(start, target_at(depart), accel, v_max)?.duration();
    for i in 1..=max_iter {
        let target = target_at(depart + SimDuration::from_secs_f64(t_trip));
        let traj = Trajectory::between(start, target, accel, v_max)?;
        if (traj.duration() - t_trip).abs() <= tol_s {
            return Ok(Intercept {
                trajectory: traj,
                arrival: depart + traj.sim_duration(),
                iterations: i,
            });
        }
        t_trip = traj.duration();
    }
    Err(KinematicsError::InterceptDiverged { max_iter })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::{AU_M, Gs};
    use crate::vec::Heliocentric;

    #[test]
    fn brachistochrone_when_under_the_cap() {
        let p = solve_profile(AU_M, Gs(250.0).to_m_s2(), 0.6 * 299_792_458.0).unwrap();
        assert!(!p.coasts());
        let mid = p.state(p.t_accel);
        assert!((mid.distance - AU_M / 2.0).abs() < 1e-3);
        assert_eq!(p.state(p.t_total()).distance, AU_M);
    }

    #[test]
    fn coasts_when_the_cap_engages() {
        let p = solve_profile(100.0 * AU_M, 9.80665, 0.01 * 299_792_458.0).unwrap();
        assert!(p.coasts());
        assert_eq!(p.state(p.t_accel + p.t_coast / 2.0).accel, 0.0);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(solve_profile(-1.0, 1.0, 1.0).is_err());
        assert!(solve_profile(1.0, 0.0, 1.0).is_err());
        assert_eq!(solve_profile(0.0, 1.0, 1.0).unwrap().t_total(), 0.0);
    }

    #[test]
    fn intercept_of_a_static_target_converges_first_try() {
        let end = Vec3::<Heliocentric>::new(AU_M, 0.0, 0.0);
        let ic = solve_intercept(
            Vec3::ZERO,
            |_| end,
            SimTime(0),
            1000.0,
            1e8,
            INTERCEPT_TOL_S,
            INTERCEPT_MAX_ITER,
        )
        .unwrap();
        assert_eq!(ic.iterations, 1);
        assert_eq!(ic.trajectory.state(ic.trajectory.duration()).position, end);
    }
}
