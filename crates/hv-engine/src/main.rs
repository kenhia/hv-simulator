//! `hv-engine` — the engine service binary.
//!
//! ```text
//! hv-engine [serve]        run the service (the default)
//! hv-engine route-check    the deploy gate: every active route compiles against
//!                          this binary's artifact (exit 1 names the ones that do not)
//! hv-engine healthcheck    GET /health on the local port (the container healthcheck)
//! hv-engine contract [--check]   write (or check) contracts/engine-openapi.json
//! ```
//!
//! Environment (all but the first optional):
//!
//! | variable | meaning | default |
//! |---|---|---|
//! | `HVSIM_UNIVERSE_DB` | the compiled universe artifact; missing = refuse to start | — |
//! | `HVSIM_ENGINE_DB` | the event log + snapshots (SQLite) | `hv-engine.db` |
//! | `HVSIM_BIND` | listen address | `0.0.0.0:8000` |
//! | `HVSIM_DEV_CLOCK` | enables `PUT /clock` and `/dev/*` | off |
//! | `HVSIM_INSTANCE` | a label for this deployment, on `/health` and shown by the UI | none |
//! | `HVSIM_UI_DIST` | the built SPA, served at `/ui` | none |
//! | `HVSIM_LOG_RETAIN_DAYS` | log retention in sim days (`off` = never prune) | `7` |
//! | `HVSIM_SNAPSHOT_EVERY` | snapshot every N applied events | `10000` |
//! | `HVSIM_WORLD_SEED` | a new world's seed | `HONR` |
//! | `HVSIM_PHANTOM_SCALE` | a new world's phantom-traffic scale | `1` |

use std::collections::BTreeMap;
use std::error::Error;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use hv_core::id::Transponder;
use hv_core::time::{SimDuration, SimTime};
use hv_engine::{Config, Engine, Started};
use hv_sim::compile::compile_route;
use hv_sim::doc::FiledDoc;
use hv_sim::repeat;
use hv_sim::runner::system_wall;
use hv_sim::store::Store;
use hv_sim::world::route_for;
use hv_sim::{EventBody, EventResult, LogPayload, Sim};
use hv_universe::Universe;
use serde_json::Value;

/// A command's outcome: any error is printed and becomes exit status 1.
type CliResult<T = ()> = Result<T, Box<dyn Error>>;

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn bind() -> String {
    env("HVSIM_BIND").unwrap_or_else(|| "0.0.0.0:8000".into())
}

fn engine_db() -> PathBuf {
    PathBuf::from(env("HVSIM_ENGINE_DB").unwrap_or_else(|| "hv-engine.db".into()))
}

