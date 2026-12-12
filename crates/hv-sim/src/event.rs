//! Events: the closed set of kinds, their order at an instant, and their payloads
//! (spec §2.1, §2.3, §2.4).
//!
//! The pending queue is ordered by [`SortKey`] `(t_us, kind_rank, tie_key, seq)`,
//! compared lexicographically. `seq` is assigned when an event is *scheduled*;
//! the log's `log_seq` is assigned when it is *applied*, and replay follows
//! `log_seq` only (§2.1).

use hv_core::id::{JunctionId, Transponder};
use hv_core::time::SimTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Every event kind the engine will ever apply. Slice 8 builds the commands and
/// `route_complete`; the junction kinds are slice 9's; the military and combat
/// kinds are **reserved** (§7) — named here so their ranks are fixed, never
/// scheduled, and refused if submitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    ClockSet,
    /// Slice 10 (§12.1): the phantom-intensity knob, as a logged command.
    PhantomScaleSet,
    RouteFiled,
    RouteAborted,
    /// Reserved (§7.3): pause / resume / clear / posture at a junction.
    JunctionOrder,
    /// Reserved (§7.2): a qualifying military ship moves to the front.
    PriorityClaim,
    /// Reserved (§7.4): a ship's route is suspended by an engagement.
    Engaged,
    /// Reserved (§7.4): an engagement's result releases the ship.
    EngagementOutcome,
    /// Slice 9 (§6.4).
    JunctionFree,
    /// Slice 9 (§6.4).
    TransitStart,
    /// Slice 9 (§6.1).
    CommArrival,
    /// Slice 9 (§6.6).
    PhantomArrival,
    RouteComplete,
}

impl EventKind {
    pub const ALL: [EventKind; 13] = [
        Self::ClockSet,
        Self::PhantomScaleSet,
        Self::RouteFiled,
        Self::RouteAborted,
        Self::JunctionOrder,
        Self::PriorityClaim,
        Self::Engaged,
        Self::EngagementOutcome,
        Self::JunctionFree,
        Self::TransitStart,
        Self::CommArrival,
        Self::PhantomArrival,
        Self::RouteComplete,
    ];

    /// The fixed `kind_rank` (§2.3): lower applies first at one instant. Outside
    /// commands, then what frees capacity, then what consumes it, then bookkeeping.
    pub const fn rank(self) -> u8 {
        match self {
            Self::ClockSet | Self::PhantomScaleSet => 0,
            Self::RouteFiled | Self::RouteAborted => 1,
            Self::JunctionOrder | Self::PriorityClaim | Self::Engaged | Self::EngagementOutcome => {
                2
            }
            Self::JunctionFree => 3,
            Self::TransitStart => 4,
            Self::CommArrival | Self::PhantomArrival => 5,
            Self::RouteComplete => 6,
        }
    }

    /// The log's `kind` column.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClockSet => "clock_set",
            Self::PhantomScaleSet => "phantom_scale_set",
            Self::RouteFiled => "route_filed",
            Self::RouteAborted => "route_aborted",
            Self::JunctionOrder => "junction_order",
            Self::PriorityClaim => "priority_claim",
            Self::Engaged => "engaged",
            Self::EngagementOutcome => "engagement_outcome",
            Self::JunctionFree => "junction_free",
            Self::TransitStart => "transit_start",
            Self::CommArrival => "comm_arrival",
            Self::PhantomArrival => "phantom_arrival",
            Self::RouteComplete => "route_complete",
        }
    }

    /// Built (slices 8 and 9). The rest are reserved (§7).
    pub const fn is_built(self) -> bool {
        !matches!(
            self,
            Self::JunctionOrder | Self::PriorityClaim | Self::Engaged | Self::EngagementOutcome
        )
    }
}

/// The per-kind tie-break (§2.4) as one comparable shape: `(a, s, b)`.
///
/// - commands (and a policy's filing): `(seq, "", 0)` — receipt order;
/// - `route_complete`: `(0, transponder, 0)`;
/// - `comm_arrival`: `(route_filed_log_seq, transponder, 0)` — earlier filing first;
/// - `phantom_arrival`: `(u64::MAX, junction_id, n)` — after every real ship;
/// - `junction_free` / `transit_start`: `(0, junction_id, 0)`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TieKey(pub u64, pub String, pub u64);

