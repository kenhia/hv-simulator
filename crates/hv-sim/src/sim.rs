//! The simulation: one world, one pending queue, one writer (spec §2.2).
//!
//! [`Sim`] owns the [`World`], applies due events in sort-key order
//! ([`Sim::drain_until`]), pushes commands *through* the queue
//! ([`Sim::submit`]), and persists every applied event to the log, with periodic
//! snapshots ([`Sim::open`] restores and replays). Wall time is always an
//! argument: the background task that calls `drain_until(clock.now(wall))` lives
//! in [`crate::runner`], so everything here is testable at any clock rate.

use std::sync::Arc;

use hv_core::clock::SimClock;
use hv_core::time::{SimDuration, SimTime};
use hv_universe::Universe;
use serde_json::Value;

use crate::compile::compile_route;
use crate::doc::FiledDoc;
use crate::event::{EventBody, EventKind, SortKey, Source};
use crate::iso;
use crate::junction::JunctionState;
use crate::repeat;
use crate::store::{LogRow, SNAPSHOT_FORMAT, SnapshotRow, Store};
use crate::world::{Applied, ApplyError, ShipState, World, WorldConfig, evaluate_route, route_for};

/// An input from outside the simulation (§2.2), stamped `t = now` at receipt.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// File a route: a `hvsim.filed-route/v1` or `hvsim.repeating-route/v1` document.
    FileRoute { doc: Value },
    /// Abort a ship's route; it holds where it is (§5.4).
    AbortRoute { ship: String },
    /// Change the clock rate and/or jump forward (§11). Never backward.
    SetClock { rate: f64, jump_to: Option<SimTime> },
    /// Multiply every junction's phantom intensity (§12.1); 0 turns it off.
    SetPhantomScale { factor: f64 },
    /// A command kind reserved by the spec (§7) — refused, the API's 501.
    Reserved(EventKind),
}

/// Why a command or the drain failed.
#[derive(Debug)]
pub enum SimError {
    /// The command was refused at receipt; nothing was queued.
    Rejected(String),
    NotBuilt(EventKind),
    Store(rusqlite::Error),
    Snapshot(String),
    /// No snapshot matches the loaded artifact's contract version (§9.3).
    ArtifactMismatch {
        artifact: String,
    },
    /// Replay re-derived a different result than the log recorded (§9.3).
    ReplayMismatch {
        log_seq: u64,
        expected: String,
        got: String,
    },
}

impl core::fmt::Display for SimError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Rejected(m) => write!(f, "command rejected: {m}"),
            Self::NotBuilt(k) => write!(f, "{} is reserved and not built", k.as_str()),
            Self::Store(e) => write!(f, "event store: {e}"),
            Self::Snapshot(m) => write!(f, "snapshot: {m}"),
            Self::ArtifactMismatch { artifact } => write!(
                f,
                "no snapshot was taken against artifact contract {artifact}; a contract change \
                 needs a migration"
            ),
            Self::ReplayMismatch {
                log_seq,
                expected,
                got,
            } => write!(
                f,
                "replay diverged at log_seq {log_seq}: logged {expected}, re-derived {got}"
            ),
        }
    }
}

impl std::error::Error for SimError {}

impl From<rusqlite::Error> for SimError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Store(e)
    }
}

impl From<ApplyError> for SimError {
    fn from(e: ApplyError) -> Self {
        match e {
            ApplyError::NotBuilt(k) => Self::NotBuilt(k),
            ApplyError::Invalid(m) => Self::Rejected(m),
        }
    }
}

/// When to snapshot (§9.2), and how much log to keep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapshotPolicy {
    pub every_events: u64,
    pub every_wall: SimDuration,
    /// Log pruning (§9.2, slice 10): after each snapshot, drop the log rows that
    /// are both covered by the oldest retained snapshot **and** older than this
    /// much sim time before the last applied event. `None` never prunes. A
    /// restart only ever needs the rows after the newest snapshot, so pruning
    /// gives up history (a feed reconnect's catch-up window, a future replay
    /// UI), never restartability.
    pub retain: Option<SimDuration>,
}

