//! §9.3.4: `catching_up` describes the backlog, so it clears once the backlog is
//! drained — not only when some later event happens to be applied on time — and
//! the snapshot the catch-up owed goes out then. (Found on the cutover deploy,
//! Sprint 057: `/health` said `catching_up: true, backlog: 0` until the next
//! phantom arrival, 46 s later.)

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use hv_engine::{Config, Engine};
use hv_sim::runner::system_wall;

fn engine() -> Engine {
    let artifact = std::env::var_os("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/universe.db")
        });
    Engine::start(&Config::new(artifact), system_wall)
        .expect("run `just artifact`")
        .0
}

#[test]
fn a_drained_backlog_ends_the_catch_up_and_sends_the_owed_snapshot() {
    let e = engine();
    let mut rx = e.feed.subscribe();
    // The state the drain leaves behind: backlog events applied late set the
    // flag, and nothing applied on time since has cleared it.
    e.feed.catching_up.store(true, Ordering::Relaxed);
    assert!(e.health().catching_up);
    assert_eq!(e.health().backlog, 0);

    e.resync_if_owed();

    assert!(!e.health().catching_up, "no backlog left: caught up");
    let msg = rx.try_recv().expect("the owed snapshot was broadcast");
    assert_eq!(msg.event, "snapshot", "a snapshot message");
    // Nothing more is owed: a second tick sends nothing.
    e.resync_if_owed();
    assert!(rx.try_recv().is_err());
}
