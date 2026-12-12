//! The event model against the real artifact: ordering (§2.1, §2.3, §2.4),
//! stale events (§2.5), the committed/forecast split (§5), abort-and-hold
//! (§5.4), the repeating-route policy (§8), the forward-only clock (§11), and
//! that the log does not depend on how the drain is chunked.

use std::path::PathBuf;
use std::sync::Arc;

use hv_core::clock::SimClock;
use hv_core::segment::Phase;
use hv_core::time::SimTime;
use hv_sim::event::EventKind;
use hv_sim::iso;
use hv_sim::store::LogRow;
use hv_sim::world::{DEFAULT_WORLD_SEED, ShipStatus, WorldConfig};
use hv_sim::{Command, LogSink, Sim, SimError, SnapshotPolicy};
use hv_universe::Universe;
use serde_json::{Value, json};

const T0: SimTime = SimTime(1_796_083_200_000_000); // 2026-12-01T00:00:00Z
const WALL: SimTime = SimTime(0);
const DAY: i64 = 86_400_000_000;

fn artifact() -> Arc<Universe> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = std::env::var_os("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("build/universe.db"));
    Arc::new(Universe::load(&path).expect("run `just artifact`"))
}

/// A frozen-clock sim whose now is `T0 - 1 day`.
fn sim(u: &Arc<Universe>) -> Sim {
    let clock = SimClock {
        rate: 0.0,
        sim_epoch: SimTime(T0.0 - DAY),
        real_epoch: WALL,
    };
    Sim::new(
        Arc::clone(u),
        WorldConfig::quiet(DEFAULT_WORLD_SEED),
        clock,
        LogSink::Memory(Vec::new()),
        SnapshotPolicy::default(),
        WALL,
    )
    .unwrap()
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

fn earth_mars(ship: &str, depart: SimTime) -> Value {
    one_shot(
        ship,
        depart,
        ("sol", "earth"),
        json!([{"mode": "nspace", "to_system": "sol", "to_body": "mars", "layover_s": 0.0}]),
    )
}

fn kinds(log: &[LogRow]) -> Vec<&str> {
    log.iter().map(|r| r.kind.as_str()).collect()
}

fn payload(r: &LogRow) -> Value {
    serde_json::from_str(&r.payload).unwrap()
}

#[test]
fn same_instant_completions_order_by_transponder() {
    let u = artifact();
    let mut s = sim(&u);
    // Two Nike-class hulls, identical stats, identical routes: they complete in
    // the same microsecond. Filed in reverse transponder order.
    s.submit(
        Command::FileRoute {
            doc: earth_mars("347.5.4", T0),
        },
        WALL,
    )
    .unwrap();
    s.submit(
        Command::FileRoute {
            doc: earth_mars("347.5.1", T0),
        },
        WALL,
    )
    .unwrap();
    s.drain_until(SimTime(T0.0 + 30 * DAY), WALL).unwrap();
    let log = s.memory_log();
    assert_eq!(
        kinds(log),
        [
            "route_filed",
            "route_filed",
            "route_complete",
            "route_complete"
        ]
    );
    assert_eq!(log[2].t_us, log[3].t_us, "same instant");
    assert_eq!(log[2].ship.as_deref(), Some("347.5.1"));
    assert_eq!(log[3].ship.as_deref(), Some("347.5.4"));
    // log_seq is application order, seq is scheduling order: they disagree here.
    assert!(log[2].seq > log[3].seq);
    assert_eq!(s.world().ships["347.5.1"].status, ShipStatus::Idle);
}

#[test]
fn a_policy_files_the_next_cycle_after_completion_and_stops_when_done() {
    let u = artifact();
    let mut s = sim(&u);
    let doc = json!({
        "schema": "hvsim.repeating-route/v1",
        "ship": "555.1.2",
        "origin": {"system": "sol", "body": "earth"},
        "start_at": iso::format(T0),
        "legs": [
            {"mode": "nspace", "to_system": "sol", "to_body": "mars"},
            {"mode": "nspace", "to_system": "sol", "to_body": "earth"},
        ],
        "repeat": {"layovers": [{"min_s": 3600.0, "max_s": 7200.0}], "cycles": 2, "seed": 3, "rules": []},
    });
    s.submit(Command::FileRoute { doc }, WALL).unwrap();
    s.drain_until(SimTime(T0.0 + 60 * DAY), WALL).unwrap();
    let log = s.memory_log();
    assert_eq!(
        kinds(log),
        [
            "route_filed",
            "route_complete",
            "route_filed",
            "route_complete"
        ]
    );
    // The policy's filing is at the completion's instant, applied after it even
    // though its rank is lower (§8: log_seq records it, replay follows log_seq).
    assert_eq!(log[1].t_us, log[2].t_us);
    assert!(log[2].log_seq > log[1].log_seq);
    let p = payload(&log[2]);
    assert_eq!(p["input"]["source"], json!({"by": "policy", "cycle": 1}));
    assert_eq!(payload(&log[3])["result"]["next_cycle"], Value::Null);
    let rec = &s.world().ships["555.1.2"];
    assert_eq!(rec.status, ShipStatus::Idle);
    assert!(rec.policy.is_none());
    // Held at the origin after the last cycle, reporting cycle 2 of 2.
    let st = s
        .state_at(&"555.1.2".into(), SimTime(T0.0 + 59 * DAY), WALL)
        .unwrap();
    assert_eq!(st.phase, Phase::Arrived);
    assert_eq!(st.cycle, Some(2));
    assert_eq!(st.system.as_ref().map(|s| s.as_str()), Some("sol"));
}

#[test]
fn an_abort_holds_the_ship_and_voids_its_completion() {
    let u = artifact();
    let mut s = sim(&u);
    s.submit(
        Command::FileRoute {
            doc: earth_mars("555.1.3", T0),
        },
        WALL,
    )
    .unwrap();
    // Jump the clock into the middle of the trip, then abort.
    let seg = s.world().ships["555.1.3"]
        .route
        .as_ref()
        .unwrap()
        .compiled
        .segments[0]
        .clone();
    let mid = SimTime((seg.t_start.0 + seg.t_end.unwrap().0) / 2);
    s.submit(
        Command::SetClock {
            rate: 0.0,
            jump_to: Some(mid),
        },
        WALL,
    )
    .unwrap();
    let before = s.state_at(&"555.1.3".into(), mid, WALL).unwrap();
    assert_eq!(before.phase, Phase::Transit);
    s.submit(
        Command::AbortRoute {
            ship: "555.1.3".into(),
        },
        WALL,
    )
    .unwrap();
    s.drain_until(SimTime(T0.0 + 30 * DAY), WALL).unwrap();
    assert_eq!(
        kinds(s.memory_log()),
        ["route_filed", "clock_set", "route_aborted"]
    );
    assert_eq!(
        s.stats().dropped_stale,
        1,
        "the voided route_complete is dropped, unlogged"
    );
    let later = s
        .state_at(&"555.1.3".into(), SimTime(T0.0 + 10 * DAY), WALL)
        .unwrap();
    assert_eq!(later.phase, Phase::Arrived);
    assert_eq!(later.position, before.position, "holds where it was");
    assert_eq!(later.velocity, [0.0; 3]);
    assert_eq!(s.world().ships["555.1.3"].status, ShipStatus::Idle);
}

#[test]
fn a_wormhole_route_commits_up_to_the_queue_and_forecasts_the_rest() {
    let u = artifact();
    let mut s = sim(&u);
    let doc = one_shot(
        "555.1.4",
        T0,
        ("manticore", "manticore:manticore"),
        json!([
            {"mode": "wormhole", "to_system": "basilisk", "to_body": null, "layover_s": 0.0},
            {"mode": "nspace", "to_system": "basilisk", "to_body": "basilisk:medusa", "layover_s": 0.0},
        ]),
    );
    s.submit(Command::FileRoute { doc }, WALL).unwrap();
    let log = s.memory_log();
    let r = payload(&log[0]);
    assert_eq!(r["result"]["open_junction"], "manticore-junction");
    assert_eq!(r["result"]["committed"], 1, "the run-out to the nexus");
    // The next decision is the comm-range arrival, not a completion (§5.2).
    let children = r["children"].as_array().unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0]["kind"], "comm_arrival");
    let route = s.world().ships["555.1.4"].route.clone().unwrap();
    let queue_at = route.open_segment().unwrap().t_start;
    assert!(children[0]["t_us"].as_i64().unwrap() < queue_at.0);
    assert_eq!(route.forecast_segments().len(), 2);
    assert_eq!(route.forecasts.len(), 1);
    assert_eq!(route.forecasts[0].wait_s(), 0.0, "an empty, quiet junction");

    // Before the arrival, beyond now: the forecast suffix answers, and says so.
    let ahead = s
        .state_at(&"555.1.4".into(), SimTime(queue_at.0 + 1_000_000), WALL)
        .unwrap();
    assert!(ahead.forecast);
    assert_eq!(ahead.system.as_ref().map(|s| s.as_str()), Some("basilisk"));

    // Run the clock past the whole trip: the ship arrives at comm range, transits
    // at its run-out's end (nobody ahead), then flies on and completes.
    let later = SimTime(queue_at.0 + DAY);
    s.submit(
        Command::SetClock {
            rate: 0.0,
            jump_to: Some(later),
        },
        WALL,
    )
    .unwrap();
    assert_eq!(
        kinds(s.memory_log()),
        [
            "route_filed",
            "clock_set",
            "comm_arrival",
            "transit_start",
            "junction_free",
            "route_complete",
        ]
    );
    let rec = &s.world().ships["555.1.4"];
    assert_eq!(rec.status, ShipStatus::Idle);
    let route = rec.route.clone().unwrap();
    assert_eq!(
        route.transits,
        [queue_at],
        "transited the moment it was ready"
    );
    assert!(route.open.is_none() && route.forecasts.is_empty());
    let st = s.state_at(&"555.1.4".into(), later, WALL).unwrap();
    assert_eq!(st.phase, Phase::Arrived);
    assert_eq!(st.system.as_ref().map(|s| s.as_str()), Some("basilisk"));
    assert!(!st.forecast);
}

