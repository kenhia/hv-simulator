//! The dev knobs' load generator (spec §12.1): `POST /dev/synthetic`.
//!
//! Files `count` generated ships on **repeating** routes between real stops, so a
//! load test runs unattended at any clock rate. Every choice — template hull,
//! route shape, stops, layovers, the route's own seed — is drawn from the
//! dedicated `synthetic:<seed>` stream (§4), so the same request against the same
//! world files the same ships. The generator is a command source, not world
//! state: what it files is logged as ordinary `route_filed` commands, and a
//! replay never re-runs it.

use hv_core::rng::Stream;
use hv_core::time::{SimDuration, SimTime};
use hv_sim::compile::ship_spec;
use hv_sim::doc::REPEATING_ROUTE_SCHEMA;
use hv_sim::find::{RouteGraph, Waypoint, plan_route_multi};
use hv_sim::{Sim, synthetic};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How the generated routes split between shapes (weights, normalised).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct Mix {
    /// Between two bodies of one system (n-space only).
    #[serde(default = "local_w")]
    pub local: f64,
    /// To a body in another system (hyper, and wormholes where faster).
    #[serde(default = "inter_w")]
    pub interstellar: f64,
    /// An interstellar destination is drawn among systems within this range.
    #[serde(default = "max_ly")]
    pub max_ly: f64,
}

fn local_w() -> f64 {
    0.3
}
fn inter_w() -> f64 {
    0.7
}
fn max_ly() -> f64 {
    60.0
}

impl Default for Mix {
    fn default() -> Self {
        Self {
            local: local_w(),
            interstellar: inter_w(),
            max_ly: max_ly(),
        }
    }
}

/// `POST /dev/synthetic` body.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct SyntheticRequest {
    /// Ships to add (at most 20 000 per request).
    pub count: u32,
    /// The `synthetic:<seed>` stream the choices are drawn from.
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub mix: Mix,
    /// Layover range at each end, seconds (default 2–12 h).
    #[serde(default = "lay_min")]
    pub layover_min_s: f64,
    #[serde(default = "lay_max")]
    pub layover_max_s: f64,
}

fn lay_min() -> f64 {
    2.0 * 3600.0
}
fn lay_max() -> f64 {
    12.0 * 3600.0
}

/// `POST /dev/synthetic` answer.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SyntheticOut {
    pub filed: usize,
    pub rejected: usize,
    pub at: String,
    pub transponders: Vec<String>,
}

/// `POST /dev/phantom-scale` body.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct PhantomScaleRequest {
    /// Multiplies every junction's `traffic_intensity`; 0 stops phantoms.
    pub factor: f64,
}

const MAX_COUNT: u32 = 20_000;
const ATTEMPTS: usize = 20;

fn pick<'a, T>(s: &mut Stream, items: &'a [T]) -> Option<&'a T> {
    if items.is_empty() {
        return None;
    }
    let i = ((s.uniform() * items.len() as f64) as usize).min(items.len() - 1);
    items.get(i)
}