impl Default for SnapshotPolicy {
    /// Every 10 000 applied events or one hour of wall time, whichever first;
    /// the log is never pruned.
    fn default() -> Self {
        Self {
            every_events: 10_000,
            every_wall: SimDuration::from_secs(3600),
            retain: None,
        }
    }
}

/// A fixed-bucket histogram of seconds (Prometheus `le` buckets).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Histogram {
    /// Cumulative counts per [`APPLY_BUCKETS`] bound, `+Inf` excluded.
    pub buckets: Vec<u64>,
    pub sum: f64,
    pub count: u64,
}

/// Upper bounds (seconds) of the per-event apply-cost histogram.
pub const APPLY_BUCKETS: [f64; 10] = [
    1e-6, 5e-6, 2.5e-5, 1e-4, 5e-4, 2.5e-3, 1e-2, 5e-2, 0.25, 1.0,
];

impl Histogram {
    pub fn observe(&mut self, secs: f64) {
        if self.buckets.is_empty() {
            self.buckets = vec![0; APPLY_BUCKETS.len()];
        }
        for (b, le) in self.buckets.iter_mut().zip(APPLY_BUCKETS) {
            if secs <= le {
                *b += 1;
            }
        }
        self.sum += secs;
        self.count += 1;
    }
}

/// Watches every applied event, after it is applied (the feed, §10.3). Runs on
/// the drain, under the simulation's lock, so it must be quick.
pub type Observer = Box<dyn FnMut(&Applied, &World, &Universe) + Send>;

/// Where applied events go.
pub enum LogSink {
    /// Nowhere (a load test of the drain alone).
    Discard,
    /// Kept in memory (tests).
    Memory(Vec<LogRow>),
    /// The SQLite log (the engine).
    Store(Box<Store>),
}

/// Counters for the meters (§12.2).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub applied: u64,
    pub dropped_stale: u64,
    pub snapshots: u64,
    /// Applied events per kind (`hvsim_events_applied_total{kind}`).
    pub by_kind: std::collections::BTreeMap<&'static str, u64>,
    /// Wall cost of applying each event, per kind (`hvsim_event_apply_seconds`).
    pub apply_seconds: std::collections::BTreeMap<&'static str, Histogram>,
    /// The last snapshot's wall cost and compressed size.
    pub last_snapshot_seconds: f64,
    pub last_snapshot_bytes: u64,
    /// Log rows pruned so far (§9.2).
    pub pruned_rows: u64,
}

/// What a restart did (§9.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Restored {
    pub snapshot_log_seq: u64,
    /// Tail rows replayed and verified (0 when the tail was migrated).
    pub replayed: u64,
    /// Set when the tail was written under another artifact and re-derived.
    pub migrated: Option<Migrated>,
}

/// What a restart across an artifact change did to the crash tail (§19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Migrated {
    /// Old tail rows replaced.
    pub superseded: u64,
    /// Commands from that tail re-applied at their logged times.
    pub commands: u64,
    /// Rows the re-derivation wrote in their place.
    pub rederived: u64,
}

/// `engine_meta` key: the digest of the artifact the log is being written under.
pub const ARTIFACT_DIGEST: &str = "artifact_digest";

/// Whether the store's recorded artifact differs from the loaded one. A store
/// from before the digest was recorded counts as changed (it is unknown which
/// artifact wrote it); an artifact with no digest (built in memory) never does.
fn artifact_changed(wrote: Option<&str>, loaded: Option<&str>) -> bool {
    match (wrote, loaded) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(a), Some(b)) => a != b,
    }
}

fn decode_snapshot(snap: &SnapshotRow) -> Result<World, SimError> {
    if snap.format != SNAPSHOT_FORMAT {
        return Err(SimError::Snapshot(format!(
            "snapshot format {} (this engine reads {SNAPSHOT_FORMAT})",
            snap.format
        )));
    }
    let json =
        zstd::decode_all(snap.state.as_slice()).map_err(|e| SimError::Snapshot(e.to_string()))?;
    let mut world: World =
        serde_json::from_slice(&json).map_err(|e| SimError::Snapshot(e.to_string()))?;
    world.reindex();
    Ok(world)
}