#[test]
fn the_clock_only_moves_forward_and_a_jump_drains_the_skipped_interval() {
    let u = artifact();
    let mut s = sim(&u);
    assert!(matches!(
        s.submit(
            Command::SetClock {
                rate: -1.0,
                jump_to: None
            },
            WALL
        ),
        Err(SimError::Rejected(_))
    ));
    assert!(matches!(
        s.submit(
            Command::SetClock {
                rate: 1.0,
                jump_to: Some(SimTime(0))
            },
            WALL
        ),
        Err(SimError::Rejected(_))
    ));
    s.submit(
        Command::FileRoute {
            doc: earth_mars("347.5.2", T0),
        },
        WALL,
    )
    .unwrap();
    s.submit(
        Command::SetClock {
            rate: 0.0,
            jump_to: Some(SimTime(T0.0 + 30 * DAY)),
        },
        WALL,
    )
    .unwrap();
    assert_eq!(
        kinds(s.memory_log()),
        ["route_filed", "clock_set", "route_complete"]
    );
    assert_eq!(s.now(WALL), SimTime(T0.0 + 30 * DAY));
    // A running clock maps wall to sim at the new rate.
    s.submit(
        Command::SetClock {
            rate: 100.0,
            jump_to: None,
        },
        WALL,
    )
    .unwrap();
    assert_eq!(
        s.now(SimTime(WALL.0 + 1_000_000)),
        SimTime(T0.0 + 30 * DAY + 100_000_000)
    );
}

