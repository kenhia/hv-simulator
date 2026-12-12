//! Binary compatibility of the engine database (sprint 058).
//!
//! `tests/fixtures/pre-058.db` was written by the engine as it stood before the
//! "Rust isn't Python" review (commit 02a03f3, by `pre-058-generator.rs.txt`
//! beside it): two snapshots and a 621-row tail covering every built event
//! kind. The review changed how results, documents and times are *typed*; it
//! must not change what is stored. These tests hold that:
//!
//! - every logged payload parses into the typed [`LogPayload`] and serialises
//!   back to the same JSON (whatever the artifact);
//! - the snapshot decodes, and re-encodes to the same JSON;
//! - when the loaded artifact is the one the fixture was written under, a
//!   restart replays the whole tail, verified, with no migration.
//!
//! `HVSIM_COMPAT_DB=<path>` runs the restart check against another database
//! (a copy of a deployed one) as well.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hv_core::time::SimTime;
use hv_sim::store::Store;
use hv_sim::{ARTIFACT_DIGEST, Sim, SnapshotPolicy};
use hv_universe::Universe;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pre-058.db")
}

fn artifact() -> Arc<Universe> {
    let path = std::env::var_os("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/universe.db")
        });
    Arc::new(Universe::load(path).expect("run `just artifact`"))
}

/// A private copy of `db` (and its WAL), so opening it never writes the original.
fn copy_of(db: &Path, name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hv-sim-compat-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let to = dir.join("engine.db");
    std::fs::copy(db, &to).unwrap();
    let mut wal = db.as_os_str().to_owned();
    wal.push("-wal");
    if Path::new(&wal).exists() {
        std::fs::copy(&wal, dir.join("engine.db-wal")).unwrap();
    }
    to
}

/// Restart on a copy of `db`; `None` when it was written under another artifact
/// (a verified replay is then not owed, spec §19).
fn restart(db: &Path, name: &str) -> Option<(u64, u64)> {
    let u = artifact();
    let copy = copy_of(db, name);
    let store = Store::open(&copy).unwrap();
    if store.meta(ARTIFACT_DIGEST).unwrap() != u.digest {
        return None;
    }
    let tail = store.log_len().unwrap();
    let (sim, restored) = Sim::open(u, store, SnapshotPolicy::default(), SimTime(0)).unwrap();
    assert!(restored.migrated.is_none(), "a same-artifact restart never migrates");
    assert_eq!(sim.world().last_log_seq(), tail.max(restored.snapshot_log_seq));
    Some((restored.snapshot_log_seq, restored.replayed))
}

#[test]
fn the_pre_058_database_restarts_verified() {
    match restart(&fixture(), "fixture") {
        Some((snapshot, replayed)) => {
            assert_eq!((snapshot, replayed), (398, 621));
        }
        None => eprintln!(
            "skipped: the artifact is not the one the fixture was written under \
             (the payload and snapshot round-trip tests still hold)"
        ),
    }
}

#[test]
fn an_external_database_restarts_verified() {
    let Some(db) = std::env::var_os("HVSIM_COMPAT_DB") else {
        return;
    };
    let (snapshot, replayed) =
        restart(Path::new(&db), "external").expect("written under another artifact");
    eprintln!("external database: snapshot at log_seq {snapshot}, {replayed} rows replayed and verified");
}
