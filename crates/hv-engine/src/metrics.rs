//! `GET /metrics`: Prometheus text exposition, rendered from the live world.
//!
//! Two families. The **fleet** gauges are the Python service's, name for name,
//! so the Grafana "Ship Status" dashboard reads either engine. The **engine**
//! meters are spec §12.2's — what finding the wall on purpose reads — plus the
//! event-log meters (bytes, rows, events/s, bytes per sim-day) the overseer
//! asked for before deciding whether phantom traffic needs a cheap mode.

use std::fmt::Write as _;
use std::sync::atomic::Ordering;

use hv_core::id::BodyId;
use hv_core::segment::{FrameKind, Phase, SegmentData};
use hv_sim::junction::Service;
use hv_sim::sim::APPLY_BUCKETS;
use hv_sim::synthetic;
use hv_sim::world::evaluate_route;

use crate::engine::Engine;
use crate::feed;

const PHASES: [Phase; 7] = [
    Phase::Predeparture,
    Phase::Transit,
    Phase::Layover,
    Phase::HyperCruise,
    Phase::Queued,
    Phase::WormholeTransit,
    Phase::Arrived,
];

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

struct Out(String);

impl Out {
    fn head(&mut self, name: &str, kind: &str, help: &str) {
        let _ = writeln!(self.0, "# HELP {name} {help}\n# TYPE {name} {kind}");
    }
    fn val(&mut self, name: &str, labels: &[(&str, &str)], v: f64) {
        if labels.is_empty() {
            let _ = writeln!(self.0, "{name} {}", fmt(v));
        } else {
            let l: Vec<String> = labels
                .iter()
                .map(|(k, v)| format!("{k}=\"{}\"", esc(v)))
                .collect();
            let _ = writeln!(self.0, "{name}{{{}}} {}", l.join(","), fmt(v));
        }
    }
    fn gauge(&mut self, name: &str, help: &str, v: f64) {
        self.head(name, "gauge", help);
        self.val(name, &[], v);
    }
    fn counter(&mut self, name: &str, help: &str, v: f64) {
        self.head(name, "counter", help);
        self.val(name, &[], v);
    }
}

fn fmt(v: f64) -> String {
    if v.is_finite() {
        format!("{v:?}")
    } else if v.is_nan() {
        "NaN".into()
    } else if v > 0.0 {
        "+Inf".into()
    } else {
        "-Inf".into()
    }
}

