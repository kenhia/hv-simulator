//! The push feed (spec §10.2–§10.3): `GET /feed`, server-sent events.
//!
//! A client gets one `snapshot` on connect — the clock and every ship's route as
//! segments (committed, open, forecast) plus every junction's live queue — and
//! then one message per applied event that changes what it would draw. Clients
//! evaluate segments; they never receive positions, and they never invent a
//! value the server has not sent (the slice 7 clearance).
//!
//! Messages are built **once**, on the drain, by the [`Observer`] this module
//! installs on the simulation, and shared by every subscriber. Each carries the
//! `log_seq` of the event that caused it as its SSE `id`, so a reconnect with
//! `Last-Event-ID` replays what it missed from a ring of recent messages, or
//! gets a fresh snapshot when that is older than the ring.
//!
//! **Catch-up** (§9.3): while the drain is applying events far behind sim-now (a
//! restart's backlog), per-event messages are suppressed and every subscriber is
//! sent one fresh snapshot once it has caught up.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use hv_core::id::{JunctionId, Transponder};
use hv_core::time::SimTime;
use hv_sim::EventResult;
use hv_sim::event::EventBody;
use hv_sim::junction::{JunctionState, Service};
use hv_sim::world::{Applied, World};
use hv_sim::{Observer, Sim};
use hv_universe::Universe;
use schemars::JsonSchema;
use serde::Serialize;
use tokio::sync::broadcast;

use crate::wire::{self, WireRoute};

/// Messages kept for `Last-Event-ID` catch-up.
pub const RING: usize = 10_000;
/// An event applied this long (wall time) after it was due is backlog (§9.3) —
/// a restart's catch-up or a forward clock jump — and is not sent one by one.
/// Wall rather than sim time, so a high clock rate is not mistaken for backlog.
pub const CATCHUP_LAG_WALL_S: f64 = 5.0;

/// The clock (§10.2): sim time is `epoch_sim + (wall - epoch_wall) * rate`.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct WireClock {
    pub epoch_wall: String,
    pub epoch_wall_us: i64,
    pub epoch_sim: String,
    pub epoch_sim_us: i64,
    pub rate: f64,
}

/// One place in a junction's queue.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct WireQueueEntry {
    /// A transponder, or `phantom:<n>` for background traffic.
    pub entrant: String,
    /// 1 == next to transit.
    pub position: usize,
    pub mass_t: f64,
    pub arrived_us: i64,
    /// When it can transit (a real ship at the end of its run-out).
    pub ready_us: i64,
    /// Forecast transit instant if nothing changes ahead (§5.3).
    pub forecast_transit_us: i64,
}

/// A junction's live state.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct WireJunction {
    pub id: String,
    pub paused: bool,
    pub busy_until_us: Option<i64>,
    pub queue: Vec<WireQueueEntry>,
}

/// `event: snapshot` — the whole world, once on connect (§10.2).
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct FeedSnapshot {
    /// The last applied event; every later message has a greater id.
    pub log_seq: u64,
    pub clock: WireClock,
    pub universe_version: String,
    pub phantom_scale: f64,
    /// Every ship that has ever had a route.
    pub ships: Vec<WireRoute>,
    pub junctions: Vec<WireJunction>,
}

/// `event: queue_joined` (`comm_arrival`, `phantom_arrival`).
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct QueueJoined {
    pub junction: String,
    pub entrant: String,
    pub position: usize,
    pub forecast_transit_us: Option<i64>,
}

/// `event: queue_changed` (`transit_start`): the whole queue, it is short.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct QueueChanged {
    pub junction: String,
    pub busy_until_us: Option<i64>,
    pub queue: Vec<WireQueueEntry>,
}

/// `event: junction_state` (`junction_free`).
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct JunctionStateMsg {
    pub junction: String,
    pub busy_until_us: Option<i64>,
    pub paused: bool,
}

/// `event: phantom_scale` (`phantom_scale_set`, a dev knob).
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct PhantomScaleMsg {
    pub factor: f64,
}

