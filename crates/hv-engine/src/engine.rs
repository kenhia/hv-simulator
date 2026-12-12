//! The engine: one simulation, drained by a background task, answering the API.
//!
//! Every handler is a function of the simulation's state under its lock, so a
//! read always sees one consistent world — the fix for the review's E1 (an
//! isolated per-route resolve disagreeing with the fleet) and E5 (two filings
//! racing a uniqueness index): commands are applied one at a time through the
//! event queue. Positions are still evaluated in closed form at the instant
//! asked; nothing here ticks.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use hv_core::clock::SimClock;
use hv_core::id::{BodyId, BodyRef, JunctionId, SystemId, Transponder};
use hv_core::segment::{FrameKind, Phase, Segment, SegmentData};
use hv_core::time::{SimDuration, SimTime, round_half_even};
use hv_core::units::{AU_M, LMIN_M};
use hv_sim::compile::{CompiledRoute, ship_spec};
use hv_sim::doc::{FiledDoc, FiledRoute};
use hv_sim::find::{RouteGraph, Waypoint, plan_route_multi};
use hv_sim::junction::Service;
use hv_sim::runner::Runner;
use hv_sim::store::Store;
use hv_sim::world::{
    ActiveRoute, QueueForecast, ShipState, WorldConfig, build_route, evaluate_route,
};
use hv_sim::{Command, LogSink, Mode, RouteLeg, Sim, SimError, SnapshotPolicy, synthetic};
use hv_universe::{DistanceMethod, Universe};
use serde_json::{Value, json};

use crate::api::*;
use crate::feed::{self, FeedHub};
use crate::wire;

/// How the engine is configured (from the environment in `main`).
#[derive(Clone, Debug)]
pub struct Config {
    pub universe_db: PathBuf,
    /// The engine database (event log + snapshots); `None` = in memory (tests).
    pub engine_db: Option<PathBuf>,
    /// `PUT /clock` and the `/dev` knobs are enabled.
    pub dev: bool,
    pub world_seed: u64,
    /// Phantom-traffic scale for a **new** world (a restart keeps the logged one).
    pub phantom_scale: f64,
    /// Log retention (sim time, §9.2); `None` never prunes.
    pub retain: Option<SimDuration>,
    /// Snapshot every this many events (§9.2).
    pub snapshot_every: u64,
    /// A label naming this deployment (`HVSIM_INSTANCE`), reported on `/health`.
    pub instance: Option<String>,
}

impl Config {
    pub fn new(universe_db: impl Into<PathBuf>) -> Self {
        Self {
            universe_db: universe_db.into(),
            engine_db: None,
            dev: false,
            world_seed: hv_sim::world::DEFAULT_WORLD_SEED,
            phantom_scale: 1.0,
            retain: None,
            snapshot_every: SnapshotPolicy::default().every_events,
            instance: None,
        }
    }
}

/// An API error: FastAPI's `{"detail": ...}` with its status.
#[derive(Clone, Debug, PartialEq)]
pub enum ApiError {
    NotFound(String),
    Unprocessable(String),
    Conflict(String),
    Forbidden(String),
    NotImplemented(String),
    Internal(String),
}

impl ApiError {
    pub fn status(&self) -> u16 {
        match self {
            Self::NotFound(_) => 404,
            Self::Unprocessable(_) => 422,
            Self::Conflict(_) => 409,
            Self::Forbidden(_) => 403,
            Self::NotImplemented(_) => 501,
            Self::Internal(_) => 500,
        }
    }

    pub fn detail(&self) -> &str {
        match self {
            Self::NotFound(m)
            | Self::Unprocessable(m)
            | Self::Conflict(m)
            | Self::Forbidden(m)
            | Self::NotImplemented(m)
            | Self::Internal(m) => m,
        }
    }
}

impl From<SimError> for ApiError {
    fn from(e: SimError) -> Self {
        match e {
            SimError::Rejected(m) => Self::Unprocessable(m),
            SimError::NotBuilt(k) => Self::NotImplemented(format!(
                "{} is reserved (spec §7) and not built",
                k.as_str()
            )),
            other => Self::Internal(other.to_string()),
        }
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

/// Why the engine would not start.
#[derive(Debug)]
pub enum StartError {
    /// The configured artifact file does not exist.
    MissingArtifact(std::path::PathBuf),
    Artifact(hv_universe::LoadError),
    /// The engine database could not be opened, restored or created.
    Sim(SimError),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingArtifact(p) => {
                write!(f, "HVSIM_UNIVERSE_DB={} does not exist", p.display())
            }
            Self::Artifact(e) => write!(f, "{e}"),
            Self::Sim(e) => write!(f, "engine database: {e}"),
        }
    }
}

impl std::error::Error for StartError {}

impl From<hv_universe::LoadError> for StartError {
    fn from(e: hv_universe::LoadError) -> Self {
        Self::Artifact(e)
    }
}

impl From<SimError> for StartError {
    fn from(e: SimError) -> Self {
        Self::Sim(e)
    }
}

