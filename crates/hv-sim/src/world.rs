//! World state (spec §3) and what applying an event does to it.
//!
//! [`World`] is everything the drain reads and writes, and everything a snapshot
//! holds: the clock, every ship's committed route, the pending event queue and
//! the two sequence counters. Applying an event ([`World::apply`]) is a pure
//! function of the world, the artifact and the event: it returns the event's
//! result (logged) and schedules any events it causes. Nothing here reads the
//! system clock, draws from an unseeded source or iterates a hash map, so the
//! same log replayed onto the same snapshot rebuilds the same world.

use std::collections::BTreeMap;

use hv_core::clock::SimClock;
use hv_core::id::{BodyId, BodyRef, JunctionId, SystemId, Transponder};
use hv_core::segment::{FrameKind, Phase, Placed, Segment, SegmentData};
use hv_core::time::SimTime;
use hv_core::vec::{Galactic, Heliocentric, Vec3};
use hv_universe::Universe;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::compile::{
    CompileError, CompiledRoute, QueueEnd, Route, comm_crossing, compile_route_with, ship_spec,
};
use crate::doc::{DocError, FiledDoc, FiledRoute, RepeatingDoc};
use crate::event::{EventBody, EventKind, SortKey, Source};
use crate::junction::{self, DEFAULT_SHIP_MASS_T, Entrant, JunctionState, QueueEntry, Service};
use crate::repeat;
use crate::result::{self, Child, EventResult, LogPayload, Noop};

/// The default world seed, "HONR" (spec §4).
pub const DEFAULT_WORLD_SEED: u64 = hv_core::rng::WORLD_SEED;

/// What a ship is doing, as world state (§3). `Engaged` is reserved (§7.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipStatus {
    Idle,
    Underway,
    /// In a junction's queue: from its `comm_arrival` to its `transit_start`
    /// (§6.1). It may still be finishing its run-out to the nexus.
    Queued,
    /// Reserved (§7.4): suspended by an engagement.
    Engaged,
}

/// A ship's automation (§8). Only repeating routes exist yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "policy", rename_all = "snake_case")]
pub enum Policy {
    /// Fly the template's cycles. `template` is the filed
    /// `hvsim.repeating-route/v1` document; `cycle` the one now flying (0-based).
    Repeating { template: RepeatingDoc, cycle: u64 },
}

/// Where an aborted route left a ship (§5.4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum Hold {
    /// At rest at a (moving) body: aborted before departure, during a layover or
    /// after arrival.
    Body { system: SystemId, body: BodyId },
    /// At rest at a point in a system's frame.
    Heliocentric {
        system: SystemId,
        position: Vec3<Heliocentric>,
    },
    /// At rest in the galactic frame (aborted mid hyper cruise).
    Galactic { position: Vec3<Galactic> },
}

/// An aborted route: when it was cut, and where the ship holds from then on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "(SimTime, Hold)", into = "(SimTime, Hold)")]
pub struct Held {
    pub since: SimTime,
    pub hold: Hold,
}

// In a snapshot a held route is the pair `[since_us, hold]`.
impl From<(SimTime, Hold)> for Held {
    fn from((since, hold): (SimTime, Hold)) -> Self {
        Self { since, hold }
    }
}

impl From<Held> for (SimTime, Hold) {
    fn from(h: Held) -> Self {
        (h.since, h.hold)
    }
}

/// The forecast at one uncleared junction (§5.3, §10.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueueForecast {
    pub junction: JunctionId,
    /// When the ship is at the head's position, ready (its queue segment's start).
    #[serde(rename = "ready_us")]
    pub ready: SimTime,
    /// The transit instant the forecast assumes.
    #[serde(rename = "transit_us")]
    pub transit: SimTime,
}

impl QueueForecast {
    /// The assumed wait, seconds (`assumed_wait_s` on the wire).
    pub fn wait_s(&self) -> f64 {
        (self.transit - self.ready).as_secs_f64()
    }
}

/// A ship's route as the world holds it: the compiled segments, split into the
/// committed prefix, at most one open queue segment, and the forecast suffix
/// (§5.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActiveRoute {
    pub compiled: CompiledRoute,
    /// `compiled.segments[..committed]` are committed.
    pub committed: usize,
    /// `Some(committed)` when the route stops at an uncleared junction's queue.
    pub open: Option<usize>,
    /// When the forecast suffix was computed (§5.3).
    #[serde(rename = "forecast_as_of_us")]
    pub forecast_as_of: SimTime,
    /// Cycle (0-based) of a repeating route.
    pub cycle: Option<u64>,
    pub cycles: Option<u64>,
    /// Set by `route_aborted`.
    pub held: Option<Held>,
    /// The one-shot document this route was compiled from (a repeating route's
    /// current cycle), kept so a transit can recompile what follows (§5.2).
    /// `None` for a route with no live junction, which is never recompiled.
    #[serde(default)]
    pub doc: Option<FiledRoute>,
    /// Actual transit instants at the live junctions already cleared, in route
    /// order. Its length is the `cursor` of §3.
    #[serde(default)]
    pub transits: Vec<SimTime>,
    /// The forecast at every live junction not yet cleared, in route order.
    #[serde(default)]
    pub forecasts: Vec<QueueForecast>,
}

impl ActiveRoute {
    /// The route `built` describes, as of `as_of`. It keeps `doc` only when it
    /// crosses a live junction: no other route is ever recompiled (§5.2).
    fn new(
        built: Built,
        as_of: SimTime,
        cycle: Option<u64>,
        cycles: Option<u64>,
        doc: FiledRoute,
        transits: Vec<SimTime>,
    ) -> Self {
        let compiled = built.compiled;
        let open = compiled.open_queue();
        Self {
            committed: open.unwrap_or(compiled.segments.len()),
            open,
            doc: (!compiled.queues.is_empty()).then_some(doc),
            compiled,
            forecast_as_of: as_of,
            cycle,
            cycles,
            held: None,
            transits,
            forecasts: built.forecasts,
        }
    }

