//! hv-sim — the Honorverse simulator's route compiler, route finder, and global
//! event queue with its persistent log.
//!
//! - [`compile`] turns a filed route into closed-form segments (a port of
//!   `hvsim.route.plan`, bit-identical on junction-free routes);
//! - [`find`] picks a route's topology on a sparse graph (a port of
//!   `hvsim.route.find`/`graph`);
//! - [`event`], [`world`] and [`sim`] are the event model of
//!   `docs/design/event-model-and-junction-queue.md` §2–§5, §8, §9: one global,
//!   time-ordered queue, drained up to sim-now; commands applied through it; a
//!   route committed up to its first uncleared junction with the rest forecast;
//!   repeating routes as the first policy;
//! - [`junction`] is the live junction queue of §6 (slice 9): a ship takes its
//!   place at comm-range arrival (closed form on its run-out), the junction serves
//!   strict FIFO one transit per `interval(M)`, each transit recompiles the ship's
//!   route from the far side, and every junction runs its own seeded phantom
//!   arrival process (M/D/1 calibrated to `traffic_intensity`) into the same queue;
//! - [`store`] is the SQLite event log + snapshots, and [`Sim::open`] the
//!   restart that replays the log, verifying every result;
//! - [`runner`] is the background task that drains to now.
//!
//! What is **not** built: the reserved military/combat kinds (§7 —
//! `junction_order`, `priority_claim`, `engaged`), refused as the API's 501.

#![forbid(unsafe_code)]

pub mod compile;
pub mod doc;
pub mod event;
pub mod find;
pub mod golden;
pub mod iso;
pub mod junction;
pub mod repeat;
pub mod result;
pub mod runner;
pub mod sim;
pub mod store;
pub mod synthetic;
pub mod world;

pub use compile::{
    CompileError, CompiledRoute, Mode, QueueAt, QueueEnd, QueueMark, Route, RouteLeg, ShipSpec,
    comm_crossing, compile_route, compile_route_with,
};
pub use event::{EventBody, EventKind, SortKey, Source, TieKey};
pub use find::{RouteGraph, plan_route, plan_route_multi};
pub use junction::{Entrant, JunctionState, QueueEntry};
pub use result::{EventResult, LogPayload};
pub use sim::{
    ARTIFACT_DIGEST, Command, LogSink, Migrated, Observer, Restored, Sim, SimError, SnapshotPolicy,
    Stats,
};
pub use world::{ShipState, ShipStatus, World, WorldConfig};