/// Every message type on the feed, by its SSE `event:` name: the `FeedMessage`
/// schema of `contracts/engine-openapi.json`, under `GET /feed`.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum FeedMessage {
    Snapshot(FeedSnapshot),
    Clock(WireClock),
    RouteChanged(WireRoute),
    QueueJoined(QueueJoined),
    QueueChanged(QueueChanged),
    JunctionState(JunctionStateMsg),
    PhantomScale(PhantomScaleMsg),
}

impl FeedMessage {
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::Snapshot(_) => "snapshot",
            Self::Clock(_) => "clock",
            Self::RouteChanged(_) => "route_changed",
            Self::QueueJoined(_) => "queue_joined",
            Self::QueueChanged(_) => "queue_changed",
            Self::JunctionState(_) => "junction_state",
            Self::PhantomScale(_) => "phantom_scale",
        }
    }
}

/// A message, encoded once for every subscriber.
#[derive(Clone, Debug)]
pub struct Encoded {
    pub event: &'static str,
    /// The SSE `id` (the causing event's `log_seq`), on the last message of an
    /// event's group only, so a resume never skips half a group.
    pub id: Option<u64>,
    pub log_seq: u64,
    pub data: Arc<str>,
}

impl Encoded {
    pub fn new(msg: &FeedMessage, log_seq: u64, id: bool) -> Self {
        let data = match msg {
            FeedMessage::Snapshot(m) => serde_json::to_string(m),
            FeedMessage::Clock(m) => serde_json::to_string(m),
            FeedMessage::RouteChanged(m) => serde_json::to_string(m),
            FeedMessage::QueueJoined(m) => serde_json::to_string(m),
            FeedMessage::QueueChanged(m) => serde_json::to_string(m),
            FeedMessage::JunctionState(m) => serde_json::to_string(m),
            FeedMessage::PhantomScale(m) => serde_json::to_string(m),
        }
        .unwrap_or_else(|e| format!("{{\"error\":{:?}}}", e.to_string()));
        Self {
            event: msg.event_name(),
            id: id.then_some(log_seq),
            log_seq,
            data: data.into(),
        }
    }

    /// Bytes on the wire for one subscriber (the SSE framing included).
    pub fn wire_len(&self) -> usize {
        let id = self.id.map_or(0, |i| 5 + i.to_string().len());
        7 + self.event.len() + 1 + id + 6 + self.data.len() + 2
    }
}

/// The feed's shared state: the broadcast channel, the resume ring, the meters.
pub struct FeedHub {
    tx: broadcast::Sender<Arc<Encoded>>,
    ring: Mutex<VecDeque<Arc<Encoded>>>,
    pub subscribers: AtomicUsize,
    pub messages: AtomicU64,
    pub bytes: AtomicU64,
    /// Messages produced (once each, before fan-out).
    pub produced: AtomicU64,
    /// The drain is applying backlog: per-event messages are held back.
    pub catching_up: AtomicBool,
    /// A snapshot is owed to every subscriber (catch-up ended).
    pub resync: AtomicBool,
    /// Set once the engine is stopping: every open stream ends, so a graceful
    /// shutdown is not held open by connected browsers.
    stop: tokio::sync::watch::Sender<bool>,
}

impl FeedHub {
    pub fn new() -> Arc<Self> {
        let (tx, _) = broadcast::channel(4096);
        Arc::new(Self {
            tx,
            ring: Mutex::new(VecDeque::with_capacity(RING)),
            subscribers: AtomicUsize::new(0),
            messages: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            produced: AtomicU64::new(0),
            catching_up: AtomicBool::new(false),
            resync: AtomicBool::new(false),
            stop: tokio::sync::watch::channel(false).0,
        })
    }

    /// End every open feed stream (the engine is stopping). Clients reconnect
    /// with `Last-Event-ID` to whatever serves next.
    pub fn close(&self) {
        self.stop.send_replace(true);
    }

