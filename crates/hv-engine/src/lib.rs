//! hv-engine — the Honorverse simulator's engine service (spec slice 10).
//!
//! One process: the universe artifact loaded once ([`hv_universe`]), one
//! simulation drained to sim-now by a background task ([`hv_sim::runner`]), and
//! an axum server answering:
//!
//! - the HTTP contract (`contracts/engine-openapi.json`), generated from this
//!   crate's types ([`openapi`]; [`api`], [`engine`]);
//! - `GET /feed`, the push feed of §10: a snapshot of every ship's segments on
//!   connect, then one message per applied event ([`feed`]);
//! - the §12 knobs (`PUT /clock`, `POST /dev/phantom-scale`, `POST|DELETE
//!   /dev/synthetic`, dev-gated) and meters (`GET /metrics`, [`metrics`]).
//!
//! The feed and the dev knobs are in the same document; `hv-engine contract`
//! writes it ([`openapi`]).

#![forbid(unsafe_code)]

pub mod api;
pub mod dev;
pub mod engine;
pub mod feed;
pub mod http;
pub mod metrics;
pub mod openapi;
pub mod wire;

pub use engine::{ApiError, Config, Engine, Started};
