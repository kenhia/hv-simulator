//! Route finding — a port of `hvsim.route.find` / `route/graph.py`, on a sparse
//! graph.
//!
//! The finder picks the *topology* of a trip — which systems, by which mode — and
//! [`compile_route`](crate::compile::compile_route) stays the source of truth for
//! its clock. Edge weights:
//!
//! ```text
//! hyper    = dist_ly * k + HYPER_LEG_OVERHEAD_S    k = T_year / (band mult x cruise c)
//! wormhole = buffer_normal_s
//! ```
//!
//! **Fixed, not ported** (korg #5301): Python relaxed a hyper edge from every
//! node to *every* placed system — a complete graph, O(V²) per search. Here the
//! search only offers hyper edges into the nodes that can matter:
//!
//! - **the destination**, and
//! - **wormhole endpoints** (systems with a junction link).
//!
//! That is exact, not a heuristic. Distances obey the triangle inequality and
//! every hyper leg pays a strictly positive overhead, so two hyper legs through an
//! intermediate system `B` always cost more than the one hyper leg that skips it:
//! `k·d(A,B) + k·d(B,C) + 2·OH > k·d(A,C) + OH`. An optimal path therefore enters
//! an intermediate system by hyper only to leave it by wormhole, and the sparse
//! graph contains every such path. The node set is the ~30 junction systems plus
//! two, so a search is a few hundred relaxations and needs no cache.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use hv_core::clock::T_YEAR;
use hv_core::time::{SimDuration, SimTime};
use hv_universe::Universe;

use crate::compile::{CompileError, Mode, Route, RouteLeg, ShipSpec, cruise_band};

/// A flat per-hyper-leg allowance for the run-out and approach, so the search
/// slightly prefers fewer hyper hops (the compiler computes the real overhead).
pub const HYPER_LEG_OVERHEAD_S: f64 = 6.0 * 3600.0;

/// The static navigable topology of one artifact.
#[derive(Clone, Debug)]
pub struct RouteGraph {
    /// Placed systems' galactic coordinates (ly).
    coords: BTreeMap<String, [f64; 3]>,
    /// True junction links ([`hv_universe::Link::is_wormhole`]), both directions.
    wormhole_adj: BTreeMap<String, BTreeSet<String>>,
    /// Wormhole endpoints that are placed (the hyper-reachable waypoints).
    portals: Vec<String>,
    buffer_s: f64,
}

/// Why no route was found.
#[derive(Clone, Debug, PartialEq)]
pub enum FindError {
    NotPlaced(String),
    Unreachable { from: String, to: String },
    Ship(CompileError),
}

impl core::fmt::Display for FindError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotPlaced(s) => write!(f, "system {s:?} is not placed (no coordinates)"),
            Self::Unreachable { from, to } => write!(f, "no route from {from:?} to {to:?}"),
            Self::Ship(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FindError {}

/// One step of a found path: reach `to_system` by `mode`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hop {
    pub mode: Mode,
    pub to_system: String,
}

/// A Dijkstra frontier entry, min-ordered by `(cost, node)` like Python's heapq.
#[derive(PartialEq)]
struct Entry<'a>(f64, &'a str);

impl Eq for Entry<'_> {}

impl Ord for Entry<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.total_cmp(&self.0).then_with(|| other.1.cmp(self.1))
    }
}

impl PartialOrd for Entry<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl RouteGraph {
    /// Read the artifact's navigable topology.
    pub fn build(u: &Universe) -> Self {
        let coords: BTreeMap<String, [f64; 3]> = u
            .systems()
            .filter_map(|s| Some((s.id.clone(), s.coords_ly?)))
            .collect();
        let mut wormhole_adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for link in &u.links {
            if let Some(to) = link.to_system_id.as_ref().filter(|_| link.is_wormhole()) {
                let from = &link.from_system_id;
                wormhole_adj
                    .entry(from.clone())
                    .or_default()
                    .insert(to.clone());
                wormhole_adj
                    .entry(to.clone())
                    .or_default()
                    .insert(from.clone());
            }
        }
        let portals = wormhole_adj
            .keys()
            .filter(|s| coords.contains_key(*s))
            .cloned()
            .collect();
        Self {
            coords,
            wormhole_adj,
            portals,
            buffer_s: u.transit_model.as_ref().map_or(0.0, |t| t.buffer_normal_s),
        }
    }

    pub fn is_placed(&self, system: &str) -> bool {
        self.coords.contains_key(system)
    }

    /// Galactic-frame distance between two placed systems, light-years.
    pub fn distance_ly(&self, a: &str, b: &str) -> Option<f64> {
        let (ca, cb) = (self.coords.get(a)?, self.coords.get(b)?);
        let sq: f64 = ca.iter().zip(cb).map(|(x, y)| (x - y) * (x - y)).sum();
        Some(sq.sqrt())
    }