    /// The first uncleared live junction's queue mark, if the route stops at one.
    pub fn open_mark(&self) -> Option<&crate::compile::QueueMark> {
        self.open?;
        self.compiled.queues.get(self.transits.len())
    }

    pub fn committed_segments(&self) -> &[Segment] {
        &self.compiled.segments[..self.committed]
    }

    pub fn open_segment(&self) -> Option<&Segment> {
        self.open.map(|i| &self.compiled.segments[i])
    }

    pub fn forecast_segments(&self) -> &[Segment] {
        match self.open {
            Some(i) => &self.compiled.segments[i + 1..],
            None => &[],
        }
    }

    /// When the committed route ends: the end of its last committed segment, or
    /// departure for an empty one. `None` while it stops at an open queue.
    pub fn committed_end(&self) -> Option<SimTime> {
        if self.open.is_some() {
            return None;
        }
        Some(
            self.committed_segments()
                .last()
                .and_then(|s| s.t_end)
                .unwrap_or(self.compiled.depart_at),
        )
    }
}

/// One ship's world state (§3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShipRecord {
    pub route_gen: u64,
    /// The document of the latest *command* filing, as received (a repeating
    /// template stays here while its cycles are filed by the policy).
    pub doc: Option<Value>,
    /// `log_seq` of the `route_filed` that produced the current route (the
    /// `comm_arrival` tie-break, §2.4).
    pub route_filed_log_seq: u64,
    pub status: ShipStatus,
    pub route: Option<ActiveRoute>,
    /// Draws made from this ship's stream (§4). Reserved for policy decisions;
    /// nothing draws yet.
    pub rng_draws: u64,
    pub policy: Option<Policy>,
    /// Sim time of the latest *command* filing (`/fleet`'s `filed_at`, the
    /// board's sort). Absent in snapshots older than slice 10.
    #[serde(default, rename = "filed_us")]
    pub filed: Option<SimTime>,
}

impl ShipRecord {
    /// A ship the world has not heard of before: no route, never filed.
    fn new() -> Self {
        Self {
            route_gen: 0,
            doc: None,
            route_filed_log_seq: 0,
            status: ShipStatus::Idle,
            route: None,
            rng_draws: 0,
            policy: None,
            filed: None,
        }
    }
}

/// Why a filing could not become a ship's route, or a route could not be
/// recompiled. The messages are logged (`rejected`, `refresh_error`).
#[derive(Clone, Debug, PartialEq)]
pub enum RouteError {
    Doc(DocError),
    Compile(CompileError),
    /// A policy's filing for a ship that has no policy.
    NoPolicy,
    /// A policy filed a whole repeating document instead of one cycle.
    PolicyFiledTemplate,
    NoRoute,
    /// The route kept no document to recompile from.
    NoDocument,
}

impl core::fmt::Display for RouteError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Doc(e) => write!(f, "{e}"),
            Self::Compile(e) => write!(f, "{e}"),
            Self::NoPolicy => f.write_str("a policy filing for a ship with no policy"),
            Self::PolicyFiledTemplate => f.write_str("a policy files one cycle at a time"),
            Self::NoRoute => f.write_str("no route"),
            // What parsing the absent document used to report.
            Self::NoDocument => {
                f.write_str("bad filed document: unexpected filed-route schema: None")
            }
        }
    }
}

impl std::error::Error for RouteError {}

impl From<DocError> for RouteError {
    fn from(e: DocError) -> Self {
        Self::Doc(e)
    }
}

impl From<CompileError> for RouteError {
    fn from(e: CompileError) -> Self {
        Self::Compile(e)
    }
}

/// A filing resolved against the ship's policy: the one-shot route to fly now
/// and the automation that goes with it.
struct Filing {
    route: FiledRoute,
    cycle: Option<u64>,
    cycles: Option<u64>,
    policy: Option<Policy>,
}

/// A compiled route and the forecasts its uncleared junctions assumed.
pub struct Built {
    pub compiled: CompiledRoute,
    pub forecasts: Vec<QueueForecast>,
}

/// Compile `doc` for `ship` against the live queues (§5.1–§5.3): the junctions
/// in `transits` are cleared at those instants; the next is left open with a
/// forecast transit; later ones are closed at their forecast. Forecasts read the
/// queues as they stand at `as_of`.
pub fn build_route(
    u: &Universe,
    junctions: &BTreeMap<JunctionId, JunctionState>,
    ship: &Transponder,
    doc: &FiledRoute,
    transits: &[SimTime],
    as_of: SimTime,
) -> Result<Built, CompileError> {
    let svc = Service::of(u);
    let empty = JunctionState::new();
    let mut forecasts = Vec::new();
    let route = route_for(u, doc)?;
    let compiled = compile_route_with(&route, u, |q| {
        if let Some(t) = transits.get(q.ordinal) {
            return QueueEnd {
                transit_at: *t,
                open: false,
            };
        }
        let j = junctions.get(q.junction).unwrap_or(&empty);
        let at = junction::forecast_transit(j, &svc, ship, q.ready, as_of);
        forecasts.push(QueueForecast {
            junction: q.junction.clone(),
            ready: q.ready,
            transit: at,
        });
        QueueEnd {
            transit_at: at,
            open: q.ordinal == transits.len(),
        }
    })?;
    Ok(Built {
        compiled,
        forecasts,
    })
}

