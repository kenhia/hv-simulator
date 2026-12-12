//! The segment model — a port of `hvsim.des.model` / `des/segment.py`.
//!
//! A compiled route is a run of [`Segment`]s in absolute time, each of a closed
//! set of kinds. In Python the set was a `Literal` with a dispatch that raised on
//! an unknown kind; here it is an enum, and [`evaluate`] is an exhaustive `match`
//! — adding a kind does not compile until every consumer handles it.
//!
//! Each kind carries only the data it needs, in the frame it lives in: a
//! `Transit` trajectory is heliocentric, a `HyperCruise` trajectory galactic. The
//! event queue that replays these segments is hv-sim's (slice 8); this module is
//! the per-segment maths.

use crate::kinematics::Trajectory;
use crate::time::SimTime;
use crate::vec::{Galactic, Heliocentric, Vec3};

/// The closed set of segment kinds (the API contract's `SegmentKind` enum).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum SegmentKind {
    Transit,
    Layover,
    HyperCruise,
    WormholeQueue,
    WormholeTransit,
}

impl SegmentKind {
    pub const ALL: [SegmentKind; 5] = [
        Self::Transit,
        Self::Layover,
        Self::HyperCruise,
        Self::WormholeQueue,
        Self::WormholeTransit,
    ];

    /// The wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Transit => "transit",
            Self::Layover => "layover",
            Self::HyperCruise => "hyper_cruise",
            Self::WormholeQueue => "wormhole_queue",
            Self::WormholeTransit => "wormhole_transit",
        }
    }
}

/// What a ship is doing at an instant (the API contract's `Phase` enum): one per
/// segment kind, plus the two states outside any segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum Phase {
    Predeparture,
    Transit,
    Layover,
    HyperCruise,
    Queued,
    WormholeTransit,
    Arrived,
}

impl Phase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Predeparture => "predeparture",
            Self::Transit => "transit",
            Self::Layover => "layover",
            Self::HyperCruise => "hyper_cruise",
            Self::Queued => "queued",
            Self::WormholeTransit => "wormhole_transit",
            Self::Arrived => "arrived",
        }
    }
}

/// The frame a position is reported in (the API contract's `Frame` enum). The
/// type-level frames of [`crate::vec`] are markers; this is their wire name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schemars", schemars(rename = "Frame"))]
pub enum FrameKind {
    /// In a star system's frame.
    Heliocentric,
    /// In the galactic frame.
    Galactic,
}

impl FrameKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Heliocentric => "heliocentric",
            Self::Galactic => "galactic",
        }
    }

    /// The frame named `name` (the strings hv-sim's states carry).
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "heliocentric" => Some(Self::Heliocentric),
            "galactic" => Some(Self::Galactic),
            _ => None,
        }
    }
}

/// A hyperspace band as a hyper cruise flies it.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Band {
    pub band_order: i64,
    pub name: String,
    /// Apparent velocity = multiplier x real velocity (Weber's chart).
    pub velocity_multiplier: f64,
}

/// What a segment is, with the data its kind needs.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(tag = "kind", rename_all = "snake_case"))]
pub enum SegmentData {
    /// A closed-form n-space run in `system`'s frame.
    Transit {
        system: String,
        trajectory: Trajectory<Heliocentric>,
    },
    /// Holding station at a (moving) body.
    Layover { system: String, body: String },
    /// An interstellar accel/coast/decel in the galactic frame, in apparent units.
    HyperCruise {
        from_system: String,
        to_system: String,
        trajectory: Trajectory<Galactic>,
        band: Band,
    },
    /// Waiting in a junction's transit queue, held at `nexus` in `from_system`'s
    /// frame (the star centre when `None`). `queue_ahead` is the sorted transit-open
    /// instants of everything ahead, once a resolver has fixed the queue.
    WormholeQueue {
        from_system: String,
        to_system: String,
        junction: Option<String>,
        nexus: Option<Vec3<Heliocentric>>,
        queue_ahead: Option<Vec<SimTime>>,
    },
    /// The near-instant junction translation, reported at `to_system`'s centre.
    WormholeTransit {
        from_system: String,
        to_system: String,
    },
}

impl SegmentData {
    pub fn kind(&self) -> SegmentKind {
        match self {
            Self::Transit { .. } => SegmentKind::Transit,
            Self::Layover { .. } => SegmentKind::Layover,
            Self::HyperCruise { .. } => SegmentKind::HyperCruise,
            Self::WormholeQueue { .. } => SegmentKind::WormholeQueue,
            Self::WormholeTransit { .. } => SegmentKind::WormholeTransit,
        }
    }
}

/// One contiguous piece of a compiled route, in absolute time.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Segment {
    pub seq: u32,
    pub t_start: SimTime,
    /// `None` -> open-ended, fixed later by a resolver (the junction queue).
    pub t_end: Option<SimTime>,
    pub data: SegmentData,
}

/// A segment with no fixed end was reached before a resolver fixed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenEndedSegment(pub SegmentKind);

impl core::fmt::Display for OpenEndedSegment {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "open-ended {} segment has no resolved end",
            self.0.as_str()
        )
    }
}

impl std::error::Error for OpenEndedSegment {}

/// A position and velocity, in the frame the segment reports.
#[derive(Clone, Debug, PartialEq)]
pub enum Placed {
    /// In a star system's frame.
    Heliocentric {
        system: String,
        position: Vec3<Heliocentric>,
        velocity: Vec3<Heliocentric>,
    },
    /// In the galactic frame.
    Galactic {
        position: Vec3<Galactic>,
        velocity: Vec3<Galactic>,
    },
}

