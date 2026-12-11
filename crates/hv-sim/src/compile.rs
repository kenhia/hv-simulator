//! The route compiler — a port of `hvsim.route.plan.compile_route`.
//!
//! A [`Route`] is an ordered list of mode-tagged legs from an origin body. The
//! compiler walks them against the [`Universe`] — hyper limits, band speeds,
//! galactic coordinates, wormhole links and nexus positions all come from the
//! artifact — and emits the closed-form [`Segment`]s a ship flies:
//!
//! - `nspace` — an in-system intercept of a (moving) body;
//! - `hyper` — a **run-out** past the origin star's hyper limit, a **hyper cruise**
//!   across the galactic-frame distance in apparent units (impeller accel and
//!   cruise velocity times the band multiplier), and an **approach** from the
//!   destination's hyper limit to the target body;
//! - `wormhole` — when the leg starts in the junction's host system, a run-out to
//!   the nexus; then the **open** queue segment and the instant translation.
//!
//! Every segment time lands on the microsecond timeline exactly as the Python
//! engine rounds it, so junction-free routes are bit-identical (the golden test).
//!
//! **Fixed, not ported** (korg #5301): where the Python compiler papered over
//! missing data — an unplaceable body flown to the star centre, a star with no
//! hyper limit given a zero-length run-out — this compiler refuses the route with
//! a [`CompileError`] naming what is missing.

use hv_core::kinematics::{
    INTERCEPT_MAX_ITER, INTERCEPT_TOL_S, KinematicsError, Trajectory, solve_intercept,
};
use hv_core::segment::{Band, Segment, SegmentData, SegmentKind};
use hv_core::time::{SimDuration, SimTime};
use hv_core::units::{FractionC, Gs, LMIN_M, SPEED_OF_LIGHT};
use hv_core::vec::{Galactic, Heliocentric, Vec3};
use hv_universe::{EffectiveShip, Universe};

use crate::doc::DocError;

/// Defaults the Python engine applies to a ship with no stats.
pub const DEFAULT_MAX_G: f64 = 200.0;
pub const DEFAULT_MAX_BAND: i64 = 4;
pub const DEFAULT_CRUISE_VELOCITY_C: f64 = 0.5;
/// The n-space velocity cap (not tracked per hull).
pub const NSPACE_CAP_C: f64 = 0.6;
/// Within 1000 km of the nexus counts as already there (no run-out).
const NEXUS_EPS_M: f64 = 1.0e6;

/// A leg's travel mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    NSpace,
    Hyper,
    Wormhole,
}

impl Mode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NSpace => "nspace",
            Self::Hyper => "hyper",
            Self::Wormhole => "wormhole",
        }
    }

    pub fn parse(s: &str) -> Result<Self, DocError> {
        match s {
            "nspace" => Ok(Self::NSpace),
            "hyper" => Ok(Self::Hyper),
            "wormhole" => Ok(Self::Wormhole),
            other => Err(DocError(format!("unknown leg mode: {other:?}"))),
        }
    }
}

/// One filed leg: reach `to_body` in `to_system` by `mode`, then wait `layover`.
#[derive(Clone, Debug, PartialEq)]
pub struct RouteLeg {
    pub mode: Mode,
    pub to_system: String,
    /// `None` -> stop at the hyper limit / the junction.
    pub to_body: Option<String>,
    pub layover: SimDuration,
}

/// The stats a route is flown with — a hull's effective (class ⊕ override) stats.
#[derive(Clone, Debug, PartialEq)]
pub struct ShipSpec {
    pub name: String,
    pub max_g: f64,
    pub max_velocity_c: f64,
    pub max_hyper_band: Option<i64>,
    pub cruise_velocity_c: Option<f64>,
    pub mass_tons: Option<f64>,
}

impl ShipSpec {
    /// Python's `_ship_from_effective`: a missing (or zero) `max_g` is 200 g.
    pub fn from_effective(eff: &EffectiveShip) -> Self {
        Self {
            name: eff.name.clone(),
            max_g: eff.max_g.filter(|g| *g != 0.0).unwrap_or(DEFAULT_MAX_G),
            max_velocity_c: NSPACE_CAP_C,
            max_hyper_band: eff.max_hyper_band,
            cruise_velocity_c: eff.real_cruise_velocity_c,
            mass_tons: eff.mass_tons,
        }
    }

    pub fn accel(&self) -> f64 {
        Gs(self.max_g).to_m_s2()
    }