/// How a world is configured at creation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldConfig {
    pub world_seed: u64,
    /// Multiplies every junction's `traffic_intensity` (§12.1's knob; 0 turns
    /// phantom traffic off). 1 is the artifact's traffic.
    pub phantom_scale: f64,
}

impl WorldConfig {
    /// No phantom traffic — real ships only.
    pub fn quiet(world_seed: u64) -> Self {
        Self {
            world_seed,
            phantom_scale: 0.0,
        }
    }
}

impl From<u64> for WorldConfig {
    fn from(world_seed: u64) -> Self {
        Self {
            world_seed,
            phantom_scale: 1.0,
        }
    }
}

fn one() -> f64 {
    1.0
}

/// A pending event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub key: SortKey,
    pub body: EventBody,
}

/// What applying one event did, for the log.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    pub log_seq: u64,
    pub key: SortKey,
    /// The log row's payload (§9.1): the event, its result, what it scheduled.
    pub payload: LogPayload,
}

impl Applied {
    pub fn body(&self) -> &EventBody {
        &self.payload.input
    }

    pub fn result(&self) -> &EventResult {
        &self.payload.result
    }
}

/// Everything the drain reads and writes (§3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct World {
    pub world_seed: u64,
    pub clock: SimClock,
    pub ships: BTreeMap<Transponder, ShipRecord>,
    pub junctions: BTreeMap<JunctionId, JunctionState>,
    /// See [`WorldConfig::phantom_scale`].
    #[serde(default = "one")]
    pub phantom_scale: f64,
    /// The pending queue, ordered by sort key. A `BTreeMap` rather than a heap so
    /// it iterates (and snapshots) in order.
    #[serde(with = "pending_serde")]
    pending: BTreeMap<SortKey, EventBody>,
    /// seq -> sort key, so replay can find a pending event by the seq it logged.
    #[serde(skip)]
    by_seq: BTreeMap<u64, SortKey>,
    next_seq: u64,
    next_log_seq: u64,
    /// Time of the last applied event (diagnostics; the drain lag meter).
    #[serde(rename = "last_applied_us")]
    pub last_applied: Option<SimTime>,
}

mod pending_serde {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        m: &BTreeMap<SortKey, EventBody>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        // The same `{key, body}` shape `Pending` reads, written from borrows.
        #[derive(Serialize)]
        struct PendingRef<'a> {
            key: &'a SortKey,
            body: &'a EventBody,
        }
        s.collect_seq(m.iter().map(|(key, body)| PendingRef { key, body }))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<BTreeMap<SortKey, EventBody>, D::Error> {
        Ok(Vec::<Pending>::deserialize(d)?
            .into_iter()
            .map(|p| (p.key, p.body))
            .collect())
    }
}

/// Why an event or command could not be applied.
#[derive(Clone, Debug, PartialEq)]
pub enum ApplyError {
    /// A reserved kind (§7).
    NotBuilt(EventKind),
    Invalid(String),
}