/// The generated repeating-route documents, and how many ships no route could be
/// found for.
pub fn generate(
    sim: &Sim,
    graph: &RouteGraph,
    req: &SyntheticRequest,
    now: SimTime,
) -> Result<(Vec<Value>, usize), String> {
    if req.count > MAX_COUNT {
        return Err(format!("count is capped at {MAX_COUNT} per request"));
    }
    if !(req.layover_min_s >= 0.0 && req.layover_max_s >= req.layover_min_s) {
        return Err("layovers need 0 <= layover_min_s <= layover_max_s".into());
    }
    let u = sim.universe();
    // Stops: planets with a position now, in systems a route can reach.
    let mut stops: Vec<(String, String)> = Vec::new();
    for s in u.systems() {
        if !graph.is_placed(&s.id) || u.hyper_limit_lmin(&s.id).is_none() {
            continue;
        }
        for b in &s.bodies {
            if b.body_type == "planet" && u.resolve_position(&s.id, &b.id, now).is_some() {
                stops.push((s.id.clone(), b.id.clone()));
            }
        }
    }
    // Templates: artifact hulls that can fly (index into the artifact's ships).
    let templates: Vec<usize> = u
        .ships
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            s.transponder
                .as_ref()
                .is_some_and(|tp| ship_spec(u, tp).is_ok_and(|sp| sp.accel() > 0.0))
        })
        .map(|(i, _)| i)
        .collect();
    if stops.len() < 2 || templates.is_empty() {
        return Err("the artifact has no stops or no hulls to generate from".into());
    }
    let mut next_hull = sim
        .world()
        .ships
        .keys()
        .filter(|tp| synthetic::is_synthetic(tp))
        .filter_map(|tp| tp.rsplit('.').next()?.parse::<u64>().ok())
        .max()
        .map_or(1, |h| h + 1);
    let mut s = Stream::at(format!("synthetic:{}", req.seed), sim.world().world_seed, 0);
    let total_w = (req.mix.local + req.mix.interstellar).max(f64::MIN_POSITIVE);
    let (mut docs, mut failed) = (Vec::new(), 0);
    for _ in 0..req.count {
        let mut doc = None;
        for _ in 0..ATTEMPTS {
            let k = *pick(&mut s, &templates).ok_or("no templates")?;
            let tp = synthetic::transponder(k, next_hull);
            let origin = pick(&mut s, &stops).ok_or("no stops")?.clone();
            let local = s.uniform() * total_w < req.mix.local;
            let candidates: Vec<&(String, String)> = stops
                .iter()
                .filter(|(sys, body)| {
                    if local {
                        *sys == origin.0 && *body != origin.1
                    } else {
                        *sys != origin.0
                            && graph
                                .distance_ly(&origin.0, sys)
                                .is_some_and(|d| d <= req.mix.max_ly)
                    }
                })
                .collect();
            let Some(dest) = pick(&mut s, &candidates).map(|d| (*d).clone()) else {
                continue;
            };
            let lay = |s: &mut Stream| {
                let a = req.layover_min_s + s.uniform() * (req.layover_max_s - req.layover_min_s);
                let b = req.layover_min_s + s.uniform() * (req.layover_max_s - req.layover_min_s);
                json!({"min_s": a.min(b), "max_s": a.max(b)})
            };
            let (out_lay, home_lay) = (lay(&mut s), lay(&mut s));
            let route_seed = s.next_u64() >> 12;
            let Ok(spec) = ship_spec(u, &tp) else {
                continue;
            };
            let wps = [
                Waypoint {
                    system: dest.0.clone(),
                    body: dest.1.clone(),
                    layover: SimDuration::ZERO,
                },
                Waypoint {
                    system: origin.0.clone(),
                    body: origin.1.clone(),
                    layover: SimDuration::ZERO,
                },
            ];
            let Ok(route) = plan_route_multi(u, graph, &spec, &origin.0, &origin.1, &wps, now)
            else {
                continue;
            };
            let first_hop_end = route
                .legs
                .iter()
                .position(|l| l.to_system == dest.0 && l.to_body.as_deref() == Some(&dest.1));
            let last = route.legs.len().saturating_sub(1);
            let layovers: Vec<Value> = (0..route.legs.len())
                .map(|i| {
                    if Some(i) == first_hop_end {
                        out_lay.clone()
                    } else if i == last {
                        home_lay.clone()
                    } else {
                        json!({"min_s": 0.0, "max_s": 0.0})
                    }
                })
                .collect();
            doc = Some(json!({
                "schema": REPEATING_ROUTE_SCHEMA,
                "ship": tp,
                "origin": {"system": origin.0, "body": origin.1},
                "start_at": hv_sim::iso::format(now),
                "legs": route.legs.iter().map(|l| json!({
                    "mode": l.mode.as_str(), "to_system": l.to_system, "to_body": l.to_body,
                })).collect::<Vec<_>>(),
                "repeat": {"layovers": layovers, "cycles": null, "seed": route_seed, "rules": []},
            }));
            break;
        }
        match doc {
            Some(d) => {
                docs.push(d);
                next_hull += 1;
            }
            None => failed += 1,
        }
    }
    Ok((docs, failed))
}

// -- the UI's meters (§12.2, slice 11) ------------------------------------------------

/// `POST /dev/ui-metrics` body: what one browser measured since its last post.
/// Accepted without dev mode — it commands nothing — so the deployed service can
/// see the wall a real viewer hits.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
pub struct UiMetricsIn {
    /// Frame times since the last post, seconds (the first 4 000 are kept).
    #[serde(default)]
    pub frame_s: Vec<f64>,
    /// Per-frame ship-evaluation time (the wasm calls), seconds.
    #[serde(default)]
    pub eval_s: Vec<f64>,
    /// Ships the client holds routes for.
    #[serde(default)]
    pub ships_known: u64,
    /// Ships drawn in the last frame.
    #[serde(default)]
    pub ships_drawn: u64,
    /// Feed bytes received since the last post.
    #[serde(default)]
    pub feed_bytes: u64,
    /// Feed messages received since the last post.
    #[serde(default)]
    pub feed_messages: u64,
}

/// Upper bounds (seconds) of the UI frame and evaluation histograms: 60 fps is
/// 0.0167, 30 fps 0.033.
pub const UI_BUCKETS: [f64; 11] = [
    0.0005, 0.001, 0.002, 0.004, 0.008, 0.0167, 0.033, 0.05, 0.1, 0.25, 1.0,
];

/// A cumulative histogram over [`UI_BUCKETS`].
#[derive(Clone, Debug, Default)]
pub struct UiHistogram {
    pub buckets: [u64; UI_BUCKETS.len()],
    pub sum: f64,
    pub count: u64,
}

impl UiHistogram {
    pub fn observe(&mut self, secs: f64) {
        if !secs.is_finite() || secs < 0.0 {
            return;
        }
        for (b, le) in self.buckets.iter_mut().zip(UI_BUCKETS) {
            if secs <= le {
                *b += 1;
            }
        }
        self.sum += secs;
        self.count += 1;
    }
}

/// Every UI post, folded together (all browsers).
#[derive(Clone, Debug, Default)]
pub struct UiMeters {
    pub frame: UiHistogram,
    pub eval: UiHistogram,
    pub ships_known: u64,
    pub ships_drawn: u64,
    pub feed_bytes: u64,
    pub feed_messages: u64,
    pub posts: u64,
}

/// Samples kept from one post.
pub const UI_SAMPLES_MAX: usize = 4_000;

impl UiMeters {
    pub fn record(&mut self, m: &UiMetricsIn) {
        for s in m.frame_s.iter().take(UI_SAMPLES_MAX) {
            self.frame.observe(*s);
        }
        for s in m.eval_s.iter().take(UI_SAMPLES_MAX) {
            self.eval.observe(*s);
        }
        self.ships_known = m.ships_known;
        self.ships_drawn = m.ships_drawn;
        self.feed_bytes += m.feed_bytes;
        self.feed_messages += m.feed_messages;
        self.posts += 1;
    }
}