    pub fn v_cap(&self) -> f64 {
        FractionC(self.max_velocity_c).to_m_s()
    }

    /// The band it cruises in (`max_hyper_band or 4`).
    pub fn band_order(&self) -> i64 {
        self.max_hyper_band
            .filter(|b| *b != 0)
            .unwrap_or(DEFAULT_MAX_BAND)
    }

    /// Real cruise velocity as a fraction of c (`or 0.5`).
    pub fn cruise_c(&self) -> f64 {
        self.cruise_velocity_c
            .filter(|v| *v != 0.0)
            .unwrap_or(DEFAULT_CRUISE_VELOCITY_C)
    }
}

/// A filed multi-mode route.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub ship: ShipSpec,
    pub origin_system: String,
    pub origin_body: String,
    pub legs: Vec<RouteLeg>,
    pub depart_at: SimTime,
}

/// Why a route could not be compiled.
#[derive(Clone, Debug, PartialEq)]
pub enum CompileError {
    UnknownShip(String),
    /// A body (or place) with no placeable position.
    Unplaceable {
        system: String,
        body: String,
    },
    /// A system the route enters or leaves by hyper has no hyper limit.
    NoHyperLimit(String),
    /// A system the route crosses by hyper has no galactic coordinates.
    Unplaced(String),
    Band(String),
    NoWormholeLink {
        from: String,
        to: String,
    },
    /// An n-space leg with no target body.
    NoTargetBody {
        leg: usize,
    },
    Kinematics(KinematicsError),
    Doc(DocError),
}

impl core::fmt::Display for CompileError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnknownShip(t) => write!(f, "no ship with transponder {t:?}"),
            Self::Unplaceable { system, body } => write!(
                f,
                "{system}/{body}: no placeable position (unknown body or no determined orbit)"
            ),
            Self::NoHyperLimit(s) => write!(f, "{s}: the primary star has no hyper limit"),
            Self::Unplaced(s) => write!(f, "system {s:?} has no galactic coordinates"),
            Self::Band(msg) => f.write_str(msg),
            Self::NoWormholeLink { from, to } => write!(f, "no wormhole link {from} -> {to}"),
            Self::NoTargetBody { leg } => write!(f, "nspace leg {leg} needs a target body"),
            Self::Kinematics(e) => write!(f, "{e}"),
            Self::Doc(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for CompileError {}

impl From<KinematicsError> for CompileError {
    fn from(e: KinematicsError) -> Self {
        Self::Kinematics(e)
    }
}

impl From<DocError> for CompileError {
    fn from(e: DocError) -> Self {
        Self::Doc(e)
    }
}

/// A compiled route: its segments plus the terminal context.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CompiledRoute {
    pub depart_at: SimTime,
    pub origin_system: String,
    pub origin_body: String,
    pub segments: Vec<Segment>,
    pub final_system: String,
    /// The last leg's body; `None` when the route ends at a hyper limit or a
    /// terminus (the ship then holds where its last segment leaves it).
    pub final_body: Option<String>,
}

impl CompiledRoute {
    /// Index of the first `wormhole_queue` segment — where the committed prefix ends
    /// (spec §5.1). `None` for a junction-free route, which is committed whole.
    pub fn first_queue(&self) -> Option<usize> {
        self.segments
            .iter()
            .position(|s| s.kind() == SegmentKind::WormholeQueue)
    }

    /// When the route ends, provisionally (a queue counts as zero wait).
    pub fn arrival(&self) -> SimTime {
        self.segments
            .last()
            .map_or(self.depart_at, |s| s.t_end.unwrap_or(s.t_start))
    }
}

/// The band a ship cruises in, as the segment carries it, plus its multiplier.
pub fn cruise_band(u: &Universe, ship: &ShipSpec) -> Result<Band, CompileError> {
    let order = ship.band_order();
    let band = u
        .band(order)
        .ok_or_else(|| CompileError::Band(format!("band {order} is not in the artifact")))?;
    let mult = band
        .velocity_multiplier
        .filter(|m| *m != 0.0)
        .ok_or_else(|| CompileError::Band(format!("band {order} has no velocity multiplier")))?;
    if band.unattainable {
        return Err(CompileError::Band(format!(
            "band {} is unattainable (needs the streak drive)",
            band.name
        )));
    }
    Ok(Band {
        band_order: order,
        name: band.name.clone(),
        velocity_multiplier: mult,
    })
}

