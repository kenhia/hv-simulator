//! Slice 10's additions to the simulation (spec §9.2, §12): the phantom-scale
//! knob as a logged command, log pruning below a retained snapshot, synthetic
//! hulls that name their template, and the observer the feed hangs off.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use hv_core::clock::SimClock;
use hv_core::time::{SimDuration, SimTime};
use hv_sim::iso;
use hv_sim::junction::Service;
use hv_sim::store::Store;
use hv_sim::world::DEFAULT_WORLD_SEED;
use hv_sim::{Command, EventKind, LogSink, Sim, SnapshotPolicy, synthetic};
use hv_universe::Universe;
use serde_json::json;

const T0: SimTime = SimTime(1_796_083_200_000_000); // 2026-12-01T00:00:00Z
const WALL: SimTime = SimTime(0);
const HOUR: i64 = 3_600_000_000;
const DAY: i64 = 24 * HOUR;

fn artifact() -> Arc<Universe> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = std::env::var_os("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("build/universe.db"));
    Arc::new(Universe::load(&path).expect("run `just artifact`"))
}

/// A frozen clock at `T0`: sim time moves only by forward jumps.
fn clock() -> SimClock {
    SimClock {
        rate: 0.0,
        sim_epoch: T0,
        real_epoch: WALL,
    }
}