impl TieKey {
    pub fn receipt(seq: u64) -> Self {
        Self(seq, String::new(), 0)
    }

    pub fn ship(transponder: &Transponder) -> Self {
        Self(0, transponder.to_string(), 0)
    }

    pub fn junction(junction: &JunctionId) -> Self {
        Self(0, junction.to_string(), 0)
    }
}

/// The pending queue's order (§2.1).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SortKey {
    #[serde(rename = "t_us")]
    pub t: SimTime,
    pub rank: u8,
    pub tie: TieKey,
    pub seq: u64,
}

/// Who filed a route.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Source {
    /// An outside command (HTTP, a test, a load generator).
    Command,
    /// A ship's policy, on its `route_complete` (§8): cycle `cycle` (0-based) of
    /// its repeating route.
    Policy { cycle: u64 },
}

/// An event's inputs — what is pushed, and what the log's payload carries as
/// `input`, enough to re-apply it (§9.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventBody {
    /// Forward-only clock change (§11): new `rate`, re-anchored at this event's
    /// sim time (or at `jump_to_us`, a forward jump) and the wall instant `wall_us`.
    ClockSet {
        rate: f64,
        #[serde(rename = "jump_to_us")]
        jump_to: Option<SimTime>,
        #[serde(rename = "wall_us")]
        wall: SimTime,
    },
    /// Multiply every junction's `traffic_intensity` by `factor` from here on
    /// (§12.1); 0 stops phantom traffic. Each junction's pending phantom arrival
    /// is redrawn at the new rate.
    PhantomScaleSet { factor: f64 },
    /// File a route. `doc` is the filed document (either schema) exactly as it
    /// was received: the log keeps the input verbatim, so it stays JSON here and
    /// is parsed ([`crate::doc::FiledDoc`]) where it is applied.
    RouteFiled {
        ship: Transponder,
        doc: Value,
        source: Source,
    },
    /// Truncate the ship's route here; it holds where it is (§5.4).
    RouteAborted { ship: Transponder },
    /// The last committed segment of generation `route_gen` has ended.
    RouteComplete { ship: Transponder, route_gen: u64 },
    /// The ship crosses comm range of `junction`'s nexus and takes its place in
    /// the queue (§6.1). `filed_log_seq` is its route's filing (the tie-break).
    CommArrival {
        ship: Transponder,
        route_gen: u64,
        junction: JunctionId,
        filed_log_seq: u64,
    },
    /// The junction's `n`-th background ship arrives (§6.6).
    PhantomArrival {
        junction: JunctionId,
        junction_gen: u64,
        n: u64,
    },
    /// The head transits (§6.4).
    TransitStart {
        junction: JunctionId,
        junction_gen: u64,
    },
    /// The interval after the last transit has elapsed (§6.4).
    JunctionFree {
        junction: JunctionId,
        junction_gen: u64,
    },
}

impl EventBody {
    pub fn kind(&self) -> EventKind {
        match self {
            Self::ClockSet { .. } => EventKind::ClockSet,
            Self::PhantomScaleSet { .. } => EventKind::PhantomScaleSet,
            Self::RouteFiled { .. } => EventKind::RouteFiled,
            Self::RouteAborted { .. } => EventKind::RouteAborted,
            Self::RouteComplete { .. } => EventKind::RouteComplete,
            Self::CommArrival { .. } => EventKind::CommArrival,
            Self::PhantomArrival { .. } => EventKind::PhantomArrival,
            Self::TransitStart { .. } => EventKind::TransitStart,
            Self::JunctionFree { .. } => EventKind::JunctionFree,
        }
    }

    /// The log's `ship` column.
    pub fn ship(&self) -> Option<&Transponder> {
        match self {
            Self::RouteFiled { ship, .. }
            | Self::RouteAborted { ship }
            | Self::RouteComplete { ship, .. }
            | Self::CommArrival { ship, .. } => Some(ship),
            Self::ClockSet { .. }
            | Self::PhantomScaleSet { .. }
            | Self::PhantomArrival { .. }
            | Self::TransitStart { .. }
            | Self::JunctionFree { .. } => None,
        }
    }

