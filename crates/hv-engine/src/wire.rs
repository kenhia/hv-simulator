//! What the engine puts on the wire: times, units, and the §10.1 segment shape.
//!
//! The shapes here are part of the HTTP contract (`contracts/engine-openapi.json`,
//! generated from these types by `hv-engine contract`). Internally everything is SI
//! (m, s); this module is the one place that converts to km/AU, km/s + c and g,
//! and formats instants the way the Python API does.

use hv_core::id::{BodyId, SystemId, Transponder};
use hv_core::segment::{FrameKind, Segment, SegmentData, SegmentKind};
use hv_core::time::{SimTime, US_PER_S, round_half_even};
use hv_core::units::{AU_M, KM_M, SPEED_OF_LIGHT, STANDARD_GRAVITY};
use hv_sim::world::{ActiveRoute, ShipRecord, ShipStatus};
use hv_universe::Universe;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

/// An instant as the Python API writes it (pydantic): UTC with `Z`, and a
/// microsecond field only when it is non-zero.
pub fn time(t: SimTime) -> String {
    let iso = hv_sim::iso::format(t);
    match iso.strip_suffix("+00:00") {
        Some(base) => format!("{base}Z"),
        None => iso,
    }
}

/// Parse a request instant: ISO-8601 with an offset, `Z`, or naive (UTC).
pub fn parse_time(s: &str) -> crate::engine::ApiResult<SimTime> {
    hv_sim::iso::parse(s).map_err(|e| crate::engine::ApiError::Unprocessable(e.to_string()))
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Vector3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

fn scaled(v: [f64; 3], by: f64) -> Vector3 {
    Vector3 {
        x: v[0] / by,
        y: v[1] / by,
        z: v[2] / by,
    }
}

fn norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct PositionOut {
    pub km: Vector3,
    pub au: Vector3,
    pub distance_from_sun_km: f64,
    pub distance_from_sun_au: f64,
}

pub fn position(m: [f64; 3]) -> PositionOut {
    let r = norm(m);
    PositionOut {
        km: scaled(m, KM_M),
        au: scaled(m, AU_M),
        distance_from_sun_km: r / KM_M,
        distance_from_sun_au: r / AU_M,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct VelocityOut {
    pub km_s: Vector3,
    pub speed_km_s: f64,
    pub fraction_c: f64,
}

pub fn velocity(m_s: [f64; 3]) -> VelocityOut {
    let speed = norm(m_s);
    VelocityOut {
        km_s: scaled(m_s, KM_M),
        speed_km_s: speed / KM_M,
        fraction_c: speed / SPEED_OF_LIGHT,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct AccelOut {
    pub m_s2: f64,
    pub km_s2: f64,
    pub g: f64,
}

pub fn accel(m_s2: f64) -> AccelOut {
    AccelOut {
        m_s2,
        km_s2: m_s2 / KM_M,
        g: m_s2 / STANDARD_GRAVITY,
    }
}

/// `1d 9h 31m`, `6h 0m`, `45s` — Python's `human_duration`, including its
/// round-half-to-even.
pub fn human_duration(seconds: f64) -> String {
    let total = round_half_even(seconds) as i64;
    if total < 60 {
        return format!("{total}s");
    }
    let (days, rem) = (total / 86_400, total % 86_400);
    let (hours, rem) = (rem / 3_600, rem % 3_600);
    let minutes = rem / 60;
    let mut parts = Vec::new();
    if days != 0 {
        parts.push(format!("{days}d"));
    }
    if days != 0 || hours != 0 {
        parts.push(format!("{hours}h"));
    }
    parts.push(format!("{minutes}m"));
    parts.join(" ")
}

/// Seconds between two instants.
pub fn secs(from: SimTime, to: SimTime) -> f64 {
    (to.0 - from.0) as f64 / US_PER_S as f64
}

// -- §10.1: segments, committed / open / forecast -----------------------------------

/// Whether a segment is fact, a queue being waited in, or an estimate (§10.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SegmentStatus {
    Committed,
    /// The queue segment the ship is waiting in or bound for: no `t_end`.
    Open,
    Forecast,
}

/// What a forecast segment assumed (§10.1).
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct WireForecast {
    pub as_of: String,
    pub as_of_us: i64,
    /// The first uncleared junction, whose assumed wait shifted this segment.
    pub basis_junction: String,
    pub assumed_wait_s: f64,
}

/// One segment on the wire (§10.1). Times are ISO strings **and** `*_us`
/// integers; the integer is authoritative.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct WireSegment {
    pub seq: u32,
    pub kind: SegmentKind,
    pub status: SegmentStatus,
    pub t_start: String,
    pub t_start_us: i64,
    pub t_end: Option<String>,
    pub t_end_us: Option<i64>,
    /// `heliocentric` (in `system`'s frame) or `galactic`.
    pub frame: FrameKind,
    pub system: Option<String>,
    /// The kind's closed-form parameters (spec §15.8): vectors are `[x, y, z]`
    /// metres in the segment's frame (a hyper cruise's in apparent units), times
    /// `i64` µs. A client evaluates these; it never invents them.
    #[schemars(schema_with = "crate::openapi::motion_schema")]
    pub motion: Value,
    pub forecast: Option<WireForecast>,
}

/// The frame and system a segment reports in.
pub fn segment_frame(seg: &Segment) -> (FrameKind, Option<&SystemId>) {
    use FrameKind::{Galactic, Heliocentric};
    match &seg.data {
        SegmentData::Transit { system, .. } | SegmentData::Layover { system, .. } => {
            (Heliocentric, Some(system))
        }
        SegmentData::HyperCruise { .. } => (Galactic, None),
        SegmentData::WormholeQueue { from_system, .. } => (Heliocentric, Some(from_system)),
        SegmentData::WormholeTransit { to_system, .. } => (Heliocentric, Some(to_system)),
    }
}

fn motion(data: &SegmentData) -> Value {
    let mut v = serde_json::to_value(data).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut v {
        m.remove("kind");
    }
    v
}

/// Every segment of `route`, in order: committed, at most one open, forecast.
pub fn segments(route: &ActiveRoute) -> Vec<WireSegment> {
    let basis = route.forecasts.first().map(|f| WireForecast {
        as_of: time(route.forecast_as_of),
        as_of_us: route.forecast_as_of.micros(),
        basis_junction: f.junction.to_string(),
        assumed_wait_s: f.wait_s(),
    });
    route
        .compiled
        .segments
        .iter()
        .enumerate()
        .map(|(i, seg)| {
            let status = match route.open {
                Some(o) if i == o => SegmentStatus::Open,
                Some(o) if i > o => SegmentStatus::Forecast,
                _ => SegmentStatus::Committed,
            };
            let (frame, system) = segment_frame(seg);
            WireSegment {
                seq: seg.seq,
                kind: seg.kind(),
                status,
                t_start: time(seg.t_start),
                t_start_us: seg.t_start.0,
                t_end: seg.t_end.map(time),
                t_end_us: seg.t_end.map(|t| t.0),
                frame,
                system: system.map(SystemId::to_string),
                motion: motion(&seg.data),
                forecast: (status == SegmentStatus::Forecast)
                    .then(|| basis.clone())
                    .flatten(),
            }
        })
        .collect()
}

/// A ship's world state, as the feed names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WireShipState {
    Idle,
    Underway,
    Queued,
    Engaged,
    /// Aborted: holding where the route was cut (§5.4).
    Held,
}

/// A route payload (§10.1): `{transponder, route_gen, segments}`, plus the
/// ship's state and the repeating-route cycle, and the route-level facts a board
/// shows (name, ends, departure and arrival) so a client derives none of them.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct WireRoute {
    pub transponder: String,
    /// The ship's name (a synthetic hull's template name).
    pub name: String,
    pub route_gen: u64,
    pub state: WireShipState,
    /// Where the route starts: the ship sits at this body before departure.
    pub origin_system: String,
    pub origin_body: String,
    /// Where it ends. `final_body` is null for a route that ends at a hyper limit
    /// or a terminus; the ship then holds where its last segment leaves it.
    pub final_system: String,
    pub final_body: Option<String>,
    pub depart_us: i64,
    /// The last segment's end: a forecast when the route has an open queue.
    pub arrival_us: i64,
    /// When the route was filed (the board's `filed_at`), µs.
    pub filed_us: Option<i64>,
    /// 1-based cycle of a repeating route, out of `cycles` (null = forever).
    pub cycle: Option<u64>,
    pub cycles: Option<u64>,
    /// When the route was cut by an abort, µs; the ship holds after it.
    pub held_us: Option<i64>,
    pub segments: Vec<WireSegment>,
}

pub fn route_payload(u: &Universe, transponder: &Transponder, rec: &ShipRecord) -> WireRoute {
    let route = rec.route.as_ref();
    let compiled = route.map(|r| &r.compiled);
    let held = route.and_then(|r| r.held.as_ref()).map(|h| h.since);
    let state = match (held, rec.status) {
        (Some(_), _) => WireShipState::Held,
        (None, ShipStatus::Idle) => WireShipState::Idle,
        (None, ShipStatus::Underway) => WireShipState::Underway,
        (None, ShipStatus::Queued) => WireShipState::Queued,
        (None, ShipStatus::Engaged) => WireShipState::Engaged,
    };
    WireRoute {
        transponder: transponder.to_string(),
        name: hv_sim::synthetic::effective_ship(u, transponder)
            .map_or_else(|| transponder.to_string(), |e| e.name.clone()),
        route_gen: rec.route_gen,
        state,
        origin_system: compiled
            .map(|c| c.origin_system.to_string())
            .unwrap_or_default(),
        origin_body: compiled
            .map(|c| c.origin_body.to_string())
            .unwrap_or_default(),
        final_system: compiled
            .map(|c| c.final_system.to_string())
            .unwrap_or_default(),
        final_body: compiled.and_then(|c| c.final_body.as_ref().map(BodyId::to_string)),
        depart_us: compiled.map_or(0, |c| c.depart_at.0),
        arrival_us: compiled.map_or(0, |c| c.arrival().0),
        filed_us: rec.filed.map(SimTime::micros),
        cycle: route.and_then(|r| r.cycle).map(|c| c + 1),
        cycles: route.and_then(|r| r.cycles),
        held_us: held.map(SimTime::micros),
        segments: route.map(segments).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_match_pydantic() {
        assert_eq!(time(SimTime(1_796_083_200_000_000)), "2026-12-01T00:00:00Z");
        assert_eq!(
            time(SimTime(1_796_083_200_000_001)),
            "2026-12-01T00:00:00.000001Z"
        );
        assert_eq!(
            parse_time("2026-12-01T00:00:00Z").unwrap(),
            SimTime(1_796_083_200_000_000)
        );
    }

    #[test]
    fn durations_match_python() {
        assert_eq!(human_duration(45.0), "45s");
        // round(59.5) == 60 (half to even), so a minute.
        assert_eq!(human_duration(59.5), "1m");
        assert_eq!(human_duration(58.5), "58s");
        assert_eq!(human_duration(6.0 * 3600.0), "6h 0m");
        assert_eq!(
            human_duration(86_400.0 + 9.0 * 3600.0 + 31.0 * 60.0),
            "1d 9h 31m"
        );
        assert_eq!(human_duration(86_400.0), "1d 0h 0m");
    }
}