/// A segment evaluated at an instant.
#[derive(Clone, Debug, PartialEq)]
pub struct Evaluated {
    pub placed: Placed,
    pub phase: Phase,
    /// Felt (real impeller) acceleration magnitude, m/s²: 0 coasting or at rest; a
    /// hyper cruise's apparent acceleration divided back by its band multiplier.
    pub acceleration_m_s2: f64,
}

impl Segment {
    pub fn kind(&self) -> SegmentKind {
        self.data.kind()
    }

    /// The segment's end, or the open-ended error the resolver seam raises.
    pub fn end(&self) -> Result<SimTime, OpenEndedSegment> {
        self.t_end.ok_or(OpenEndedSegment(self.kind()))
    }

    /// Seconds since the segment started (Python `total_seconds()`).
    fn elapsed(&self, when: SimTime) -> f64 {
        (when - self.t_start).as_secs_f64()
    }

    /// Where the ship is, and what it is doing, at `when` inside this segment.
    ///
    /// `body_at(system, body, when)` places a body (a layover's anchor).
    pub fn evaluate(
        &self,
        when: SimTime,
        mut body_at: impl FnMut(&str, &str, SimTime) -> Vec3<Heliocentric>,
    ) -> Evaluated {
        match &self.data {
            SegmentData::Transit { system, trajectory } => {
                let st = trajectory.state(self.elapsed(when));
                Evaluated {
                    placed: Placed::Heliocentric {
                        system: system.clone(),
                        position: st.position,
                        velocity: st.velocity,
                    },
                    phase: Phase::Transit,
                    acceleration_m_s2: st.acceleration.norm(),
                }
            }
            SegmentData::Layover { system, body } => Evaluated {
                placed: Placed::Heliocentric {
                    system: system.clone(),
                    position: body_at(system, body, when),
                    velocity: Vec3::ZERO,
                },
                phase: Phase::Layover,
                acceleration_m_s2: 0.0,
            },
            SegmentData::HyperCruise {
                trajectory, band, ..
            } => {
                let st = trajectory.state(self.elapsed(when));
                Evaluated {
                    placed: Placed::Galactic {
                        position: st.position,
                        velocity: st.velocity,
                    },
                    phase: Phase::HyperCruise,
                    acceleration_m_s2: st.acceleration.norm() / band.velocity_multiplier,
                }
            }
            SegmentData::WormholeQueue {
                from_system, nexus, ..
            } => Evaluated {
                placed: Placed::Heliocentric {
                    system: from_system.clone(),
                    position: nexus.unwrap_or(Vec3::ZERO),
                    velocity: Vec3::ZERO,
                },
                phase: Phase::Queued,
                acceleration_m_s2: 0.0,
            },
            SegmentData::WormholeTransit { to_system, .. } => Evaluated {
                placed: Placed::Heliocentric {
                    system: to_system.clone(),
                    position: Vec3::ZERO,
                    velocity: Vec3::ZERO,
                },
                phase: Phase::WormholeTransit,
                acceleration_m_s2: 0.0,
            },
        }
    }

    /// Queue position (1 = next to transit) of a resolved `WormholeQueue` at `when`:
    /// the transit-opens still ahead, plus one. `None` for any other kind, or
    /// before the resolver has run.
    pub fn queue_position(&self, when: SimTime) -> Option<usize> {
        match &self.data {
            SegmentData::WormholeQueue {
                queue_ahead: Some(ahead),
                ..
            } => Some(ahead.iter().filter(|&&t| t > when).count() + 1),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(ahead: Option<Vec<SimTime>>) -> Segment {
        Segment {
            seq: 0,
            t_start: SimTime(0),
            t_end: None,
            data: SegmentData::WormholeQueue {
                from_system: "manticore".into(),
                to_system: "basilisk".into(),
                junction: Some("manticore-junction".into()),
                nexus: Some(Vec3::new(1.0, 2.0, 0.0)),
                queue_ahead: ahead,
            },
        }
    }

    #[test]
    fn kinds_have_their_wire_names() {
        let names: Vec<_> = SegmentKind::ALL.iter().map(|k| k.as_str()).collect();
        assert_eq!(
            names,
            [
                "transit",
                "layover",
                "hyper_cruise",
                "wormhole_queue",
                "wormhole_transit"
            ]
        );
    }

    #[test]
    fn open_ended_queue_reports_queued_at_the_nexus() {
        let q = queue(None);
        assert_eq!(q.end(), Err(OpenEndedSegment(SegmentKind::WormholeQueue)));
        let ev = q.evaluate(SimTime(5), |_, _, _| unreachable!());
        assert_eq!(ev.phase, Phase::Queued);
        assert!(
            matches!(ev.placed, Placed::Heliocentric { position, .. } if position == Vec3::new(1.0, 2.0, 0.0))
        );
        assert_eq!(q.queue_position(SimTime(5)), None);
    }

    #[test]
    fn queue_position_counts_down() {
        let q = queue(Some(vec![SimTime(10), SimTime(20)]));
        assert_eq!(q.queue_position(SimTime(5)), Some(3));
        assert_eq!(q.queue_position(SimTime(10)), Some(2));
        assert_eq!(q.queue_position(SimTime(25)), Some(1));
    }
}
