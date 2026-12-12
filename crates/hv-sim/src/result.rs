//! What applying an event did: the log payload's `result` and `children`
//! (spec §9.1), as types.
//!
//! The log row's payload is `{"input", "result", "children"}`. `input` is the
//! [`EventBody`]; this module is the other two. The JSON each type writes is
//! the log's stored format: a restart re-derives every result and compares it
//! with the logged one, so a field renamed here is a replay mismatch on every
//! existing database. `tests/compat.rs` holds the format to a database written
//! before these types existed.
//!
//! Times are [`SimTime`] under their logged `*_us` names (a `SimTime`
//! serialises as its integer microsecond count).

use std::collections::BTreeMap;

use hv_core::id::JunctionId;
use hv_core::time::SimTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::event::{EventBody, EventKind};
use crate::junction::Entrant;
use crate::world::Hold;

/// Why an event changed nothing. It is still logged: it was applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Noop {
    #[serde(rename = "unknown ship")]
    UnknownShip,
    #[serde(rename = "no route")]
    NoRoute,
    #[serde(rename = "not bound for this junction")]
    NotBound,
    #[serde(rename = "unknown junction")]
    UnknownJunction,
    #[serde(rename = "empty queue")]
    EmptyQueue,
}

/// `clock_set`: the clock as it now stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClockSet {
    pub rate: f64,
    #[serde(rename = "sim_epoch_us")]
    pub sim_epoch: SimTime,
    #[serde(rename = "wall_epoch_us")]
    pub wall_epoch: SimTime,
}

/// `phantom_scale_set`: each junction's next phantom arrival at the new rate
/// (`None` where the process no longer runs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhantomScaleSet {
    pub factor: f64,
    #[serde(rename = "next_phantom_us")]
    pub next_phantom: BTreeMap<JunctionId, Option<SimTime>>,
}

/// `route_filed`, accepted: the route the ship now flies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteFiled {
    pub route_gen: u64,
    /// Cycle (0-based) of a repeating route.
    pub cycle: Option<u64>,
    /// Segments compiled, and how many of them are committed.
    pub segments: usize,
    pub committed: usize,
    /// The first uncleared junction, where the committed route stops.
    pub open_junction: Option<JunctionId>,
    #[serde(rename = "depart_us")]
    pub depart: SimTime,
    #[serde(rename = "committed_end_us")]
    pub committed_end: Option<SimTime>,
    /// When the ship is ready at the open junction's nexus.
    #[serde(rename = "queue_at_us")]
    pub queue_at: Option<SimTime>,
    #[serde(rename = "forecast_arrival_us")]
    pub forecast_arrival: SimTime,
    /// The queue the ship gave up by re-filing. Absent, not null, when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_queue: Option<JunctionId>,
}

/// `route_filed`, refused: a policy's filing the artifact no longer supports.
/// The message is the log's record of why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteRejected {
    pub rejected: String,
}

/// `route_aborted`: where the ship holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteAborted {
    pub route_gen: u64,
    pub hold: Hold,
    pub left_queue: Option<JunctionId>,
}

/// `route_complete`: the cycle its policy files next, if any.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteComplete {
    pub next_cycle: Option<u64>,
}

/// `comm_arrival`: the place the ship took.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommArrival {
    /// 1-based.
    pub position: usize,
    pub mass_t: f64,
    #[serde(rename = "ready_us")]
    pub ready: SimTime,
    #[serde(rename = "forecast_transit_us")]
    pub forecast_transit: Option<SimTime>,
    /// Why the ship's forecast could not be refreshed (the message, as logged).
    pub refresh_error: Option<String>,
}

/// `phantom_arrival`: the place the phantom took and the draw it came from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhantomArrival {
    /// 1-based.
    pub position: usize,
    pub mass_t: f64,
    /// The junction stream's counter before this arrival's draws.
    pub draw: u64,
    #[serde(rename = "next_us")]
    pub next: Option<SimTime>,
}

/// What a real ship's transit did to its route (§5.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShipTransit {
    pub next_junction: Option<JunctionId>,
    pub committed_end: Option<SimTime>,
    /// Why the route could not be recompiled from the far side (as logged).
    pub refresh_error: Option<String>,
}

/// `transit_start`: the head transited.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "TransitStartRepr", into = "TransitStartRepr")]
pub struct TransitStart {
    pub entrant: Entrant,
    pub mass_t: f64,
    pub interval_s: f64,
    pub busy_until: SimTime,
    pub waited_s: f64,
    /// `None` for a phantom.
    pub ship: Option<ShipTransit>,
}

/// [`TransitStart`] as logged: flat, the ship's keys present only for a ship.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransitStartRepr {
    #[serde(with = "entrant_label")]
    entrant: Entrant,
    mass_t: f64,
    interval_s: f64,
    busy_until_us: SimTime,
    waited_s: f64,
    /// Present (possibly null) for a ship; absent for a phantom.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    next_junction: Option<Option<JunctionId>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    committed_end_us: Option<Option<SimTime>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_error: Option<String>,
}