/// A wall clock: the host's, or a test's.
pub type Wall = fn() -> SimTime;

/// The running engine.
pub struct Engine {
    runner: Runner,
    u: Arc<Universe>,
    graph: RouteGraph,
    pub dev: bool,
    pub feed: Arc<FeedHub>,
    pub wall: Wall,
    /// (wall µs, applied) samples for the events/s meter.
    rate_samples: Mutex<VecDeque<(i64, u64)>>,
    /// The last events/s reading (f64 bits).
    rate_now: std::sync::atomic::AtomicU64,
    /// The browsers' meters (`POST /dev/ui-metrics`).
    pub ui: Mutex<crate::dev::UiMeters>,
    /// This deployment's label (`HVSIM_INSTANCE`).
    pub instance: Option<String>,
}

/// What a restart did, for the startup log.
#[derive(Clone, Debug)]
pub enum Started {
    New,
    Restored {
        snapshot_log_seq: u64,
        replayed: u64,
        /// The crash tail was written under another artifact and re-derived (§19).
        migrated: Option<hv_sim::Migrated>,
    },
}

impl Engine {
    /// Load the artifact, open (or create) the world, start the drain.
    ///
    /// A configured artifact that is missing or for another contract is a hard
    /// failure (the review's E8: the Python service came up "healthy" and 503'd
    /// every galaxy call). So is a store whose snapshots were taken against
    /// another contract (§9.3: that needs a migration, decided then).
    pub fn start(config: &Config, wall: Wall) -> Result<(Self, Started), StartError> {
        if !config.universe_db.exists() {
            return Err(StartError::MissingArtifact(config.universe_db.clone()));
        }
        let u = Arc::new(Universe::load(&config.universe_db)?);
        let graph = RouteGraph::build(&u);
        let policy = SnapshotPolicy {
            every_events: config.snapshot_every,
            retain: config.retain,
            ..SnapshotPolicy::default()
        };
        let w = wall();
        let store = match &config.engine_db {
            Some(p) => Store::open(p),
            None => Store::in_memory(),
        }
        .map_err(SimError::from)?;
        let (mut sim, started) = if store.snapshot_count().map_err(SimError::from)? > 0 {
            let (sim, r) = Sim::open(Arc::clone(&u), store, policy, w)?;
            (
                sim,
                Started::Restored {
                    snapshot_log_seq: r.snapshot_log_seq,
                    replayed: r.replayed,
                    migrated: r.migrated,
                },
            )
        } else {
            let cfg = WorldConfig {
                world_seed: config.world_seed,
                phantom_scale: config.phantom_scale,
            };
            let sim = Sim::new(
                Arc::clone(&u),
                cfg,
                SimClock::real_time(w),
                LogSink::Store(Box::new(store)),
                policy,
                w,
            )?;
            (sim, Started::New)
        };
        let feed = FeedHub::new();
        sim.set_observer(feed.observer(wall));
        let runner = Runner::spawn(sim, wall);
        Ok((
            Self {
                runner,
                u,
                graph,
                dev: config.dev,
                feed,
                wall,
                rate_samples: Mutex::new(VecDeque::new()),
                rate_now: std::sync::atomic::AtomicU64::new(0),
                ui: Mutex::new(crate::dev::UiMeters::default()),
                instance: config.instance.clone(),
            },
            started,
        ))
    }

    pub fn universe(&self) -> &Universe {
        &self.u
    }