    /// Watches for [`FeedHub::close`].
    pub fn stopping(&self) -> tokio::sync::watch::Receiver<bool> {
        self.stop.subscribe()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Encoded>> {
        self.tx.subscribe()
    }

    /// Publish to every subscriber and keep it for resumes.
    pub fn publish(&self, enc: Encoded) {
        let enc = Arc::new(enc);
        self.produced.fetch_add(1, Ordering::Relaxed);
        {
            let mut ring = self.ring.lock().unwrap_or_else(|p| p.into_inner());
            if ring.len() == RING {
                ring.pop_front();
            }
            ring.push_back(Arc::clone(&enc));
        }
        let _ = self.tx.send(enc);
    }

    /// Broadcast a snapshot to everyone now subscribed (not kept in the ring:
    /// a resume past it is served from the ring's own events).
    pub fn broadcast_snapshot(&self, snap: FeedSnapshot) {
        let log_seq = snap.log_seq;
        let enc = Encoded::new(&FeedMessage::Snapshot(snap), log_seq, true);
        let _ = self.tx.send(Arc::new(enc));
    }

    /// The messages after `log_seq`, if the ring still covers it. `head` is the
    /// world's last applied `log_seq`: a client claiming to be past it saw a
    /// different world (the database was reset under it), so it gets `None` and
    /// with that a fresh snapshot, never an empty resume over stale state.
    pub fn since(&self, log_seq: u64, head: u64) -> Option<Vec<Arc<Encoded>>> {
        if log_seq > head {
            return None;
        }
        let ring = self.ring.lock().unwrap_or_else(|p| p.into_inner());
        let oldest = ring.front().map(|m| m.log_seq)?;
        if log_seq + 1 < oldest {
            return None;
        }
        Some(
            ring.iter()
                .filter(|m| m.log_seq > log_seq)
                .cloned()
                .collect(),
        )
    }

    /// The installable observer: turns each applied event into its messages.
    pub fn observer(self: &Arc<Self>, wall: fn() -> SimTime) -> Observer {
        let hub = Arc::clone(self);
        Box::new(move |a: &Applied, world: &World, u: &Universe| {
            let now = world.clock.now(wall());
            let lag_wall_s = (now - a.key.t).as_secs_f64() / world.clock.rate.max(1e-9);
            if lag_wall_s > CATCHUP_LAG_WALL_S {
                hub.catching_up.store(true, Ordering::Relaxed);
                return;
            }
            if hub.catching_up.swap(false, Ordering::Relaxed) {
                hub.resync.store(true, Ordering::Relaxed);
            }
            let msgs = messages(a, world, u);
            let n = msgs.len();
            for (i, m) in msgs.into_iter().enumerate() {
                hub.publish(Encoded::new(&m, a.log_seq, i + 1 == n));
            }
        })
    }
}

/// The clock on the wire.
pub fn clock(world: &World) -> WireClock {
    let c = &world.clock;
    WireClock {
        epoch_wall: wire::time(c.real_epoch),
        epoch_wall_us: c.real_epoch.0,
        epoch_sim: wire::time(c.sim_epoch),
        epoch_sim_us: c.sim_epoch.0,
        rate: c.rate,
    }
}

/// A junction's queue with each entry's forecast transit: the head at
/// `max(free, ready)`, each next one an interval later or at its own ready time.
pub fn queue_entries(j: &JunctionState, svc: &Service, now: SimTime) -> Vec<WireQueueEntry> {
    let mut free = j.busy_until.map_or(now, |busy| busy.max(now));
    j.queue
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let at = free.max(e.ready);
            free = at + svc.interval(e.mass_t);
            WireQueueEntry {
                entrant: e.entrant.label(),
                position: i + 1,
                mass_t: e.mass_t,
                arrived_us: e.arrived.micros(),
                ready_us: e.ready.micros(),
                forecast_transit_us: at.micros(),
            }
        })
        .collect()
}

