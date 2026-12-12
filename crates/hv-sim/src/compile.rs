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

use hv_core::id::{BodyId, BodyRef, JunctionId, SystemId, Transponder};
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
            other => Err(DocError::UnknownMode(other.into())),
        }
    }
}

/// One filed leg: reach `to_body` in `to_system` by `mode`, then wait `layover`.
#[derive(Clone, Debug, PartialEq)]
pub struct RouteLeg {
    pub mode: Mode,
    pub to_system: SystemId,
    /// `None` -> stop at the hyper limit / the junction.
    pub to_body: Option<BodyId>,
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

// Zero reads as "missing" here (`max_g`, the band, the cruise velocity), as
// Python's `x or default` did. Kept: which routes compile, and at what speed,
// depends on it; the fix is to refuse zeros in the data (review 2026-12-11, K4).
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
    pub origin: BodyRef,
    pub legs: Vec<RouteLeg>,
    pub depart_at: SimTime,
}

/// Why a route could not be compiled.
#[derive(Clone, Debug, PartialEq)]
pub enum CompileError {
    UnknownShip(Transponder),
    /// A body (or place) with no placeable position.
    Unplaceable(BodyRef),
    /// A system the route enters or leaves by hyper has no hyper limit.
    NoHyperLimit(SystemId),
    /// A system the route crosses by hyper has no galactic coordinates.
    Unplaced(SystemId),
    /// The ship's cruise band is not in the artifact.
    NoBand(i64),
    /// The band has no velocity multiplier.
    NoBandMultiplier(i64),
    /// The band needs the streak drive; the name is the band's.
    BandUnattainable(String),
    NoWormholeLink {
        from: SystemId,
        to: SystemId,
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
            Self::Unplaceable(BodyRef { system, body }) => write!(
                f,
                "{system}/{body}: no placeable position (unknown body or no determined orbit)"
            ),
            Self::NoHyperLimit(s) => write!(f, "{s}: the primary star has no hyper limit"),
            Self::Unplaced(s) => write!(f, "system {s:?} has no galactic coordinates"),
            Self::NoBand(order) => write!(f, "band {order} is not in the artifact"),
            Self::NoBandMultiplier(order) => write!(f, "band {order} has no velocity multiplier"),
            Self::BandUnattainable(name) => {
                write!(f, "band {name} is unattainable (needs the streak drive)")
            }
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
    pub origin_system: SystemId,
    pub origin_body: BodyId,
    pub segments: Vec<Segment>,
    pub final_system: SystemId,
    /// The last leg's body; `None` when the route ends at a hyper limit or a
    /// terminus (the ship then holds where its last segment leaves it).
    pub final_body: Option<BodyId>,
    /// Every queue at a **live** junction (one the artifact knows), in route
    /// order — the stopping points of spec §5.1. A link with no junction is
    /// crossed at zero wait and is not listed.
    #[serde(default)]
    pub queues: Vec<QueueMark>,
}

/// One live junction queue on a compiled route.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QueueMark {
    /// Index of the `wormhole_queue` segment.
    pub segment: usize,
    pub junction: JunctionId,
    /// Index of the run-out to the nexus that ends where the queue starts, when
    /// the ship flies one (host side, not already at the nexus). Spec §6.1
    /// computes the comm-range crossing from it in closed form.
    pub run_out: Option<usize>,
}

/// How a queue ends, as the caller of [`compile_route_with`] decides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueEnd {
    /// The instant the ship transits (the queue segment's end, and the
    /// translation's start).
    pub transit_at: SimTime,
    /// `true` -> the queue segment is left open (`t_end` none): the first
    /// uncleared junction. The translation is still placed at `transit_at` — the
    /// forecast (§5.3).
    pub open: bool,
}

/// What a queue resolver is told about one live queue: its ordinal among the
/// route's live queues, its junction, and when the ship is ready at the head
/// (the queue segment's start).
#[derive(Clone, Copy, Debug)]
pub struct QueueAt<'a> {
    pub ordinal: usize,
    pub junction: &'a JunctionId,
    pub ready: SimTime,
}

impl CompiledRoute {
    /// Where the route starts. The stored shape keeps the flat fields (K7).
    pub fn origin(&self) -> BodyRef {
        BodyRef::new(self.origin_system.clone(), self.origin_body.clone())
    }

    /// Where the route ends, when it ends at a body.
    pub fn final_ref(&self) -> Option<BodyRef> {
        let body = self.final_body.clone()?;
        Some(BodyRef::new(self.final_system.clone(), body))
    }

    /// Index of the first `wormhole_queue` segment — where the committed prefix ends
    /// (spec §5.1). `None` for a junction-free route, which is committed whole.
    pub fn first_queue(&self) -> Option<usize> {
        self.segments
            .iter()
            .position(|s| s.kind() == SegmentKind::WormholeQueue)
    }

