//! The HTTP request and response shapes — the committed contract's
//! (`contracts/engine-openapi.json`), field for field and in the same order.
//!
//! Until cutover (slice 11) the contract is generated from the Python engine,
//! which is frozen; these types conform to it, and `tests/contract.rs` validates
//! every response the Rust service gives against the contract's own schemas. The
//! Rust-only surface (the feed, the dev knobs) is in `contracts/engine-feed.json`,
//! generated from [`crate::feed`] and [`crate::dev`].

use serde::{Deserialize, Serialize};

pub use crate::wire::{AccelOut, PositionOut, Vector3, VelocityOut};

// -- requests ------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ClockUpdate {
    pub rate: Option<f64>,
    pub jump_to: Option<String>,
    pub advance_seconds: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FiledLegIn {
    pub mode: String,
    pub to_system: String,
    #[serde(default)]
    pub to_body: Option<String>,
    #[serde(default)]
    pub layover_s: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct FiledOriginIn {
    pub system: String,
    pub body: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct LayoverRangeIn {
    pub min_s: f64,
    pub max_s: f64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CycleRuleIn {
    pub every: i64,
    pub stop: i64,
    pub layover_s: f64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RepeatIn {
    #[serde(default)]
    pub layovers: Vec<LayoverRangeIn>,
    #[serde(default)]
    pub cycles: Option<i64>,
    #[serde(default)]
    pub seed: i64,
    #[serde(default)]
    pub rules: Vec<CycleRuleIn>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FiledRouteIn {
    pub ship: String,
    pub origin: FiledOriginIn,
    pub legs: Vec<FiledLegIn>,
    #[serde(default)]
    pub depart_at: Option<String>,
    #[serde(default)]
    pub repeat: Option<RepeatIn>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PlanWaypoint {
    pub system: String,
    pub body: String,
    #[serde(default)]
    pub layover_s: f64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PlanRequest {
    pub ship: String,
    pub origin: FiledOriginIn,
    pub waypoints: Vec<PlanWaypoint>,
    #[serde(default)]
    pub depart_at: Option<String>,
}

// -- responses -----------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct HealthOut {
    pub status: &'static str,
    /// Rust-only (spec §9.3): the drain is working through a backlog.
    pub catching_up: bool,
    /// Rust-only: events due and not yet applied.
    pub backlog: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct BandOut {
    pub order: i64,
    pub name: Option<String>,
    pub velocity_multiplier: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct StateOut {
    pub when: String,
    pub phase: &'static str,
    pub segment_seq: Option<u32>,
    pub position: PositionOut,
    pub velocity: VelocityOut,
    pub eta: Option<String>,
    pub percent_complete: Option<f64>,
    pub destination: Option<String>,
    pub distance_to_destination_km: Option<f64>,
    pub distance_from_origin_km: Option<f64>,
    pub acceleration: Option<AccelOut>,
    pub subjective_time_delta_s: Option<f64>,
    pub system: Option<String>,
    pub frame: &'static str,
    pub transponder: Option<String>,
    pub queue_position: Option<usize>,
    pub cycle: Option<u64>,
    pub cycles: Option<u64>,
    pub band: Option<BandOut>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SegmentOut {
    pub seq: u32,
    pub kind: &'static str,
    pub t_start: String,
    pub t_end: String,
    pub duration_seconds: f64,
    pub duration_human: String,
    pub body: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RouteOut {
    pub transponder: String,
    pub status: &'static str,
    pub origin: FiledOriginIn,
    pub depart_at: String,
    pub arrival: String,
    pub total_duration_seconds: f64,
    pub total_duration_human: String,
    pub segments: Vec<SegmentOut>,
    pub cycle: Option<u64>,
    pub cycles: Option<u64>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PlanOut {
    /// The `hvsim.filed-route/v1` document, verbatim: POST it to `/fleet/routes`.
    pub filed: serde_json::Value,
    pub route: RouteOut,
}

#[derive(Clone, Debug, Serialize)]
pub struct FleetEntry {
    pub transponder: String,
    pub ship: String,
    pub phase: &'static str,
    pub system: Option<String>,
    pub eta: Option<String>,
    pub percent_complete: Option<f64>,
    pub queue_position: Option<usize>,
    pub filed_at: Option<String>,
    pub cycle: Option<u64>,
    pub cycles: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FleetOut {
    pub when: String,
    pub ships: Vec<FleetEntry>,
}

#[derive(Clone, Debug, Serialize)]
pub struct JunctionQueueEntry {
    pub transponder: Option<String>,
    pub position: usize,
    pub mass_tons: f64,
    /// A forecast (spec §10.4): the transit instant if nothing changes ahead.
    pub transit_eta: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct JunctionQueue {
    pub junction_id: String,
    pub when: String,
    pub traffic_intensity: Option<f64>,
    pub entries: Vec<JunctionQueueEntry>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SystemCoords {
    pub x_ly: f64,
    pub y_ly: f64,
    pub z_ly: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct SystemOut {
    pub id: String,
    pub name: String,
    pub star_nation_id: Option<String>,
    pub is_binary: bool,
    pub distance_ly: Option<f64>,
    pub coordinates: Option<SystemCoords>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BinaryOut {
    pub system_id: String,
    pub eccentricity: Option<f64>,
    pub barycenter_a_lmin: Option<f64>,
    pub barycenter_b_lmin: Option<f64>,
    pub separation_periastron_lmin: Option<f64>,
    pub separation_apastron_lmin: Option<f64>,
    pub orbital_period_days: Option<f64>,
    pub canon: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct JunctionOut {
    pub id: String,
    pub name: String,
    pub host_system_id: Option<String>,
    pub traffic_intensity: Option<f64>,
    pub nexus_dist_lmin: Option<f64>,
    pub nexus_bearing_deg: Option<f64>,
    pub canon: i64,
    pub nexus_position: Option<PositionOut>,
}

#[derive(Clone, Debug, Serialize)]
pub struct WormholeLinkOut {
    pub id: String,
    pub junction_id: Option<String>,
    pub from_system_id: String,
    pub to_system_id: Option<String>,
    pub to_terminus_name: Option<String>,
    pub distance_ly: Option<f64>,
    pub transit: Option<String>,
    pub discovered_pd: Option<i64>,
    pub canon: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct BodyOut {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub body_type: Option<String>,
    pub parent_star_id: Option<String>,
    pub position: PositionOut,
}

#[derive(Clone, Debug, Serialize)]
pub struct DistanceOut {
    pub from: String,
    pub to: String,
    pub distance_ly: Option<f64>,
    pub method: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct AbortOut {
    pub transponder: String,
    pub status: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct StarOut {
    pub id: String,
    pub name: Option<String>,
    pub role: Option<String>,
    pub spectral_type: Option<String>,
    pub mass_solar: Option<f64>,
    pub hyper_limit_lmin: Option<f64>,
    pub position: Option<PositionOut>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SystemDetail {
    pub id: String,
    pub name: String,
    pub star_nation_id: Option<String>,
    pub is_binary: bool,
    pub distance_ly: Option<f64>,
    pub coordinates: Option<SystemCoords>,
    pub primary_hyper_limit_lmin: Option<f64>,
    pub primary_hyper_limit_au: Option<f64>,
    pub stars: Vec<StarOut>,
    pub binary: Option<BinaryOut>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PlaceOut {
    pub id: String,
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub place_type: Option<String>,
    pub rides_on_body_id: Option<String>,
    pub position: Option<PositionOut>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NationOut {
    pub id: String,
    pub code: i64,
    pub name: String,
    pub short_name: String,
    pub color: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ShipCatalogEntry {
    pub transponder: String,
    pub name: String,
    pub nation_code: String,
    pub ship_class: Option<String>,
    pub military: bool,
    pub under_way: bool,
    pub location_system: Option<String>,
    pub location_body: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ClockOut {
    pub now: String,
    pub rate: f64,
    pub sim_epoch: String,
    pub real_epoch: String,
    pub dev_controls_enabled: bool,
}
