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
//! - [`store`] is the SQLite event log + snapshots, and [`Sim::open`] the
//!   restart that replays the log, verifying every result;
//! - [`runner`] is the background task that drains to now.
//!
//! What this slice does **not** build: the live junction queue (`comm_arrival`,
//! `transit_start`, `junction_free`, phantom traffic — slice 9) and the reserved
//! military/combat kinds (§7). A ship that reaches a junction waits in its open
//! queue segment.

#![forbid(unsafe_code)]

pub mod compile;
pub mod doc;
pub mod event;
pub mod find;
pub mod iso;
pub mod repeat;
pub mod runner;
pub mod sim;
pub mod store;
pub mod world;

pub use compile::{CompileError, CompiledRoute, Mode, Route, RouteLeg, ShipSpec, compile_route};
pub use event::{EventBody, EventKind, SortKey, Source, TieKey};
pub use find::{RouteGraph, plan_route, plan_route_multi};
pub use sim::{Command, LogSink, Sim, SimError, SnapshotPolicy};
pub use world::{ShipState, ShipStatus, World};
