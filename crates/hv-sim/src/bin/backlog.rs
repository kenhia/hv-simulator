//! `hv-sim-backlog` — drain a synthetic backlog, for throughput and for the
//! kill-and-restart test.
//!
//! Files one repeating route per ship (the first `--ships` hulls of the artifact,
//! three route shapes: an n-space Earth<->Mars shuttle, an n-space Sphinx<->Gryphon
//! shuttle, and a hyper Manticore<->Grayson loop; with `--junction-every K`, every
//! K-th ship instead loops Sphinx -> Basilisk -> Sphinx through the Manticore
//! Junction's live queue, both ways), then drains the simulation
//! forward in `--step-hours` steps until `--days` of sim time have passed. With
//! `--db`, events go to the SQLite log and a rerun on the same file restarts
//! from it (snapshot + replay) and carries on. Prints one `progress` line per
//! step and `done` at the end; the last line is the throughput.
//!
//! ```text
//! hv-sim-backlog --db .scratch/backlog.db --ships 300 --days 365
//! hv-sim-backlog --ships 300 --days 365 --sink discard
//! hv-sim-backlog --ships 300 --days 30 --sink discard --junction-every 10 --phantom-scale 1
//! ```
//!
//! `--phantom-scale` multiplies every junction's phantom traffic (default 1: the
//! artifact's intensities; 0 turns it off). The last line also reports the
//! applied events by kind, and per junction.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use hv_core::clock::SimClock;
use hv_core::id::Transponder;
use hv_core::time::{SimDuration, SimTime};
use hv_sim::iso;
use hv_sim::store::Store;
use hv_sim::world::{DEFAULT_WORLD_SEED, WorldConfig};
use hv_sim::{Command, LogSink, Sim, SnapshotPolicy};
use hv_universe::Universe;
use serde_json::{Value, json};

/// Sim time the backlog starts at: 2026-12-01T00:00:00Z.
const T0: SimTime = SimTime(1_796_083_200_000_000);

struct Args {
    db: Option<PathBuf>,
    artifact: PathBuf,
    ships: usize,
    days: i64,
    step_hours: i64,
    snapshot_every: u64,
    throttle_ms: u64,
    sink: String,
    phantom_scale: f64,
    junction_every: usize,
}

fn args() -> Args {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut a = Args {
        db: None,
        artifact: std::env::var_os("HVSIM_UNIVERSE_DB")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("build/universe.db")),
        ships: 60,
        days: 365,
        step_hours: 24,
        snapshot_every: 10_000,
        throttle_ms: 0,
        sink: "store".into(),
        phantom_scale: 1.0,
        junction_every: 0,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut val = || it.next().unwrap_or_else(|| panic!("{flag} needs a value"));
        match flag.as_str() {
            "--db" => a.db = Some(PathBuf::from(val())),
            "--artifact" => a.artifact = PathBuf::from(val()),
            "--ships" => a.ships = val().parse().unwrap(),
            "--days" => a.days = val().parse().unwrap(),
            "--step-hours" => a.step_hours = val().parse().unwrap(),
            "--snapshot-every" => a.snapshot_every = val().parse().unwrap(),
            "--throttle-ms" => a.throttle_ms = val().parse().unwrap(),
            "--sink" => a.sink = val(),
            "--phantom-scale" => a.phantom_scale = val().parse().unwrap(),
            "--junction-every" => a.junction_every = val().parse().unwrap(),
            other => panic!("unknown flag {other}"),
        }
    }
    a
}

/// One repeating route for ship `i`.
fn doc(transponder: &str, i: usize, junction_every: usize) -> Value {
    if junction_every > 0 && i % junction_every == 0 {
        return json!({
            "schema": "hvsim.repeating-route/v1",
            "ship": transponder,
            "origin": {"system": "manticore", "body": "manticore:sphinx"},
            "start_at": iso::format(T0 + SimDuration::from_secs((i as i64 * 997) % 86_400)),
            "legs": [
                {"mode": "wormhole", "to_system": "basilisk", "to_body": null},
                {"mode": "nspace", "to_system": "basilisk", "to_body": "basilisk:medusa"},
                {"mode": "wormhole", "to_system": "manticore", "to_body": null},
                {"mode": "nspace", "to_system": "manticore", "to_body": "manticore:sphinx"},
            ],
            "repeat": {
                "layovers": [
                    {"min_s": 0.0, "max_s": 0.0},
                    {"min_s": 3600.0, "max_s": 14400.0},
                    {"min_s": 0.0, "max_s": 0.0},
                    {"min_s": 3600.0, "max_s": 14400.0},
                ],
                "cycles": null,
                "seed": i,
                "rules": [],
            },
        });
    }
    let (origin, legs) = match i % 3 {
        0 => (
            ("sol", "earth"),
            vec![("nspace", "sol", "mars"), ("nspace", "sol", "earth")],
        ),
        1 => (
            ("manticore", "manticore:sphinx"),
            vec![
                ("nspace", "manticore", "manticore:gryphon"),
                ("nspace", "manticore", "manticore:sphinx"),
            ],
        ),
        _ => (
            ("manticore", "manticore:manticore"),
            vec![
                ("hyper", "yeltsins-star", "yeltsins-star:grayson"),
                ("hyper", "manticore", "manticore:manticore"),
            ],
        ),
    };
    json!({
        "schema": "hvsim.repeating-route/v1",
        "ship": transponder,
        "origin": {"system": origin.0, "body": origin.1},
        // Stagger departures over the first day so events do not all coincide.
        "start_at": iso::format(T0 + SimDuration::from_secs((i as i64 * 997) % 86_400)),
        "legs": legs.iter().map(|(m, s, b)| json!({"mode": m, "to_system": s, "to_body": b})).collect::<Vec<_>>(),
        "repeat": {
            "layovers": [{"min_s": 3600.0, "max_s": 14400.0}, {"min_s": 3600.0, "max_s": 14400.0}],
            "cycles": null,
            "seed": i,
            "rules": [],
        },
    })
}

