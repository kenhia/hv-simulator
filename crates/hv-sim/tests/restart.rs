//! Persistence and restart (spec §9): the log + snapshots survive a crash, a
//! restart replays the tail in `log_seq` order and verifies every result, and a
//! process killed mid-backlog finishes with the same log as one that was not.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command as Proc, Stdio};
use std::sync::Arc;

use hv_core::clock::SimClock;
use hv_core::id::Transponder;
use hv_core::time::SimTime;
use hv_sim::iso;
use hv_sim::runner::Runner;
use hv_sim::store::Store;
use hv_sim::world::{DEFAULT_WORLD_SEED, WorldConfig};
use hv_sim::{Command, LogSink, Sim, SimError, SnapshotPolicy};
use hv_universe::Universe;
use serde_json::json;

const T0: SimTime = SimTime(1_796_083_200_000_000);
const WALL: SimTime = SimTime(0);
const DAY: i64 = 86_400_000_000;

fn artifact_path() -> PathBuf {
    std::env::var_os("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/universe.db")
        })
}

fn artifact() -> Arc<Universe> {
    Arc::new(Universe::load(artifact_path()).expect("run `just artifact`"))
}

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hv-sim-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn policy(every: u64) -> SnapshotPolicy {
    SnapshotPolicy {
        every_events: every,
        ..SnapshotPolicy::default()
    }
}

fn shuttle(tp: &str, i: usize) -> serde_json::Value {
    json!({
        "schema": "hvsim.repeating-route/v1",
        "ship": tp,
        "origin": {"system": "sol", "body": "earth"},
        "start_at": iso::format(SimTime(T0.0 + i as i64 * 1_800_000_000)),
        "legs": [
            {"mode": "nspace", "to_system": "sol", "to_body": "mars"},
            {"mode": "nspace", "to_system": "sol", "to_body": "earth"},
        ],
        "repeat": {"layovers": [{"min_s": 600.0, "max_s": 7200.0}, {"min_s": 600.0, "max_s": 7200.0}], "seed": i},
    })
}

/// A fresh store-backed world with eight shuttles filed.
fn seeded(u: &Arc<Universe>, db: &Path, every: u64) -> Sim {
    let clock = SimClock {
        rate: 0.0,
        sim_epoch: T0,
        real_epoch: WALL,
    };
    let store = Store::open(db).unwrap();
    // Real ships only: restart through live phantom traffic, mid-queue, is
    // tests/junction.rs's.
    let mut s = Sim::new(
        Arc::clone(u),
        WorldConfig::quiet(DEFAULT_WORLD_SEED),
        clock,
        LogSink::Store(Box::new(store)),
        policy(every),
        WALL,
    )
    .unwrap();
    let ships: Vec<Transponder> = u
        .ships
        .iter()
        .filter_map(|s| s.transponder.clone())
        .take(8)
        .collect();
    for (i, tp) in ships.iter().enumerate() {
        s.submit(
            Command::FileRoute {
                doc: shuttle(tp.as_str(), i),
            },
            WALL,
        )
        .unwrap();
    }
    s
}

/// The log, minus the diagnostic wall time.
fn log(db: &Path) -> Vec<(u64, u64, i64, String, Option<String>, String)> {
    Store::open(db)
        .unwrap()
        .rows_after(0)
        .unwrap()
        .into_iter()
        .map(|r| (r.log_seq, r.seq, r.t_us, r.kind, r.ship, r.payload))
        .collect()
}

#[test]
fn a_crash_mid_backlog_restarts_to_the_same_log() {
    let u = artifact();
    let dir = tmp("crash");
    let end = SimTime(T0.0 + 120 * DAY);

    // Reference: one uninterrupted run.
    let a = dir.join("a.db");
    let mut s = seeded(&u, &a, 50);
    s.drain_until(end, WALL).unwrap();
    drop(s);

    // Crash: drain part-way (several snapshots, then rows past the last one),
    // and drop the sim without a shutdown snapshot.
    let b = dir.join("b.db");
    let mut s = seeded(&u, &b, 50);
    s.drain_until(SimTime(T0.0 + 47 * DAY), WALL).unwrap();
    let crashed_at = s.world().last_log_seq();
    drop(s);

    let (mut s, r) = Sim::open(Arc::clone(&u), Store::open(&b).unwrap(), policy(50), WALL).unwrap();
    assert!(r.replayed > 0, "rows after the last snapshot were replayed");
    assert!(r.snapshot_log_seq > 0 && r.snapshot_log_seq < crashed_at);
    assert_eq!(s.world().last_log_seq(), crashed_at);
    s.drain_until(end, WALL).unwrap();
    drop(s);

    let (la, lb) = (log(&a), log(&b));
    assert!(la.len() > 500, "{} events", la.len());
    assert_eq!(la, lb);
}