/// §9.3.2: replay `rows` onto `world`, verifying each re-derived result.
fn replay_verified(u: &Universe, mut world: World, rows: &[LogRow]) -> Result<World, SimError> {
    let mut max_seq = 0;
    for row in rows {
        let bad = |why: &str| SimError::ReplayMismatch {
            log_seq: row.log_seq,
            expected: row.payload.clone(),
            got: why.to_string(),
        };
        let logged: Value = serde_json::from_str(&row.payload).map_err(|e| bad(&e.to_string()))?;
        let input: EventBody =
            serde_json::from_value(logged["input"].clone()).map_err(|e| bad(&e.to_string()))?;
        if row.log_seq != world.next_log_seq() {
            return Err(bad("a gap in log_seq"));
        }
        let key = match world.take_by_seq(row.seq) {
            Some((key, body)) if body == input => key,
            Some(_) => return Err(bad("the pending event with this seq differs")),
            None if input.is_command() => SortKey {
                t_us: row.t_us,
                rank: input.kind().rank(),
                tie: input.tie(row.seq),
                seq: row.seq,
            },
            None => return Err(bad("a scheduled event that is not pending")),
        };
        let children = logged["children"].as_array().cloned().unwrap_or_default();
        if let Some(first) = children.first().and_then(|c| c["seq"].as_u64()) {
            world.set_next_seq(first);
        }
        let applied = world.apply(u, key, input);
        if applied.payload != logged {
            return Err(bad(&applied.payload.to_string()));
        }
        max_seq = children
            .iter()
            .filter_map(|c| c["seq"].as_u64())
            .fold(max_seq.max(row.seq), u64::max);
    }
    world.bump_next_seq_past(max_seq);
    Ok(world)
}

/// Rows written per transaction during a long drain.
const FLUSH_EVERY: usize = 5_000;

/// The simulation.
pub struct Sim {
    u: Arc<Universe>,
    world: World,
    sink: LogSink,
    policy: SnapshotPolicy,
    since_snapshot: u64,
    last_snapshot_wall: SimTime,
    stats: Stats,
    observer: Option<Observer>,
}

fn row_of(a: &Applied, wall: SimTime) -> LogRow {
    LogRow {
        log_seq: a.log_seq,
        seq: a.key.seq,
        t_us: a.key.t_us,
        kind: a.body.kind().as_str().to_string(),
        ship: a.body.ship().map(String::from),
        junction: a.body.junction().map(String::from),
        payload: a.payload.to_string(),
        wall_applied: iso::format(wall),
    }
}

impl Sim {
    /// A fresh world. With a [`LogSink::Store`], the store must be empty: it gets
    /// `engine_meta` and an initial snapshot (`log_seq` 0), so a restart always
    /// has a base to replay onto.
    ///
    /// `config` is a world seed (phantom traffic at the artifact's intensities)
    /// or a [`WorldConfig`]. Every junction's phantom process starts at sim-now.
    pub fn new(
        u: Arc<Universe>,
        config: impl Into<WorldConfig>,
        clock: SimClock,
        sink: LogSink,
        policy: SnapshotPolicy,
        wall: SimTime,
    ) -> Result<Self, SimError> {
        let config = config.into();
        let world_seed = config.world_seed;
        let mut world = World::new(config, clock);
        world.start_junctions(&u, clock.now(wall));
        let mut sim = Self {
            u,
            world,
            sink,
            policy,
            since_snapshot: 0,
            last_snapshot_wall: wall,
            stats: Stats::default(),
            observer: None,
        };
        let snap = sim.snapshot_row()?;
        if let LogSink::Store(store) = &mut sim.sink {
            if store.log_len()? > 0 || store.snapshot_count()? > 0 {
                return Err(SimError::Snapshot(
                    "the store already holds a world; use Sim::open".into(),
                ));
            }
            let tx = store.transaction()?;
            Store::set_meta(&tx, "world_seed", &world_seed.to_string())?;
            Store::set_meta(&tx, "created_wall", &iso::format(wall))?;
            if let Some(digest) = &sim.u.digest {
                Store::set_meta(&tx, ARTIFACT_DIGEST, digest)?;
            }
            Store::set_meta(&tx, "last_wall_seen", &iso::format(wall))?;
            Store::put_snapshot(&tx, &snap, &iso::format(wall))?;
            tx.commit()?;
        }
        Ok(sim)
    }