#[test]
fn reserved_and_invalid_commands_are_refused_and_not_logged() {
    let u = artifact();
    let mut s = sim(&u);
    for kind in [
        EventKind::JunctionOrder,
        EventKind::PriorityClaim,
        EventKind::Engaged,
    ] {
        assert!(
            matches!(s.submit(Command::Reserved(kind), WALL), Err(SimError::NotBuilt(k)) if k == kind)
        );
    }
    // An unknown ship, an unplaceable body, and a hyper leg to a star with no
    // hyper limit (Python flew the last two to the star centre / a zero run-out).
    let bad = [
        earth_mars("9.9.9", T0),
        one_shot(
            "347.5.1",
            T0,
            ("sol", "earth"),
            json!([{"mode": "nspace", "to_system": "sol", "to_body": "vulcan"}]),
        ),
        one_shot(
            "347.5.1",
            T0,
            ("sol", "earth"),
            json!([{"mode": "hyper", "to_system": "warner", "to_body": null}]),
        ),
    ];
    for doc in bad {
        assert!(matches!(
            s.submit(Command::FileRoute { doc }, WALL),
            Err(SimError::Rejected(_))
        ));
    }
    assert!(s.memory_log().is_empty());
    // A ship that never had a route has no known location (as Python).
    assert!(s.state_at(&"347.5.1".into(), T0, WALL).is_none());
}