fn universe_db() -> CliResult<PathBuf> {
    env("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .ok_or_else(|| "HVSIM_UNIVERSE_DB is not set".into())
}

fn config() -> CliResult<Config> {
    let mut c = Config::new(universe_db()?);
    c.engine_db = Some(engine_db());
    c.dev = env("HVSIM_DEV_CLOCK").is_some();
    c.instance = env("HVSIM_INSTANCE").filter(|s| !s.is_empty());
    c.retain = match env("HVSIM_LOG_RETAIN_DAYS").as_deref() {
        Some("off" | "never") => None,
        Some(d) => Some(SimDuration::from_secs_f64(
            d.parse::<f64>()
                .map_err(|e| format!("HVSIM_LOG_RETAIN_DAYS: {e}"))?
                * 86_400.0,
        )),
        None => Some(SimDuration::from_secs(7 * 86_400)),
    };
    if let Some(n) = env("HVSIM_SNAPSHOT_EVERY") {
        c.snapshot_every = n
            .parse()
            .map_err(|e| format!("HVSIM_SNAPSHOT_EVERY: {e}"))?;
    }
    if let Some(s) = env("HVSIM_WORLD_SEED") {
        c.world_seed = s.parse().map_err(|e| format!("HVSIM_WORLD_SEED: {e}"))?;
    }
    if let Some(s) = env("HVSIM_PHANTOM_SCALE") {
        c.phantom_scale = s.parse().map_err(|e| format!("HVSIM_PHANTOM_SCALE: {e}"))?;
    }
    Ok(c)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    tokio::select! { () = ctrl_c => {}, () = term => {} }
}

fn serve() -> CliResult {
    let config = config()?;
    let (engine, started) = Engine::start(&config, system_wall)?;
    match started {
        Started::New => eprintln!(
            "hv-engine: new world in {} (seed {}, phantom scale {})",
            engine_db().display(),
            config.world_seed,
            config.phantom_scale
        ),
        Started::Restored {
            snapshot_log_seq,
            replayed,
            migrated,
        } => {
            eprintln!(
                "hv-engine: restored {} from snapshot at log_seq {snapshot_log_seq}, replayed {replayed}",
                engine_db().display()
            );
            if let Some(m) = migrated {
                eprintln!(
                    "hv-engine: the artifact changed under a crash tail: {} rows written by the \
                     previous artifact were re-derived as {} ({} commands re-applied, spec §19)",
                    m.superseded, m.rederived, m.commands
                );
            }
        }
    }
    let engine = Arc::new(engine);
    let ui = env("HVSIM_UI_DIST")
        .map(PathBuf::from)
        .filter(|p| p.join("index.html").is_file());
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        // Housekeeping, not physics: a catch-up's owed snapshot, the events/s meter.
        let tick = Arc::clone(&engine);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(1));
            let mut n = 0u64;
            loop {
                every.tick().await;
                n += 1;
                let e = Arc::clone(&tick);
                let _ = tokio::task::spawn_blocking(move || {
                    e.resync_if_owed();
                    if n % 10 == 0 {
                        e.sample_applied();
                    }
                })
                .await;
            }
        });
        let listener = tokio::net::TcpListener::bind(bind())
            .await
            .map_err(|e| format!("bind {}: {e}", bind()))?;
        eprintln!("hv-engine: listening on {}", bind());
        let feed = Arc::clone(&engine.feed);
        axum::serve(listener, hv_engine::http::router(Arc::clone(&engine), ui))
            .with_graceful_shutdown(async move {
                shutdown_signal().await;
                // Open /feed streams never end on their own; without this a
                // connected browser holds the shutdown open until SIGKILL, and
                // the final snapshot below is never taken.
                feed.close();
            })
            .await
            .map_err(|e| e.to_string())
    })?;
    // A clean shutdown leaves a snapshot at the last applied event, so the next
    // start (perhaps on a new artifact) replays nothing.
    let snap = engine.lock().snapshot(system_wall());
    eprintln!(
        "hv-engine: stopped ({})",
        if snap.is_ok() {
            "snapshot taken"
        } else {
            "snapshot FAILED"
        }
    );
    Ok(())
}