    /// Restart from a store (§9.3): load the newest snapshot taken against this
    /// artifact, replay the log after it in `log_seq` order — verifying every
    /// re-derived result against the logged one — and leave the backlog pending
    /// for the next drain.
    ///
    /// **An artifact change under a crash tail** (§19): the rows after the
    /// snapshot were written by the previous artifact, so re-deriving them with a
    /// new one may legitimately differ. When verified replay fails *and* the
    /// store's `artifact_digest` names a different artifact than `u`, the tail is
    /// migrated instead of refused: the snapshot is restored, the tail's
    /// **commands** are re-applied at their logged times, everything they cause
    /// is re-derived under the new artifact, and the old tail rows are replaced by
    /// the re-derived ones in one transaction, with a snapshot after them. With
    /// the same artifact a mismatch is still a determinism break and stops the
    /// start, as before.
    pub fn open(
        u: Arc<Universe>,
        store: Store,
        policy: SnapshotPolicy,
        wall: SimTime,
    ) -> Result<(Self, Restored), SimError> {
        let snap =
            store
                .latest_snapshot(&u.contract)?
                .ok_or_else(|| SimError::ArtifactMismatch {
                    artifact: u.contract.clone(),
                })?;
        let base = decode_snapshot(&snap)?;
        let rows = store.rows_after(snap.log_seq)?;
        let replayed = rows.len() as u64;
        let (world, migrated) = match replay_verified(&u, base.clone(), &rows) {
            Ok(world) => (world, None),
            Err(e @ SimError::ReplayMismatch { .. }) => {
                let wrote = store.meta(ARTIFACT_DIGEST)?;
                if !artifact_changed(wrote.as_deref(), u.digest.as_deref()) {
                    return Err(e);
                }
                (base, Some(rows))
            }
            Err(e) => return Err(e),
        };
        let mut sim = Self {
            u,
            world,
            sink: LogSink::Store(Box::new(store)),
            policy,
            since_snapshot: replayed,
            last_snapshot_wall: wall,
            stats: Stats::default(),
            observer: None,
        };
        let mut restored = Restored {
            snapshot_log_seq: snap.log_seq,
            replayed,
            migrated: None,
        };
        if let Some(tail) = migrated {
            restored.replayed = 0;
            restored.migrated = Some(sim.migrate_tail(snap.log_seq, &tail, wall)?);
        }
        sim.record_artifact()?;
        Ok((sim, restored))
    }