/// The same commands give the same log whether the drain runs in one call or in
/// hundreds of small steps.
#[test]
fn the_log_does_not_depend_on_how_the_drain_is_chunked() {
    let u = artifact();
    let run = |step: i64| {
        let mut s = sim(&u);
        for (i, tp) in ["347.5.1", "347.5.2", "555.1.1", "555.1.5"]
            .iter()
            .enumerate()
        {
            let doc = json!({
                "schema": "hvsim.repeating-route/v1",
                "ship": tp,
                "origin": {"system": "sol", "body": "earth"},
                "start_at": iso::format(SimTime(T0.0 + i as i64 * 3_600_000_000)),
                "legs": [
                    {"mode": "nspace", "to_system": "sol", "to_body": "mars"},
                    {"mode": "nspace", "to_system": "sol", "to_body": "earth"},
                ],
                "repeat": {"layovers": [{"min_s": 600.0, "max_s": 7200.0}, {"min_s": 600.0, "max_s": 7200.0}], "seed": i},
            });
            s.submit(Command::FileRoute { doc }, WALL).unwrap();
        }
        let end = T0.0 + 90 * DAY;
        let mut t = T0.0;
        while t < end {
            t = (t + step).min(end);
            s.drain_until(SimTime(t), WALL).unwrap();
        }
        s.memory_log()
            .iter()
            .map(|r| (r.log_seq, r.seq, r.t_us, r.kind.clone(), r.payload.clone()))
            .collect::<Vec<_>>()
    };
    let whole = run(90 * DAY);
    let hourly = run(3_600_000_000);
    assert!(whole.len() > 100, "{} events", whole.len());
    assert_eq!(whole, hourly);
    assert_eq!(whole, run(90 * DAY), "and the same twice");
}

#[test]
fn a_route_filed_in_the_past_catches_up_at_once() {
    // Its completion is already due when it is filed, so the same drain applies
    // it — before the next command, which is stamped later.
    let u = artifact();
    let mut s = sim(&u);
    s.submit(
        Command::FileRoute {
            doc: earth_mars("347.5.3", SimTime(T0.0 - 3 * DAY)),
        },
        WALL,
    )
    .unwrap();
    s.submit(
        Command::SetClock {
            rate: 0.0,
            jump_to: None,
        },
        WALL,
    )
    .unwrap();
    assert_eq!(
        kinds(s.memory_log()),
        ["route_filed", "route_complete", "clock_set"]
    );
    assert!(
        s.memory_log()[1].t_us < s.memory_log()[0].t_us,
        "completion was in the past"
    );
}

#[test]
fn a_bridge_is_a_junction_and_gets_a_queue() {
    // Bridges are stored as junctions of class "bridge": a wormhole leg over one
    // runs out to its nexus and stops at its queue like any junction. (No bridge
    // has placeable bodies at both ends yet, so this files the leg by hand.)
    let u = artifact();
    let origin = u
        .body_positions(&"mannerheim".into(), T0)
        .keys()
        .next()
        .unwrap()
        .clone();
    let doc = one_shot(
        "555.1.1",
        T0,
        ("mannerheim", origin.as_str()),
        json!([{"mode": "wormhole", "to_system": "warner", "to_body": null, "layover_s": 0.0}]),
    );
    let mut s = sim(&u);
    s.submit(Command::FileRoute { doc }, WALL).unwrap();
    let r = payload(&s.memory_log()[0]);
    assert_eq!(r["result"]["open_junction"], "mannerheim-warner-bridge");
    let route = s.world().ships["555.1.1"].route.clone().unwrap();
    match &route.open_segment().unwrap().data {
        hv_core::segment::SegmentData::WormholeQueue { nexus, .. } => {
            assert_eq!(
                *nexus,
                u.junction_nexus_position(&"mannerheim-warner-bridge".into())
            );
        }
        other => panic!("not a queue: {other:?}"),
    }
}