fn jump(sim: &mut Sim, to: SimTime) {
    sim.submit(
        Command::SetClock {
            rate: 0.0,
            jump_to: Some(to),
        },
        WALL,
    )
    .unwrap();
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

fn phantoms(sim: &Sim) -> u64 {
    sim.stats()
        .by_kind
        .get(&EventKind::PhantomArrival)
        .copied()
        .unwrap_or(0)
}

#[test]
fn phantom_scale_is_a_logged_command_that_replays() {
    let u = artifact();
    let db = scratch("knobs-scale.db");
    let mut sim = Sim::new(
        Arc::clone(&u),
        DEFAULT_WORLD_SEED,
        clock(),
        LogSink::Store(Box::new(Store::open(&db).unwrap())),
        SnapshotPolicy::default(),
        WALL,
    )
    .unwrap();
    jump(&mut sim, SimTime(T0.0 + DAY));
    let at_one = phantoms(&sim);
    assert!(
        at_one > 100,
        "a day of phantom traffic at scale 1: {at_one}"
    );

    // Scale 0: every junction's pending arrival is withdrawn; nothing arrives.
    sim.submit(Command::SetPhantomScale { factor: 0.0 }, WALL)
        .unwrap();
    assert_eq!(sim.world().phantom_scale, 0.0);
    assert!(
        sim.world()
            .junctions
            .values()
            .all(|j| j.next_phantom.is_none())
    );
    jump(&mut sim, SimTime(T0.0 + 2 * DAY));
    assert_eq!(phantoms(&sim), at_one, "no phantoms at scale 0");

    // Scale 4: four times every L. The M/D/1 calibration saturates (rho < 1),
    // so arrivals rise by the ratio of the calibrated rates, not by four.
    sim.submit(Command::SetPhantomScale { factor: 4.0 }, WALL)
        .unwrap();
    jump(&mut sim, SimTime(T0.0 + 3 * DAY));
    let at_four = phantoms(&sim) - at_one;
    let svc = Service::of(&u);
    let rate = |scale: f64| -> f64 {
        u.junctions
            .iter()
            .map(|j| svc.phantom_rate(j.traffic_intensity.unwrap_or(0.0) * scale))
            .sum()
    };
    let expected = rate(4.0) / rate(1.0);
    let measured = at_four as f64 / at_one as f64;
    assert!(expected > 1.1, "the knob must matter: {expected}");
    assert!(
        (measured / expected - 1.0).abs() < 0.1,
        "arrivals rose {measured:.3}x, the calibrated rates say {expected:.3}x"
    );
    assert!(
        sim.submit(Command::SetPhantomScale { factor: -1.0 }, WALL)
            .is_err()
    );

    // The command is in the log, and a restart replays it to the same world.
    let world = sim.world().clone();
    drop(sim);
    let (sim, r) = Sim::open(
        Arc::clone(&u),
        Store::open(&db).unwrap(),
        SnapshotPolicy::default(),
        WALL,
    )
    .unwrap();
    assert!(r.replayed > 0);
    assert_eq!(sim.world().phantom_scale, 4.0);
    assert_eq!(*sim.world(), world);
}

#[test]
fn pruning_keeps_the_window_and_restartability() {
    let u = artifact();
    let db = scratch("knobs-prune.db");
    let policy = SnapshotPolicy {
        every_events: 500,
        retain: Some(SimDuration(DAY)),
        ..SnapshotPolicy::default()
    };
    let mut sim = Sim::new(
        Arc::clone(&u),
        DEFAULT_WORLD_SEED,
        clock(),
        LogSink::Store(Box::new(Store::open(&db).unwrap())),
        policy,
        WALL,
    )
    .unwrap();
    for d in 1..=5 {
        jump(&mut sim, SimTime(T0.0 + d * DAY));
    }
    let stats = sim.store().unwrap().log_stats().unwrap();
    assert!(sim.stats().pruned_rows > 0, "five days, one retained");
    let span = stats.last_t_us.unwrap() - stats.first_t_us.unwrap();
    // At least the retention window is kept, and not much more than it plus
    // the stretch back to the oldest of the three retained snapshots.
    assert!(span >= DAY - HOUR, "kept {span} µs");
    assert!(span < 3 * DAY, "kept {span} µs");
    assert_eq!(
        stats.rows,
        stats.last_log_seq.unwrap() - stats.first_log_seq.unwrap() + 1
    );
    assert!(stats.db_bytes > 0);

    // A restart still has everything it needs.
    let world = sim.world().clone();
    drop(sim);
    let (sim, _) = Sim::open(Arc::clone(&u), Store::open(&db).unwrap(), policy, WALL).unwrap();
    assert_eq!(*sim.world(), world);
}

#[test]
fn synthetic_ships_fly_as_their_template() {
    let u = artifact();
    let k = u
        .ships
        .iter()
        .position(|s| s.transponder.as_ref().map(|s| s.as_str()) == Some("347.13.1"))
        .unwrap();
    let tp = synthetic::transponder(k, 7);
    let eff = synthetic::effective_ship(&u, &tp).unwrap();
    assert_eq!(
        eff.transponder.as_ref().map(|s| s.as_str()),
        Some("347.13.1")
    );
    assert!(synthetic::effective_ship(&u, &"9999.999999.1".into()).is_none());

    let mut sim = Sim::new(
        Arc::clone(&u),
        hv_sim::world::WorldConfig::quiet(DEFAULT_WORLD_SEED),
        clock(),
        LogSink::Memory(Vec::new()),
        SnapshotPolicy::default(),
        WALL,
    )
    .unwrap();
    let doc = json!({
        "schema": "hvsim.filed-route/v1",
        "ship": tp,
        "origin": {"system": "sol", "body": "earth"},
        "depart_at": iso::format(T0),
        "legs": [{"mode": "nspace", "to_system": "sol", "to_body": "mars", "layover_s": 0.0}],
    });
    sim.submit(Command::FileRoute { doc }, WALL).unwrap();
    let st = sim.state_at(&tp, SimTime(T0.0 + HOUR), WALL).unwrap();
    assert_eq!(st.phase, hv_core::segment::Phase::Transit);
    sim.submit(Command::AbortRoute { ship: tp.clone() }, WALL)
        .unwrap();
}

#[test]
fn the_observer_sees_every_applied_event_in_order() {
    let u = artifact();
    let mut sim = Sim::new(
        Arc::clone(&u),
        DEFAULT_WORLD_SEED,
        clock(),
        LogSink::Discard,
        SnapshotPolicy::default(),
        WALL,
    )
    .unwrap();
    let seen: Arc<Mutex<Vec<u64>>> = Arc::default();
    let sink = Arc::clone(&seen);
    sim.set_observer(Box::new(move |a, world, _| {
        assert_eq!(a.log_seq, world.last_log_seq());
        sink.lock().unwrap().push(a.log_seq);
    }));
    jump(&mut sim, SimTime(T0.0 + DAY));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len() as u64, sim.stats().applied);
    assert!(seen.windows(2).all(|w| w[1] == w[0] + 1));
    let h = &sim.stats().apply_seconds[&EventKind::PhantomArrival];
    assert_eq!(h.count, sim.stats().by_kind[&EventKind::PhantomArrival]);
    assert_eq!(*h.buckets.last().unwrap(), h.count, "all under a second");
}