    /// Replace a tail written under another artifact (see [`Sim::open`]): re-apply
    /// its commands at their logged times onto the restored snapshot, drain to the
    /// tail's last instant under this artifact, and swap the rows atomically.
    fn migrate_tail(
        &mut self,
        snapshot_log_seq: u64,
        tail: &[LogRow],
        wall: SimTime,
    ) -> Result<Migrated, SimError> {
        let mut commands = 0;
        let mut until = self.world.last_applied_us.unwrap_or(i64::MIN);
        for row in tail {
            until = until.max(row.t_us);
            let logged: Value = serde_json::from_str(&row.payload)
                .map_err(|e| SimError::Snapshot(format!("tail log_seq {}: {e}", row.log_seq)))?;
            let input: EventBody = serde_json::from_value(logged["input"].clone())
                .map_err(|e| SimError::Snapshot(format!("tail log_seq {}: {e}", row.log_seq)))?;
            if input.is_command() {
                self.world.schedule(SimTime(row.t_us), input);
                commands += 1;
            }
        }
        // Re-derive into memory first, so the store never holds a half-swapped log.
        let store = std::mem::replace(&mut self.sink, LogSink::Memory(Vec::new()));
        let drained = self.drain_until(SimTime(until), wall);
        let LogSink::Memory(fresh) = std::mem::replace(&mut self.sink, store) else {
            unreachable!("the sink was memory for the re-derivation");
        };
        drained?;
        let snap = self.snapshot_row()?;
        let LogSink::Store(store) = &mut self.sink else {
            unreachable!("Sim::open always has a store");
        };
        let tx = store.transaction()?;
        let superseded = Store::truncate_after(&tx, snapshot_log_seq)?;
        for row in &fresh {
            Store::append(&tx, row)?;
        }
        Store::put_snapshot(&tx, &snap, &iso::format(wall))?;
        tx.commit()?;
        self.since_snapshot = 0;
        self.last_snapshot_wall = wall;
        Ok(Migrated {
            superseded,
            commands,
            rederived: fresh.len() as u64,
        })
    }

