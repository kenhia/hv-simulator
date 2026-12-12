//! `hv-engine route-check`, the deploy gate (it replaced the Python
//! `hvsim-route-check`, #5289): it must see routes filed after the newest
//! snapshot, and fail a deploy whose artifact no longer compiles one.

use std::path::PathBuf;
use std::process::Command as Proc;
use std::sync::Arc;

use hv_core::clock::SimClock;
use hv_core::time::SimTime;
use hv_sim::store::{LogRow, Store};
use hv_sim::world::DEFAULT_WORLD_SEED;
use hv_sim::{Command, LogSink, Sim, SnapshotPolicy};
use hv_universe::Universe;
use serde_json::json;

const T0: SimTime = SimTime(1_796_083_200_000_000); // 2026-12-01T00:00:00Z
const WALL: SimTime = SimTime(0);

fn artifact_path() -> PathBuf {
    std::env::var_os("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/universe.db")
        })
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.scratch/tests");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    for suffix in ["", "-wal", "-shm"] {
        let mut f = p.clone().into_os_string();
        f.push(suffix);
        let _ = std::fs::remove_file(f);
    }
    p
}

fn route_check(db: &PathBuf) -> (bool, String) {
    let out = Proc::new(env!("CARGO_BIN_EXE_hv-engine"))
        .arg("route-check")
        .env("HVSIM_UNIVERSE_DB", artifact_path())
        .env("HVSIM_ENGINE_DB", db)
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

#[test]
fn route_check_sees_routes_filed_after_the_snapshot() {
    let u = Arc::new(Universe::load(artifact_path()).expect("run `just artifact`"));
    let db = scratch("route-check.db");
    let clock = SimClock {
        rate: 0.0,
        sim_epoch: T0,
        real_epoch: WALL,
    };
    let mut sim = Sim::new(
        Arc::clone(&u),
        DEFAULT_WORLD_SEED,
        clock,
        LogSink::Store(Box::new(Store::open(&db).unwrap())),
        SnapshotPolicy::default(),
        WALL,
    )
    .unwrap();
    let doc = json!({
        "schema": "hvsim.filed-route/v1",
        "ship": "347.13.1",
        "origin": {"system": "sol", "body": "earth"},
        "depart_at": hv_sim::iso::format(T0),
        "legs": [{"mode": "nspace", "to_system": "sol", "to_body": "mars", "layover_s": 0.0}],
    });
    sim.submit(Command::FileRoute { doc }, WALL).unwrap();
    drop(sim); // no closing snapshot: the filing exists only in the log

    let (ok, text) = route_check(&db);
    assert!(ok, "{text}");
    assert!(text.contains("OK (1 against"), "{text}");

    // A filing the artifact cannot fly (an unknown body) fails the gate.
    let mut store = Store::open(&db).unwrap();
    let next = store.log_stats().unwrap().last_log_seq.unwrap() + 1;
    let tx = store.transaction().unwrap();
    let bad = json!({
        "input": {"kind": "route_filed", "ship": "347.13.2", "source": {"by": "command"}, "doc": {
            "schema": "hvsim.filed-route/v1",
            "ship": "347.13.2",
            "origin": {"system": "sol", "body": "earth"},
            "depart_at": hv_sim::iso::format(T0),
            "legs": [{"mode": "nspace", "to_system": "sol", "to_body": "no-such-body", "layover_s": 0.0}],
        }},
        // A whole row, as the engine writes one: the gate reads typed payloads.
        "result": {
            "route_gen": 1, "cycle": null, "segments": 1, "committed": 1,
            "open_junction": null, "depart_us": T0.0, "committed_end_us": T0.0,
            "queue_at_us": null, "forecast_arrival_us": T0.0,
        },
        "children": [],
    });
    Store::append(
        &tx,
        &LogRow {
            log_seq: next,
            seq: 1_000_000_000,
            t_us: T0.0,
            kind: "route_filed".into(),
            ship: Some("347.13.2".into()),
            junction: None,
            payload: bad.to_string(),
            wall_applied: "w".into(),
        },
    )
    .unwrap();
    tx.commit().unwrap();
    let (ok, text) = route_check(&db);
    assert!(!ok, "{text}");
    assert!(text.contains("347.13.2"), "{text}");
}
