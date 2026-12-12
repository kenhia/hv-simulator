//! The HTTP contract, generated from the Rust service: `contracts/engine-openapi.json`.
//!
//! Since slice 11 this is the **single source** of the API's shape. The request
//! and response types ([`crate::api`], [`crate::wire`], [`crate::feed`],
//! [`crate::dev`]) derive their JSON Schemas (`schemars`); this module adds the
//! routes and writes one OpenAPI 3.1 document. `hv-engine contract` writes it,
//! `hv-engine contract --check` is the drift gate in `just contracts`, and the
//! UI's `ui/src/lib/api.gen.ts` is generated from it (openapi-typescript).
//!
//! The feed (`GET /feed`, server-sent events) is in the same document: its
//! message union is `FeedMessage`, under the path's `text/event-stream` content,
//! so the UI's feed types come from the same file as its HTTP types.
//!
//! Two rules the generator applies to the derived schemas:
//!
//! - **Responses are required-and-nullable.** Every response field is always
//!   serialised (`null` when absent), so every property of a schema that is only
//!   reachable from responses is listed in `required`.
//! - **`motion`** is described per segment kind ([`motion_schema`]) rather than
//!   left as "any JSON", so a client can type the parameters it evaluates.

use std::collections::BTreeSet;

use schemars::generate::{SchemaGenerator, SchemaSettings};
use schemars::{JsonSchema, Schema};
use serde_json::{Map, Value, json};

use crate::api::*;
use crate::dev::{PhantomScaleRequest, SyntheticOut, SyntheticRequest, UiMetricsIn};
use crate::feed::FeedMessage;

/// `{"detail": "..."}`: every error the service returns.
#[derive(Clone, Debug, serde::Serialize, JsonSchema)]
pub struct ErrorOut {
    pub detail: String,
}

/// `DELETE /dev/synthetic`.
#[derive(Clone, Debug, serde::Serialize, JsonSchema)]
pub struct SyntheticRemovedOut {
    pub aborted: u64,
}

/// `POST /dev/phantom-scale`.
#[derive(Clone, Debug, serde::Serialize, JsonSchema)]
pub struct PhantomScaleOut {
    pub phantom_scale: f64,
}

/// `POST /dev/ui-metrics`.
#[derive(Clone, Debug, serde::Serialize, JsonSchema)]
pub struct UiMetricsOut {
    /// Posts received since the service started, all browsers.
    pub posts: u64,
}

/// A segment's closed-form parameters, per kind (spec §15.8). Vectors are
/// `[x, y, z]` metres in the segment's frame (a hyper cruise's in apparent
/// units); a client evaluates these and never invents them.
pub fn motion_schema(_: &mut SchemaGenerator) -> Schema {
    let vec3 = json!({
        "type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3
    });
    let profile = json!({
        "type": "object",
        "required": ["distance", "accel", "v_max", "v_peak", "t_accel", "t_coast"],
        "properties": {
            "distance": {"type": "number"}, "accel": {"type": "number"},
            "v_max": {"type": "number"}, "v_peak": {"type": "number"},
            "t_accel": {"type": "number"}, "t_coast": {"type": "number"},
        },
    });
    let trajectory = json!({
        "type": "object",
        "required": ["origin", "direction", "profile"],
        "properties": {"origin": vec3, "direction": vec3, "profile": profile},
    });
    let string = json!({"type": "string"});
    let opt_string = json!({"type": ["string", "null"]});
    json!({
        "title": "Motion",
        "description": "The kind's closed-form parameters (spec §15.8). A transit's \
            position at elapsed t is origin + direction * d(t), with d the flip-and-burn \
            profile; a hyper cruise's the same in the galactic frame, apparent units.",
        "anyOf": [
            {"title": "TransitMotion", "type": "object", "required": ["system", "trajectory"],
             "properties": {"system": string, "trajectory": trajectory}},
            {"title": "LayoverMotion", "type": "object", "required": ["system", "body"],
             "properties": {"system": string, "body": string}},
            {"title": "HyperCruiseMotion", "type": "object",
             "required": ["from_system", "to_system", "trajectory", "band"],
             "properties": {
                "from_system": string, "to_system": string, "trajectory": trajectory,
                "band": {"type": "object", "required": ["band_order", "name", "velocity_multiplier"],
                         "properties": {"band_order": {"type": "integer"}, "name": string,
                                        "velocity_multiplier": {"type": "number"}}},
             }},
            {"title": "WormholeQueueMotion", "type": "object",
             "required": ["from_system", "to_system", "junction", "nexus", "queue_ahead"],
             "properties": {
                "from_system": string, "to_system": string, "junction": opt_string,
                "nexus": {"anyOf": [vec3, {"type": "null"}]},
                "queue_ahead": {"anyOf": [{"type": "array", "items": {"type": "integer"}},
                                          {"type": "null"}]},
             }},
            {"title": "WormholeTransitMotion", "type": "object",
             "required": ["from_system", "to_system"],
             "properties": {"from_system": string, "to_system": string}},
        ],
    })
    .try_into()
    .unwrap_or_default()
}

