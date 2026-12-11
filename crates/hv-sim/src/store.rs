//! Persistence: the SQLite event log, snapshots and engine metadata (spec §9).
//!
//! The log is the source of truth: one row per applied event, append-only, in
//! `log_seq` order. Snapshots are periodic full copies of [`World`](crate::World)
//! (JSON, zstd-compressed) so a restart replays only the tail. The artifact stays
//! a separate read-only file; this is the engine's own database.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, params};

/// Bumped when the snapshot's JSON shape changes incompatibly.
pub const SNAPSHOT_FORMAT: i64 = 1;
/// Snapshots kept (§9.2).
pub const SNAPSHOTS_KEPT: i64 = 3;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS event_log (
    log_seq      INTEGER PRIMARY KEY,
    seq          INTEGER NOT NULL UNIQUE,
    t_us         INTEGER NOT NULL,
    kind         TEXT    NOT NULL,
    ship         TEXT,
    junction     TEXT,
    payload      TEXT    NOT NULL,
    wall_applied TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_event_log_t    ON event_log(t_us);
CREATE INDEX IF NOT EXISTS idx_event_log_ship ON event_log(ship, log_seq);
CREATE TABLE IF NOT EXISTS snapshot (
    log_seq          INTEGER PRIMARY KEY,
    t_us             INTEGER NOT NULL,
    format           INTEGER NOT NULL,
    artifact_version TEXT    NOT NULL,
    world_seed       INTEGER NOT NULL,
    state            BLOB    NOT NULL,
    wall_taken       TEXT    NOT NULL
);
CREATE TABLE IF NOT EXISTS engine_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

/// One `event_log` row.
#[derive(Clone, Debug, PartialEq)]
pub struct LogRow {
    pub log_seq: u64,
    pub seq: u64,
    pub t_us: i64,
    pub kind: String,
    pub ship: Option<String>,
    pub junction: Option<String>,
    pub payload: String,
    pub wall_applied: String,
}

/// One stored snapshot.
#[derive(Clone, Debug)]
pub struct SnapshotRow {
    pub log_seq: u64,
    pub t_us: i64,
    pub format: i64,
    pub artifact_version: String,
    pub world_seed: u64,
    /// zstd-compressed JSON.
    pub state: Vec<u8>,
}

/// The engine database.
pub struct Store {
    con: Connection,
}

impl Store {
    /// Open (creating if needed) the database at `path`, in WAL mode.
    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let con = Connection::open(path)?;
        con.pragma_update(None, "journal_mode", "WAL")?;
        con.pragma_update(None, "synchronous", "NORMAL")?;
        con.execute_batch(SCHEMA)?;
        Ok(Self { con })
    }

    /// An in-memory database (tests).
    pub fn in_memory() -> rusqlite::Result<Self> {
        let con = Connection::open_in_memory()?;
        con.execute_batch(SCHEMA)?;
        Ok(Self { con })
    }

    pub fn transaction(&mut self) -> rusqlite::Result<Transaction<'_>> {
        self.con.transaction()
    }

    pub fn append(tx: &Transaction<'_>, row: &LogRow) -> rusqlite::Result<()> {
        tx.prepare_cached(
            "INSERT INTO event_log (log_seq, seq, t_us, kind, ship, junction, payload, \
             wall_applied) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?
        .execute(params![
            row.log_seq as i64,
            row.seq as i64,
            row.t_us,
            row.kind,
            row.ship,
            row.junction,
            row.payload,
            row.wall_applied,
        ])?;
        Ok(())
    }

    /// Write a snapshot and prune to the newest [`SNAPSHOTS_KEPT`].
    pub fn put_snapshot(
        tx: &Transaction<'_>,
        snap: &SnapshotRow,
        wall_taken: &str,
    ) -> rusqlite::Result<()> {
        tx.execute(
            "INSERT OR REPLACE INTO snapshot (log_seq, t_us, format, artifact_version, world_seed, \
             state, wall_taken) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                snap.log_seq as i64,
                snap.t_us,
                snap.format,
                snap.artifact_version,
                snap.world_seed as i64,
                snap.state,
                wall_taken,
            ],
        )?;
        tx.execute(
            "DELETE FROM snapshot WHERE log_seq NOT IN \
             (SELECT log_seq FROM snapshot ORDER BY log_seq DESC LIMIT ?1)",
            params![SNAPSHOTS_KEPT],
        )?;
        Ok(())
    }

    pub fn set_meta(tx: &Transaction<'_>, key: &str, value: &str) -> rusqlite::Result<()> {
        tx.prepare_cached("INSERT OR REPLACE INTO engine_meta (key, value) VALUES (?1, ?2)")?
            .execute(params![key, value])?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> rusqlite::Result<Option<String>> {
        self.con
            .query_row("SELECT value FROM engine_meta WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
    }

    /// The newest snapshot taken against `artifact_version`.
    pub fn latest_snapshot(&self, artifact_version: &str) -> rusqlite::Result<Option<SnapshotRow>> {
        self.con
            .query_row(
                "SELECT log_seq, t_us, format, artifact_version, world_seed, state FROM snapshot \
                 WHERE artifact_version = ?1 ORDER BY log_seq DESC LIMIT 1",
                [artifact_version],
                |r| {
                    Ok(SnapshotRow {
                        log_seq: r.get::<_, i64>(0)? as u64,
                        t_us: r.get(1)?,
                        format: r.get(2)?,
                        artifact_version: r.get(3)?,
                        world_seed: r.get::<_, i64>(4)? as u64,
                        state: r.get(5)?,
                    })
                },
            )
            .optional()
    }

    pub fn snapshot_count(&self) -> rusqlite::Result<i64> {
        self.con
            .query_row("SELECT count(*) FROM snapshot", [], |r| r.get(0))
    }

    /// Every log row after `log_seq`, in `log_seq` order.
    pub fn rows_after(&self, log_seq: u64) -> rusqlite::Result<Vec<LogRow>> {
        let mut stmt = self.con.prepare(
            "SELECT log_seq, seq, t_us, kind, ship, junction, payload, wall_applied \
             FROM event_log WHERE log_seq > ?1 ORDER BY log_seq",
        )?;
        let rows = stmt
            .query_map([log_seq as i64], |r| {
                Ok(LogRow {
                    log_seq: r.get::<_, i64>(0)? as u64,
                    seq: r.get::<_, i64>(1)? as u64,
                    t_us: r.get(2)?,
                    kind: r.get(3)?,
                    ship: r.get(4)?,
                    junction: r.get(5)?,
                    payload: r.get(6)?,
                    wall_applied: r.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn log_len(&self) -> rusqlite::Result<u64> {
        self.con
            .query_row("SELECT count(*) FROM event_log", [], |r| r.get::<_, i64>(0))
            .map(|n| n as u64)
    }
}