/// A key that is present, even as null, reads `Some`.
fn present<'de, T, D>(d: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    T::deserialize(d).map(Some)
}

/// An [`Entrant`] as the spec spells it (§3): a transponder or `phantom:<n>`.
mod entrant_label {
    use super::Entrant;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(e: &Entrant, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&e.label())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Entrant, D::Error> {
        Ok(Entrant::from_label(&String::deserialize(d)?))
    }
}

impl From<TransitStartRepr> for TransitStart {
    fn from(r: TransitStartRepr) -> Self {
        let ship = r.next_junction.map(|next_junction| ShipTransit {
            next_junction,
            committed_end: r.committed_end_us.flatten(),
            refresh_error: r.refresh_error,
        });
        Self {
            entrant: r.entrant,
            mass_t: r.mass_t,
            interval_s: r.interval_s,
            busy_until: r.busy_until_us,
            waited_s: r.waited_s,
            ship,
        }
    }
}

impl From<TransitStart> for TransitStartRepr {
    fn from(t: TransitStart) -> Self {
        let (next_junction, committed_end_us, refresh_error) = match t.ship {
            Some(s) => (
                Some(s.next_junction),
                Some(s.committed_end),
                s.refresh_error,
            ),
            None => (None, None, None),
        };
        Self {
            entrant: t.entrant,
            mass_t: t.mass_t,
            interval_s: t.interval_s,
            busy_until_us: t.busy_until,
            waited_s: t.waited_s,
            next_junction,
            committed_end_us,
            refresh_error,
        }
    }
}

/// `junction_free`: the junction as the interval ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JunctionFree {
    #[serde(rename = "busy_until_us")]
    pub busy_until: Option<SimTime>,
    /// Entries waiting.
    pub queue: usize,
}

/// An applied event's result, one shape per kind (plus the two every kind
/// shares: nothing happened, or the filing was refused).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum EventResult {
    Noop { noop: Noop },
    ClockSet(ClockSet),
    PhantomScaleSet(PhantomScaleSet),
    RouteFiled(RouteFiled),
    RouteRejected(RouteRejected),
    RouteAborted(RouteAborted),
    RouteComplete(RouteComplete),
    CommArrival(CommArrival),
    PhantomArrival(PhantomArrival),
    TransitStart(TransitStart),
    JunctionFree(JunctionFree),
}

impl From<Noop> for EventResult {
    fn from(noop: Noop) -> Self {
        Self::Noop { noop }
    }
}

impl EventResult {
    /// Read the result logged for an event of `kind`. The kind picks the shape:
    /// the JSON alone does not say which it is.
    pub fn from_logged(kind: EventKind, v: Value) -> Result<Self, serde_json::Error> {
        use serde::de::Error;
        if let Some(noop) = v.get("noop") {
            return Noop::deserialize(noop).map(Self::from);
        }
        Ok(match kind {
            EventKind::ClockSet => Self::ClockSet(serde_json::from_value(v)?),
            EventKind::PhantomScaleSet => Self::PhantomScaleSet(serde_json::from_value(v)?),
            EventKind::RouteFiled if v.get("rejected").is_some() => {
                Self::RouteRejected(serde_json::from_value(v)?)
            }
            EventKind::RouteFiled => Self::RouteFiled(serde_json::from_value(v)?),
            EventKind::RouteAborted => Self::RouteAborted(serde_json::from_value(v)?),
            EventKind::RouteComplete => Self::RouteComplete(serde_json::from_value(v)?),
            EventKind::CommArrival => Self::CommArrival(serde_json::from_value(v)?),
            EventKind::PhantomArrival => Self::PhantomArrival(serde_json::from_value(v)?),
            EventKind::TransitStart => Self::TransitStart(serde_json::from_value(v)?),
            EventKind::JunctionFree => Self::JunctionFree(serde_json::from_value(v)?),
            EventKind::JunctionOrder
            | EventKind::PriorityClaim
            | EventKind::Engaged
            | EventKind::EngagementOutcome => {
                return Err(serde_json::Error::custom(format_args!(
                    "{} is reserved and is never logged",
                    kind.as_str()
                )));
            }
        })
    }
}

/// An event that applying another one scheduled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Child {
    pub seq: u64,
    #[serde(rename = "t_us")]
    pub t: SimTime,
    pub kind: EventKind,
}

/// One log row's payload (§9.1): enough to re-apply the event and check the
/// answer.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LogPayload {
    pub input: EventBody,
    pub result: EventResult,
    pub children: Vec<Child>,
}

impl LogPayload {
    /// Read a stored payload.
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            input: EventBody,
            result: Value,
            children: Vec<Child>,
        }
        let raw: Raw = serde_json::from_str(text)?;
        Ok(Self {
            result: EventResult::from_logged(raw.input.kind(), raw.result)?,
            input: raw.input,
            children: raw.children,
        })
    }

    /// The payload as JSON. Replay compares these.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("a log payload is plain data")
    }

    /// The stored text: keys sorted, as every engine version has written it.
    pub fn to_text(&self) -> String {
        self.to_value().to_string()
    }
}