    /// The log's `junction` column.
    pub fn junction(&self) -> Option<&JunctionId> {
        match self {
            Self::CommArrival { junction, .. }
            | Self::PhantomArrival { junction, .. }
            | Self::TransitStart { junction, .. }
            | Self::JunctionFree { junction, .. } => Some(junction),
            Self::ClockSet { .. }
            | Self::PhantomScaleSet { .. }
            | Self::RouteFiled { .. }
            | Self::RouteAborted { .. }
            | Self::RouteComplete { .. } => None,
        }
    }

    /// A command arrives from outside the simulation; everything else is scheduled
    /// by applying another event. (A policy's filing is a `RouteFiled` too, but it
    /// is scheduled — replay finds it in the pending queue, not in the payload.)
    pub fn is_command(&self) -> bool {
        match self {
            Self::ClockSet { .. } | Self::PhantomScaleSet { .. } | Self::RouteAborted { .. } => {
                true
            }
            Self::RouteFiled { source, .. } => *source == Source::Command,
            Self::RouteComplete { .. }
            | Self::CommArrival { .. }
            | Self::PhantomArrival { .. }
            | Self::TransitStart { .. }
            | Self::JunctionFree { .. } => false,
        }
    }

    /// The tie key this event sorts with, given its `seq`.
    pub fn tie(&self, seq: u64) -> TieKey {
        match self {
            Self::RouteComplete { ship, .. } => TieKey::ship(ship),
            Self::CommArrival {
                ship,
                filed_log_seq,
                ..
            } => TieKey(*filed_log_seq, ship.to_string(), 0),
            Self::PhantomArrival { junction, n, .. } => TieKey(u64::MAX, junction.to_string(), *n),
            Self::TransitStart { junction, .. } | Self::JunctionFree { junction, .. } => {
                TieKey::junction(junction)
            }
            Self::ClockSet { .. }
            | Self::PhantomScaleSet { .. }
            | Self::RouteFiled { .. }
            | Self::RouteAborted { .. } => TieKey::receipt(seq),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_follow_the_spec_table() {
        let ranks: Vec<_> = EventKind::ALL.iter().map(|k| k.rank()).collect();
        assert_eq!(ranks, [0, 0, 1, 1, 2, 2, 2, 2, 3, 4, 5, 5, 6]);
        assert!(
            EventKind::ALL
                .windows(2)
                .all(|w| w[0].rank() <= w[1].rank())
        );
    }

    #[test]
    fn sort_key_is_lexicographic() {
        let k = |t, rank, tie: TieKey, seq| SortKey {
            t: SimTime(t),
            rank,
            tie,
            seq,
        };
        // Time first, then rank, then the tie key, then seq.
        assert!(k(1, 6, TieKey::ship(&"z".into()), 9) < k(2, 0, TieKey::receipt(0), 0));
        assert!(k(1, 1, TieKey::receipt(9), 9) < k(1, 6, TieKey::ship(&"a".into()), 0));
        assert!(k(1, 6, TieKey::ship(&"a".into()), 9) < k(1, 6, TieKey::ship(&"b".into()), 0));
        assert!(k(1, 6, TieKey::ship(&"a".into()), 1) < k(1, 6, TieKey::ship(&"a".into()), 2));
        // A phantom sorts after every real ship at the same instant (§2.4).
        let real = TieKey(123, "9.9.9".into(), 0);
        let phantom = TieKey(u64::MAX, "manticore-junction".into(), 0);
        assert!(real < phantom);
    }

    #[test]
    fn bodies_serialise_with_their_kind() {
        let b = EventBody::RouteComplete {
            ship: "1.2.3".into(),
            route_gen: 4,
        };
        let v = serde_json::to_value(&b).unwrap();
        assert_eq!(v["kind"], "route_complete");
        assert_eq!(serde_json::from_value::<EventBody>(v).unwrap(), b);
    }
}