#[test]
fn replay_refuses_a_log_that_does_not_re_derive() {
    let u = artifact();
    let dir = tmp("tamper");
    let db = dir.join("t.db");
    let mut s = seeded(&u, &db, 1_000_000);
    s.drain_until(SimTime(T0.0 + 20 * DAY), WALL).unwrap();
    drop(s);
    // Edit one logged result.
    let con = rusqlite::Connection::open(&db).unwrap();
    con.execute(
        "UPDATE event_log SET payload = replace(payload, '\"next_cycle\":1', '\"next_cycle\":7') \
         WHERE log_seq = (SELECT min(log_seq) FROM event_log WHERE kind = 'route_complete')",
        [],
    )
    .unwrap();
    drop(con);
    match Sim::open(
        Arc::clone(&u),
        Store::open(&db).unwrap(),
        policy(1_000_000),
        WALL,
    ) {
        Err(SimError::ReplayMismatch { .. }) => {}
        other => panic!("expected a replay mismatch, got {:?}", other.map(|_| ())),
    }
}

/// A copy of the artifact with Mars moved out 10 %: same contract, different
/// digest, and every Earth-Mars shuttle compiles to a different route.
fn changed_artifact(dir: &Path) -> Arc<Universe> {
    let path = dir.join("changed-universe.db");
    std::fs::copy(artifact_path(), &path).unwrap();
    let con = rusqlite::Connection::open(&path).unwrap();
    let n = con
        .execute(
            "UPDATE bodies SET a_au = a_au * 1.1 WHERE system_id = 'sol' AND id LIKE '%mars'",
            [],
        )
        .unwrap();
    assert_eq!(n, 1, "moved Mars");
    drop(con);
    Arc::new(Universe::load(&path).unwrap())
}

/// Spec §19: a crash leaves a tail after the last snapshot, and the next start
/// brings a new artifact. Verified replay cannot re-derive that tail; the restart
/// migrates it instead — the tail's commands re-applied at their logged times,
/// everything else re-derived under the new artifact — and the store then
/// restarts cleanly and verifies under the new artifact from there on.
#[test]
fn a_crash_tail_under_a_changed_artifact_is_migrated() {
    let u = artifact();
    let dir = tmp("migrate");
    let db = dir.join("m.db");
    let changed = changed_artifact(&dir);
    assert_ne!(u.digest, changed.digest);

    // Crash with a tail: no snapshot after the initial one, eight filings in it.
    let mut s = seeded(&u, &db, 1_000_000);
    s.drain_until(SimTime(T0.0 + 20 * DAY), WALL).unwrap();
    let tail = s.world().last_log_seq();
    drop(s);
    assert_eq!(
        Store::open(&db)
            .unwrap()
            .meta(hv_sim::ARTIFACT_DIGEST)
            .unwrap(),
        u.digest,
        "a new world records the artifact it is written under"
    );

    // The same artifact still replays it, verified.
    let copy = dir.join("copy.db");
    std::fs::copy(&db, &copy).unwrap();
    let (_, r) = Sim::open(
        Arc::clone(&u),
        Store::open(&copy).unwrap(),
        policy(1_000_000),
        WALL,
    )
    .unwrap();
    assert_eq!((r.replayed, r.migrated), (tail, None));

    // The changed artifact migrates it.
    let (mut s, r) = Sim::open(
        Arc::clone(&changed),
        Store::open(&db).unwrap(),
        policy(1_000_000),
        WALL,
    )
    .unwrap();
    let m = r.migrated.expect("the tail was migrated");
    assert_eq!(m.superseded, tail);
    assert_eq!(m.commands, 8, "every filing in the tail was re-applied");
    assert!(m.rederived >= 8);
    assert_eq!(s.world().last_log_seq(), r.snapshot_log_seq + m.rederived);
    assert_eq!(
        s.world().ships.values().filter(|r| r.doc.is_some()).count(),
        8
    );
    // The shuttles now fly to the moved Mars: the re-derived log differs.
    let after = log(&db);
    assert!(after.iter().any(|row| row.3 == "route_complete"));

    // Run on under the new artifact, crash again, restart: verified, no migration.
    s.drain_until(SimTime(T0.0 + 40 * DAY), WALL).unwrap();
    let crashed_at = s.world().last_log_seq();
    drop(s);
    assert_eq!(
        Store::open(&db)
            .unwrap()
            .meta(hv_sim::ARTIFACT_DIGEST)
            .unwrap(),
        changed.digest
    );
    let (s, r) = Sim::open(
        Arc::clone(&changed),
        Store::open(&db).unwrap(),
        policy(1_000_000),
        WALL,
    )
    .unwrap();
    assert!(r.replayed > 0);
    assert_eq!(r.migrated, None);
    assert_eq!(s.world().last_log_seq(), crashed_at);
}

