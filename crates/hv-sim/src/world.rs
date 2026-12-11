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
use hv_core::segment::{Phase, Placed, Segment, SegmentData};
use hv_core::time::SimTime;
use hv_core::vec::Vec3;
use hv_universe::Universe;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::compile::{CompiledRoute, Route, compile_route, ship_spec};
use crate::doc::{FiledDoc, FiledRoute, RepeatingDoc};
use crate::event::{EventBody, EventKind, SortKey, Source};
use crate::repeat;

/// The default world seed, "HONR" (spec §4).
pub const DEFAULT_WORLD_SEED: u64 = hv_core::rng::WORLD_SEED;

/// What a ship is doing, as world state (§3). `Engaged` is reserved (§7.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipStatus {
    Idle,
    Underway,
    /// Set by `comm_arrival` (slice 9). In this slice a ship that reaches a
    /// junction stays `underway` in world state; queries report it `queued`.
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
    Repeating { template: Value, cycle: u64 },
}

/// Where an aborted route left a ship (§5.4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum Hold {
    /// At rest at a (moving) body: aborted before departure, during a layover or
    /// after arrival.
    Body { system: String, body: String },
    /// At rest at a point in a system's frame.
    Heliocentric { system: String, position: [f64; 3] },
    /// At rest in the galactic frame (aborted mid hyper cruise).
    Galactic { position: [f64; 3] },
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
    pub forecast_as_of_us: i64,
    /// Cycle (0-based) of a repeating route.
    pub cycle: Option<u64>,
    pub cycles: Option<u64>,
    /// Set by `route_aborted`: the instant the route was cut, and where it holds.
    pub held: Option<(i64, Hold)>,
}

impl ActiveRoute {
    fn new(
        compiled: CompiledRoute,
        as_of: SimTime,
        cycle: Option<u64>,
        cycles: Option<u64>,
    ) -> Self {
        let open = compiled.first_queue();
        Self {
            committed: open.unwrap_or(compiled.segments.len()),
            open,
            compiled,
            forecast_as_of_us: as_of.0,
            cycle,
            cycles,
            held: None,
        }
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
    /// The document of the latest *command* filing (a repeating template stays
    /// here while its cycles are filed by the policy).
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
}

/// A junction's world state (§3). **Reserved**: slice 9 builds the live queue;
/// in this slice the map stays empty and every forecast wait is zero.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JunctionState {
    pub junction_gen: u64,
    pub queue: Vec<Value>,
    pub busy_until_us: Option<i64>,
    pub paused: bool,
    pub rng_draws: u64,
    pub next_phantom_us: Option<i64>,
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
    pub body: EventBody,
    /// `{"input", "result", "children"}` — the log row's payload (§9.1).
    pub payload: Value,
}

/// Everything the drain reads and writes (§3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct World {
    pub world_seed: u64,
    pub clock: SimClock,
    pub ships: BTreeMap<String, ShipRecord>,
    pub junctions: BTreeMap<String, JunctionState>,
    /// The pending queue, ordered by sort key. A `BTreeMap` rather than a heap so
    /// it iterates (and snapshots) in order.
    #[serde(with = "pending_serde")]
    pending: BTreeMap<SortKey, EventBody>,
    /// seq -> sort key, so replay can find a pending event by the seq it logged.
    #[serde(skip)]
    by_seq: BTreeMap<u64, SortKey>,
    next_seq: u64,
    next_log_seq: u64,
    /// `t_us` of the last applied event (diagnostics; the drain lag meter).
    pub last_applied_us: Option<i64>,
}

mod pending_serde {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        m: &BTreeMap<SortKey, EventBody>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let v: Vec<Pending> = m
            .iter()
            .map(|(k, b)| Pending {
                key: k.clone(),
                body: b.clone(),
            })
            .collect();
        v.serialize(s)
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
    /// A reserved kind (§7) or a slice-9 kind.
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
    pub fn new(world_seed: u64, clock: SimClock) -> Self {
        Self {
            world_seed,
            clock,
            ships: BTreeMap::new(),
            junctions: BTreeMap::new(),
            pending: BTreeMap::new(),
            by_seq: BTreeMap::new(),
            next_seq: 1,
            next_log_seq: 1,
            last_applied_us: None,
        }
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
        self.pending.keys().next().map(|k| SimTime(k.t_us))
    }