    /// The first queue whose segment is still open (no `t_end`).
    pub fn open_queue(&self) -> Option<usize> {
        self.segments
            .iter()
            .position(|s| s.kind() == SegmentKind::WormholeQueue && s.t_end.is_none())
    }

    /// When the route ends, provisionally (a queue counts as zero wait).
    pub fn arrival(&self) -> SimTime {
        self.segments
            .last()
            .map_or(self.depart_at, |s| s.t_end.unwrap_or(s.t_start))
    }
}

/// When a ship crosses `range_m` of the nexus on its way to `mark`'s queue —
/// the `comm_arrival` instant (spec §6.1), in closed form.
///
/// The run-out is a straight accel/[coast]/decel line ending at rest at the
/// nexus, so the distance left falls monotonically and the crossing is one of
/// three closed forms:
///
/// - inside the decel phase (`N <= d_dec`): `t_end - sqrt(2N / a)`;
/// - inside the coast: `t_coast_end - (N - d_dec) / v_peak`;
/// - inside the accel phase: the accel quadratic, `sqrt(2 (D - N) / a)` from the
///   start; the run-out's start when it begins within `N`.
///
/// With no run-out — a non-host terminus (korg #77), or a ship already at the
/// nexus from a previous transit through it — the crossing is the queue's start.
pub fn comm_crossing(route: &CompiledRoute, mark: &QueueMark, range_m: f64) -> SimTime {
    let queue_start = route.segments[mark.segment].t_start;
    let Some(seg) = mark.run_out.map(|i| &route.segments[i]) else {
        return queue_start;
    };
    let SegmentData::Transit { trajectory, .. } = &seg.data else {
        return queue_start;
    };
    let p = &trajectory.profile;
    let (a, total) = (p.accel, p.distance);
    if total <= range_m || a <= 0.0 {
        return seg.t_start;
    }
    let d_dec = 0.5 * a * p.t_accel * p.t_accel;
    let elapsed = if range_m <= d_dec {
        p.t_total() - (2.0 * range_m / a).sqrt()
    } else if p.coasts() && range_m <= d_dec + p.v_peak * p.t_coast {
        p.t_accel + p.t_coast - (range_m - d_dec) / p.v_peak
    } else {
        (2.0 * (total - range_m) / a).sqrt()
    };
    let end = seg.t_end.unwrap_or(queue_start);
    (seg.t_start + SimDuration::from_secs_f64(elapsed.max(0.0))).min(end)
}

/// The band a ship cruises in, as the segment carries it, plus its multiplier.
pub fn cruise_band(u: &Universe, ship: &ShipSpec) -> Result<Band, CompileError> {
    let order = ship.band_order();
    let band = u.band(order).ok_or(CompileError::NoBand(order))?;
    let mult = band
        .velocity_multiplier
        .filter(|m| *m != 0.0)
        .ok_or(CompileError::NoBandMultiplier(order))?;
    if band.unattainable {
        return Err(CompileError::BandUnattainable(band.name.clone()));
    }
    Ok(Band {
        band_order: order,
        name: band.name.clone(),
        velocity_multiplier: mult,
    })
}

fn place(u: &Universe, at: &BodyRef, when: SimTime) -> Result<Vec3<Heliocentric>, CompileError> {
    u.resolve_position(at, when)
        .ok_or_else(|| CompileError::Unplaceable(at.clone()))
}

fn limit_m(u: &Universe, system: &SystemId) -> Result<f64, CompileError> {
    u.hyper_limit_lmin(system)
        .map(|l| l * LMIN_M)
        .ok_or_else(|| CompileError::NoHyperLimit(system.clone()))
}

