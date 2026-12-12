//! The live junction queue (spec §6) against the real artifact — the tests §13
//! owes for slice 9, and the cases around them:
//!
//! - determinism: the same commands give byte-identical `event_log` payloads;
//! - two ships crossing comm range in the same microsecond order by filing;
//! - phantom traffic's mean depth over a long run is within tolerance of `L`, on
//!   junctions with no real ships (§6.4 says why);
//! - a restart mid-queue gives the same log;
//! - chained junctions (the wait at the first moves the arrival at the second),
//!   an abort at the head, and a stub terminus.

use std::path::PathBuf;
use std::sync::Arc;

use hv_core::clock::SimClock;
use hv_core::segment::Phase;
use hv_core::time::{SimDuration, SimTime};
use hv_sim::iso;
use hv_sim::junction::Service;
use hv_sim::store::{LogRow, Store};
use hv_sim::world::{DEFAULT_WORLD_SEED, ShipStatus, WorldConfig};
use hv_sim::{Command, LogSink, Sim, SnapshotPolicy};
use hv_universe::Universe;
use serde_json::{Value, json};

const T0: SimTime = SimTime(1_796_083_200_000_000); // 2026-12-01T00:00:00Z
const WALL: SimTime = SimTime(0);
const HOUR: i64 = 3_600_000_000;
const DAY: i64 = 24 * HOUR;
/// Three Agamemnon-class hulls with no overrides: identical ships.
const A1: &str = "347.13.1";
const A2: &str = "347.13.2";
const A3: &str = "347.13.3";

fn artifact() -> Arc<Universe> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = std::env::var_os("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("build/universe.db"));
    Arc::new(Universe::load(&path).expect("run `just artifact`"))
}

fn clock() -> SimClock {
    SimClock {
        rate: 0.0,
        sim_epoch: SimTime(T0.0 - DAY),
        real_epoch: WALL,
    }
}

fn sim_with(u: &Arc<Universe>, config: WorldConfig, sink: LogSink) -> Sim {
    Sim::new(
        Arc::clone(u),
        config,
        clock(),
        sink,
        SnapshotPolicy::default(),
        WALL,
    )
    .unwrap()
}

fn quiet(u: &Arc<Universe>) -> Sim {
    sim_with(
        u,
        WorldConfig::quiet(DEFAULT_WORLD_SEED),
        LogSink::Memory(Vec::new()),
    )
}

fn busy(u: &Arc<Universe>) -> Sim {
    sim_with(u, DEFAULT_WORLD_SEED.into(), LogSink::Memory(Vec::new()))
}

fn one_shot(ship: &str, depart: SimTime, origin: (&str, &str), legs: Value) -> Value {
    json!({
        "schema": "hvsim.filed-route/v1",
        "ship": ship,
        "origin": {"system": origin.0, "body": origin.1},
        "depart_at": iso::format(depart),
        "legs": legs,
    })
}

/// Sphinx -> the Manticore Junction -> Basilisk -> Medusa.
fn to_basilisk(ship: &str, depart: SimTime) -> Value {
    one_shot(
        ship,
        depart,
        ("manticore", "manticore:sphinx"),
        json!([
            {"mode": "wormhole", "to_system": "basilisk", "to_body": null, "layover_s": 0.0},
            {"mode": "nspace", "to_system": "basilisk", "to_body": "basilisk:medusa", "layover_s": 0.0},
        ]),
    )
}

fn file(s: &mut Sim, doc: Value) {
    s.submit(Command::FileRoute { doc }, WALL).unwrap();
}

fn run_to(s: &mut Sim, t: SimTime) {
    s.submit(
        Command::SetClock {
            rate: 0.0,
            jump_to: Some(t),
        },
        WALL,
    )
    .unwrap();
}

fn payload(r: &LogRow) -> Value {
    serde_json::from_str(&r.payload).unwrap()
}

/// The applied rows of `kind` that concern `who` (ship or junction column).
fn rows<'a>(s: &'a Sim, kind: &str, who: &str) -> Vec<&'a LogRow> {
    s.memory_log()
        .iter()
        .filter(|r| {
            r.kind == kind
                && (r.ship.as_deref() == Some(who)
                    || (r.junction.as_deref() == Some(who) && r.ship.is_none()))
        })
        .collect()
}