/// The deploy gate (it replaced the Python `hvsim-route-check`, #5289): load the NEW
/// artifact, read the LIVE database's newest snapshot, and recompile every
/// active ship's current route against it. Also refuses a snapshot taken
/// against another contract, which the new engine would refuse to start on.
fn route_check() -> CliResult {
    let u = Universe::load(universe_db()?)?;
    let db = engine_db();
    if !db.exists() {
        println!(
            "route-check: no engine database at {} yet: nothing to check",
            db.display()
        );
        return Ok(());
    }
    let store = Store::open(&db)?;
    if store.snapshot_count()? == 0 {
        println!(
            "route-check: {} holds no world yet: nothing to check",
            db.display()
        );
        return Ok(());
    }
    let world = Sim::latest_snapshot_world(&u, &store)?;
    let snap = store
        .latest_snapshot(&u.contract)?
        .ok_or("route-check: the snapshot vanished while reading it")?;

    // The active set at the snapshot: each ship's filed doc, cycle and departure.
    let mut active: BTreeMap<Transponder, Filed> = BTreeMap::new();
    for (tp, rec) in &world.ships {
        let (Some(route), Some(doc)) = (rec.route.as_ref().filter(|r| r.held.is_none()), &rec.doc)
        else {
            continue;
        };
        active.insert(
            tp.clone(),
            Filed {
                doc: doc.clone(),
                cycle: route.cycle.unwrap_or(0),
                depart: route.compiled.depart_at,
            },
        );
    }
    // A snapshot can be old: overlay the route events logged since, so a route
    // filed after it is checked too, and one aborted since is not. An arrived
    // route stays filed, as it does in Python's gate (#5289), so it is checked.
    let rows = store.rows_after(snap.log_seq)?;
    for row in &rows {
        let payload = LogPayload::parse(&row.payload)?;
        match (payload.input, payload.result) {
            (EventBody::RouteFiled { ship, doc, .. }, EventResult::RouteFiled(filed)) => {
                active.insert(
                    ship,
                    Filed {
                        doc,
                        cycle: filed.cycle.unwrap_or(0),
                        depart: filed.depart,
                    },
                );
            }
            // A refused filing, or an abort: the ship has no active route.
            (EventBody::RouteFiled { ship, .. } | EventBody::RouteAborted { ship }, _) => {
                active.remove(&ship);
            }
            _ => {}
        }
    }

    let (mut ok, mut bad) = (0, Vec::new());
    for (tp, filed) in &active {
        match filed.compiles(&u) {
            Ok(()) => ok += 1,
            Err(e) => bad.push(format!("{tp}: {e}")),
        }
    }
    if bad.is_empty() {
        println!(
            "route-check: active routes OK ({ok} against contract {}; snapshot at log_seq {} + {} rows after)",
            u.contract,
            snap.log_seq,
            rows.len()
        );
        Ok(())
    } else {
        Err(format!(
            "route-check: {} route(s) no longer compile:\n  {}",
            bad.len(),
            bad.join("\n  ")
        )
        .into())
    }
}

/// One ship's active route as the gate re-checks it: the document it filed, and
/// which cycle of it is flying.
struct Filed {
    doc: Value,
    cycle: u64,
    depart: SimTime,
}

impl Filed {
    /// Whether the route still compiles against `u`.
    fn compiles(&self, u: &Universe) -> CliResult {
        let first = match FiledDoc::from_json(&self.doc)? {
            FiledDoc::OneShot(r) => r,
            FiledDoc::Repeating(rep) => repeat::cycle_route(&rep, self.cycle, self.depart),
        };
        compile_route(&route_for(u, &first)?, u)?;
        Ok(())
    }
}

fn healthcheck() -> CliResult {
    let port = bind().rsplit(':').next().unwrap_or("8000").to_string();
    let mut s = TcpStream::connect(format!("127.0.0.1:{port}"))?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    s.write_all(b"GET /health HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    match buf.lines().next() {
        Some(line) if line.contains(" 200 ") => Ok(()),
        other => Err(format!("unhealthy: {other:?}").into()),
    }
}

fn contract(args: &[String]) -> CliResult {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/engine-openapi.json");
    let text = hv_engine::openapi::render();
    if args.iter().any(|a| a == "--check") {
        let current = std::fs::read_to_string(&path).unwrap_or_default();
        if current != text {
            return Err(format!(
                "{} is stale: run `just openapi` and commit the result",
                path.display()
            )
            .into());
        }
        println!("  engine contract: {} matches the engine", path.display());
        return Ok(());
    }
    std::fs::write(&path, text)?;
    println!("wrote {}", path.display());
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        None | Some("serve") => serve(),
        Some("route-check") => route_check(),
        Some("healthcheck") => healthcheck(),
        Some("contract") => contract(&args[1..]),
        Some(other) => Err(format!(
            "unknown command {other:?} (serve | route-check | healthcheck | contract)"
        )
        .into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("hv-engine: {e}");
            ExitCode::FAILURE
        }
    }
}