fn galactic(u: &Universe, system: &SystemId) -> Result<Vec3<Galactic>, CompileError> {
    u.galactic_position(system)
        .ok_or_else(|| CompileError::Unplaced(system.clone()))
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
///
/// Every queue is left open at zero wait — the slice-8 shape, and the provisional
/// answer a planner previews.
pub fn compile_route(route: &Route, u: &Universe) -> Result<CompiledRoute, CompileError> {
    compile_route_with(route, u, |q| QueueEnd {
        transit_at: q.ready,
        open: true,
    })
}

/// Compile a route, asking `resolve` how each live junction's queue ends (spec
/// §5.1–§5.3): a cleared junction at its actual transit, the first uncleared one
/// open with a forecast transit, later ones closed at their forecast. Every leg
/// after a queue is compiled from the transit instant — so a wait moves the
/// downstream intercepts, not just their times. A link with no junction is
/// crossed at zero wait without asking.
///
/// Pure for a pure `resolve`.
pub fn compile_route_with(
    route: &Route,
    u: &Universe,
    mut resolve: impl FnMut(QueueAt<'_>) -> QueueEnd,
) -> Result<CompiledRoute, CompileError> {
    let ship = &route.ship;
    let (accel, v_cap) = (ship.accel(), ship.v_cap());
    let band = cruise_band(u, ship)?;
    let hyper_accel = accel * band.velocity_multiplier;
    let hyper_vcap = ship.cruise_c() * SPEED_OF_LIGHT * band.velocity_multiplier;

    // Every body the route names must be placeable (Python warned and flew to the
    // star centre; that is now an error).
    place(u, &route.origin, route.depart_at)?;
    for (i, leg) in route.legs.iter().enumerate() {
        if let Some(body) = &leg.to_body {
            place(
                u,
                &BodyRef::new(leg.to_system.clone(), body.clone()),
                route.depart_at,
            )?;
        } else if leg.mode == Mode::NSpace {
            return Err(CompileError::NoTargetBody { leg: i });
        }
    }
    // The body resolver for intercepts: every body was checked above, and an
    // orbit placeable at departure is placeable at any instant.
    let at = |target: &BodyRef, t: SimTime| u.resolve_position(target, t).unwrap_or(Vec3::ZERO);

    let mut when = route.depart_at;
    let mut system = route.origin.system.clone();
    let mut pos = at(&route.origin, when);
    let mut segments: Vec<Segment> = Vec::new();
    let mut queues: Vec<QueueMark> = Vec::new();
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
                // Checked above: an n-space leg has a target body.
                let body = leg.to_body.clone().unwrap_or_else(BodyId::empty);
                let target = BodyRef::new(system.clone(), body);
                let ic = solve_intercept(
                    pos,
                    |t| at(&target, t),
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
                pos = at(&target, when);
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
                        let target = BodyRef::new(system.clone(), body.clone());
                        let entry = unit_or_z(at(&target, when)) * limit;
                        let ic = solve_intercept(
                            entry,
                            |t| at(&target, t),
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
                        pos = at(&target, when);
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
                    .as_ref()
                    .and_then(|j| u.junction(j))
                    .and_then(|j| j.host_system_id.clone());
                let nexus = junction.as_ref().and_then(|j| u.junction_nexus_position(j));

                // Run out to the nexus before queuing (Sprint 037), only from the
                // host system; skip when already there.
                let mut hold = None;
                let mut run_out = None;
                if let Some(nx) = nexus.filter(|_| host.as_ref() == Some(&system)) {
                    hold = Some(nx);
                    if (pos - nx).norm() > NEXUS_EPS_M {
                        run_out = Some(segments.len());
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
                // The queue (spec §5.1): open until the ship transits; how it ends
                // is the resolver's answer. A link with no live junction has no
                // queue to wait in and is crossed at once.
                let live = junction.as_ref().filter(|j| u.junction(j).is_some());
                let end = match live {
                    Some(j) => {
                        let end = resolve(QueueAt {
                            ordinal: queues.len(),
                            junction: j,
                            ready: when,
                        });
                        queues.push(QueueMark {
                            segment: segments.len(),
                            junction: j.clone(),
                            run_out,
                        });
                        QueueEnd {
                            transit_at: end.transit_at.max(when),
                            open: end.open,
                        }
                    }
                    None => QueueEnd {
                        transit_at: when,
                        open: false,
                    },
                };
                push(
                    &mut segments,
                    when,
                    (!end.open).then_some(end.transit_at),
                    SegmentData::WormholeQueue {
                        from_system: system.clone(),
                        to_system: leg.to_system.clone(),
                        junction,
                        nexus: hold,
                        queue_ahead: None,
                    },
                );
                when = end.transit_at;
                // The translation, instantaneous at the transit.
                push(
                    &mut segments,
                    when,
                    Some(when),
                    SegmentData::WormholeTransit {
                        from_system: system.clone(),
                        to_system: leg.to_system.clone(),
                    },
                );
                let at_host = nexus.is_some() && host.as_ref() == Some(&leg.to_system);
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
            pos = at(&BodyRef::new(system.clone(), body.clone()), end);
        }
    }

    let final_body = route
        .legs
        .last()
        .and_then(|l| l.to_body.clone())
        .or_else(|| route.legs.is_empty().then(|| route.origin.body.clone()));
    Ok(CompiledRoute {
        depart_at: route.depart_at,
        origin_system: route.origin.system.clone(),
        origin_body: route.origin.body.clone(),
        segments,
        final_system: system,
        final_body,
        queues,
    })
}

/// Build a [`Route`] for the ship squawking `transponder`.
pub fn ship_spec(u: &Universe, transponder: &Transponder) -> Result<ShipSpec, CompileError> {
    crate::synthetic::effective_ship(u, transponder)
        .map(ShipSpec::from_effective)
        .ok_or_else(|| CompileError::UnknownShip(transponder.clone()))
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