    /// Record which artifact this world now runs on (`engine_meta.artifact_digest`).
    fn record_artifact(&mut self) -> Result<(), SimError> {
        let Some(digest) = self.u.digest.clone() else {
            return Ok(());
        };
        if let LogSink::Store(store) = &mut self.sink {
            let tx = store.transaction()?;
            Store::set_meta(&tx, ARTIFACT_DIGEST, &digest)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// The world as the newest snapshot taken against `u`'s contract holds it,
    /// **without** replaying the log after it — what a deploy gate inspects
    /// before a new artifact is swapped in (the old engine is still writing; the
    /// new one starts from the snapshot its predecessor takes on shutdown).
    pub fn latest_snapshot_world(u: &Universe, store: &Store) -> Result<World, SimError> {
        let snap =
            store
                .latest_snapshot(&u.contract)?
                .ok_or_else(|| SimError::ArtifactMismatch {
                    artifact: u.contract.clone(),
                })?;
        decode_snapshot(&snap)
    }

    pub fn universe(&self) -> &Universe {
        &self.u
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    /// Watch every event applied from now on (the feed). Replaces any observer.
    pub fn set_observer(&mut self, observer: Observer) {
        self.observer = Some(observer);
    }

    pub fn snapshot_policy(&self) -> &SnapshotPolicy {
        &self.policy
    }

    pub fn set_snapshot_policy(&mut self, policy: SnapshotPolicy) {
        self.policy = policy;
    }

    /// Sim time at the wall instant `wall`.
    pub fn now(&self, wall: SimTime) -> SimTime {
        self.world.clock.now(wall)
    }

    /// The head of the pending queue.
    pub fn next_due(&self) -> Option<SimTime> {
        self.world.next_due()
    }

    /// Events due at `now` and not yet applied (the backlog, §9.3).
    pub fn backlog(&self, now: SimTime) -> usize {
        self.world
            .pending()
            .take_while(|(k, _)| k.t_us <= now.0)
            .count()
    }

    /// The in-memory log ([`LogSink::Memory`] only).
    pub fn memory_log(&self) -> &[LogRow] {
        match &self.sink {
            LogSink::Memory(rows) => rows,
            _ => &[],
        }
    }

    /// Take the in-memory log so far, leaving it empty ([`LogSink::Memory`] only)
    /// — for a long run that consumes rows as it goes.
    pub fn take_memory_log(&mut self) -> Vec<LogRow> {
        match &mut self.sink {
            LogSink::Memory(rows) => std::mem::take(rows),
            _ => Vec::new(),
        }
    }

    pub fn store(&self) -> Option<&Store> {
        match &self.sink {
            LogSink::Store(s) => Some(s),
            _ => None,
        }
    }

    /// Validate a command at receipt, stamp it `t = now`, push it and drain to
    /// now. Returns the `log_seq` it was applied at.
    pub fn submit(&mut self, cmd: Command, wall: SimTime) -> Result<u64, SimError> {
        let now = self.now(wall);
        let body = match cmd {
            Command::Reserved(kind) => return Err(SimError::NotBuilt(kind)),
            Command::FileRoute { doc } => {
                let parsed =
                    FiledDoc::from_json(&doc).map_err(|e| SimError::Rejected(e.to_string()))?;
                let first = match &parsed {
                    FiledDoc::OneShot(r) => r.clone(),
                    FiledDoc::Repeating(rep) => repeat::cycle_route(rep, 0, rep.start_at),
                };
                let route =
                    route_for(&self.u, &first).map_err(|e| SimError::Rejected(e.to_string()))?;
                compile_route(&route, &self.u).map_err(|e| SimError::Rejected(e.to_string()))?;
                EventBody::RouteFiled {
                    ship: parsed.ship().to_string(),
                    doc,
                    source: Source::Command,
                }
            }
            Command::AbortRoute { ship } => {
                if crate::synthetic::effective_ship(&self.u, &ship).is_none() {
                    return Err(SimError::Rejected(format!(
                        "no ship with transponder {ship:?}"
                    )));
                }
                EventBody::RouteAborted { ship }
            }
            Command::SetPhantomScale { factor } => {
                if !factor.is_finite() || factor < 0.0 {
                    return Err(SimError::Rejected(format!(
                        "phantom scale must be >= 0, got {factor}"
                    )));
                }
                EventBody::PhantomScaleSet { factor }
            }
            Command::SetClock { rate, jump_to } => {
                if !rate.is_finite() || rate < 0.0 {
                    return Err(SimError::Rejected(format!("rate must be >= 0, got {rate}")));
                }
                if jump_to.is_some_and(|j| j < now) {
                    return Err(SimError::Rejected(
                        "the clock only moves forward (§11)".into(),
                    ));
                }
                EventBody::ClockSet {
                    rate,
                    jump_to_us: jump_to.map(|j| j.0),
                    wall_us: wall.0,
                }
            }
        };
        let seq = self.world.schedule(now, body);
        // A jump moves now forward; drain to wherever the clock says now *after*
        // the command, so the skipped interval is worked through before return.
        let mut applied_at = None;
        loop {
            let target = self.now(wall);
            self.drain_inner(target, wall, Some((seq, &mut applied_at)))?;
            if self.now(wall) == target {
                break;
            }
        }
        applied_at.ok_or_else(|| SimError::Rejected("the command was dropped".into()))
    }

    /// Apply every event due at or before `now`, in sort-key order (§2.2), and
    /// persist them. Returns how many were applied.
    pub fn drain_until(&mut self, now: SimTime, wall: SimTime) -> Result<usize, SimError> {
        self.drain_inner(now, wall, None)
    }

    fn drain_inner(
        &mut self,
        now: SimTime,
        wall: SimTime,
        mut watch: Option<(u64, &mut Option<u64>)>,
    ) -> Result<usize, SimError> {
        let mut rows: Vec<LogRow> = Vec::new();
        let mut applied = 0;
        while let Some((key, body)) = self.world.pop_due(now) {
            if self.world.is_stale(&key, &body) {
                self.stats.dropped_stale += 1;
                continue;
            }
            let seq = key.seq;
            let started = std::time::Instant::now();
            let a = self.world.apply(&self.u, key, body);
            let cost = started.elapsed().as_secs_f64();
            let kind = a.body.kind().as_str();
            self.stats
                .apply_seconds
                .entry(kind)
                .or_default()
                .observe(cost);
            if let Some(observe) = self.observer.as_mut() {
                observe(&a, &self.world, &self.u);
            }
            if let Some((want, out)) = watch.as_mut()
                && *want == seq
            {
                **out = Some(a.log_seq);
            }
            applied += 1;
            self.stats.applied += 1;
            *self.stats.by_kind.entry(kind).or_insert(0) += 1;
            self.since_snapshot += 1;
            match &mut self.sink {
                LogSink::Discard => {}
                LogSink::Memory(log) => log.push(row_of(&a, wall)),
                LogSink::Store(_) => rows.push(row_of(&a, wall)),
            }
            let snapshot_due = self.since_snapshot >= self.policy.every_events;
            if snapshot_due || rows.len() >= FLUSH_EVERY {
                self.flush(&mut rows, wall, snapshot_due)?;
            }
        }
        let wall_due = wall - self.last_snapshot_wall >= self.policy.every_wall;
        self.flush(&mut rows, wall, wall_due && self.since_snapshot > 0)?;
        Ok(applied)
    }

    /// Write buffered log rows — and, if asked, a snapshot of the world after
    /// them — in one transaction, so a snapshot never names a log_seq that is not
    /// on disk (§9.2).
    fn flush(
        &mut self,
        rows: &mut Vec<LogRow>,
        wall: SimTime,
        snapshot: bool,
    ) -> Result<(), SimError> {
        let started = std::time::Instant::now();
        let snap = if snapshot && matches!(self.sink, LogSink::Store(_)) {
            Some(self.snapshot_row()?)
        } else {
            None
        };
        let prune_before = self
            .policy
            .retain
            .zip(self.world.last_applied_us)
            .map(|(keep, last)| last - keep.0);
        if snapshot {
            self.since_snapshot = 0;
            self.last_snapshot_wall = wall;
        }
        let LogSink::Store(store) = &mut self.sink else {
            return Ok(());
        };
        if rows.is_empty() && snap.is_none() {
            return Ok(());
        }
        let tx = store.transaction()?;
        for row in rows.iter() {
            Store::append(&tx, row)?;
        }
        let mut pruned = 0;
        if let Some(snap) = &snap {
            Store::put_snapshot(&tx, snap, &iso::format(wall))?;
            if let Some(before) = prune_before {
                pruned = Store::prune(&tx, before)?;
            }
        }
        Store::set_meta(&tx, "last_wall_seen", &iso::format(wall))?;
        tx.commit()?;
        rows.clear();
        if let Some(snap) = &snap {
            self.stats.snapshots += 1;
            self.stats.last_snapshot_bytes = snap.state.len() as u64;
            self.stats.last_snapshot_seconds = started.elapsed().as_secs_f64();
            self.stats.pruned_rows += pruned;
        }
        Ok(())
    }

    fn snapshot_row(&self) -> Result<SnapshotRow, SimError> {
        let json =
            serde_json::to_vec(&self.world).map_err(|e| SimError::Snapshot(e.to_string()))?;
        let state =
            zstd::encode_all(json.as_slice(), 3).map_err(|e| SimError::Snapshot(e.to_string()))?;
        Ok(SnapshotRow {
            log_seq: self.world.last_log_seq(),
            t_us: self.world.last_applied_us.unwrap_or(0),
            format: SNAPSHOT_FORMAT,
            artifact_version: self.u.contract.clone(),
            world_seed: self.world.world_seed,
            state,
        })
    }

    /// Take a snapshot now (clean shutdown, §9.2).
    pub fn snapshot(&mut self, wall: SimTime) -> Result<(), SimError> {
        self.flush(&mut Vec::new(), wall, true)
    }

    /// The junction `ship` is queued at and its 1-based position, now (§6.5).
    pub fn queue_position(&self, ship: &str) -> Option<(&str, usize)> {
        self.world.queue_position(ship)
    }

    /// A junction's live state.
    pub fn junction(&self, id: &str) -> Option<&JunctionState> {
        self.world.junctions.get(id)
    }

    /// Where `ship` is at `when`, with sim-now taken from the clock at `wall`.
    /// `None` for a ship that has never had a route (no known location).
    pub fn state_at(&self, ship: &str, when: SimTime, wall: SimTime) -> Option<ShipState> {
        let route = self.world.ships.get(ship)?.route.as_ref()?;
        Some(evaluate_route(&self.u, route, when, self.now(wall)))
    }
}