/// The migration is only for an artifact change: under the same artifact a log
/// that does not re-derive is still a determinism break, refused without
/// touching the log.
#[test]
fn a_mismatch_under_the_same_artifact_is_not_migrated() {
    let u = artifact();
    let dir = tmp("nomigrate");
    let db = dir.join("n.db");
    let mut s = seeded(&u, &db, 1_000_000);
    s.drain_until(SimTime(T0.0 + 20 * DAY), WALL).unwrap();
    drop(s);
    let con = rusqlite::Connection::open(&db).unwrap();
    con.execute(
        "UPDATE event_log SET payload = replace(payload, '\"next_cycle\":1', '\"next_cycle\":7') \
         WHERE log_seq = (SELECT min(log_seq) FROM event_log WHERE kind = 'route_complete')",
        [],
    )
    .unwrap();
    drop(con);
    let before = log(&db);
    assert!(matches!(
        Sim::open(
            Arc::clone(&u),
            Store::open(&db).unwrap(),
            policy(1_000_000),
            WALL
        ),
        Err(SimError::ReplayMismatch { .. })
    ));
    assert_eq!(log(&db), before, "a refused start leaves the log alone");
}

#[test]
fn a_snapshot_from_another_contract_is_refused() {
    let u = artifact();
    let dir = tmp("contract");
    let db = dir.join("c.db");
    drop(seeded(&u, &db, 10));
    let con = rusqlite::Connection::open(&db).unwrap();
    con.execute("UPDATE snapshot SET artifact_version = '0.0.1'", [])
        .unwrap();
    drop(con);
    assert!(matches!(
        Sim::open(Arc::clone(&u), Store::open(&db).unwrap(), policy(10), WALL),
        Err(SimError::ArtifactMismatch { .. })
    ));
}

#[test]
fn snapshots_are_kept_to_three() {
    let u = artifact();
    let dir = tmp("keep");
    let db = dir.join("k.db");
    let mut s = seeded(&u, &db, 20);
    s.drain_until(SimTime(T0.0 + 60 * DAY), WALL).unwrap();
    assert!(s.stats().snapshots > 3);
    assert_eq!(s.store().unwrap().snapshot_count().unwrap(), 3);
}

/// The binary, killed with SIGKILL mid-backlog, then rerun on the same file.
#[test]
fn a_killed_process_restarts_to_the_same_log() {
    let bin = env!("CARGO_BIN_EXE_hv-sim-backlog");
    let dir = tmp("kill");
    let args = |db: &Path| {
        let mut c = Proc::new(bin);
        c.args([
            "--db",
            db.to_str().unwrap(),
            "--ships",
            "30",
            "--days",
            "240",
        ])
        .args(["--step-hours", "24", "--snapshot-every", "300"])
        // Every fourth ship loops through the Manticore Junction's live queue;
        // phantom traffic off keeps the debug-build run short.
        .args(["--junction-every", "4", "--phantom-scale", "0"])
        .args(["--artifact", artifact_path().to_str().unwrap()]);
        c
    };

    let clean = dir.join("clean.db");
    let out = args(&clean).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let killed = dir.join("killed.db");
    let mut child = args(&killed)
        .args(["--throttle-ms", "20"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    // Wait for well into the backlog, then kill -9.
    let mut progress = 0;
    for line in lines.by_ref() {
        let line = line.unwrap();
        assert!(
            !line.starts_with("done"),
            "finished before it could be killed"
        );
        if line.starts_with("progress") {
            progress += 1;
            if progress == 60 {
                break;
            }
        }
    }
    child.kill().unwrap();
    child.wait().unwrap();

    let out = args(&killed).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.starts_with("restored"), "{stdout}");
    assert_eq!(log(&clean), log(&killed));
}

#[test]
fn the_background_drain_applies_events_as_the_clock_reaches_them() {
    let u = artifact();
    fn wall() -> SimTime {
        hv_sim::runner::system_wall()
    }
    // A clock running 100 000x real time from just before departure.
    let now = wall();
    let clock = SimClock {
        rate: 100_000.0,
        sim_epoch: SimTime(T0.0 - 60_000_000),
        real_epoch: now,
    };
    let sim = Sim::new(
        Arc::clone(&u),
        DEFAULT_WORLD_SEED,
        clock,
        LogSink::Memory(Vec::new()),
        SnapshotPolicy::default(),
        now,
    )
    .unwrap();
    let runner = Runner::spawn(sim, wall);
    let doc = json!({
        "schema": "hvsim.filed-route/v1",
        "ship": "347.5.1",
        "origin": {"system": "sol", "body": "earth"},
        "depart_at": iso::format(T0),
        "legs": [{"mode": "nspace", "to_system": "sol", "to_body": "mars", "layover_s": 0.0}],
    });
    runner.submit(Command::FileRoute { doc }).unwrap();
    // Earth->Mars is a few hours: under a second of wall time at this rate.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let done = runner
            .lock()
            .memory_log()
            .iter()
            .any(|r| r.kind == "route_complete");
        if done {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the drain never reached the completion"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(runner.last_error().is_none());
    let sim = runner.stop();
    // Never beyond now: the completion's time is not after the clock's now.
    let last = sim.memory_log().last().unwrap().t_us;
    assert!(last <= sim.now(wall()).0);
}