    pub fn lock(&self) -> MutexGuard<'_, Sim> {
        self.runner.lock()
    }

    /// Stop the drain (it snapshots on the way out).
    pub fn stop(self) -> Sim {
        self.runner.stop()
    }

    pub fn now(&self) -> SimTime {
        self.lock().now((self.wall)())
    }

    fn when(&self, sim: &Sim, at: Option<&str>) -> ApiResult<SimTime> {
        match at {
            Some(s) => wire::parse_time(s),
            None => Ok(sim.now((self.wall)())),
        }
    }

    fn require_dev(&self, what: &str) -> ApiResult<()> {
        if self.dev {
            Ok(())
        } else {
            Err(ApiError::Forbidden(format!(
                "{what} are disabled (set HVSIM_DEV_CLOCK)"
            )))
        }
    }

    fn submit(&self, cmd: Command) -> ApiResult<u64> {
        let out = self.runner.submit(cmd);
        Ok(out?)
    }

    // -- health and clock ------------------------------------------------------------

    pub fn health(&self) -> HealthOut {
        let sim = self.lock();
        let backlog = sim.backlog(sim.now((self.wall)()));
        HealthOut {
            status: "ok",
            catching_up: self
                .feed
                .catching_up
                .load(std::sync::atomic::Ordering::Relaxed),
            backlog,
            instance: self.instance.clone(),
        }
    }

    pub fn clock(&self) -> ClockOut {
        let sim = self.lock();
        let c = &sim.world().clock;
        ClockOut {
            now: wire::time(sim.now((self.wall)())),
            rate: c.rate,
            sim_epoch: wire::time(c.sim_epoch),
            real_epoch: wire::time(c.real_epoch),
            dev_controls_enabled: self.dev,
        }
    }

    /// `PUT /clock` (§11): forward only; a jump is drained before it answers.
    pub fn set_clock(&self, body: &ClockUpdate) -> ApiResult<ClockOut> {
        self.require_dev("clock controls")?;
        let (rate, now) = {
            let sim = self.lock();
            (sim.world().clock.rate, sim.now((self.wall)()))
        };
        let rate = body.rate.unwrap_or(rate);
        if rate < 0.0 {
            return Err(ApiError::Unprocessable("rate must be >= 0".into()));
        }
        let mut target = match &body.jump_to {
            Some(s) => Some(wire::parse_time(s)?),
            None => None,
        };
        if let Some(adv) = body.advance_seconds {
            target = Some(target.unwrap_or(now) + SimDuration::from_secs_f64(adv));
        }
        self.submit(Command::SetClock {
            rate,
            jump_to: target,
        })?;
        Ok(self.clock())
    }

    // -- universe reads --------------------------------------------------------------

    fn coords(s: &hv_universe::System) -> Option<SystemCoords> {
        s.coords_ly.map(|[x, y, z]| SystemCoords {
            x_ly: x,
            y_ly: y,
            z_ly: z,
        })
    }

    pub fn systems(&self) -> Vec<SystemOut> {
        self.u
            .systems()
            .map(|s| SystemOut {
                id: s.id.to_string(),
                name: s.name.clone(),
                star_nation_id: s.star_nation_id.clone(),
                is_binary: s.is_binary,
                distance_ly: s.distance_ly,
                coordinates: Self::coords(s),
            })
            .collect()
    }

    pub fn system_detail(&self, id: &SystemId, at: Option<&str>) -> ApiResult<SystemDetail> {
        let s = self
            .u
            .system(id)
            .ok_or_else(|| ApiError::NotFound(format!("unknown system {id:?}")))?;
        let when = self.when(&self.lock(), at)?;
        let hl = self.u.hyper_limit_lmin(id);
        let spos = self.u.star_positions(id, when);
        Ok(SystemDetail {
            id: s.id.to_string(),
            name: s.name.clone(),
            star_nation_id: s.star_nation_id.clone(),
            is_binary: s.is_binary,
            distance_ly: s.distance_ly,
            coordinates: Self::coords(s),
            primary_hyper_limit_lmin: hl,
            primary_hyper_limit_au: hl.map(|h| h * LMIN_M / AU_M),
            stars: s
                .stars
                .iter()
                .map(|st| StarOut {
                    id: st.id.clone(),
                    name: Some(st.name.clone()),
                    role: st.role.map(|r| r.as_str().to_string()),
                    spectral_type: st.spectral_type.clone(),
                    mass_solar: st.mass_solar,
                    hyper_limit_lmin: st.hyper_limit_lmin,
                    position: spos
                        .iter()
                        .find(|(sid, _)| *sid == st.id)
                        .map(|(_, p)| wire::position(p.to_array())),
                })
                .collect(),
            binary: s.binary.as_ref().map(|b| BinaryOut {
                system_id: s.id.to_string(),
                eccentricity: b.eccentricity,
                barycenter_a_lmin: b.barycenter_a_lmin,
                barycenter_b_lmin: b.barycenter_b_lmin,
                separation_periastron_lmin: b.separation_periastron_lmin,
                separation_apastron_lmin: b.separation_apastron_lmin,
                orbital_period_days: b.orbital_period_days,
                canon: i64::from(b.canon),
            }),
        })
    }

    pub fn places(&self, id: &SystemId, at: Option<&str>) -> ApiResult<Vec<PlaceOut>> {
        let s = self
            .u
            .system(id)
            .ok_or_else(|| ApiError::NotFound(format!("unknown system {id:?}")))?;
        let when = self.when(&self.lock(), at)?;
        let positions = self.u.body_positions(id, when);
        Ok(s.places
            .iter()
            .map(|p| PlaceOut {
                id: p.id.to_string(),
                name: Some(p.name.clone()),
                place_type: Some(p.place_type.clone()),
                rides_on_body_id: p.rides_on_body_id.as_ref().map(BodyId::to_string),
                position: p
                    .rides_on_body_id
                    .as_ref()
                    .and_then(|r| positions.get(r))
                    .map(|v| wire::position(v.to_array())),
            })
            .collect())
    }

    pub fn bodies(&self, id: &SystemId, at: Option<&str>) -> ApiResult<Vec<BodyOut>> {
        let s = self
            .u
            .system(id)
            .ok_or_else(|| ApiError::NotFound(format!("unknown system {id:?}")))?;
        let when = self.when(&self.lock(), at)?;
        Ok(self
            .u
            .body_positions(id, when)
            .into_iter()
            .map(|(bid, v)| {
                let b = s.bodies.iter().find(|b| b.id == bid);
                BodyOut {
                    name: b.map_or_else(|| bid.to_string(), |b| b.name.clone()),
                    body_type: b.map(|b| b.body_type.clone()),
                    parent_star_id: b.and_then(|b| b.parent_star_id.clone()),
                    position: wire::position(v.to_array()),
                    id: bid.to_string(),
                }
            })
            .collect())
    }

    pub fn junctions(&self) -> Vec<JunctionOut> {
        self.u
            .junctions
            .iter()
            .map(|j| JunctionOut {
                id: j.id.to_string(),
                name: j.name.clone(),
                host_system_id: j.host_system_id.as_ref().map(SystemId::to_string),
                traffic_intensity: j.traffic_intensity,
                nexus_dist_lmin: j.nexus_dist_lmin,
                nexus_bearing_deg: j.nexus_bearing_deg,
                canon: i64::from(j.canon),
                nexus_position: self
                    .u
                    .junction_nexus_position(&j.id)
                    .map(|p| wire::position(p.to_array())),
            })
            .collect()
    }

    pub fn nations(&self) -> Vec<NationOut> {
        self.u
            .nations
            .iter()
            .map(|n| NationOut {
                id: n.id.clone(),
                code: n.code.unwrap_or(0),
                name: n.name.clone(),
                short_name: n.short_name.clone().unwrap_or_else(|| n.name.clone()),
                color: n.color.clone(),
            })
            .collect()
    }

    pub fn wormholes(&self) -> Vec<WormholeLinkOut> {
        self.u
            .links
            .iter()
            .map(|l| WormholeLinkOut {
                id: l.id.clone(),
                junction_id: l.junction_id.as_ref().map(JunctionId::to_string),
                from_system_id: l.from_system_id.to_string(),
                to_system_id: l.to_system_id.as_ref().map(SystemId::to_string),
                to_terminus_name: l.to_terminus_name.clone(),
                distance_ly: l.distance_ly,
                transit: l.transit.clone(),
                discovered_pd: l.discovered_pd,
                canon: i64::from(l.canon),
            })
            .collect()
    }

    /// Canon wormhole span if linked, else the frame distance rounded to 3
    /// places as the Python API does. hv-universe keeps it unrounded (intended
    /// difference #4); the API boundary rounds.
    pub fn distance(&self, a: &SystemId, b: &SystemId) -> DistanceOut {
        let (distance_ly, method) = match self.u.inter_system_distance(a, b) {
            Some((d, DistanceMethod::WormholeCanon)) => (Some(d), "wormhole-canon"),
            Some((d, DistanceMethod::Frame)) => {
                (Some(round_half_even(d * 1000.0) / 1000.0), "frame")
            }
            None => (None, "unknown"),
        };
        DistanceOut {
            from: a.to_string(),
            to: b.to_string(),
            distance_ly,
            method,
        }
    }

    // -- the fleet -------------------------------------------------------------------

    /// A ship's active route: it has one and it has not been aborted. (An
    /// aborted route is off the board, as in Python; the ship holds.)
    fn active<'s>(sim: &'s Sim, tp: &Transponder) -> ApiResult<&'s ActiveRoute> {
        sim.world()
            .ships
            .get(tp)
            .and_then(|r| r.route.as_ref())
            .filter(|r| r.held.is_none())
            .ok_or_else(|| ApiError::NotFound(format!("no active route for {tp:?}")))
    }

    fn state_of(
        &self,
        sim: &Sim,
        tp: &Transponder,
        when: SimTime,
    ) -> ApiResult<(StateOut, ShipState)> {
        let route = Self::active(sim, tp)?;
        let now = sim.now((self.wall)());
        let st = evaluate_route(&self.u, route, when, now);
        Ok((self.state_out(sim, tp, route, &st), st))
    }

    fn state_out(
        &self,
        sim: &Sim,
        tp: &Transponder,
        route: &ActiveRoute,
        st: &ShipState,
    ) -> StateOut {
        let c = &route.compiled;
        let when = st.when;
        let (depart, arrival) = (c.depart_at, c.arrival());
        let span = wire::secs(depart, arrival);
        let pct = (span > 0.0).then(|| (wire::secs(depart, when) / span).clamp(0.0, 1.0));
        let dist_km = |at: Option<BodyRef>| -> Option<f64> {
            let at = at?;
            if st.frame != FrameKind::Heliocentric || st.system.as_ref() != Some(&at.system) {
                return None;
            }
            let p = self.u.resolve_position(&at, when)?.to_array();
            let d = [
                st.position[0] - p[0],
                st.position[1] - p[1],
                st.position[2] - p[2],
            ];
            Some((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() / 1000.0)
        };
        let seg = st.segment_seq.and_then(|i| c.segments.get(i as usize));
        let band = match seg.map(|s| &s.data) {
            Some(SegmentData::HyperCruise { band, .. }) => Some(BandOut {
                order: band.band_order,
                name: Some(band.name.clone()),
                velocity_multiplier: band.velocity_multiplier,
            }),
            _ => None,
        };
        StateOut {
            when: wire::time(when),
            phase: st.phase,
            segment_seq: st.segment_seq,
            position: wire::position(st.position),
            velocity: wire::velocity(st.velocity),
            eta: Some(wire::time(arrival)),
            eta_as_of: Self::forecast_as_of(route),
            percent_complete: pct,
            destination: c.final_body.as_ref().map(BodyId::to_string),
            distance_to_destination_km: dist_km(c.final_ref()),
            distance_from_origin_km: dist_km(Some(c.origin())),
            acceleration: (st.acceleration_m_s2 > 1e-9).then(|| wire::accel(st.acceleration_m_s2)),
            subjective_time_delta_s: None,
            system: st.system.as_ref().map(SystemId::to_string),
            frame: st.frame,
            transponder: Some(tp.to_string()),
            queue_position: (st.phase == Phase::Queued)
                .then(|| sim.queue_position(tp).map(|(_, p)| p))
                .flatten(),
            cycle: route.cycle.map(|c| c + 1),
            cycles: route.cycles,
            band,
        }
    }

    pub fn ship_state(&self, tp: &Transponder, at: Option<&str>) -> ApiResult<StateOut> {
        let sim = self.lock();
        let when = self.when(&sim, at)?;
        Ok(self.state_of(&sim, tp, when)?.0)
    }

    /// The route as `RouteOut`. An open queue segment ends, on this read, at its
    /// forecast transit (§10.4: a forecast, not a resolved time).
    #[allow(clippy::too_many_arguments)]
    fn route_out(
        tp: &Transponder,
        status: &'static str,
        compiled: &CompiledRoute,
        open: Option<usize>,
        forecasts: &[QueueForecast],
        as_of: Option<String>,
        cycle: Option<u64>,
        cycles: Option<u64>,
    ) -> RouteOut {
        let open_end = forecasts.first().map(|f| f.transit);
        let segments = compiled
            .segments
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let end = s
                    .t_end
                    .or(if Some(i) == open { open_end } else { None })
                    .unwrap_or(s.t_start);
                let dur = wire::secs(s.t_start, end);
                SegmentOut {
                    seq: s.seq,
                    kind: s.kind(),
                    t_start: wire::time(s.t_start),
                    t_end: wire::time(end),
                    duration_seconds: dur,
                    duration_human: wire::human_duration(dur),
                    body: segment_body(s),
                }
            })
            .collect();
        let (depart, arrival) = (compiled.depart_at, compiled.arrival());
        let total = wire::secs(depart, arrival);
        RouteOut {
            transponder: tp.to_string(),
            status,
            origin: FiledOriginIn {
                system: compiled.origin_system.to_string(),
                body: compiled.origin_body.to_string(),
            },
            depart_at: wire::time(depart),
            arrival: wire::time(arrival),
            arrival_as_of: as_of,
            total_duration_seconds: total,
            total_duration_human: wire::human_duration(total),
            segments,
            cycle,
            cycles,
            warnings: Vec::new(),
        }
    }

    fn active_route_out(tp: &Transponder, route: &ActiveRoute) -> RouteOut {
        Self::route_out(
            tp,
            "active",
            &route.compiled,
            route.open,
            &route.forecasts,
            Self::forecast_as_of(route),
            route.cycle.map(|c| c + 1),
            route.cycles,
        )
    }

    /// When the route's arrival is a forecast — it waits on a junction it has not
    /// cleared — the instant that forecast was computed (§10.4); `None` when the
    /// whole route is committed.
    fn forecast_as_of(route: &ActiveRoute) -> Option<String> {
        (route.open.is_some() || !route.forecasts.is_empty())
            .then(|| wire::time(route.forecast_as_of))
    }

    /// `GET /fleet/{tp}/route`. The route the world holds now: a repeating
    /// route's current cycle (the `at` of the Python API selected a cycle by
    /// time; here the world has one route per ship, so `at` is not needed).
    pub fn ship_route(&self, tp: &Transponder) -> ApiResult<RouteOut> {
        let sim = self.lock();
        Ok(Self::active_route_out(tp, Self::active(&sim, tp)?))
    }

    /// Where a ship at rest can file from (`navigable_location`): its origin
    /// before departure, its layover body, or its destination once arrived; none
    /// while it is moving.
    fn navigable<'a>(
        route: &'a ActiveRoute,
        st: &ShipState,
    ) -> Option<(&'a SystemId, Option<&'a BodyId>)> {
        let c = &route.compiled;
        match st.phase {
            Phase::Predeparture => Some((&c.origin_system, Some(&c.origin_body))),
            Phase::Arrived => Some((&c.final_system, c.final_body.as_ref())),
            Phase::Layover => match st
                .segment_seq
                .and_then(|i| c.segments.get(i as usize))
                .map(|s| &s.data)
            {
                Some(SegmentData::Layover { system, body }) => Some((system, Some(body))),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn ships_catalog(&self) -> Vec<ShipCatalogEntry> {
        let sim = self.lock();
        let now = sim.now((self.wall)());
        self.u
            .ships
            .iter()
            .filter_map(|s| {
                let tp = s.transponder.as_ref()?;
                let class = self.u.ship_class(&s.class_id);
                let active = Self::active(&sim, tp).ok();
                let loc = active.and_then(|r| {
                    let st = evaluate_route(&self.u, r, now, now);
                    Self::navigable(r, &st)
                });
                Some(ShipCatalogEntry {
                    transponder: tp.to_string(),
                    name: s.name.clone(),
                    nation_code: tp
                        .as_str()
                        .split('.')
                        .next()
                        .unwrap_or_default()
                        .to_string(),
                    ship_class: class.map(|c| c.name.clone()),
                    military: class.is_some_and(|c| c.warship),
                    under_way: active.is_some() && loc.is_none(),
                    location_system: loc.map(|l| l.0.to_string()),
                    location_body: loc.and_then(|l| l.1).map(BodyId::to_string),
                })
            })
            .collect()
    }

    pub fn fleet(&self, at: Option<&str>) -> ApiResult<FleetOut> {
        let sim = self.lock();
        let when = self.when(&sim, at)?;
        let now = sim.now((self.wall)());
        let mut ships = Vec::new();
        for (tp, rec) in &sim.world().ships {
            let Some(route) = rec.route.as_ref().filter(|r| r.held.is_none()) else {
                continue;
            };
            let st = evaluate_route(&self.u, route, when, now);
            let s = self.state_out(&sim, tp, route, &st);
            ships.push(FleetEntry {
                transponder: tp.to_string(),
                ship: synthetic::effective_ship(&self.u, tp)
                    .map_or_else(|| tp.to_string(), |e| e.name.clone()),
                phase: s.phase,
                system: s.system,
                eta: s.eta,
                eta_as_of: s.eta_as_of,
                percent_complete: s.percent_complete,
                queue_position: s.queue_position,
                filed_at: rec.filed.map(wire::time),
                cycle: s.cycle,
                cycles: s.cycles,
            });
        }
        Ok(FleetOut {
            when: wire::time(when),
            ships,
        })
    }

    /// `GET /junctions/{id}/queue`: the live queue (§10.4), each entry with its
    /// forecast transit.
    pub fn junction_queue(&self, id: &JunctionId, at: Option<&str>) -> ApiResult<JunctionQueue> {
        let spec = self
            .u
            .junction(id)
            .ok_or_else(|| ApiError::NotFound(format!("unknown junction {id:?}")))?;
        let sim = self.lock();
        let when = self.when(&sim, at)?;
        let now = sim.now((self.wall)());
        let entries = match sim.junction(id) {
            Some(j) => feed::queue_entries(j, &Service::of(&self.u), now)
                .into_iter()
                .zip(&j.queue)
                .map(|(w, e)| JunctionQueueEntry {
                    transponder: e.entrant.ship().map(Transponder::to_string),
                    position: w.position,
                    mass_tons: w.mass_t,
                    transit_eta: wire::time(SimTime(w.forecast_transit_us)),
                })
                .collect(),
            None => Vec::new(),
        };
        Ok(JunctionQueue {
            junction_id: id.to_string(),
            when: wire::time(when),
            as_of: wire::time(now),
            traffic_intensity: spec.traffic_intensity,
            entries,
        })
    }

    // -- commands --------------------------------------------------------------------

    /// `POST /plan`: plan and compile a preview against the live queues. Computed,
    /// not filed.
    pub fn plan(&self, body: &PlanRequest) -> ApiResult<PlanOut> {
        let ship = Transponder::from(body.ship.as_str());
        if synthetic::effective_ship(&self.u, &ship).is_none() {
            return Err(ApiError::NotFound(format!(
                "no ship with transponder {:?}",
                body.ship
            )));
        }
        if body.waypoints.is_empty() {
            return Err(ApiError::Unprocessable(
                "at least one waypoint is required".into(),
            ));
        }
        let sim = self.lock();
        let now = sim.now((self.wall)());
        let depart = match &body.depart_at {
            Some(s) => wire::parse_time(s)?,
            None => now,
        };
        let spec = ship_spec(&self.u, &ship).map_err(|e| ApiError::Unprocessable(e.to_string()))?;
        let wps: Vec<Waypoint> = body
            .waypoints
            .iter()
            .map(|w| Waypoint {
                at: BodyRef::new(w.system.as_str(), w.body.as_str()),
                layover: SimDuration::from_secs_f64(w.layover_s),
            })
            .collect();
        let origin = BodyRef::new(body.origin.system.as_str(), body.origin.body.as_str());
        let route = plan_route_multi(&self.u, &self.graph, &spec, &origin, &wps, depart)
            .map_err(|e| ApiError::Unprocessable(e.to_string()))?;
        let filed = FiledRoute {
            ship: ship.clone(),
            origin: route.origin.clone(),
            depart_at: route.depart_at,
            legs: route.legs.clone(),
        };
        let built = build_route(&self.u, &sim.world().junctions, &ship, &filed, &[], now)
            .map_err(|e| ApiError::Unprocessable(e.to_string()))?;
        let open = built.compiled.open_queue();
        Ok(PlanOut {
            filed: filed.to_json(),
            route: Self::route_out(
                &ship,
                "planned",
                &built.compiled,
                open,
                &built.forecasts,
                (open.is_some() || !built.forecasts.is_empty()).then(|| wire::time(now)),
                None,
                None,
            ),
        })
    }

    /// The filed document a `POST /fleet/routes` body describes.
    fn filed_doc(body: &FiledRouteIn, depart: SimTime) -> ApiResult<Value> {
        if body.legs.is_empty() {
            return Err(ApiError::Unprocessable(
                "a route needs at least one leg".into(),
            ));
        }
        let origin = json!({"system": body.origin.system, "body": body.origin.body});
        Ok(match &body.repeat {
            None => {
                let legs = body
                    .legs
                    .iter()
                    .map(|l| {
                        Ok(RouteLeg {
                            mode: Mode::parse(&l.mode)
                                .map_err(|e| ApiError::Unprocessable(e.to_string()))?,
                            to_system: l.to_system.as_str().into(),
                            to_body: l.to_body.as_deref().map(BodyId::from),
                            layover: SimDuration::from_secs_f64(l.layover_s),
                        })
                    })
                    .collect::<ApiResult<Vec<_>>>()?;
                FiledRoute {
                    ship: body.ship.as_str().into(),
                    origin: BodyRef::new(body.origin.system.as_str(), body.origin.body.as_str()),
                    depart_at: depart,
                    legs,
                }
                .to_json()
            }
            Some(rep) => {
                let layovers: Vec<Value> = if rep.layovers.is_empty() {
                    body.legs
                        .iter()
                        .map(|l| json!({"min_s": l.layover_s, "max_s": l.layover_s}))
                        .collect()
                } else {
                    rep.layovers
                        .iter()
                        .map(|r| json!({"min_s": r.min_s, "max_s": r.max_s}))
                        .collect()
                };
                json!({
                    "schema": hv_sim::doc::REPEATING_ROUTE_SCHEMA,
                    "ship": body.ship,
                    "origin": origin,
                    "start_at": hv_sim::iso::format(depart),
                    "legs": body.legs.iter().map(|l| json!({
                        "mode": l.mode, "to_system": l.to_system, "to_body": l.to_body,
                    })).collect::<Vec<_>>(),
                    "repeat": {
                        "layovers": layovers,
                        "cycles": rep.cycles,
                        "seed": rep.seed,
                        "rules": rep.rules.iter().map(|r| json!({
                            "every": r.every, "stop": r.stop, "layover_s": r.layover_s,
                        })).collect::<Vec<_>>(),
                    },
                })
            }
        })
    }

    /// `POST /fleet/routes`: file (or re-file) a ship's route. Unless dev, a ship
    /// with an active route must be at rest at the new route's origin.
    pub fn file_route(&self, body: &FiledRouteIn) -> ApiResult<RouteOut> {
        let ship = Transponder::from(body.ship.as_str());
        if synthetic::effective_ship(&self.u, &ship).is_none() {
            return Err(ApiError::NotFound(format!(
                "no ship with transponder {:?}",
                body.ship
            )));
        }
        let now = self.now();
        let depart = match &body.depart_at {
            Some(s) => wire::parse_time(s)?,
            None => now,
        };
        let doc = Self::filed_doc(body, depart)?;
        if !self.dev {
            let sim = self.lock();
            if let Ok(route) = Self::active(&sim, &ship) {
                let st = evaluate_route(&self.u, route, now, now);
                let loc = Self::navigable(route, &st);
                let at_origin = loc.is_some_and(|(s, b)| {
                    *s == *body.origin.system && b.is_some_and(|b| *b == *body.origin.body)
                });
                if !at_origin {
                    let at = match loc {
                        Some((s, b)) => format!("{s}/{}", b.map_or("", BodyId::as_str)),
                        None => "under way".into(),
                    };
                    return Err(ApiError::Conflict(format!(
                        "ship is at {at}, not the route origin {}/{}",
                        body.origin.system, body.origin.body
                    )));
                }
            }
        }
        FiledDoc::from_json(&doc).map_err(|e| ApiError::Unprocessable(e.to_string()))?;
        self.submit(Command::FileRoute { doc })?;
        let sim = self.lock();
        Ok(Self::active_route_out(&ship, Self::active(&sim, &ship)?))
    }

    pub fn abort_route(&self, tp: &Transponder) -> ApiResult<AbortOut> {
        {
            let sim = self.lock();
            Self::active(&sim, tp)?;
        }
        self.submit(Command::AbortRoute { ship: tp.clone() })?;
        Ok(AbortOut {
            transponder: tp.to_string(),
            status: "aborted",
        })
    }

    // -- dev knobs (§12.1) -------------------------------------------------------------

    pub fn set_phantom_scale(&self, factor: f64) -> ApiResult<Value> {
        self.require_dev("dev knobs")?;
        self.submit(Command::SetPhantomScale { factor })?;
        Ok(json!({"phantom_scale": factor}))
    }

    pub fn add_synthetic(&self, req: &crate::dev::SyntheticRequest) -> ApiResult<Value> {
        self.require_dev("dev knobs")?;
        let (docs, failed, now) = {
            let sim = self.lock();
            let now = sim.now((self.wall)());
            let (docs, failed) = crate::dev::generate(&sim, &self.graph, req, now)
                .map_err(ApiError::Unprocessable)?;
            (docs, failed, now)
        };
        let mut filed = Vec::new();
        let mut rejected = failed;
        for doc in docs {
            let tp = doc["ship"].as_str().unwrap_or_default().to_string();
            match self.submit(Command::FileRoute { doc }) {
                Ok(_) => filed.push(tp),
                Err(_) => rejected += 1,
            }
        }
        Ok(json!({
            "filed": filed.len(),
            "rejected": rejected,
            "at": wire::time(now),
            "transponders": filed,
        }))
    }

    /// `POST /dev/ui-metrics`: fold one browser's frame meters in (§12.2). Not
    /// dev-gated: it commands nothing.
    pub fn record_ui_metrics(&self, m: &crate::dev::UiMetricsIn) -> ApiResult<Value> {
        let mut ui = self.ui.lock().unwrap_or_else(|p| p.into_inner());
        ui.record(m);
        Ok(json!({"posts": ui.posts}))
    }

    pub fn remove_synthetic(&self) -> ApiResult<Value> {
        self.require_dev("dev knobs")?;
        let ships: Vec<Transponder> = {
            let sim = self.lock();
            sim.world()
                .ships
                .iter()
                .filter(|(tp, r)| {
                    synthetic::is_synthetic(tp)
                        && r.route.as_ref().is_some_and(|r| r.held.is_none())
                })
                .map(|(tp, _)| tp.clone())
                .collect()
        };
        for tp in &ships {
            self.submit(Command::AbortRoute { ship: tp.clone() })?;
        }
        Ok(json!({"aborted": ships.len()}))
    }

    // -- meters ------------------------------------------------------------------------

    /// Events applied per wall second over the last minute (the housekeeping
    /// task samples every ten seconds).
    pub fn events_per_second(&self) -> f64 {
        f64::from_bits(self.rate_now.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Take an events/s sample (the housekeeping task, every ten seconds).
    pub fn sample_applied(&self) {
        let applied = self.lock().stats().applied;
        let r = self.sample_rate(applied);
        self.rate_now
            .store(r.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }

    fn sample_rate(&self, applied: u64) -> f64 {
        let w = (self.wall)().0;
        let mut s = self.rate_samples.lock().unwrap_or_else(|p| p.into_inner());
        s.push_back((w, applied));
        while s.len() > 2 && w - s[0].0 > 60_000_000 {
            s.pop_front();
        }
        match (s.front(), s.back()) {
            (Some(a), Some(b)) if b.0 > a.0 => (b.1 - a.1) as f64 / ((b.0 - a.0) as f64 / 1e6),
            _ => 0.0,
        }
    }

    /// Send a fresh snapshot to every subscriber if catch-up ended (§9.3).
    pub fn resync_if_owed(&self) {
        use std::sync::atomic::Ordering;
        let mut owed = self.feed.resync.swap(false, Ordering::Relaxed);
        if !owed && !self.feed.catching_up.load(Ordering::Relaxed) {
            return;
        }
        let sim = self.lock();
        let now = sim.now((self.wall)());
        // The flag is cleared by the next event applied on time, but once the
        // backlog is drained there may be no such event for a while (at the live
        // rate about one every ten seconds; with phantoms off, none until a ship's
        // next boundary). Caught up is a fact about the backlog, so read it there
        // (§9.3.4): clear the flag and send the snapshot the catch-up owed.
        if sim.backlog(now) == 0 && self.feed.catching_up.swap(false, Ordering::Relaxed) {
            owed = true;
        }
        if owed {
            self.feed.broadcast_snapshot(feed::snapshot(&sim, now));
        }
    }
}

/// `SegmentOut.body`: Python's `s.body or s.system or s.to_system`.
fn segment_body(s: &Segment) -> Option<String> {
    Some(match &s.data {
        SegmentData::Layover { body, .. } => body.to_string(),
        SegmentData::Transit { system, .. } => system.to_string(),
        SegmentData::HyperCruise { to_system, .. }
        | SegmentData::WormholeQueue { to_system, .. }
        | SegmentData::WormholeTransit { to_system, .. } => to_system.to_string(),
    })
}