fn junction(id: &JunctionId, j: &JunctionState, svc: &Service, now: SimTime) -> WireJunction {
    WireJunction {
        id: id.to_string(),
        paused: j.paused,
        busy_until_us: j.busy_until.map(SimTime::micros),
        queue: queue_entries(j, svc, now),
    }
}

fn route_changed(world: &World, u: &Universe, ship: &Transponder) -> Option<FeedMessage> {
    let rec = world.ships.get(ship)?;
    Some(FeedMessage::RouteChanged(wire::route_payload(u, ship, rec)))
}

/// The messages one applied event produces (§10.3).
pub fn messages(a: &Applied, world: &World, u: &Universe) -> Vec<FeedMessage> {
    let at = a.key.t;
    let svc = Service::of(u);
    match a.body() {
        EventBody::ClockSet { .. } => vec![FeedMessage::Clock(clock(world))],
        EventBody::PhantomScaleSet { factor } => {
            vec![FeedMessage::PhantomScale(PhantomScaleMsg {
                factor: *factor,
            })]
        }
        EventBody::RouteFiled { ship, .. }
        | EventBody::RouteAborted { ship }
        | EventBody::RouteComplete { ship, .. } => {
            route_changed(world, u, ship).into_iter().collect()
        }
        EventBody::CommArrival {
            junction: id, ship, ..
        } => {
            let EventResult::CommArrival(joined) = a.result() else {
                return Vec::new();
            };
            let mut out = vec![FeedMessage::QueueJoined(QueueJoined {
                junction: id.to_string(),
                entrant: ship.to_string(),
                position: joined.position,
                forecast_transit_us: joined.forecast_transit.map(SimTime::micros),
            })];
            // The ship's forecast was refreshed against the queue it joined.
            out.extend(route_changed(world, u, ship));
            out
        }
        EventBody::PhantomArrival {
            junction: id, n, ..
        } => {
            let EventResult::PhantomArrival(joined) = a.result() else {
                return Vec::new();
            };
            let j = world.junctions.get(id);
            let position = joined.position;
            let forecast = j
                .and_then(|j| {
                    queue_entries(j, &svc, at)
                        .get(position.saturating_sub(1))
                        .cloned()
                })
                .map(|e| e.forecast_transit_us);
            vec![FeedMessage::QueueJoined(QueueJoined {
                junction: id.to_string(),
                entrant: format!("phantom:{n}"),
                position,
                forecast_transit_us: forecast,
            })]
        }
        EventBody::TransitStart { junction: id, .. } => {
            let Some(j) = world.junctions.get(id) else {
                return Vec::new();
            };
            let mut out = vec![FeedMessage::QueueChanged(QueueChanged {
                junction: id.to_string(),
                busy_until_us: j.busy_until.map(SimTime::micros),
                queue: queue_entries(j, &svc, at),
            })];
            if let EventResult::TransitStart(transit) = a.result()
                && let Some(ship) = transit.entrant.ship()
            {
                out.extend(route_changed(world, u, ship));
            }
            out
        }
        EventBody::JunctionFree { junction: id, .. } => world
            .junctions
            .get(id)
            .map(|j| {
                FeedMessage::JunctionState(JunctionStateMsg {
                    junction: id.to_string(),
                    busy_until_us: j.busy_until.map(SimTime::micros),
                    paused: j.paused,
                })
            })
            .into_iter()
            .collect(),
    }
}

/// The whole world, for a connect or a resync (§10.2).
pub fn snapshot(sim: &Sim, now: SimTime) -> FeedSnapshot {
    let world = sim.world();
    let u = sim.universe();
    let svc = Service::of(u);
    FeedSnapshot {
        log_seq: world.last_log_seq(),
        clock: clock(world),
        universe_version: u.contract.clone(),
        phantom_scale: world.phantom_scale,
        ships: world
            .ships
            .iter()
            .filter(|(_, r)| r.route.is_some())
            .map(|(tp, r)| wire::route_payload(u, tp, r))
            .collect(),
        junctions: world
            .junctions
            .iter()
            .map(|(id, j)| junction(id, j, &svc, now))
            .collect(),
    }
}