/// `transit_start` rows whose head was `ship`.
fn transits_of<'a>(s: &'a Sim, ship: &str) -> Vec<&'a LogRow> {
    s.memory_log()
        .iter()
        .filter(|r| r.kind == "transit_start" && payload(r)["result"]["entrant"] == ship)
        .collect()
}

#[test]
fn the_same_commands_give_a_byte_identical_log() {
    let u = artifact();
    let run = || {
        let mut s = busy(&u);
        file(&mut s, to_basilisk(A1, T0));
        file(&mut s, to_basilisk(A2, SimTime(T0.0 + 600_000_000)));
        run_to(&mut s, SimTime(T0.0 + 2 * DAY));
        s.memory_log()
            .iter()
            .map(|r| {
                (
                    r.log_seq,
                    r.seq,
                    r.t_us,
                    r.kind.clone(),
                    r.ship.clone(),
                    r.junction.clone(),
                    r.payload.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let (a, b) = (run(), run());
    let kinds: std::collections::BTreeSet<_> = a.iter().map(|r| r.3.as_str()).collect();
    for k in [
        "comm_arrival",
        "phantom_arrival",
        "transit_start",
        "junction_free",
        "route_complete",
    ] {
        assert!(kinds.contains(k), "the run exercises {k}");
    }
    eprintln!("determinism: {} log rows, byte-identical", a.len());
    assert_eq!(a, b);
}

#[test]
fn simultaneous_comm_arrivals_order_by_filing() {
    let u = artifact();
    let mut s = quiet(&u);
    // Identical hulls, identical routes, same departure: both cross comm range in
    // the same microsecond. A2 is filed first though its transponder sorts after
    // A1's, so the order shows filing decides, not the transponder.
    file(&mut s, to_basilisk(A2, T0));
    file(&mut s, to_basilisk(A1, T0));
    let a2 = rows(&s, "route_filed", A2)[0].log_seq;
    let a1 = rows(&s, "route_filed", A1)[0].log_seq;
    assert!(a2 < a1);
    run_to(&mut s, SimTime(T0.0 + DAY));

    let (c2, c1) = (
        rows(&s, "comm_arrival", A2)[0],
        rows(&s, "comm_arrival", A1)[0],
    );
    assert_eq!(c1.t_us, c2.t_us, "the same microsecond");
    assert!(
        c2.log_seq < c1.log_seq,
        "the earlier filing is applied first"
    );
    assert_eq!(payload(c2)["result"]["position"], 1);
    assert_eq!(payload(c1)["result"]["position"], 2);
    // A1's forecast at its arrival is one interval behind A2.
    let ready = payload(c2)["result"]["ready_us"].as_i64().unwrap();
    let interval = (Service::of(&u).interval_s(1_750_750.0) * 1e6) as i64;
    assert_eq!(
        payload(c1)["result"]["forecast_transit_us"].as_i64(),
        Some(ready + interval)
    );
    // And the junction serves them in that order, one interval apart.
    let (t2, t1) = (transits_of(&s, A2)[0], transits_of(&s, A1)[0]);
    assert_eq!(t2.t_us, ready);
    assert_eq!(t1.t_us, ready + interval);
    // The forecast was right: nothing else was in the queue.
    assert_eq!(
        s.world().ships[A1].route.as_ref().unwrap().transits,
        [SimTime(ready + interval)]
    );
}

/// Time-averaged queue length per junction (entries waiting, the head included
/// until it transits), integrated exactly from the log rows as they stream past,
/// in `batches` equal slices of `[from, to)` for a batch-means standard error.
struct DepthMeter {
    from: i64,
    to: i64,
    width: i64,
    /// junction -> (depth now, time of the last change, area per batch)
    at: std::collections::BTreeMap<String, (i64, i64, Vec<f64>)>,
}

impl DepthMeter {
    fn new(from: i64, to: i64, batches: usize) -> Self {
        Self {
            from,
            to,
            width: (to - from) / batches as i64,
            at: std::collections::BTreeMap::new(),
        }
    }

    fn batches(&self) -> usize {
        ((self.to - self.from) / self.width) as usize
    }

    /// Spread `[a, b)` at depth `d` over the batches it covers.
    fn add(&self, area: &mut [f64], a: i64, b: i64, d: i64) {
        let (mut x, b) = (a.max(self.from), b.min(self.to));
        let n = area.len();
        while x < b {
            let k = (((x - self.from) / self.width) as usize).min(n - 1);
            let edge = if k == n - 1 {
                self.to
            } else {
                self.from + (k as i64 + 1) * self.width
            };
            let y = edge.min(b);
            area[k] += d as f64 * (y - x) as f64;
            x = y;
        }
    }

    fn feed(&mut self, rows: &[LogRow]) {
        let n = self.batches();
        for r in rows {
            let delta = match r.kind.as_str() {
                "phantom_arrival" | "comm_arrival" => 1,
                "transit_start" => -1,
                _ => continue,
            };
            let Some(j) = r.junction.clone() else {
                continue;
            };
            let mut e = self.at.remove(&j).unwrap_or((0, self.from, vec![0.0; n]));
            if r.t_us > e.1 {
                self.add(&mut e.2, e.1, r.t_us, e.0);
                e.1 = r.t_us;
            }
            e.0 += delta;
            self.at.insert(j, e);
        }
    }

    /// (mean, batch-means standard error) for `junction`, closing at `to`.
    fn result(&self, junction: &str) -> (f64, f64) {
        let n = self.batches();
        let (d, last, mut area) =
            self.at
                .get(junction)
                .cloned()
                .unwrap_or((0, self.from, vec![0.0; n]));
        self.add(&mut area, last, self.to, d);
        let means: Vec<f64> = area
            .iter()
            .enumerate()
            .map(|(k, a)| {
                let w = if k == n - 1 {
                    self.to - (self.from + k as i64 * self.width)
                } else {
                    self.width
                };
                a / w as f64
            })
            .collect();
        let mean = means.iter().sum::<f64>() / n as f64;
        let var = means.iter().map(|m| (m - mean).powi(2)).sum::<f64>() / (n as f64 - 1.0);
        (mean, (var / n as f64).sqrt())
    }
}

#[test]
fn phantom_depth_matches_traffic_intensity_with_no_real_ships() {
    // Every junction runs its own phantom process; none has a real ship. Measure
    // the mean depth at each against its L (M/D/1 with s = the buffer, §6.6).
    // `HVSIM_DEPTH_DAYS` lengthens the run (the default keeps the gate quick).
    let u = artifact();
    let days: i64 = std::env::var("HVSIM_DEPTH_DAYS")
        .ok()
        .and_then(|d| d.parse().ok())
        .unwrap_or(400);
    let mut s = busy(&u);
    let start = T0.0 - DAY;
    let end = start + days * DAY;
    // Skip a warm-up: every queue starts empty.
    let mut meter = DepthMeter::new(start + 10 * DAY, end, 40);
    let mut t = start;
    while t < end {
        t = (t + 10 * DAY).min(end);
        s.drain_until(SimTime(t), WALL).unwrap();
        meter.feed(&s.take_memory_log());
    }

    let mut table = Vec::new();
    for j in &u.junctions {
        let l = j.traffic_intensity.unwrap_or(0.0);
        let (mean, se) = meter.result(j.id.as_str());
        let rel = (mean - l) / l;
        table.push(format!(
            "{:<26} L={l:<4} measured={mean:.3} se={se:.3} rel={:+.1}%",
            j.id,
            rel * 100.0
        ));
    }
    eprintln!("phantom depth over {days} days:\n{}", table.join("\n"));
    for j in &u.junctions {
        let l = j.traffic_intensity.unwrap_or(0.0);
        let (mean, se) = meter.result(j.id.as_str());
        // Within four batch standard errors (plus the ~0.5 % the buffer-only
        // service model leaves, §6.6); and for the moderate intensities (L <= 3)
        // never more than 15 % off. The heavy L = 6 junction mixes slowly, so it
        // gets the statistical bound alone.
        assert!(
            (mean - l).abs() <= 4.0 * se + 0.01 * l,
            "{}: mean depth {mean:.3} vs L {l} (se {se:.3})",
            j.id
        );
        if l <= 3.0 {
            assert!((mean - l).abs() / l < 0.15, "{}: {mean:.3} vs {l}", j.id);
        }
    }
    let distinct: std::collections::BTreeSet<_> = u
        .junctions
        .iter()
        .filter_map(|j| j.traffic_intensity.map(|l| (l * 100.0) as i64))
        .collect();
    assert!(distinct.len() >= 2, "at least two L values are measured");
}

fn tmp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("junction-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn stored(u: &Arc<Universe>, db: &PathBuf) -> Sim {
    let mut s = Sim::new(
        Arc::clone(u),
        DEFAULT_WORLD_SEED,
        clock(),
        LogSink::Store(Box::new(Store::open(db).unwrap())),
        SnapshotPolicy {
            every_events: 400,
            ..SnapshotPolicy::default()
        },
        WALL,
    )
    .unwrap();
    for (i, tp) in [A1, A2, A3].iter().enumerate() {
        file(
            &mut s,
            to_basilisk(tp, SimTime(T0.0 + i as i64 * 60_000_000)),
        );
    }
    s
}

/// A log row minus the diagnostic wall time.
type Row = (
    u64,
    u64,
    i64,
    String,
    Option<String>,
    Option<String>,
    String,
);

fn stored_log(db: &PathBuf) -> Vec<Row> {
    Store::open(db)
        .unwrap()
        .rows_after(0)
        .unwrap()
        .into_iter()
        .map(|r| {
            (
                r.log_seq, r.seq, r.t_us, r.kind, r.ship, r.junction, r.payload,
            )
        })
        .collect()
}

#[test]
fn a_restart_mid_queue_gives_the_same_log() {
    let u = artifact();
    let dir = tmp("restart");
    let end = SimTime(T0.0 + 2 * DAY);

    let a = dir.join("a.db");
    let mut s = stored(&u, &a);
    s.drain_until(end, WALL).unwrap();
    drop(s);

    // Find an instant with real ships queued at the Manticore Junction: after the
    // first comm arrival, before the last of the three transits.
    let log = stored_log(&a);
    let first_comm = log.iter().find(|r| r.3 == "comm_arrival").unwrap().2;
    let crash = SimTime(first_comm + 1);

    let b = dir.join("b.db");
    let mut s = stored(&u, &b);
    s.drain_until(crash, WALL).unwrap();
    let queued: Vec<_> = [A1, A2, A3]
        .iter()
        .filter(|tp| s.queue_position(&(**tp).into()).is_some())
        .collect();
    assert!(!queued.is_empty(), "a real ship is queued at the crash");
    assert_eq!(s.world().ships[*queued[0]].status, ShipStatus::Queued);
    let crashed_at = s.world().last_log_seq();
    drop(s); // no shutdown snapshot

    let (mut s, r) = Sim::open(
        Arc::clone(&u),
        Store::open(&b).unwrap(),
        SnapshotPolicy {
            every_events: 400,
            ..SnapshotPolicy::default()
        },
        WALL,
    )
    .unwrap();
    assert!(r.replayed > 0);
    assert_eq!(s.world().last_log_seq(), crashed_at);
    assert!(
        s.queue_position(&(*queued[0]).into()).is_some(),
        "still queued after replay"
    );
    s.drain_until(end, WALL).unwrap();
    drop(s);

    let lb = stored_log(&b);
    eprintln!(
        "restart mid-queue: {} rows, crash after log_seq {crashed_at}, replayed {}",
        lb.len(),
        r.replayed
    );
    assert_eq!(log, lb);
}

/// Sphinx -> Manticore Junction -> Hennesy -> (an unanchored link, no junction)
/// -> Terra Haute -> Erewhon Junction (from its terminus side) -> Erewhon.
fn chained(ship: &str, depart: SimTime) -> Value {
    one_shot(
        ship,
        depart,
        ("manticore", "manticore:sphinx"),
        json!([
            {"mode": "wormhole", "to_system": "hennesy", "to_body": null, "layover_s": 0.0},
            {"mode": "wormhole", "to_system": "terra-haute", "to_body": null, "layover_s": 0.0},
            {"mode": "wormhole", "to_system": "erewhon", "to_body": null, "layover_s": 0.0},
            {"mode": "nspace", "to_system": "erewhon", "to_body": "erewhon:erewhon", "layover_s": 0.0},
        ]),
    )
}

#[test]
fn chained_junctions_arrive_at_the_second_when_the_first_clears() {
    let u = artifact();
    let mut out = Vec::new();
    for mut s in [quiet(&u), busy(&u)] {
        file(&mut s, chained(A1, T0));
        let r = s.world().ships[A1].route.clone().unwrap();
        assert_eq!(
            r.compiled.queues.len(),
            2,
            "two live junctions; the link is not one"
        );
        assert_eq!(r.forecasts.len(), 2, "both forecast at filing");
        run_to(&mut s, SimTime(T0.0 + 3 * DAY));

        let comms = rows(&s, "comm_arrival", A1);
        let transits = transits_of(&s, A1);
        assert_eq!(comms.len(), 2);
        assert_eq!(transits.len(), 2);
        assert_eq!(comms[0].junction.as_deref(), Some("manticore-junction"));
        assert_eq!(comms[1].junction.as_deref(), Some("erewhon-junction"));
        // The unanchored link costs nothing; the Erewhon terminus side has no
        // modelled entry point (korg #77), so the ship arrives there the instant
        // it leaves the first junction.
        assert_eq!(comms[1].t_us, transits[0].t_us);
        assert!(transits[1].t_us >= comms[1].t_us);
        let rec = &s.world().ships[A1];
        assert_eq!(rec.status, ShipStatus::Idle, "flew on and completed");
        let st = s
            .state_at(&A1.into(), SimTime(T0.0 + 3 * DAY), WALL)
            .unwrap();
        assert_eq!(st.phase, Phase::Arrived);
        assert_eq!(st.system.as_ref().map(|s| s.as_str()), Some("erewhon"));
        out.push((transits[0].t_us, comms[1].t_us, transits[1].t_us));
    }
    let (quiet_run, busy_run) = (out[0], out[1]);
    eprintln!(
        "chained: quiet first transit {} / second arrival {}; with phantoms {} / {} (+{:.0} s)",
        quiet_run.0,
        quiet_run.1,
        busy_run.0,
        busy_run.1,
        (busy_run.1 - quiet_run.1) as f64 / 1e6
    );
    // Phantom traffic at the first junction delays the arrival at the second.
    assert!(busy_run.0 > quiet_run.0);
    assert!(busy_run.1 > quiet_run.1);
}

#[test]
fn an_abort_at_the_head_hands_the_junction_to_the_next() {
    let u = artifact();
    let mut s = quiet(&u);
    file(&mut s, to_basilisk(A1, T0));
    file(&mut s, to_basilisk(A2, T0));
    // Both are queued once comm range is crossed; A1 is the head, its transit
    // pending at its run-out's end.
    let comm = s
        .world()
        .pending()
        .find(|(_, b)| b.kind() == hv_sim::EventKind::CommArrival);
    let comm_t = comm.unwrap().0.t;
    run_to(&mut s, comm_t);
    assert_eq!(
        s.queue_position(&A1.into()).map(|(j, p)| (j.as_str(), p)),
        Some(("manticore-junction", 1))
    );
    assert_eq!(
        s.queue_position(&A2.into()).map(|(j, p)| (j.as_str(), p)),
        Some(("manticore-junction", 2))
    );

    s.submit(Command::AbortRoute { ship: A1.into() }, WALL)
        .unwrap();
    assert_eq!(s.queue_position(&A1.into()), None);
    assert_eq!(
        s.queue_position(&A2.into()).map(|(j, p)| (j.as_str(), p)),
        Some(("manticore-junction", 1))
    );
    assert_eq!(s.world().ships[A1].status, ShipStatus::Idle);
    run_to(&mut s, SimTime(T0.0 + DAY));

    // A1's transit was superseded and dropped, unlogged; A2 transits the moment
    // it is ready — the junction was never busy.
    assert!(transits_of(&s, A1).is_empty());
    let t2 = transits_of(&s, A2)[0];
    let ready = payload(rows(&s, "comm_arrival", A2)[0])["result"]["ready_us"]
        .as_i64()
        .unwrap();
    assert_eq!(t2.t_us, ready);
    assert!(s.stats().dropped_stale >= 1);
    // A1 holds where it was cut (on its run-out), at rest.
    let st = s.state_at(&A1.into(), SimTime(T0.0 + DAY), WALL).unwrap();
    assert_eq!(st.phase, Phase::Arrived);
    assert_eq!(st.velocity, [0.0; 3]);
}

#[test]
fn a_stub_terminus_does_not_stop_the_queue() {
    // Warner is a stub (no position). A route over the Mannerheim-Warner bridge
    // queues at the bridge, transits, and holds at Warner's (unknown) centre.
    let u = artifact();
    let origin = u
        .body_positions(&"mannerheim".into(), T0)
        .keys()
        .next()
        .unwrap()
        .clone();
    let mut s = quiet(&u);
    file(
        &mut s,
        one_shot(
            A1,
            T0,
            ("mannerheim", origin.as_str()),
            json!([{"mode": "wormhole", "to_system": "warner", "to_body": null, "layover_s": 0.0}]),
        ),
    );
    run_to(&mut s, SimTime(T0.0 + 3 * DAY));
    assert_eq!(transits_of(&s, A1).len(), 1);
    assert_eq!(rows(&s, "route_complete", A1).len(), 1);
    let st = s
        .state_at(&A1.into(), SimTime(T0.0 + 3 * DAY), WALL)
        .unwrap();
    assert_eq!(st.phase, Phase::Arrived);
    assert_eq!(st.system.as_ref().map(|s| s.as_str()), Some("warner"));
    assert_eq!(st.position, [0.0; 3], "a stub has no position: its centre");
}

#[test]
fn a_queued_ship_holds_at_the_nexus_with_a_forecast_beyond_now() {
    let u = artifact();
    let mut s = busy(&u);
    file(&mut s, to_basilisk(A1, T0));
    let filed = s.world().ships[A1].route.clone().unwrap();
    let ready = filed.open_segment().unwrap().t_start;
    // Run to the moment its run-out ends: it is queued and at the nexus.
    run_to(&mut s, ready);
    let route = s.world().ships[A1].route.clone().unwrap();
    let rec = &s.world().ships[A1];
    if rec.status == ShipStatus::Queued {
        let nexus = u
            .junction_nexus_position(&"manticore-junction".into())
            .unwrap();
        let st = s.state_at(&A1.into(), ready, WALL).unwrap();
        assert_eq!(st.phase, Phase::Queued);
        assert_eq!(st.position, nexus.to_array());
        assert_eq!(st.eta, None, "an open queue has no end yet");
        // Beyond now, the forecast transit answers.
        let f = &route.forecasts[0];
        assert!(f.transit >= ready);
        assert!(
            route.forecast_as_of > filed.forecast_as_of,
            "refreshed at comm arrival"
        );
        let past = s
            .state_at(&A1.into(), f.transit + SimDuration::from_secs(1), WALL)
            .unwrap();
        assert!(past.forecast);
        assert_eq!(past.system.as_ref().map(|s| s.as_str()), Some("basilisk"));
    } else {
        // Nobody ahead and the junction free: it transited on arrival.
        assert_eq!(route.transits, [ready]);
    }
}

#[test]
fn a_ship_refiled_while_queued_gives_up_its_place() {
    let u = artifact();
    let mut s = quiet(&u);
    file(&mut s, to_basilisk(A1, T0));
    file(&mut s, to_basilisk(A2, T0));
    let comm = s
        .world()
        .pending()
        .find(|(_, b)| b.kind() == hv_sim::EventKind::CommArrival)
        .unwrap()
        .0
        .t;
    run_to(&mut s, comm);
    assert_eq!(
        s.queue_position(&A1.into()).map(|(j, p)| (j.as_str(), p)),
        Some(("manticore-junction", 1))
    );

    // A1 is re-filed on the same trip, departing a day later: it leaves the queue
    // at once, and A2 is the head.
    file(&mut s, to_basilisk(A1, SimTime(T0.0 + DAY)));
    let filed = s.memory_log().last().unwrap();
    assert_eq!(filed.kind, "route_filed");
    assert_eq!(payload(filed)["result"]["left_queue"], "manticore-junction");
    assert_eq!(s.queue_position(&A1.into()), None);
    assert_eq!(
        s.queue_position(&A2.into()).map(|(j, p)| (j.as_str(), p)),
        Some(("manticore-junction", 1))
    );
    assert_eq!(s.world().ships[A1].status, ShipStatus::Underway);
    // Its new route forecasts against the queue without its old entry.
    assert_eq!(
        s.world().ships[A1].route.as_ref().unwrap().forecasts.len(),
        1
    );

    run_to(&mut s, SimTime(T0.0 + 3 * DAY));
    assert_eq!(
        transits_of(&s, A1).len(),
        1,
        "one transit, on the new route"
    );
    assert_eq!(transits_of(&s, A2).len(), 1);
    assert!(transits_of(&s, A2)[0].t_us < transits_of(&s, A1)[0].t_us);
}