    /// Min-time hops `origin -> dest` for speed class `k`.
    ///
    /// The search borrows every node name from the graph (or the two
    /// arguments); only the returned hops own their strings.
    pub fn hops<'a>(
        &'a self,
        k: f64,
        origin: &'a str,
        dest: &'a str,
    ) -> Result<Vec<Hop>, FindError> {
        for s in [origin, dest] {
            if !self.is_placed(s) {
                return Err(FindError::NotPlaced(s.into()));
            }
        }
        let mut dist: BTreeMap<&str, f64> = BTreeMap::from([(origin, 0.0)]);
        let mut prev: BTreeMap<&str, (&str, Mode)> = BTreeMap::new();
        let mut pq = BinaryHeap::from([Entry(0.0, origin)]);
        while let Some(Entry(d, node)) = pq.pop() {
            if d > dist.get(node).copied().unwrap_or(f64::INFINITY) {
                continue;
            }
            if node == dest {
                break;
            }
            let mut edges: Vec<(&str, Mode, f64)> = Vec::new();
            for nb in self.wormhole_adj.get(node).into_iter().flatten() {
                edges.push((nb, Mode::Wormhole, self.buffer_s));
            }
            if self.is_placed(node) {
                let targets = self.portals.iter().map(String::as_str).chain([dest]);
                for nb in targets {
                    if nb != node
                        && let Some(d_ly) = self.distance_ly(node, nb)
                    {
                        edges.push((nb, Mode::Hyper, d_ly * k + HYPER_LEG_OVERHEAD_S));
                    }
                }
            }
            for (nb, mode, w) in edges {
                let nd = d + w;
                if nd < dist.get(nb).copied().unwrap_or(f64::INFINITY) {
                    dist.insert(nb, nd);
                    prev.insert(nb, (node, mode));
                    pq.push(Entry(nd, nb));
                }
            }
        }
        if dest != origin && !prev.contains_key(dest) {
            return Err(FindError::Unreachable {
                from: origin.into(),
                to: dest.into(),
            });
        }
        let mut out = Vec::new();
        let mut node = dest;
        while node != origin {
            let (from, mode) = prev[node];
            out.push(Hop {
                mode,
                to_system: node.to_string(),
            });
            node = from;
        }
        out.reverse();
        Ok(out)
    }
}

/// A ship's hyper cost per light-year (s/ly) — its routing speed class.
pub fn speed_class(u: &Universe, ship: &ShipSpec) -> Result<f64, FindError> {
    let band = cruise_band(u, ship).map_err(FindError::Ship)?;
    Ok(T_YEAR.as_secs_f64() / (band.velocity_multiplier * ship.cruise_c()))
}

/// Turn hops into legs that end at the destination body.
fn legs(path: Vec<Hop>, dest_system: &str, dest_body: &str) -> Vec<RouteLeg> {
    let mut legs: Vec<RouteLeg> = path
        .into_iter()
        .map(|hop| RouteLeg {
            mode: hop.mode,
            to_system: hop.to_system,
            to_body: None,
            layover: SimDuration::ZERO,
        })
        .collect();
    match legs.last_mut() {
        // A same-system trip: one n-space hop.
        None => legs.push(RouteLeg {
            mode: Mode::NSpace,
            to_system: dest_system.into(),
            to_body: Some(dest_body.into()),
            layover: SimDuration::ZERO,
        }),
        // The final hyper leg's approach targets the destination body.
        Some(last) if last.mode == Mode::Hyper => last.to_body = Some(dest_body.into()),
        // Arrived by wormhole: add the in-system hop.
        Some(_) => legs.push(RouteLeg {
            mode: Mode::NSpace,
            to_system: dest_system.into(),
            to_body: Some(dest_body.into()),
            layover: SimDuration::ZERO,
        }),
    }
    legs
}

/// One stop of a multi-destination plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Waypoint {
    pub system: String,
    pub body: String,
    pub layover: SimDuration,
}

/// Plan an ordered multi-destination route: origin -> waypoint 1 -> waypoint 2 ...
pub fn plan_route_multi(
    u: &Universe,
    graph: &RouteGraph,
    ship: &ShipSpec,
    origin_system: &str,
    origin_body: &str,
    waypoints: &[Waypoint],
    depart_at: SimTime,
) -> Result<Route, FindError> {
    let k = speed_class(u, ship)?;
    let mut out = Vec::new();
    let mut cursor = origin_system.to_string();
    for wp in waypoints {
        let mut hop = legs(graph.hops(k, &cursor, &wp.system)?, &wp.system, &wp.body);
        if wp.layover > SimDuration::ZERO
            && let Some(last) = hop.last_mut()
        {
            last.layover = wp.layover;
        }
        out.extend(hop);
        cursor = wp.system.clone();
    }
    Ok(Route {
        ship: ship.clone(),
        origin_system: origin_system.into(),
        origin_body: origin_body.into(),
        legs: out,
        depart_at,
    })
}

/// Plan the time-optimal route to one destination.
pub fn plan_route(
    u: &Universe,
    graph: &RouteGraph,
    ship: &ShipSpec,
    origin: (&str, &str),
    dest: (&str, &str),
    depart_at: SimTime,
) -> Result<Route, FindError> {
    plan_route_multi(
        u,
        graph,
        ship,
        origin.0,
        origin.1,
        &[Waypoint {
            system: dest.0.into(),
            body: dest.1.into(),
            layover: SimDuration::ZERO,
        }],
        depart_at,
    )
}
