//! The Rust service against the committed contract.
//!
//! `contracts/engine-openapi.json` is the API's single source, generated from
//! this crate's types (`hv-engine contract`, slice 11). Every response here is
//! validated against the schema that contract declares for it, so serde and the
//! derived schemas cannot disagree (a field the schema says is required but the
//! serialiser skips, an enum value it does not list). The committed file is
//! checked for drift, and the feed is checked end to end, each message against
//! the contract's `FeedMessage`: a snapshot on connect, then the events a filing
//! causes.

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use hv_engine::{Config, Engine};
use hv_sim::runner::system_wall;
use serde_json::{Value, json};
use tower::ServiceExt;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn engine(dev: bool) -> Arc<Engine> {
    let artifact = std::env::var_os("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("build/universe.db"));
    let mut c = Config::new(artifact);
    c.dev = dev;
    Arc::new(
        Engine::start(&c, system_wall)
            .expect("run `just artifact`")
            .0,
    )
}

struct Contract(Value);

impl Contract {
    fn load() -> Self {
        let text = std::fs::read_to_string(root().join("contracts/engine-openapi.json")).unwrap();
        Self(serde_json::from_str(&text).unwrap())
    }

    /// The 2xx response schema the contract declares for `method path`.
    fn schema(&self, method: &str, path: &str) -> Value {
        let op = &self.0["paths"][path][method];
        let responses = op["responses"].as_object().expect("path in the contract");
        let ok = responses
            .iter()
            .find(|(code, _)| code.starts_with('2'))
            .map(|(_, r)| r)
            .unwrap();
        let mut schema = ok["content"]["application/json"]["schema"].clone();
        schema["components"] = self.0["components"].clone();
        schema
    }

    /// Validate one feed message (`event`, `data`) against `FeedMessage`.
    fn check_feed(&self, event: &str, data: &Value) {
        let mut schema = json!({"$ref": "#/components/schemas/FeedMessage"});
        schema["components"] = self.0["components"].clone();
        let v = jsonschema::draft202012::new(&schema).unwrap();
        let msg = json!({"event": event, "data": data});
        let errors: Vec<String> = v
            .iter_errors(&msg)
            .map(|e| format!("{} at {}", e, e.instance_path()))
            .collect();
        assert!(
            errors.is_empty(),
            "feed {event} does not match the contract:\n  {}",
            errors.join("\n  ")
        );
    }

    fn check(&self, method: &str, path: &str, body: &Value) {
        let schema = self.schema(method, path);
        let v = jsonschema::draft202012::new(&schema).unwrap();
        let errors: Vec<String> = v
            .iter_errors(body)
            .map(|e| format!("{} at {}", e, e.instance_path()))
            .collect();
        assert!(
            errors.is_empty(),
            "{method} {path} does not match the contract:\n  {}\nbody: {}",
            errors.join("\n  "),
            &body.to_string()[..body.to_string().len().min(600)]
        );
    }
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri);
    let req = match body {
        Some(b) => req
            .header("content-type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = serde_json::from_slice(&bytes)
        .unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    (status, v)
}

/// GET `uri` (the contract's `path`), expect 200, validate.
async fn get_ok(app: &axum::Router, c: &Contract, path: &str, uri: &str) -> Value {
    let (s, v) = call(app, "GET", uri, None).await;
    assert_eq!(s, StatusCode::OK, "GET {uri}: {v}");
    c.check("get", path, &v);
    v
}

#[tokio::test(flavor = "multi_thread")]
async fn every_endpoint_matches_the_contract() {
    let c = Contract::load();
    let e = engine(true);
    let app = hv_engine::http::router(Arc::clone(&e), None);

    get_ok(&app, &c, "/health", "/health").await;
    get_ok(&app, &c, "/clock", "/clock").await;
    let systems = get_ok(&app, &c, "/systems", "/systems").await;
    assert!(systems.as_array().unwrap().len() > 100);
    get_ok(&app, &c, "/junctions", "/junctions").await;
    get_ok(&app, &c, "/nations", "/nations").await;
    get_ok(&app, &c, "/wormholes", "/wormholes").await;
    get_ok(&app, &c, "/fleet/ships", "/fleet/ships").await;
    for sys in ["sol", "manticore", "yeltsins-star"] {
        get_ok(&app, &c, "/systems/{system_id}", &format!("/systems/{sys}")).await;
        get_ok(
            &app,
            &c,
            "/systems/{system_id}/places",
            &format!("/systems/{sys}/places"),
        )
        .await;
        get_ok(
            &app,
            &c,
            "/systems/{system_id}/bodies",
            &format!("/systems/{sys}/bodies"),
        )
        .await;
    }
    let d = get_ok(
        &app,
        &c,
        "/systems/{a}/distance/{b}",
        "/systems/manticore/distance/sol",
    )
    .await;
    assert_eq!(d["method"], "frame");
    get_ok(
        &app,
        &c,
        "/junctions/{junction_id}/queue",
        "/junctions/manticore-junction/queue",
    )
    .await;

    // Plan and file three shapes: in-system, hyper, and through the Manticore
    // Junction's live queue.
    let routes = [
        ("1.1.1", ("sol", "earth"), ("sol", "mars")),
        (
            "347.13.1",
            ("manticore", "sphinx"),
            ("yeltsins-star", "grayson"),
        ),
        ("347.13.2", ("manticore", "sphinx"), ("basilisk", "medusa")),
    ];
    for (tp, from, to) in routes {
        let plan = json!({
            "ship": tp,
            "origin": {"system": from.0, "body": from.1},
            "waypoints": [{"system": to.0, "body": to.1, "layover_s": 0}],
        });
        let (s, p) = call(&app, "POST", "/plan", Some(plan)).await;
        assert_eq!(s, StatusCode::OK, "plan {tp}: {p}");
        c.check("post", "/plan", &p);
        let (s, r) = call(&app, "POST", "/fleet/routes", Some(p["filed"].clone())).await;
        assert_eq!(s, StatusCode::CREATED, "file {tp}: {r}");
        c.check("post", "/fleet/routes", &r);
        let st = get_ok(
            &app,
            &c,
            "/fleet/{transponder}/state",
            &format!("/fleet/{tp}/state"),
        )
        .await;
        assert_eq!(st["transponder"], tp);
        get_ok(
            &app,
            &c,
            "/fleet/{transponder}/route",
            &format!("/fleet/{tp}/route"),
        )
        .await;
        let later = "2027-01-01T00:00:00Z";
        get_ok(
            &app,
            &c,
            "/fleet/{transponder}/state",
            &format!("/fleet/{tp}/state?at={later}"),
        )
        .await;
    }
    let fleet = get_ok(&app, &c, "/fleet", "/fleet").await;
    assert_eq!(fleet["ships"].as_array().unwrap().len(), 3);
    assert!(fleet["ships"][0]["filed_at"].is_string());
    get_ok(&app, &c, "/fleet/ships", "/fleet/ships").await;

    // A repeating route, filed by its body (not a planner document).
    let rep = json!({
        "ship": "1.1.1",
        "origin": {"system": "sol", "body": "mars"},
        "legs": [
            {"mode": "nspace", "to_system": "sol", "to_body": "earth", "layover_s": 3600},
            {"mode": "nspace", "to_system": "sol", "to_body": "mars", "layover_s": 3600},
        ],
        "repeat": {"layovers": [{"min_s": 3600, "max_s": 7200}, {"min_s": 3600, "max_s": 7200}], "cycles": null, "seed": 7, "rules": []},
    });
    let (s, r) = call(&app, "POST", "/fleet/routes", Some(rep)).await;
    assert_eq!(s, StatusCode::CREATED, "repeating: {r}");
    assert_eq!(r["cycle"], 1);
    c.check("post", "/fleet/routes", &r);

    // The clock (dev): forward only.
    let (s, clk) = call(
        &app,
        "PUT",
        "/clock",
        Some(json!({"advance_seconds": 3600})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{clk}");
    c.check("put", "/clock", &clk);
    let (s, _) = call(
        &app,
        "PUT",
        "/clock",
        Some(json!({"advance_seconds": -3600})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // Abort: off the board, 404 after.
    let (s, a) = call(&app, "DELETE", "/fleet/347.13.1/route", None).await;
    assert_eq!(s, StatusCode::OK);
    c.check("delete", "/fleet/{transponder}/route", &a);
    let (s, _) = call(&app, "GET", "/fleet/347.13.1/state", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Errors.
    assert_eq!(
        call(&app, "GET", "/systems/nowhere", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, "GET", "/junctions/nope/queue", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, "GET", "/fleet/9.9.9/state", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &app,
            "POST",
            "/junctions/manticore-junction/orders",
            Some(json!({}))
        )
        .await
        .0,
        StatusCode::NOT_IMPLEMENTED
    );

    // Metrics: the Python names and the §12.2 meters.
    let res = app
        .clone()
        .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let text =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    for name in [
        "hvsim_ship_info{",
        "hvsim_ships{phase=\"transit\"}",
        "hvsim_junction_queue_depth{junction=\"manticore-junction\"}",
        "hvsim_events_applied_total{kind=\"route_filed\"}",
        "hvsim_event_apply_seconds_bucket{",
        "hvsim_drain_lag_seconds ",
        "hvsim_event_queue_depth ",
        "hvsim_feed_subscribers ",
        "hvsim_event_log_bytes ",
        "hvsim_event_log_bytes_per_sim_day ",
    ] {
        assert!(text.contains(name), "/metrics lacks {name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dev_knobs_are_gated_and_work() {
    let off = hv_engine::http::router(engine(false), None);
    for (m, uri, body) in [
        ("PUT", "/clock", json!({"rate": 2})),
        ("POST", "/dev/phantom-scale", json!({"factor": 2})),
        ("POST", "/dev/synthetic", json!({"count": 1})),
    ] {
        assert_eq!(
            call(&off, m, uri, Some(body)).await.0,
            StatusCode::FORBIDDEN,
            "{m} {uri}"
        );
    }

    let e = engine(true);
    let app = hv_engine::http::router(Arc::clone(&e), None);
    let (s, v) = call(
        &app,
        "POST",
        "/dev/phantom-scale",
        Some(json!({"factor": 0.5})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(e.lock().world().phantom_scale, 0.5);

    let (s, v) = call(
        &app,
        "POST",
        "/dev/synthetic",
        Some(json!({"count": 25, "seed": 3})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["filed"], 25, "{v}");
    let tps: Vec<String> = serde_json::from_value(v["transponders"].clone()).unwrap();
    assert!(tps.iter().all(|t| t.starts_with("9999.")));
    let fleet = call(&app, "GET", "/fleet", None).await.1;
    assert_eq!(fleet["ships"].as_array().unwrap().len(), 25);
    // The same request again adds 25 more, with fresh hull numbers.
    let v2 = call(
        &app,
        "POST",
        "/dev/synthetic",
        Some(json!({"count": 25, "seed": 3})),
    )
    .await
    .1;
    let tps2: Vec<String> = serde_json::from_value(v2["transponders"].clone()).unwrap();
    assert!(tps2.iter().all(|t| !tps.contains(t)));
    let (s, v) = call(&app, "DELETE", "/dev/synthetic", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["aborted"], 50);
    let fleet = call(&app, "GET", "/fleet", None).await.1;
    assert!(fleet["ships"].as_array().unwrap().is_empty());
}

/// Read SSE frames from a response body until `n` events have arrived.
async fn sse_events(body: Body, n: usize) -> Vec<(String, Option<String>, Value)> {
    let mut body = body.into_data_stream();
    let mut buf = String::new();
    let mut out = Vec::new();
    use futures_util::StreamExt;
    while out.len() < n {
        let chunk = tokio::time::timeout(std::time::Duration::from_secs(10), body.next())
            .await
            .expect("feed message within 10 s")
            .expect("stream open")
            .unwrap();
        buf.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(i) = buf.find("\n\n") {
            let frame: String = buf.drain(..i + 2).collect();
            let (mut ev, mut id, mut data) = (String::new(), None, String::new());
            for line in frame.lines() {
                if let Some(v) = line.strip_prefix("event: ").or(line.strip_prefix("event:")) {
                    ev = v.to_string();
                } else if let Some(v) = line.strip_prefix("id: ").or(line.strip_prefix("id:")) {
                    id = Some(v.to_string());
                } else if let Some(v) = line.strip_prefix("data: ").or(line.strip_prefix("data:")) {
                    data.push_str(v);
                }
            }
            if !ev.is_empty() {
                out.push((ev, id, serde_json::from_str(&data).unwrap_or(Value::Null)));
            }
        }
    }
    out
}

/// A stopping engine ends every open feed stream, so a graceful shutdown is not
/// held open by a connected browser (found in sprint 056: a SIGTERM'd shadow kept
/// serving its subscribers and never reached its final snapshot).
#[tokio::test(flavor = "multi_thread")]
async fn closing_the_feed_ends_open_streams() {
    use futures_util::StreamExt;
    let e = engine(false);
    let app = hv_engine::http::router(Arc::clone(&e), None);
    let res = app
        .oneshot(Request::get("/feed").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let mut body = res.into_body().into_data_stream();
    // The snapshot arrives, then the stream idles (keep-alives only).
    let first = tokio::time::timeout(std::time::Duration::from_secs(10), body.next())
        .await
        .expect("snapshot within 10 s");
    assert!(first.is_some());
    e.feed.close();
    let end = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while body.next().await.is_some() {}
    })
    .await;
    assert!(end.is_ok(), "the stream did not end after FeedHub::close");
}

/// A `Last-Event-ID` past the world's head comes from a different world (the
/// database was reset under the client): it gets a snapshot, not an empty resume.
#[tokio::test(flavor = "multi_thread")]
async fn a_resume_from_ahead_of_the_world_gets_a_snapshot() {
    let e = engine(true);
    let app = hv_engine::http::router(Arc::clone(&e), None);
    // Something in the ring, so an empty-ring fallback is not what is tested.
    let (s, _) = call(
        &app,
        "POST",
        "/fleet/routes",
        Some(json!({
            "ship": "1.1.1", "origin": {"system": "sol", "body": "earth"},
            "legs": [{"mode": "nspace", "to_system": "sol", "to_body": "mars"}],
        })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let res = app
        .oneshot(
            Request::get("/feed")
                .header("last-event-id", "999999")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let got = sse_events(res.into_body(), 1).await;
    assert_eq!(got[0].0, "snapshot");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_feed_snapshots_then_pushes_changes() {
    let e = engine(true);
    let app = hv_engine::http::router(Arc::clone(&e), None);
    // A ship on the board before the client connects.
    let (s, _) = call(
        &app,
        "POST",
        "/fleet/routes",
        Some(json!({
            "ship": "1.1.1", "origin": {"system": "sol", "body": "earth"},
            "legs": [{"mode": "nspace", "to_system": "sol", "to_body": "mars"}],
        })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);

    let res = app
        .clone()
        .oneshot(Request::get("/feed").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body();
    let reader = tokio::spawn(sse_events(body, 3));

    // Let the snapshot go first, then file a junction route and jump the clock.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let plan = call(
        &app,
        "POST",
        "/plan",
        Some(
            json!({"ship": "347.13.2", "origin": {"system": "manticore", "body": "sphinx"},
                    "waypoints": [{"system": "basilisk", "body": "medusa"}]}),
        ),
    )
    .await
    .1;
    assert_eq!(
        call(&app, "POST", "/fleet/routes", Some(plan["filed"].clone()))
            .await
            .0,
        StatusCode::CREATED
    );
    call(&app, "PUT", "/clock", Some(json!({"rate": 2.0}))).await;

    let events = reader.await.unwrap();
    let c = Contract::load();
    for (ev, _, data) in &events {
        c.check_feed(ev, data);
    }
    let (ev, id, snap) = &events[0];
    assert_eq!(ev, "snapshot");
    let snap_seq = snap["log_seq"].as_u64().unwrap();
    assert_eq!(id.as_deref(), Some(snap_seq.to_string().as_str()));
    assert_eq!(snap["ships"].as_array().unwrap().len(), 1);
    let seg = &snap["ships"][0]["segments"][0];
    assert_eq!(seg["status"], "committed");
    assert!(seg["t_start_us"].is_i64() && seg["motion"].is_object());
    assert!(snap["junctions"].as_array().unwrap().len() >= 10);

    // The filing: its route, with an open queue segment and a forecast suffix.
    let (ev, id, route) = &events[1];
    assert_eq!(ev, "route_changed");
    assert!(id.as_deref().unwrap().parse::<u64>().unwrap() > snap_seq);
    assert_eq!(route["transponder"], "347.13.2");
    let statuses: Vec<&str> = route["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["status"].as_str().unwrap())
        .collect();
    assert!(statuses.contains(&"open"), "{statuses:?}");
    assert!(statuses.contains(&"forecast"), "{statuses:?}");
    let fc = route["segments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["status"] == "forecast")
        .unwrap();
    assert_eq!(fc["forecast"]["basis_junction"], "manticore-junction");
    let (ev, _, clock) = &events[2];
    // Phantom traffic may land in between; the clock change is on the way.
    assert!(
        ev == "clock" || ev.starts_with("queue") || ev == "junction_state",
        "{ev}"
    );
    if ev == "clock" {
        assert_eq!(clock["rate"], 2.0);
    }
}

#[test]
fn the_validator_rejects_a_drifted_shape() {
    let c = Contract::load();
    let schema = c.schema("get", "/fleet/{transponder}/state");
    let v = jsonschema::draft202012::new(&schema).unwrap();
    // A phase outside the contract's enum, and a missing required field.
    assert!(!v.is_valid(&json!({"when": "2026-12-01T00:00:00Z", "phase": "warp"})));
    let schema = c.schema("get", "/health");
    let v = jsonschema::draft202012::new(&schema).unwrap();
    assert!(!v.is_valid(
        &json!({"status": "fine", "catching_up": false, "backlog": 0, "instance": null})
    ));
    assert!(
        !v.is_valid(&json!({"status": "ok"})),
        "catching_up, backlog and instance are required"
    );
    assert!(
        v.is_valid(&json!({"status": "ok", "catching_up": false, "backlog": 0, "instance": null}))
    );
    assert!(v.is_valid(
        &json!({"status": "ok", "catching_up": false, "backlog": 0, "instance": "shadow"})
    ));
}

#[test]
fn the_contract_is_current() {
    let path = root().join("contracts/engine-openapi.json");
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == hv_engine::openapi::render(),
        "{} is stale: run `just openapi` (or `cargo run -p hv-engine -- contract`) and commit it",
        path.display()
    );
}