    /// Schedule `body` at `t`; returns its seq.
    pub fn schedule(&mut self, t: SimTime, body: EventBody) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        let key = SortKey {
            t_us: t.0,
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
        let key = self.pending.keys().next()?.clone();
        if key.t_us > now.0 {
            return None;
        }
        self.by_seq.remove(&key.seq);
        let body = self.pending.remove(&key)?;
        Some((key, body))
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
    /// generation has moved on is stale and is dropped, unlogged.
    pub fn is_stale(&self, body: &EventBody) -> bool {
        match body {
            EventBody::RouteComplete { ship, route_gen } => self
                .ships
                .get(ship)
                .is_none_or(|s| s.route_gen != *route_gen),
            _ => false,
        }
    }

    /// Apply one popped event at its key's instant. Returns the log entry;
    /// schedules what it causes.
    pub fn apply(&mut self, u: &Universe, key: SortKey, body: EventBody) -> Applied {
        let log_seq = self.next_log_seq;
        self.next_log_seq += 1;
        self.last_applied_us = Some(key.t_us);
        let t = SimTime(key.t_us);
        let first_child = self.next_seq;
        let result = match &body {
            EventBody::ClockSet {
                rate,
                jump_to_us,
                wall_us,
            } => {
                self.clock = SimClock {
                    rate: *rate,
                    sim_epoch: SimTime(jump_to_us.unwrap_or(key.t_us)),
                    real_epoch: SimTime(*wall_us),
                };
                json!({"rate": rate, "sim_epoch_us": self.clock.sim_epoch.0, "wall_epoch_us": wall_us})
            }
            EventBody::RouteFiled { ship, doc, source } => {
                self.apply_route_filed(u, t, log_seq, ship, doc, source)
            }
            EventBody::RouteAborted { ship } => self.apply_route_aborted(u, t, ship),
            EventBody::RouteComplete { ship, .. } => self.apply_route_complete(t, ship),
        };
        let children: Vec<Value> = (first_child..self.next_seq)
            .filter_map(|seq| self.by_seq.get(&seq))
            .map(|k| json!({"seq": k.seq, "t_us": k.t_us, "kind": self.pending[k].kind().as_str()}))
            .collect();
        let payload = json!({
            "input": body,
            "result": result,
            "children": children,
        });
        Applied {
            log_seq,
            key,
            body,
            payload,
        }
    }

    fn apply_route_filed(
        &mut self,
        u: &Universe,
        t: SimTime,
        log_seq: u64,
        ship: &str,
        doc: &Value,
        source: &Source,
    ) -> Value {
        let compiled = (|| {
            let parsed = FiledDoc::from_json(doc).map_err(|e| e.to_string())?;
            let (route_doc, cycle, cycles, policy) = match (&parsed, source) {
                (FiledDoc::Repeating(rep), Source::Command) => (
                    repeat::cycle_route(rep, 0, rep.start_at),
                    Some(0),
                    rep.cycles,
                    Some(Policy::Repeating {
                        template: doc.clone(),
                        cycle: 0,
                    }),
                ),
                (FiledDoc::OneShot(r), Source::Command) => (r.clone(), None, None, None),
                (FiledDoc::OneShot(r), Source::Policy { cycle }) => {
                    let template = match self.ships.get(ship).and_then(|s| s.policy.clone()) {
                        Some(Policy::Repeating { template, .. }) => template,
                        None => return Err("a policy filing for a ship with no policy".into()),
                    };
                    let cycles = RepeatingDoc::from_json(&template)
                        .map_err(|e| e.to_string())?
                        .cycles;
                    (
                        r.clone(),
                        Some(*cycle),
                        cycles,
                        Some(Policy::Repeating {
                            template,
                            cycle: *cycle,
                        }),
                    )
                }
                (FiledDoc::Repeating(_), Source::Policy { .. }) => {
                    return Err("a policy files one cycle at a time".into());
                }
            };
            let route = route_for(u, &route_doc).map_err(|e| e.to_string())?;
            let compiled = compile_route(&route, u).map_err(|e| e.to_string())?;
            Ok::<_, String>((compiled, cycle, cycles, policy))
        })();

        let rec = self.ships.entry(ship.to_string()).or_insert(ShipRecord {
            route_gen: 0,
            doc: None,
            route_filed_log_seq: 0,
            status: ShipStatus::Idle,
            route: None,
            rng_draws: 0,
            policy: None,
        });
        let (compiled, cycle, cycles, policy) = match compiled {
            Ok(c) => c,
            Err(msg) => {
                // A command was validated at submit, so this is a policy filing
                // the artifact no longer supports: the ship stops where it is.
                rec.policy = None;
                rec.status = ShipStatus::Idle;
                return json!({"rejected": msg});
            }
        };
        rec.route_gen += 1;
        if *source == Source::Command {
            rec.doc = Some(doc.clone());
        }
        rec.route_filed_log_seq = log_seq;
        rec.policy = policy;
        rec.status = ShipStatus::Underway;
        let route = ActiveRoute::new(compiled, t, cycle, cycles);
        let gen_ = rec.route_gen;
        let result = json!({
            "route_gen": gen_,
            "cycle": cycle,
            "segments": route.compiled.segments.len(),
            "committed": route.committed,
            "open_junction": route.open_segment().and_then(|s| match &s.data {
                SegmentData::WormholeQueue { junction, .. } => junction.clone(),
                _ => None,
            }),
            "depart_us": route.compiled.depart_at.0,
            "committed_end_us": route.committed_end().map(|e| e.0),
            "queue_at_us": route.open_segment().map(|s| s.t_start.0),
        });
        let end = route.committed_end();
        rec.route = Some(route);
        // A junction-free route is committed whole: its end is the next decision.
        // A route that stops at a queue waits for slice 9's comm_arrival.
        if let Some(end) = end {
            self.schedule(
                end,
                EventBody::RouteComplete {
                    ship: ship.to_string(),
                    route_gen: gen_,
                },
            );
        }
        result
    }

    fn apply_route_aborted(&mut self, u: &Universe, t: SimTime, ship: &str) -> Value {
        let Some(rec) = self.ships.get_mut(ship) else {
            return json!({"noop": "unknown ship"});
        };
        let Some(route) = rec.route.as_mut().filter(|r| r.held.is_none()) else {
            return json!({"noop": "no route"});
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
        route.held = Some((t.0, hold.clone()));
        rec.route_gen += 1;
        rec.status = ShipStatus::Idle;
        rec.policy = None;
        json!({"route_gen": rec.route_gen, "hold": hold})
    }

    fn apply_route_complete(&mut self, t: SimTime, ship: &str) -> Value {
        let Some(rec) = self.ships.get_mut(ship) else {
            return json!({"noop": "unknown ship"});
        };
        rec.status = ShipStatus::Idle;
        let next = match &rec.policy {
            Some(Policy::Repeating { template, cycle }) => {
                match RepeatingDoc::from_json(template) {
                    Ok(rep) if repeat::has_next(&rep, *cycle) => {
                        Some((repeat::cycle_route(&rep, cycle + 1, t), cycle + 1))
                    }
                    _ => None,
                }
            }
            None => None,
        };
        match next {
            Some((route, cycle)) => {
                // The policy's answer is a route_filed at this same instant (§8):
                // scheduled, applied after this event.
                self.schedule(
                    t,
                    EventBody::RouteFiled {
                        ship: ship.to_string(),
                        doc: route.to_json(),
                        source: Source::Policy { cycle },
                    },
                );
                json!({"next_cycle": cycle})
            }
            None => {
                rec.policy = None;
                json!({"next_cycle": null})
            }
        }
    }
}

/// The compiler's [`Route`] for a one-shot document.
pub fn route_for(u: &Universe, doc: &FiledRoute) -> Result<Route, crate::compile::CompileError> {
    Ok(Route {
        ship: ship_spec(u, &doc.ship)?,
        origin_system: doc.origin_system.clone(),
        origin_body: doc.origin_body.clone(),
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
                system: st.system.clone().unwrap_or_default(),
                position: st.position,
            },
        },
        Phase::Arrived => match &route.compiled.final_body {
            Some(body) => Hold::Body {
                system: route.compiled.final_system.clone(),
                body: body.clone(),
            },
            None => Hold::Heliocentric {
                system: route.compiled.final_system.clone(),
                position: st.position,
            },
        },
        _ => match st.frame {
            "galactic" => Hold::Galactic {
                position: st.position,
            },
            _ => Hold::Heliocentric {
                system: st.system.clone().unwrap_or_default(),
                position: st.position,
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
    pub system: Option<String>,
    /// `"heliocentric"` (in `system`'s frame) or `"galactic"`.
    pub frame: &'static str,
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub acceleration_m_s2: f64,
    /// 1-based cycle of a repeating route.
    pub cycle: Option<u64>,
    /// True when the answer comes from the forecast suffix (§5.3).
    pub forecast: bool,
}

fn placed_parts(p: Placed) -> (Option<String>, &'static str, [f64; 3], [f64; 3]) {
    match p {
        Placed::Heliocentric {
            system,
            position,
            velocity,
        } => (
            Some(system),
            "heliocentric",
            position.to_array(),
            velocity.to_array(),
        ),
        Placed::Galactic { position, velocity } => {
            (None, "galactic", position.to_array(), velocity.to_array())
        }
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
    let body_at = |system: &str, body: &str, t: SimTime| {
        u.resolve_position(system, body, t).unwrap_or(Vec3::ZERO)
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

    if let Some((cut, hold)) = &route.held
        && when.0 >= *cut
    {
        let placed = match hold {
            Hold::Body { system, body } => Placed::Heliocentric {
                system: system.clone(),
                position: body_at(system, body, when),
                velocity: Vec3::ZERO,
            },
            Hold::Heliocentric { system, position } => Placed::Heliocentric {
                system: system.clone(),
                position: Vec3::new(position[0], position[1], position[2]),
                velocity: Vec3::ZERO,
            },
            Hold::Galactic { position } => Placed::Galactic {
                position: Vec3::new(position[0], position[1], position[2]),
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