/// Render the exposition. Takes the simulation's lock once.
pub fn render(engine: &Engine) -> String {
    let wall = (engine.wall)();
    let sim = engine.lock();
    let u = sim.universe();
    let world = sim.world();
    let now = sim.now(wall);
    let mut o = Out(String::with_capacity(64 * 1024));

    // -- fleet (the Python service's gauges) ----------------------------------------
    struct Row {
        id: String,
        name: String,
        phase: Phase,
        dest: String,
        speed_c: f64,
        speed_kms: f64,
        pct: f64,
        dist_km: f64,
        eta_s: f64,
    }
    let mut rows = Vec::new();
    for (tp, rec) in &world.ships {
        let Some(route) = rec.route.as_ref().filter(|r| r.held.is_none()) else {
            continue;
        };
        let st = evaluate_route(u, route, now, now);
        let c = &route.compiled;
        let mult = match st
            .segment_seq
            .and_then(|i| c.segments.get(i as usize))
            .map(|s| &s.data)
        {
            Some(SegmentData::HyperCruise { band, .. }) => band.velocity_multiplier,
            _ => 1.0,
        };
        let v = st.velocity;
        let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() / mult;
        let (depart, arrival) = (c.depart_at, c.arrival());
        let span = (arrival.0 - depart.0) as f64;
        let pct = if span > 0.0 {
            ((now.0 - depart.0) as f64 / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let dist_km = match (c.final_ref(), st.frame, st.system.as_ref()) {
            (Some(at), FrameKind::Heliocentric, Some(sys)) if *sys == at.system => u
                .resolve_position(&at, now)
                .map(|p| {
                    let p = p.to_array();
                    let d = [
                        st.position[0] - p[0],
                        st.position[1] - p[1],
                        st.position[2] - p[2],
                    ];
                    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() / 1000.0
                })
                .unwrap_or(0.0),
            _ => 0.0,
        };
        rows.push(Row {
            id: tp.to_string(),
            name: synthetic::effective_ship(u, tp)
                .map_or_else(|| tp.to_string(), |e| e.name.clone()),
            phase: st.phase,
            dest: c
                .final_body
                .as_ref()
                .map_or_else(|| "none".into(), BodyId::to_string),
            speed_c: speed / hv_core::units::SPEED_OF_LIGHT,
            speed_kms: speed / 1000.0,
            pct,
            dist_km,
            eta_s: ((arrival.0 - now.0) as f64 / 1e6).max(0.0),
        });
    }
    let ship_gauge = |o: &mut Out, name: &str, help: &str, f: &dyn Fn(&Row) -> f64| {
        o.head(name, "gauge", help);
        for r in &rows {
            o.val(name, &[("ship_id", &r.id), ("name", &r.name)], f(r));
        }
    };
    ship_gauge(
        &mut o,
        "hvsim_ship_speed_fraction_c",
        "Ship speed as a fraction of c",
        &|r| r.speed_c,
    );
    ship_gauge(
        &mut o,
        "hvsim_ship_speed_km_s",
        "Ship speed in km/s",
        &|r| r.speed_kms,
    );
    ship_gauge(
        &mut o,
        "hvsim_ship_percent_complete",
        "Trip completion (0-1)",
        &|r| r.pct,
    );
    ship_gauge(
        &mut o,
        "hvsim_ship_distance_to_destination_km",
        "Straight-line distance to destination (km)",
        &|r| r.dist_km,
    );
    ship_gauge(
        &mut o,
        "hvsim_ship_eta_seconds",
        "Seconds until arrival (0 if idle/arrived)",
        &|r| r.eta_s,
    );
    o.head(
        "hvsim_ship_info",
        "gauge",
        "Ship state (always 1); carries phase/destination labels",
    );
    for r in &rows {
        o.val(
            "hvsim_ship_info",
            &[
                ("ship_id", &r.id),
                ("name", &r.name),
                ("phase", r.phase.as_str()),
                ("destination", &r.dest),
            ],
            1.0,
        );
    }
    o.head("hvsim_ships", "gauge", "Ship count by phase");
    for p in PHASES {
        let n = rows.iter().filter(|r| r.phase == p).count();
        o.val("hvsim_ships", &[("phase", p.as_str())], n as f64);
    }
    let bodies: usize = u.systems().map(|s| s.bodies.len()).sum();
    o.gauge(
        "hvsim_bodies_total",
        "Number of known bodies",
        bodies as f64,
    );
    o.gauge(
        "hvsim_clock_rate",
        "SimClock rate multiplier",
        world.clock.rate,
    );
    o.gauge(
        "hvsim_sim_time_seconds",
        "Simulated time (unix seconds)",
        now.unix_seconds(),
    );

    // -- junctions (live state) ------------------------------------------------------
    let svc = Service::of(u);
    /// (junction, real ships queued, all entries, longest real wait s, transits)
    type Depth = (String, usize, usize, f64, u64);
    let mut depth: Vec<Depth> = Vec::new();
    for (id, j) in &world.junctions {
        let entries = feed::queue_entries(j, &svc, now);
        let reals: Vec<_> = j
            .queue
            .iter()
            .zip(&entries)
            .filter(|(e, _)| e.entrant.ship().is_some())
            .collect();
        let wait = reals
            .iter()
            .map(|(_, w)| (w.forecast_transit_us - now.0) as f64 / 1e6)
            .fold(0.0, f64::max);
        depth.push((id.to_string(), reals.len(), j.queue.len(), wait, j.transits));
    }
    let jgauge = |o: &mut Out, name: &str, kind: &str, help: &str, f: &dyn Fn(&Depth) -> f64| {
        o.head(name, kind, help);
        for d in &depth {
            o.val(name, &[("junction", &d.0)], f(d));
        }
    };
    jgauge(
        &mut o,
        "hvsim_junction_queue_depth",
        "gauge",
        "Real ships currently queued at a wormhole junction",
        &|d| d.1 as f64,
    );
    jgauge(
        &mut o,
        "hvsim_junction_queue_wait_seconds",
        "gauge",
        "Longest current (forecast) queue wait of a real ship at a junction (s)",
        &|d| d.3,
    );
    jgauge(
        &mut o,
        "hvsim_junction_queue_entries",
        "gauge",
        "Every entry in a junction's queue, phantom traffic included",
        &|d| d.2 as f64,
    );
    jgauge(
        &mut o,
        "hvsim_junction_transits_total",
        "counter",
        "Transits served at a junction (real and phantom)",
        &|d| d.4 as f64,
    );

    // -- the event engine (§12.2) ----------------------------------------------------
    let stats = sim.stats();
    o.head(
        "hvsim_events_applied_total",
        "counter",
        "Events applied, by kind",
    );
    for (kind, n) in &stats.by_kind {
        let kind = kind.as_str();
        o.val("hvsim_events_applied_total", &[("kind", kind)], *n as f64);
    }
    o.counter(
        "hvsim_events_dropped_stale_total",
        "Scheduled events dropped as stale (spec §2.5)",
        stats.dropped_stale as f64,
    );
    o.head(
        "hvsim_event_apply_seconds",
        "histogram",
        "Wall cost of applying one event, by kind",
    );
    for (kind, h) in &stats.apply_seconds {
        let kind = kind.as_str();
        for (le, n) in APPLY_BUCKETS.iter().zip(&h.buckets) {
            let le = format!("{le:?}");
            o.val(
                "hvsim_event_apply_seconds_bucket",
                &[("kind", kind), ("le", &le)],
                *n as f64,
            );
        }
        o.val(
            "hvsim_event_apply_seconds_bucket",
            &[("kind", kind), ("le", "+Inf")],
            h.count as f64,
        );
        o.val("hvsim_event_apply_seconds_sum", &[("kind", kind)], h.sum);
        o.val(
            "hvsim_event_apply_seconds_count",
            &[("kind", kind)],
            h.count as f64,
        );
    }
    ui_meters(&mut o, &engine.ui.lock().unwrap_or_else(|p| p.into_inner()));
    let lag = sim
        .next_due()
        .filter(|due| *due <= now)
        .map_or(0.0, |due| (now.0 - due.0) as f64 / 1e6);
    o.gauge(
        "hvsim_drain_lag_seconds",
        "Sim-now minus the oldest due-but-unapplied event (sim s); 0 = keeping up",
        lag,
    );
    o.gauge(
        "hvsim_event_queue_depth",
        "Pending events",
        world.pending_len() as f64,
    );
    o.gauge(
        "hvsim_events_applied_per_second",
        "Events applied per wall second, over the last minute of scrapes",
        engine.events_per_second(),
    );
    o.gauge(
        "hvsim_phantom_scale",
        "Multiplier on every junction's phantom traffic",
        world.phantom_scale,
    );
    o.gauge(
        "hvsim_world_ships",
        "Ships the world holds a record for",
        world.ships.len() as f64,
    );

    // -- feed ------------------------------------------------------------------------
    let f = &engine.feed;
    o.gauge(
        "hvsim_feed_subscribers",
        "Connected feed clients",
        f.subscribers.load(Ordering::Relaxed) as f64,
    );
    o.counter(
        "hvsim_feed_messages_total",
        "Feed messages written to clients (one per client per message)",
        f.messages.load(Ordering::Relaxed) as f64,
    );
    o.counter(
        "hvsim_feed_bytes_total",
        "Feed bytes written to clients",
        f.bytes.load(Ordering::Relaxed) as f64,
    );
    o.counter(
        "hvsim_feed_messages_produced_total",
        "Feed messages produced (once each, before fan-out)",
        f.produced.load(Ordering::Relaxed) as f64,
    );

    // -- persistence -----------------------------------------------------------------
    o.counter(
        "hvsim_snapshots_total",
        "Snapshots taken since start",
        stats.snapshots as f64,
    );
    o.gauge(
        "hvsim_snapshot_seconds",
        "Wall cost of the last snapshot",
        stats.last_snapshot_seconds,
    );
    o.gauge(
        "hvsim_snapshot_bytes",
        "Compressed size of the last snapshot",
        stats.last_snapshot_bytes as f64,
    );
    o.counter(
        "hvsim_event_log_pruned_rows_total",
        "Log rows pruned since start (spec §9.2)",
        stats.pruned_rows as f64,
    );
    if let Some(ls) = sim.store().and_then(|s| s.log_stats().ok()) {
        o.gauge(
            "hvsim_event_log_bytes",
            "Engine database on disk: the log, snapshots and indexes, WAL included",
            ls.db_bytes as f64,
        );
        o.gauge(
            "hvsim_event_log_free_bytes",
            "Pages freed by pruning and not yet reused",
            ls.free_bytes as f64,
        );
        o.gauge(
            "hvsim_event_log_rows",
            "Rows in the event log",
            ls.rows as f64,
        );
        let span_days = ls
            .first_t_us
            .zip(ls.last_t_us)
            .map_or(0.0, |(a, b)| (b - a).max(0) as f64 / 86_400e6);
        o.gauge(
            "hvsim_event_log_sim_days",
            "Sim days the retained log spans",
            span_days,
        );
        let used = ls.used_bytes as f64;
        o.gauge(
            "hvsim_event_log_bytes_per_sim_day",
            "Main-file bytes in use (WAL excluded) per sim day of retained log",
            if span_days > 0.0 {
                used / span_days
            } else {
                0.0
            },
        );
    }
    o.0
}

/// The browsers' meters (§12.2): frame and evaluation histograms, and the last
/// post's ship counts.
fn ui_meters(o: &mut Out, ui: &crate::dev::UiMeters) {
    use crate::dev::UI_BUCKETS;
    for (name, help, h) in [
        (
            "hvsim_ui_frame_seconds",
            "Browser frame time, as the UI measured it",
            &ui.frame,
        ),
        (
            "hvsim_ui_eval_seconds",
            "Browser per-frame ship evaluation time (hv-core wasm)",
            &ui.eval,
        ),
    ] {
        o.head(name, "histogram", help);
        let bucket = format!("{name}_bucket");
        for (le, n) in UI_BUCKETS.iter().zip(&h.buckets) {
            o.val(&bucket, &[("le", &format!("{le:?}"))], *n as f64);
        }
        o.val(&bucket, &[("le", "+Inf")], h.count as f64);
        o.val(&format!("{name}_sum"), &[], h.sum);
        o.val(&format!("{name}_count"), &[], h.count as f64);
    }
    o.gauge(
        "hvsim_ui_ships_known",
        "Ships the last reporting browser held routes for",
        ui.ships_known as f64,
    );
    o.gauge(
        "hvsim_ui_ships_drawn",
        "Ships the last reporting browser drew in a frame",
        ui.ships_drawn as f64,
    );
    o.counter(
        "hvsim_ui_feed_bytes_total",
        "Feed bytes browsers report receiving",
        ui.feed_bytes as f64,
    );
    o.counter(
        "hvsim_ui_feed_messages_total",
        "Feed messages browsers report receiving",
        ui.feed_messages as f64,
    );
    o.counter(
        "hvsim_ui_metrics_posts_total",
        "POST /dev/ui-metrics calls",
        ui.posts as f64,
    );
}