impl core::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotBuilt(k) => write!(f, "{} is not built yet", k.as_str()),
            Self::Invalid(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ApplyError {}

impl World {
    pub fn new(config: impl Into<WorldConfig>, clock: SimClock) -> Self {
        let config = config.into();
        Self {
            world_seed: config.world_seed,
            clock,
            ships: BTreeMap::new(),
            junctions: BTreeMap::new(),
            phantom_scale: config.phantom_scale,
            pending: BTreeMap::new(),
            by_seq: BTreeMap::new(),
            next_seq: 1,
            next_log_seq: 1,
            last_applied: None,
        }
    }

    /// Give every junction in the artifact its state, and start the phantom
    /// process (§6.6) at each one with traffic: its first arrival is one
    /// exponential gap after `at`. Called once, when a world is created; the
    /// pending arrivals are in the first snapshot.
    pub fn start_junctions(&mut self, u: &Universe, at: SimTime) {
        let svc = Service::of(u);
        for j in &u.junctions {
            let mut state = JunctionState::new();
            let lambda = svc.phantom_rate(j.traffic_intensity.unwrap_or(0.0) * self.phantom_scale);
            if lambda > 0.0 {
                let mut stream = junction::stream(self.world_seed, &j.id, 0);
                let first = at + junction::phantom_gap(&mut stream, lambda);
                state.rng_draws = stream.n;
                state.next_phantom = Some(first);
                self.schedule(
                    first,
                    EventBody::PhantomArrival {
                        junction: j.id.clone(),
                        junction_gen: 0,
                        n: 0,
                    },
                );
            }
            self.junctions.insert(j.id.clone(), state);
        }
    }

    /// The junction `ship` is queued at, and its 1-based position (§6.5).
    pub fn queue_position(&self, ship: &Transponder) -> Option<(&JunctionId, usize)> {
        if self.ships.get(ship)?.status != ShipStatus::Queued {
            return None;
        }
        self.junctions
            .iter()
            .find_map(|(id, j)| j.position_of(ship).map(|p| (id, p)))
    }

    /// Rebuild the derived seq index after deserialising.
    pub(crate) fn reindex(&mut self) {
        self.by_seq = self.pending.keys().map(|k| (k.seq, k.clone())).collect();
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn pending(&self) -> impl Iterator<Item = (&SortKey, &EventBody)> {
        self.pending.iter()
    }

    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    pub fn next_log_seq(&self) -> u64 {
        self.next_log_seq
    }

    /// The `log_seq` of the last applied event (0 before any).
    pub fn last_log_seq(&self) -> u64 {
        self.next_log_seq - 1
    }

    /// The head's due time.
    pub fn next_due(&self) -> Option<SimTime> {
        self.pending.keys().next().map(|k| k.t)
    }

    /// Schedule `body` at `t`; returns its seq.
    pub fn schedule(&mut self, t: SimTime, body: EventBody) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        let key = SortKey {
            t,
            rank: body.kind().rank(),
            tie: body.tie(seq),
            seq,
        };
        self.by_seq.insert(seq, key.clone());
        self.pending.insert(key, body);
        seq
    }

    /// Pop the head if it is due at `now`.
    pub fn pop_due(&mut self, now: SimTime) -> Option<(SortKey, EventBody)> {
        if self.pending.first_key_value()?.0.t > now {
            return None;
        }
        let (key, body) = self.pending.pop_first()?;
        self.by_seq.remove(&key.seq);
        Some((key, body))
    }

    /// Remove every pending event `drop` selects; returns how many.
    fn unschedule(&mut self, mut drop: impl FnMut(&EventBody) -> bool) -> usize {
        let before = self.pending.len();
        let by_seq = &mut self.by_seq;
        self.pending.retain(|k, b| {
            let gone = drop(b);
            if gone {
                by_seq.remove(&k.seq);
            }
            !gone
        });
        before - self.pending.len()
    }

    /// Remove a pending event by its seq (replay).
    pub(crate) fn take_by_seq(&mut self, seq: u64) -> Option<(SortKey, EventBody)> {
        let key = self.by_seq.remove(&seq)?;
        let body = self.pending.remove(&key)?;
        Some((key, body))
    }

    pub(crate) fn set_next_seq(&mut self, seq: u64) {
        self.next_seq = seq;
    }

    pub(crate) fn bump_next_seq_past(&mut self, seq: u64) {
        self.next_seq = self.next_seq.max(seq + 1);
    }

    /// Re-validate a popped event (§2.5): a scheduled ship event whose route
    /// generation has moved on, or a junction event whose generation has, is
    /// stale and is dropped, unlogged. So is a `transit_start` that is no longer
    /// the junction's pending one (its head left the queue).
    pub fn is_stale(&self, key: &SortKey, body: &EventBody) -> bool {
        let ship_gen = |ship: &Transponder, gen_: u64| {
            self.ships.get(ship).is_none_or(|s| s.route_gen != gen_)
        };
        let junction =
            |id: &JunctionId, gen_: u64| self.junctions.get(id).filter(|j| j.junction_gen == gen_);
        match body {
            EventBody::RouteComplete { ship, route_gen }
            | EventBody::CommArrival {
                ship, route_gen, ..
            } => ship_gen(ship, *route_gen),
            EventBody::PhantomArrival {
                junction: id,
                junction_gen,
                ..
            }
            | EventBody::JunctionFree {
                junction: id,
                junction_gen,
            } => junction(id, *junction_gen).is_none(),
            EventBody::TransitStart {
                junction: id,
                junction_gen,
            } => junction(id, *junction_gen).is_none_or(|j| j.pending_transit != Some(key.seq)),
            EventBody::ClockSet { .. }
            | EventBody::PhantomScaleSet { .. }
            | EventBody::RouteFiled { .. }
            | EventBody::RouteAborted { .. } => false,
        }
    }

    /// Apply one popped event at its key's instant. Returns the log entry;
    /// schedules what it causes.
    pub fn apply(&mut self, u: &Universe, key: SortKey, body: EventBody) -> Applied {
        let log_seq = self.next_log_seq;
        self.next_log_seq += 1;
        self.last_applied = Some(key.t);
        let t = key.t;
        let first_child = self.next_seq;
        let result = match &body {
            EventBody::ClockSet {
                rate,
                jump_to,
                wall,
            } => {
                self.clock = SimClock {
                    rate: *rate,
                    sim_epoch: jump_to.unwrap_or(t),
                    real_epoch: *wall,
                };
                EventResult::ClockSet(result::ClockSet {
                    rate: *rate,
                    sim_epoch: self.clock.sim_epoch,
                    wall_epoch: *wall,
                })
            }
            EventBody::PhantomScaleSet { factor } => self.apply_phantom_scale(u, t, *factor),
            EventBody::RouteFiled { ship, doc, source } => {
                self.apply_route_filed(u, t, log_seq, ship, doc, source)
            }
            EventBody::RouteAborted { ship } => self.apply_route_aborted(u, t, ship),
            EventBody::RouteComplete { ship, .. } => self.apply_route_complete(t, ship),
            EventBody::CommArrival { ship, junction, .. } => {
                self.apply_comm_arrival(u, t, ship, junction)
            }
            EventBody::PhantomArrival { junction, n, .. } => {
                self.apply_phantom_arrival(u, t, junction, *n)
            }
            EventBody::TransitStart { junction, .. } => self.apply_transit_start(u, t, junction),
            EventBody::JunctionFree { junction, .. } => self.apply_junction_free(t, junction),
        };
        let children = (first_child..self.next_seq)
            .filter_map(|seq| self.by_seq.get(&seq))
            .map(|k| Child {
                seq: k.seq,
                t: k.t,
                kind: self.pending[k].kind(),
            })
            .collect();
        Applied {
            log_seq,
            key,
            payload: LogPayload {
                input: body,
                result,
                children,
            },
        }
    }

    /// Resolve a filing against the ship's policy (§8): a command's repeating
    /// document starts its policy at cycle 0; a policy's filing is one cycle of
    /// the template the ship already carries.
    fn resolve_filing(
        &self,
        ship: &Transponder,
        doc: &Value,
        source: &Source,
    ) -> Result<Filing, RouteError> {
        Ok(match (FiledDoc::from_json(doc)?, source) {
            (FiledDoc::Repeating(rep), Source::Command) => Filing {
                route: repeat::cycle_route(&rep, 0, rep.start_at),
                cycle: Some(0),
                cycles: rep.cycles,
                policy: Some(Policy::Repeating {
                    template: rep,
                    cycle: 0,
                }),
            },
            (FiledDoc::OneShot(route), Source::Command) => Filing {
                route,
                cycle: None,
                cycles: None,
                policy: None,
            },
            (FiledDoc::OneShot(route), Source::Policy { cycle }) => {
                let Some(Policy::Repeating { template, .. }) =
                    self.ships.get(ship).and_then(|s| s.policy.as_ref())
                else {
                    return Err(RouteError::NoPolicy);
                };
                Filing {
                    route,
                    cycle: Some(*cycle),
                    cycles: template.cycles,
                    policy: Some(Policy::Repeating {
                        template: template.clone(),
                        cycle: *cycle,
                    }),
                }
            }
            (FiledDoc::Repeating(_), Source::Policy { .. }) => {
                return Err(RouteError::PolicyFiledTemplate);
            }
        })
    }

    fn apply_route_filed(
        &mut self,
        u: &Universe,
        t: SimTime,
        log_seq: u64,
        ship: &Transponder,
        doc: &Value,
        source: &Source,
    ) -> EventResult {
        // A ship re-filed while queued gives up its place first, so its old entry
        // does not count against its new forecast.
        let left_queue = self.leave_queues(t, ship);
        let compiled = self.resolve_filing(ship, doc, source).and_then(|filing| {
            let built = build_route(u, &self.junctions, ship, &filing.route, &[], t)?;
            Ok((filing, built))
        });

        let rec = self
            .ships
            .entry(ship.clone())
            .or_insert_with(ShipRecord::new);
        let (filing, built) = match compiled {
            Ok(c) => c,
            Err(e) => {
                // A command was validated at submit, so this is a policy filing
                // the artifact no longer supports: the ship stops where it is.
                rec.policy = None;
                rec.status = ShipStatus::Idle;
                return EventResult::RouteRejected(result::RouteRejected {
                    rejected: e.to_string(),
                });
            }
        };
        rec.route_gen += 1;
        if *source == Source::Command {
            rec.doc = Some(doc.clone());
            rec.filed = Some(t);
        }
        rec.route_filed_log_seq = log_seq;
        rec.policy = filing.policy;
        rec.status = ShipStatus::Underway;
        let route = ActiveRoute::new(
            built,
            t,
            filing.cycle,
            filing.cycles,
            filing.route,
            Vec::new(),
        );
        let result = result::RouteFiled {
            route_gen: rec.route_gen,
            cycle: filing.cycle,
            segments: route.compiled.segments.len(),
            committed: route.committed,
            open_junction: route.open_mark().map(|m| m.junction.clone()),
            depart: route.compiled.depart_at,
            committed_end: route.committed_end(),
            queue_at: route.open_segment().map(|s| s.t_start),
            forecast_arrival: route.compiled.arrival(),
            left_queue,
        };
        rec.route = Some(route);
        self.schedule_next(u, t, ship);
        EventResult::RouteFiled(result)
    }

    /// Schedule a ship's next decision event (§5.2 step 3): its arrival at the
    /// first uncleared junction, or the end of its committed route.
    fn schedule_next(&mut self, u: &Universe, t: SimTime, ship: &Transponder) {
        let Some(rec) = self.ships.get(ship) else {
            return;
        };
        let Some(route) = &rec.route else {
            return;
        };
        let gen_ = rec.route_gen;
        if let Some(mark) = route.open_mark() {
            let at = comm_crossing(&route.compiled, mark, Service::of(u).comm_range_m).max(t);
            let body = EventBody::CommArrival {
                ship: ship.clone(),
                route_gen: gen_,
                junction: mark.junction.clone(),
                filed_log_seq: rec.route_filed_log_seq,
            };
            self.schedule(at, body);
        } else if let Some(end) = route.committed_end() {
            self.schedule(
                end,
                EventBody::RouteComplete {
                    ship: ship.clone(),
                    route_gen: gen_,
                },
            );
        }
    }

    /// Recompile `ship`'s route against the queues as they stand at `t` (its
    /// cleared transits unchanged), keeping its cycle. The committed prefix is
    /// the same by purity; the forecast moves.
    fn refresh_route(
        &mut self,
        u: &Universe,
        t: SimTime,
        ship: &Transponder,
    ) -> Result<(), RouteError> {
        let rec = self.ships.get_mut(ship).ok_or(RouteError::NoRoute)?;
        let route = rec.route.as_ref().ok_or(RouteError::NoRoute)?;
        let doc = route.doc.as_ref().ok_or(RouteError::NoDocument)?;
        let built = build_route(u, &self.junctions, ship, doc, &route.transits, t)?;
        let old = rec.route.take().ok_or(RouteError::NoRoute)?;
        let doc = old.doc.ok_or(RouteError::NoDocument)?;
        rec.route = Some(ActiveRoute::new(
            built,
            t,
            old.cycle,
            old.cycles,
            doc,
            old.transits,
        ));
        Ok(())
    }

    /// Remove `ship` from any queue it holds a place in (abort, re-filing); if it
    /// was the head, the junction serves the next (§6.4). Returns the junction.
    fn leave_queues(&mut self, t: SimTime, ship: &Transponder) -> Option<JunctionId> {
        let id = self
            .junctions
            .iter()
            .find(|(_, j)| j.position_of(ship).is_some())
            .map(|(id, _)| id.clone())?;
        let j = self.junctions.get_mut(&id)?;
        let i = j
            .queue
            .iter()
            .position(|e| e.entrant.ship() == Some(ship))?;
        j.queue.remove(i);
        if i == 0 {
            j.pending_transit = None;
            self.serve(t, &id);
        }
        Some(id)
    }

    /// The serve check (§6.4): if the junction has a head and no pending
    /// transit for it, schedule one when the junction is free and the head ready
    /// — never before `t`.
    fn serve(&mut self, t: SimTime, id: &JunctionId) {
        let Some(j) = self.junctions.get(id) else {
            return;
        };
        if j.paused || j.pending_transit.is_some() {
            return;
        }
        let Some(at) = j.serve_at() else {
            return;
        };
        let gen_ = j.junction_gen;
        let seq = self.schedule(
            at.max(t),
            EventBody::TransitStart {
                junction: id.clone(),
                junction_gen: gen_,
            },
        );
        if let Some(j) = self.junctions.get_mut(id) {
            j.pending_transit = Some(seq);
        }
    }

    fn apply_comm_arrival(
        &mut self,
        u: &Universe,
        t: SimTime,
        ship: &Transponder,
        id: &JunctionId,
    ) -> EventResult {
        let Some(route) = self.ships.get(ship).and_then(|r| r.route.as_ref()) else {
            return Noop::NoRoute.into();
        };
        let Some(mark) = route.open_mark().filter(|m| m.junction == *id) else {
            return Noop::NotBound.into();
        };
        let ready = route.compiled.segments[mark.segment].t_start;
        let mass_t = crate::synthetic::effective_ship(u, ship)
            .and_then(|e| e.mass_tons)
            .filter(|m| *m > 0.0)
            .unwrap_or(DEFAULT_SHIP_MASS_T);
        let Some(j) = self.junctions.get_mut(id) else {
            return Noop::UnknownJunction.into();
        };
        j.queue.push(QueueEntry {
            entrant: Entrant::Ship {
                transponder: ship.clone(),
            },
            mass_t,
            arrived: t,
            ready,
            priority: false,
        });
        let position = j.queue.len();
        if let Some(rec) = self.ships.get_mut(ship) {
            rec.status = ShipStatus::Queued;
        }
        // The ship's own event: its forecast is refreshed against the queue it
        // has just joined (§5.3).
        let refreshed = self.refresh_route(u, t, ship);
        self.serve(t, id);
        let forecast_transit = self
            .ships
            .get(ship)
            .and_then(|r| r.route.as_ref())
            .and_then(|r| r.forecasts.first())
            .map(|f| f.transit);
        EventResult::CommArrival(result::CommArrival {
            position,
            mass_t,
            ready,
            forecast_transit,
            refresh_error: refreshed.err().map(|e| e.to_string()),
        })
    }

    fn apply_phantom_arrival(
        &mut self,
        u: &Universe,
        t: SimTime,
        id: &JunctionId,
        n: u64,
    ) -> EventResult {
        let svc = Service::of(u);
        let intensity = u
            .junction(id)
            .and_then(|j| j.traffic_intensity)
            .unwrap_or(0.0);
        let lambda = svc.phantom_rate(intensity * self.phantom_scale);
        let seed = self.world_seed;
        let Some(j) = self.junctions.get_mut(id) else {
            return Noop::UnknownJunction.into();
        };
        let draw = j.rng_draws;
        let mut stream = junction::stream(seed, id, draw);
        let mass_t = junction::phantom_mass(&mut stream);
        j.queue.push(QueueEntry {
            entrant: Entrant::Phantom { n },
            mass_t,
            arrived: t,
            ready: t,
            priority: false,
        });
        j.phantoms = n + 1;
        let position = j.queue.len();
        let next = (lambda > 0.0).then(|| t + junction::phantom_gap(&mut stream, lambda));
        j.rng_draws = stream.n;
        j.next_phantom = next;
        let gen_ = j.junction_gen;
        if let Some(next) = next {
            self.schedule(
                next,
                EventBody::PhantomArrival {
                    junction: id.clone(),
                    junction_gen: gen_,
                    n: n + 1,
                },
            );
        }
        self.serve(t, id);
        EventResult::PhantomArrival(result::PhantomArrival {
            position,
            mass_t,
            draw,
            next,
        })
    }

    /// §12.1's knob at run time: every junction's phantom process restarts at
    /// the new rate. The pending arrival (drawn at the old rate) is withdrawn and
    /// the next is drawn from `t` — the gaps are exponential, so a fresh draw from
    /// the change is the same process from here on. Queues are untouched.
    fn apply_phantom_scale(&mut self, u: &Universe, t: SimTime, factor: f64) -> EventResult {
        self.phantom_scale = factor;
        let svc = Service::of(u);
        let seed = self.world_seed;
        let mut next_phantom = BTreeMap::new();
        for spec in &u.junctions {
            let id = &spec.id;
            self.unschedule(
                |b| matches!(b, EventBody::PhantomArrival { junction, .. } if junction == id),
            );
            let lambda = svc.phantom_rate(spec.traffic_intensity.unwrap_or(0.0) * factor);
            let Some(j) = self.junctions.get_mut(id) else {
                continue;
            };
            let at = (lambda > 0.0).then(|| {
                let mut stream = junction::stream(seed, id, j.rng_draws);
                let at = t + junction::phantom_gap(&mut stream, lambda);
                j.rng_draws = stream.n;
                at
            });
            j.next_phantom = at;
            let (gen_, n) = (j.junction_gen, j.phantoms);
            if let Some(at) = at {
                self.schedule(
                    at,
                    EventBody::PhantomArrival {
                        junction: id.clone(),
                        junction_gen: gen_,
                        n,
                    },
                );
            }
            next_phantom.insert(id.clone(), at);
        }
        EventResult::PhantomScaleSet(result::PhantomScaleSet {
            factor,
            next_phantom,
        })
    }

    fn apply_transit_start(&mut self, u: &Universe, t: SimTime, id: &JunctionId) -> EventResult {
        let svc = Service::of(u);
        let Some(j) = self.junctions.get_mut(id) else {
            return Noop::UnknownJunction.into();
        };
        j.pending_transit = None;
        if j.queue.is_empty() {
            return Noop::EmptyQueue.into();
        }
        let head = j.queue.remove(0);
        let interval = svc.interval(head.mass_t);
        let busy = t + interval;
        j.busy_until = Some(busy);
        j.transits += 1;
        let gen_ = j.junction_gen;
        self.schedule(
            busy,
            EventBody::JunctionFree {
                junction: id.clone(),
                junction_gen: gen_,
            },
        );
        let ship = head.entrant.ship().map(|ship| {
            // §5.2: close the queue at t, recompile what follows from the far
            // side, commit through the next uncleared junction's run-out.
            if let Some(rec) = self.ships.get_mut(ship) {
                rec.status = ShipStatus::Underway;
                if let Some(route) = rec.route.as_mut() {
                    route.transits.push(t);
                }
            }
            let refreshed = self.refresh_route(u, t, ship);
            if refreshed.is_ok() {
                self.schedule_next(u, t, ship);
            }
            let route = self.ships.get(ship).and_then(|r| r.route.as_ref());
            result::ShipTransit {
                next_junction: route
                    .and_then(|r| r.open_mark())
                    .map(|m| m.junction.clone()),
                committed_end: route.and_then(|r| r.committed_end()),
                refresh_error: refreshed.err().map(|e| e.to_string()),
            }
        });
        self.serve(t, id);
        EventResult::TransitStart(result::TransitStart {
            waited_s: (t - head.ready.min(t)).as_secs_f64(),
            entrant: head.entrant,
            mass_t: head.mass_t,
            interval_s: interval.as_secs_f64(),
            busy_until: busy,
            ship,
        })
    }

    fn apply_junction_free(&mut self, t: SimTime, id: &JunctionId) -> EventResult {
        let Some(j) = self.junctions.get(id) else {
            return Noop::UnknownJunction.into();
        };
        let out = result::JunctionFree {
            busy_until: j.busy_until,
            queue: j.queue.len(),
        };
        // The head's transit was scheduled when it became the head; the serve
        // check here is the spec's backstop and is idempotent.
        self.serve(t, id);
        EventResult::JunctionFree(out)
    }

    fn apply_route_aborted(&mut self, u: &Universe, t: SimTime, ship: &Transponder) -> EventResult {
        let left_queue = self.leave_queues(t, ship);
        let Some(rec) = self.ships.get_mut(ship) else {
            return Noop::UnknownShip.into();
        };
        let Some(route) = rec.route.as_mut().filter(|r| r.held.is_none()) else {
            return Noop::NoRoute.into();
        };
        let hold = hold_at(u, route, t);
        // Truncate the committed segments at t (§5.4); drop the open and forecast.
        let segs = &mut route.compiled.segments;
        segs.truncate(route.committed.min(segs.len()));
        segs.retain(|s| s.t_start <= t);
        if let Some(last) = segs.last_mut()
            && last.t_end.is_none_or(|e| e > t)
        {
            last.t_end = Some(t);
        }
        route.committed = segs.len();
        route.open = None;
        route.forecasts.clear();
        route.held = Some(Held {
            since: t,
            hold: hold.clone(),
        });
        rec.route_gen += 1;
        rec.status = ShipStatus::Idle;
        rec.policy = None;
        EventResult::RouteAborted(result::RouteAborted {
            route_gen: rec.route_gen,
            hold,
            left_queue,
        })
    }

    fn apply_route_complete(&mut self, t: SimTime, ship: &Transponder) -> EventResult {
        let Some(rec) = self.ships.get_mut(ship) else {
            return Noop::UnknownShip.into();
        };
        rec.status = ShipStatus::Idle;
        let next = match &rec.policy {
            Some(Policy::Repeating { template, cycle }) if repeat::has_next(template, *cycle) => {
                Some((repeat::cycle_route(template, cycle + 1, t), cycle + 1))
            }
            _ => None,
        };
        let Some((route, cycle)) = next else {
            rec.policy = None;
            return EventResult::RouteComplete(result::RouteComplete { next_cycle: None });
        };
        // The policy's answer is a route_filed at this same instant (§8):
        // scheduled, applied after this event.
        self.schedule(
            t,
            EventBody::RouteFiled {
                ship: ship.clone(),
                doc: route.to_json(),
                source: Source::Policy { cycle },
            },
        );
        EventResult::RouteComplete(result::RouteComplete {
            next_cycle: Some(cycle),
        })
    }
}

/// The compiler's [`Route`] for a one-shot document.
pub fn route_for(u: &Universe, doc: &FiledRoute) -> Result<Route, crate::compile::CompileError> {
    Ok(Route {
        ship: ship_spec(u, &doc.ship)?,
        origin: doc.origin.clone(),
        legs: doc.legs.clone(),
        depart_at: doc.depart_at,
    })
}

/// Where a ship aborted at `t` holds (§5.4): at a body if it was at rest at one,
/// else at its position at `t`, velocity zeroed.
fn hold_at(u: &Universe, route: &ActiveRoute, t: SimTime) -> Hold {
    let st = evaluate_route(u, route, t, t);
    match st.phase {
        Phase::Predeparture => Hold::Body {
            system: route.compiled.origin_system.clone(),
            body: route.compiled.origin_body.clone(),
        },
        Phase::Layover => match st
            .segment_seq
            .map(|q| &route.compiled.segments[q as usize].data)
        {
            Some(SegmentData::Layover { system, body }) => Hold::Body {
                system: system.clone(),
                body: body.clone(),
            },
            _ => Hold::Heliocentric {
                system: st.system.clone().unwrap_or_else(SystemId::empty),
                position: Vec3::from_array(st.position),
            },
        },
        Phase::Arrived => match &route.compiled.final_body {
            Some(body) => Hold::Body {
                system: route.compiled.final_system.clone(),
                body: body.clone(),
            },
            None => Hold::Heliocentric {
                system: route.compiled.final_system.clone(),
                position: Vec3::from_array(st.position),
            },
        },
        _ => match st.frame {
            FrameKind::Galactic => Hold::Galactic {
                position: Vec3::from_array(st.position),
            },
            FrameKind::Heliocentric => Hold::Heliocentric {
                system: st.system.clone().unwrap_or_else(SystemId::empty),
                position: Vec3::from_array(st.position),
            },
        },
    }
}

/// Where a ship is at an instant (SI units) — the Python `ShipState`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ShipState {
    pub when: SimTime,
    pub phase: Phase,
    pub segment_seq: Option<u32>,
    /// End of the current segment; departure while pre-departure; none once
    /// arrived or while waiting in an open queue.
    pub eta: Option<SimTime>,
    pub system: Option<SystemId>,
    /// Heliocentric (in `system`'s frame) or galactic.
    pub frame: FrameKind,
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub acceleration_m_s2: f64,
    /// 1-based cycle of a repeating route.
    pub cycle: Option<u64>,
    /// True when the answer comes from the forecast suffix (§5.3).
    pub forecast: bool,
}

