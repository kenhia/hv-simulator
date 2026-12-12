//! hv-core — the pure maths under the Honorverse simulator.
//!
//! Ported from the Python engine's pure modules (`kinematics`, `ephemeris`,
//! `api/units.py`, `clock`, `rng`, the segment model in `des/model.py`; deleted at
//! the Sprint 057 cutover, tag `python-engine-final`) and held to the golden-state
//! file (`crates/hv-sim/tests/golden/parity.json`), whose exact cases are still the
//! Python engine's values.
//!
//! Rules this crate keeps, because the UI will build it for `wasm32` and the
//! simulation must be deterministic:
//!
//! - **no I/O, no threads, no system clock** — "now" is always an argument;
//! - **no hash maps** — ordered containers only, so iteration is reproducible;
//! - **SI `f64` internally**, human units only through the [`units`] newtypes;
//! - **time is [`SimTime`]**, an `i64` count of microseconds (spec §2.1).

#![forbid(unsafe_code)]

pub mod clock;
pub mod id;
pub mod kepler;
pub mod kinematics;
pub mod rng;
pub mod segment;
pub mod time;
pub mod units;
pub mod vec;

pub use id::{BodyId, BodyRef, JunctionId, SystemId, Transponder};
pub use time::{SimDuration, SimTime};
pub use vec::{Frame, Galactic, Heliocentric, Vec3};