fn place(
    u: &Universe,
    system: &str,
    body: &str,
    when: SimTime,
) -> Result<Vec3<Heliocentric>, CompileError> {
    u.resolve_position(system, body, when)
        .ok_or_else(|| CompileError::Unplaceable {
            system: system.into(),
            body: body.into(),
        })
}

fn limit_m(u: &Universe, system: &str) -> Result<f64, CompileError> {
    u.hyper_limit_lmin(system)
        .map(|l| l * LMIN_M)
        .ok_or_else(|| CompileError::NoHyperLimit(system.into()))
}

fn galactic(u: &Universe, system: &str) -> Result<Vec3<Galactic>, CompileError> {
    u.galactic_position(system)
        .ok_or_else(|| CompileError::Unplaced(system.into()))
}

const ZAXIS: Vec3<Heliocentric> = Vec3::new(0.0, 0.0, 1.0);

fn unit_or_z(v: Vec3<Heliocentric>) -> Vec3<Heliocentric> {
    if v.norm() > 0.0 {
        v.unit().unwrap_or(ZAXIS)
    } else {
        ZAXIS
    }
}

/// Compile a route into segments. Pure: same route, same artifact, same answer.
pub fn compile_route(route: &Route, u: &Universe) -> Result<CompiledRoute, CompileError> {
    let ship = &route.ship;
    let (accel, v_cap) = (ship.accel(), ship.v_cap());
    let band = cruise_band(u, ship)?;
    let hyper_accel = accel * band.velocity_multiplier;
    let hyper_vcap = ship.cruise_c() * SPEED_OF_LIGHT * band.velocity_multiplier;

    // Every body the route names must be placeable (Python warned and flew to the
    // star centre; that is now an error).
    place(u, &route.origin_system, &route.origin_body, route.depart_at)?;
    for (i, leg) in route.legs.iter().enumerate() {
        if let Some(body) = &leg.to_body {
            place(u, &leg.to_system, body, route.depart_at)?;
        } else if leg.mode == Mode::NSpace {
            return Err(CompileError::NoTargetBody { leg: i });
        }
    }
    // The body resolver for intercepts: every body was checked above, and an
    // orbit placeable at departure is placeable at any instant.
    let at = |system: &str, body: &str, t: SimTime| {
        u.resolve_position(system, body, t).unwrap_or(Vec3::ZERO)
    };

    let mut when = route.depart_at;
    let mut system = route.origin_system.clone();
    let mut pos = at(&system, &route.origin_body, when);
    let mut segments: Vec<Segment> = Vec::new();
    let push = |segments: &mut Vec<Segment>, t_start, t_end, data| {
        let seq = segments.len() as u32;
        segments.push(Segment {
            seq,
            t_start,
            t_end,
            data,
        });
    };

    for leg in &route.legs {
        match leg.mode {
            Mode::NSpace => {
                let body = leg.to_body.as_deref().unwrap_or_default();
                let ic = solve_intercept(
                    pos,
                    |t| at(&system, body, t),
                    when,
                    accel,
                    v_cap,
                    INTERCEPT_TOL_S,
                    INTERCEPT_MAX_ITER,
                )?;
                push(
                    &mut segments,
                    when,
                    Some(ic.arrival),
                    SegmentData::Transit {
                        system: system.clone(),
                        trajectory: ic.trajectory,
                    },
                );
                when = ic.arrival;
                pos = at(&system, body, when);
            }
            Mode::Hyper => {
                // 1. Run out past the origin star's hyper limit (an n-space leg).
                let limit = limit_m(u, &system)?;
                let limit_point = unit_or_z(pos) * limit.max(pos.norm());
                let run_out = Trajectory::between(pos, limit_point, accel, v_cap)?;
                let run_end = when + run_out.sim_duration();
                push(
                    &mut segments,
                    when,
                    Some(run_end),
                    SegmentData::Transit {
                        system: system.clone(),
                        trajectory: run_out,
                    },
                );
                when = run_end;

                // 2. The hyper cruise, galactic frame, apparent units.
                let from_gal = galactic(u, &system)?;
                let to_gal = galactic(u, &leg.to_system)?;
                let cruise = Trajectory::between(from_gal, to_gal, hyper_accel, hyper_vcap)?;
                let cruise_end = when + cruise.sim_duration();
                push(
                    &mut segments,
                    when,
                    Some(cruise_end),
                    SegmentData::HyperCruise {
                        from_system: system.clone(),
                        to_system: leg.to_system.clone(),
                        trajectory: cruise,
                        band: band.clone(),
                    },
                );
                when = cruise_end;
                system = leg.to_system.clone();

                // 3. The approach from the destination's hyper limit.
                let limit = limit_m(u, &system)?;
                match &leg.to_body {
                    Some(body) => {
                        let entry = unit_or_z(at(&system, body, when)) * limit;
                        let ic = solve_intercept(
                            entry,
                            |t| at(&system, body, t),
                            when,
                            accel,
                            v_cap,
                            INTERCEPT_TOL_S,
                            INTERCEPT_MAX_ITER,
                        )?;
                        push(
                            &mut segments,
                            when,
                            Some(ic.arrival),
                            SegmentData::Transit {
                                system: system.clone(),
                                trajectory: ic.trajectory,
                            },
                        );
                        when = ic.arrival;
                        pos = at(&system, body, when);
                    }
                    None => pos = ZAXIS * limit,
                }
            }
            Mode::Wormhole => {
                let link = u.link_between(&system, &leg.to_system).ok_or_else(|| {
                    CompileError::NoWormholeLink {
                        from: system.clone(),
                        to: leg.to_system.clone(),
                    }
                })?;
                let junction = link.junction_id.clone();
                let host = junction
                    .as_deref()
                    .and_then(|j| u.junction(j))
                    .and_then(|j| j.host_system_id.clone());
                let nexus = junction
                    .as_deref()
                    .and_then(|j| u.junction_nexus_position(j));

                // Run out to the nexus before queuing (Sprint 037), only from the
                // host system; skip when already there.
                let mut hold = None;
                if let Some(nx) = nexus.filter(|_| host.as_deref() == Some(system.as_str())) {
                    hold = Some(nx);
                    if (pos - nx).norm() > NEXUS_EPS_M {
                        let run = Trajectory::between(pos, nx, accel, v_cap)?;
                        let run_end = when + run.sim_duration();
                        push(
                            &mut segments,
                            when,
                            Some(run_end),
                            SegmentData::Transit {
                                system: system.clone(),
                                trajectory: run,
                            },
                        );
                        when = run_end;
                    }
                }
                // The queue: open-ended until the ship transits (spec §5.1).
                push(
                    &mut segments,
                    when,
                    None,
                    SegmentData::WormholeQueue {
                        from_system: system.clone(),
                        to_system: leg.to_system.clone(),
                        junction,
                        nexus: hold,
                        queue_ahead: None,
                    },
                );
                // The translation, provisionally at zero wait (a forecast).
                push(
                    &mut segments,
                    when,
                    Some(when),
                    SegmentData::WormholeTransit {
                        from_system: system.clone(),
                        to_system: leg.to_system.clone(),
                    },
                );
                let at_host = nexus.is_some() && host.as_deref() == Some(leg.to_system.as_str());
                system = leg.to_system.clone();
                pos = match nexus {
                    Some(nx) if at_host => nx,
                    _ => Vec3::ZERO,
                };
            }
        }

        if leg.layover > SimDuration::ZERO
            && let Some(body) = &leg.to_body
        {
            let end = when + leg.layover;
            push(
                &mut segments,
                when,
                Some(end),
                SegmentData::Layover {
                    system: system.clone(),
                    body: body.clone(),
                },
            );
            when = end;
            pos = at(&system, body, end);
        }
    }

    let final_body = route
        .legs
        .last()
        .and_then(|l| l.to_body.clone())
        .or_else(|| route.legs.is_empty().then(|| route.origin_body.clone()));
    Ok(CompiledRoute {
        depart_at: route.depart_at,
        origin_system: route.origin_system.clone(),
        origin_body: route.origin_body.clone(),
        segments,
        final_system: system,
        final_body,
    })
}

/// Build a [`Route`] for the ship squawking `transponder`.
pub fn ship_spec(u: &Universe, transponder: &str) -> Result<ShipSpec, CompileError> {
    u.effective_ship_by_transponder(transponder)
        .map(ShipSpec::from_effective)
        .ok_or_else(|| CompileError::UnknownShip(transponder.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_round_trip() {
        for m in [Mode::NSpace, Mode::Hyper, Mode::Wormhole] {
            assert_eq!(Mode::parse(m.as_str()).unwrap(), m);
        }
        assert!(Mode::parse("warp").is_err());
    }
}