#[derive(Clone, Copy)]
enum Param {
    Path(&'static str),
    /// The optional `?at=` instant.
    At,
}

struct Op {
    method: &'static str,
    path: &'static str,
    id: &'static str,
    summary: &'static str,
    params: &'static [Param],
    body: Option<Value>,
    /// Status, content type, schema.
    ok: (u16, &'static str, Value),
}

fn op(
    method: &'static str,
    path: &'static str,
    id: &'static str,
    summary: &'static str,
    params: &'static [Param],
    body: Option<Value>,
    ok: Value,
) -> Op {
    Op {
        method,
        path,
        id,
        summary,
        params,
        body,
        ok: (200, "application/json", ok),
    }
}

fn s<T: JsonSchema>(g: &mut SchemaGenerator) -> Value {
    g.subschema_for::<T>().to_value()
}

fn ops(g: &mut SchemaGenerator) -> Vec<Op> {
    use Param::{At, Path};
    const TP: &[Param] = &[Path("transponder")];
    const TP_AT: &[Param] = &[Path("transponder"), At];
    const SYS_AT: &[Param] = &[Path("system_id"), At];
    let mut v = vec![
        op(
            "get",
            "/health",
            "health",
            "Liveness, and whether the drain is catching up",
            &[],
            None,
            s::<HealthOut>(g),
        ),
        op(
            "get",
            "/systems",
            "list_systems",
            "Every system, placed or stub",
            &[],
            None,
            s::<Vec<SystemOut>>(g),
        ),
        op(
            "get",
            "/systems/{system_id}",
            "get_system",
            "One system: stars, hyper limit, binary",
            SYS_AT,
            None,
            s::<SystemDetail>(g),
        ),
        op(
            "get",
            "/systems/{system_id}/places",
            "list_places",
            "Stations and other places, positioned",
            SYS_AT,
            None,
            s::<Vec<PlaceOut>>(g),
        ),
        op(
            "get",
            "/systems/{system_id}/bodies",
            "list_bodies",
            "Planets and moons, positioned",
            SYS_AT,
            None,
            s::<Vec<BodyOut>>(g),
        ),
        op(
            "get",
            "/systems/{a}/distance/{b}",
            "system_distance",
            "Light-years between two systems",
            &[Path("a"), Path("b")],
            None,
            s::<DistanceOut>(g),
        ),
        op(
            "get",
            "/junctions",
            "list_junctions",
            "Every wormhole junction, with its nexus",
            &[],
            None,
            s::<Vec<JunctionOut>>(g),
        ),
        op(
            "get",
            "/junctions/{junction_id}/queue",
            "junction_queue",
            "A junction's live queue, each entry with its forecast transit",
            &[Path("junction_id"), At],
            None,
            s::<JunctionQueue>(g),
        ),
        op(
            "get",
            "/nations",
            "list_nations",
            "Every star nation",
            &[],
            None,
            s::<Vec<NationOut>>(g),
        ),
        op(
            "get",
            "/wormholes",
            "list_wormholes",
            "Every wormhole link",
            &[],
            None,
            s::<Vec<WormholeLinkOut>>(g),
        ),
        op(
            "post",
            "/plan",
            "plan_route",
            "Plan and preview a route (computed, not filed)",
            &[],
            Some(s::<PlanRequest>(g)),
            s::<PlanOut>(g),
        ),
        op(
            "get",
            "/fleet",
            "fleet_board",
            "Every ship with an active route",
            &[At],
            None,
            s::<FleetOut>(g),
        ),
        op(
            "get",
            "/fleet/ships",
            "ship_catalog",
            "Every registered ship, and where an idle one is",
            &[],
            None,
            s::<Vec<ShipCatalogEntry>>(g),
        ),
        op(
            "get",
            "/fleet/{transponder}/state",
            "ship_state",
            "Where a ship is, and what it is doing",
            TP_AT,
            None,
            s::<StateOut>(g),
        ),
        op(
            "get",
            "/fleet/{transponder}/route",
            "ship_route",
            "A ship's active route, segment by segment",
            TP,
            None,
            s::<RouteOut>(g),
        ),
        op(
            "delete",
            "/fleet/{transponder}/route",
            "abort_route",
            "Abort a ship's route; it holds where it is",
            TP,
            None,
            s::<AbortOut>(g),
        ),
        op(
            "get",
            "/clock",
            "get_clock",
            "The sim clock",
            &[],
            None,
            s::<ClockOut>(g),
        ),
        op(
            "put",
            "/clock",
            "set_clock",
            "Set the clock's rate or jump it (dev only)",
            &[],
            Some(s::<ClockUpdate>(g)),
            s::<ClockOut>(g),
        ),
        op(
            "post",
            "/dev/phantom-scale",
            "set_phantom_scale",
            "Scale every junction's phantom traffic (dev only)",
            &[],
            Some(s::<PhantomScaleRequest>(g)),
            s::<PhantomScaleOut>(g),
        ),
        op(
            "post",
            "/dev/synthetic",
            "add_synthetic",
            "File generated ships on repeating routes (dev only)",
            &[],
            Some(s::<SyntheticRequest>(g)),
            s::<SyntheticOut>(g),
        ),
        op(
            "delete",
            "/dev/synthetic",
            "remove_synthetic",
            "Abort every generated ship (dev only)",
            &[],
            None,
            s::<SyntheticRemovedOut>(g),
        ),
        op(
            "post",
            "/dev/ui-metrics",
            "record_ui_metrics",
            "A browser's frame meters (not dev-gated: it commands nothing)",
            &[],
            Some(s::<UiMetricsIn>(g)),
            s::<UiMetricsOut>(g),
        ),
    ];
    let mut file = op(
        "post",
        "/fleet/routes",
        "file_route",
        "File a route for a ship",
        &[],
        Some(s::<FiledRouteIn>(g)),
        s::<RouteOut>(g),
    );
    file.ok.0 = 201;
    v.push(file);
    let mut feed = op(
        "get",
        "/feed",
        "feed",
        "The push feed (server-sent events): a snapshot, then one message per change. \
         Each message's SSE `event:` is the `event` tag of FeedMessage and its `data:` the \
         matching `data` object; `id:` is the causing event's log_seq. Resume with \
         Last-Event-ID.",
        &[],
        None,
        s::<FeedMessage>(g),
    );
    feed.ok.1 = "text/event-stream";
    v.push(feed);
    let mut metrics = op(
        "get",
        "/metrics",
        "metrics",
        "Prometheus metrics",
        &[],
        None,
        json!({"type": "string"}),
    );
    metrics.ok.1 = "text/plain";
    v.push(metrics);
    v
}

fn parameter(p: Param) -> Value {
    match p {
        Param::Path(name) => json!({
            "name": name, "in": "path", "required": true, "schema": {"type": "string"}
        }),
        Param::At => json!({
            "name": "at", "in": "query", "required": false,
            "description": "An instant (ISO-8601); default sim-now.",
            "schema": {"type": "string", "format": "date-time"}
        }),
    }
}

/// The component names `root` reaches, through `$ref`s, transitively.
fn reachable(root: &Value, defs: &Map<String, Value>, out: &mut BTreeSet<String>) {
    match root {
        Value::Object(m) => {
            if let Some(Value::String(r)) = m.get("$ref")
                && let Some(name) = r.strip_prefix("#/components/schemas/")
                && out.insert(name.to_string())
                && let Some(d) = defs.get(name)
            {
                reachable(d, defs, out);
            }
            for v in m.values() {
                reachable(v, defs, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|v| reachable(v, defs, out)),
        _ => {}
    }
}

/// Mark every property of `schema` (and of its inline object subschemas) required.
fn require_all(schema: &mut Value) {
    if let Value::Object(m) = schema {
        if let Some(Value::Object(props)) = m.get("properties") {
            let names: Vec<Value> = props.keys().cloned().map(Value::String).collect();
            m.insert("required".into(), Value::Array(names));
        }
        for key in ["oneOf", "anyOf", "allOf"] {
            if let Some(Value::Array(subs)) = m.get_mut(key) {
                subs.iter_mut().for_each(require_all);
            }
        }
    }
}

pub fn document() -> Value {
    let mut settings = SchemaSettings::draft2020_12();
    settings.definitions_path = "/components/schemas".into();
    let mut g = SchemaGenerator::new(settings);
    let ops = ops(&mut g);
    let error = s::<ErrorOut>(&mut g);
    let mut defs: Map<String, Value> = g.take_definitions(true).into_iter().collect();

    // Responses are required-and-nullable: every schema reachable only from a
    // response gets every property required.
    let mut req = BTreeSet::new();
    for o in &ops {
        if let Some(b) = &o.body {
            reachable(b, &defs, &mut req);
        }
    }
    for (name, schema) in defs.iter_mut() {
        if !req.contains(name) {
            require_all(schema);
        }
    }

    let mut paths = Map::new();
    for o in &ops {
        let mut operation = json!({
            "operationId": o.id,
            "summary": o.summary,
            "responses": {
                o.ok.0.to_string(): {
                    "description": "OK",
                    "content": {o.ok.1: {"schema": o.ok.2}},
                },
                "default": {
                    "description": "An error: 403 dev-only, 404 unknown, 422 refused, 501 reserved",
                    "content": {"application/json": {"schema": error}},
                },
            },
        });
        if !o.params.is_empty() {
            operation["parameters"] = o.params.iter().map(|p| parameter(*p)).collect();
        }
        if let Some(b) = &o.body {
            operation["requestBody"] = json!({
                "required": true, "content": {"application/json": {"schema": b}}
            });
        }
        let entry = paths
            .entry(o.path.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        entry[o.method] = operation;
    }

    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Honorverse Ship Simulator",
            "description": "The hv-engine service: it loads a compiled universe artifact, accepts \
                filed routes by transponder, runs the event model, and answers where everything \
                is at a time. Units are human-facing (km/AU, km/s + fraction of c, g) except on \
                the feed, whose segments carry SI parameters for a client to evaluate. Generated \
                from crates/hv-engine by `hv-engine contract` (`just openapi`); do not edit.",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "paths": paths,
        "components": {"schemas": defs},
    })
}

pub fn render() -> String {
    serde_json::to_string_pretty(&document()).unwrap_or_default() + "\n"
}