fn placed_parts(p: Placed) -> (Option<SystemId>, FrameKind, [f64; 3], [f64; 3]) {
    match p {
        Placed::Heliocentric {
            system,
            position,
            velocity,
        } => (
            Some(system),
            FrameKind::Heliocentric,
            position.to_array(),
            velocity.to_array(),
        ),
        Placed::Galactic { position, velocity } => (
            None,
            FrameKind::Galactic,
            position.to_array(),
            velocity.to_array(),
        ),
    }
}

/// Evaluate a route at `when`, given sim-now (`now`): at or before now the
/// committed route (and an open queue) is fact; after now the forecast suffix is
/// consulted too (§2.2).
///
/// Mirrors the Python `Simulation.state`: the active segment is the last one
/// started by `when` (ties by seq); inside it the closed form is evaluated; past
/// its end the ship has arrived.
pub fn evaluate_route(u: &Universe, route: &ActiveRoute, when: SimTime, now: SimTime) -> ShipState {
    let c = &route.compiled;
    let body_at = |system: &SystemId, body: &BodyId, t: SimTime| {
        u.resolve_position(&BodyRef::new(system.clone(), body.clone()), t)
            .unwrap_or(Vec3::ZERO)
    };
    let cycle = route.cycle.map(|c| c + 1);
    let state = |phase, seq, eta, placed: Placed, accel, forecast| {
        let (system, frame, position, velocity) = placed_parts(placed);
        ShipState {
            when,
            phase,
            segment_seq: seq,
            eta,
            system,
            frame,
            position,
            velocity,
            acceleration_m_s2: accel,
            cycle,
            forecast,
        }
    };

    if let Some(held) = &route.held
        && when >= held.since
    {
        let placed = match &held.hold {
            Hold::Body { system, body } => Placed::Heliocentric {
                system: system.clone(),
                position: body_at(system, body, when),
                velocity: Vec3::ZERO,
            },
            Hold::Heliocentric { system, position } => Placed::Heliocentric {
                system: system.clone(),
                position: *position,
                velocity: Vec3::ZERO,
            },
            Hold::Galactic { position } => Placed::Galactic {
                position: *position,
                velocity: Vec3::ZERO,
            },
        };
        return state(Phase::Arrived, None, None, placed, 0.0, false);
    }

    let visible = match route.open {
        Some(i) if when <= now => i + 1,
        _ => c.segments.len(),
    };
    let segs = &c.segments[..visible];
    let active = segs.iter().rposition(|s| s.t_start <= when);
    let Some(i) = active else {
        let placed = Placed::Heliocentric {
            system: c.origin_system.clone(),
            position: body_at(&c.origin_system, &c.origin_body, when),
            velocity: Vec3::ZERO,
        };
        return state(
            Phase::Predeparture,
            None,
            Some(c.depart_at),
            placed,
            0.0,
            false,
        );
    };
    let seg = &segs[i];
    let forecast = route.open.is_some_and(|o| i > o);
    match seg.t_end {
        // An open queue: holding at the nexus until it transits.
        None => {
            let ev = seg.evaluate(when, body_at);
            state(ev.phase, Some(seg.seq), None, ev.placed, 0.0, false)
        }
        Some(end) if when < end => {
            let ev = seg.evaluate(when, body_at);
            state(
                ev.phase,
                Some(seg.seq),
                Some(end),
                ev.placed,
                ev.acceleration_m_s2,
                forecast,
            )
        }
        Some(end) => {
            // Past the last segment's end: arrived at the final body, or — for a
            // route that ends at a hyper limit or a terminus — where the last
            // segment left the ship.
            let placed = match &c.final_body {
                Some(body) => Placed::Heliocentric {
                    system: c.final_system.clone(),
                    position: body_at(&c.final_system, body, when),
                    velocity: Vec3::ZERO,
                },
                None => match seg.evaluate(end, body_at).placed {
                    Placed::Heliocentric {
                        system, position, ..
                    } => Placed::Heliocentric {
                        system,
                        position,
                        velocity: Vec3::ZERO,
                    },
                    Placed::Galactic { position, .. } => Placed::Galactic {
                        position,
                        velocity: Vec3::ZERO,
                    },
                },
            };
            state(Phase::Arrived, None, None, placed, 0.0, forecast)
        }
    }
}