fn main() {
    let a = args();
    let u = Arc::new(Universe::load(&a.artifact).expect("load the artifact"));
    let policy = SnapshotPolicy {
        every_events: a.snapshot_every,
        every_wall: SimDuration::from_secs(3600),
        retain: None,
    };
    // The clock is frozen: the backlog is drained by explicit sim instants, so the
    // run is independent of how fast the host is.
    let wall = SimTime(0);
    let resume = a.db.as_ref().is_some_and(|p| p.exists());
    let mut sim = if resume {
        let store = Store::open(a.db.as_ref().unwrap()).expect("open the store");
        let (sim, r) = Sim::open(Arc::clone(&u), store, policy, wall).expect("restart");
        println!(
            "restored snapshot_log_seq={} replayed={}",
            r.snapshot_log_seq, r.replayed
        );
        sim
    } else {
        let sink = match (&a.db, a.sink.as_str()) {
            (Some(p), _) => LogSink::Store(Box::new(Store::open(p).expect("create the store"))),
            (None, "discard") => LogSink::Discard,
            (None, _) => LogSink::Store(Box::new(Store::in_memory().unwrap())),
        };
        let clock = SimClock {
            rate: 0.0,
            sim_epoch: T0,
            real_epoch: wall,
        };
        let mut sim = Sim::new(
            Arc::clone(&u),
            WorldConfig {
                world_seed: DEFAULT_WORLD_SEED,
                phantom_scale: a.phantom_scale,
            },
            clock,
            sink,
            policy,
            wall,
        )
        .expect("a new world");
        let ships: Vec<Transponder> = u
            .ships
            .iter()
            .filter_map(|s| s.transponder.clone())
            .take(a.ships)
            .collect();
        for (i, tp) in ships.iter().enumerate() {
            sim.submit(
                Command::FileRoute {
                    doc: doc(tp.as_str(), i, a.junction_every),
                },
                wall,
            )
            .expect("file a route");
        }
        println!("ready ships={}", ships.len());
        sim
    };

    let end = T0 + SimDuration::from_secs(a.days * 86_400);
    let step = SimDuration::from_secs(a.step_hours * 3600);
    let started = Instant::now();
    let applied0 = sim.stats().applied;
    let mut t = T0 + step;
    while t <= end {
        if sim.world().last_applied.is_none_or(|last| t >= last) {
            sim.drain_until(t, wall).expect("drain");
            println!(
                "progress t={} log_seq={} pending={}",
                iso::format(t),
                sim.world().last_log_seq(),
                sim.world().pending_len()
            );
            if a.throttle_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(a.throttle_ms));
            }
        }
        t += step;
    }
    sim.snapshot(wall).expect("final snapshot");
    let secs = started.elapsed().as_secs_f64();
    let applied = sim.stats().applied - applied0;
    println!("done log_seq={}", sim.world().last_log_seq());
    let by_kind: Vec<String> = sim
        .stats()
        .by_kind
        .iter()
        .map(|(k, n)| format!("{}={n}", k.as_str()))
        .collect();
    println!("kinds {}", by_kind.join(" "));
    let by_junction: Vec<String> = sim
        .world()
        .junctions
        .iter()
        .filter(|(_, j)| j.transits > 0)
        .map(|(id, j)| format!("{id}={}", j.transits))
        .collect();
    println!("transits {}", by_junction.join(" "));
    println!(
        "throughput applied={applied} seconds={secs:.3} events_per_s={:.0} sink={} snapshots={}",
        applied as f64 / secs,
        if a.db.is_some() {
            "sqlite-file"
        } else {
            a.sink.as_str()
        },
        sim.stats().snapshots
    );
}
