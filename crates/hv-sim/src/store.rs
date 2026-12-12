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
    path: Option<std::path::PathBuf>,
}

/// What the log holds now (the persistence meters).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LogStats {
    pub rows: u64,
    pub first_log_seq: Option<u64>,
    pub last_log_seq: Option<u64>,
    /// `t_us` of the first retained row (apply order).
    pub first_t_us: Option<i64>,
    /// The newest `t_us` in the log. Not the last row's: apply order is not
    /// always time order (see [`Store::prune`]).
    pub last_t_us: Option<i64>,
    /// The database file plus its WAL, bytes: what the disk holds.
    pub db_bytes: u64,
    /// Pages in use in the main file (not free, not WAL), bytes: what the
    /// content takes once checkpointed. The WAL is bounded scratch (SQLite
    /// recycles it at each checkpoint), so growth is measured on this.
    pub used_bytes: u64,
    /// Bytes SQLite has allocated and not yet reused (pruned pages).
    pub free_bytes: u64,
}

impl Store {
    /// Open (creating if needed) the database at `path`, in WAL mode.
    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let con = Connection::open(path.as_ref())?;
        con.pragma_update(None, "journal_mode", "WAL")?;
        con.pragma_update(None, "synchronous", "NORMAL")?;
        con.execute_batch(SCHEMA)?;
        Ok(Self {
            con,
            path: Some(path.as_ref().to_path_buf()),
        })
    }

    /// An in-memory database (tests).
    pub fn in_memory() -> rusqlite::Result<Self> {
        let con = Connection::open_in_memory()?;
        con.execute_batch(SCHEMA)?;
        Ok(Self { con, path: None })
    }

    /// Drop the log rows a restart cannot need and the retention window does
    /// not keep (§9.2): the log's **prefix** up to the oldest retained
    /// snapshot's `log_seq`, cut before the first row whose `t_us` is inside the
    /// window (`>= before_us`). Returns rows deleted.
    ///
    /// The log is in apply order, which is not always time order: a repeating
    /// route filed with a past start logs its past cycle boundaries after the
    /// command that filed it. So the cut is "everything before the first row in
    /// the window", never "the last row before it" — the latter would delete
    /// in-window rows that sit ahead of a later, older-stamped one.
    pub fn prune(tx: &Transaction<'_>, before_us: i64) -> rusqlite::Result<u64> {
        let oldest: Option<i64> =
            tx.query_row("SELECT MIN(log_seq) FROM snapshot", [], |r| r.get(0))?;
        let first_kept: Option<i64> = tx.query_row(
            "SELECT MIN(log_seq) FROM event_log WHERE t_us >= ?1",
            params![before_us],
            |r| r.get(0),
        )?;
        let aged = match first_kept {
            Some(k) => Some(k - 1),
            None => tx.query_row("SELECT MAX(log_seq) FROM event_log", [], |r| r.get(0))?,
        };
        let Some(cut) = oldest.zip(aged).map(|(a, b)| a.min(b)) else {
            return Ok(0);
        };
        Ok(tx.execute("DELETE FROM event_log WHERE log_seq <= ?1", params![cut])? as u64)
    }

    /// Delete every log row after `log_seq` — a crash tail being replaced by its
    /// re-derivation under a new artifact (`Sim::open`, spec §19). Returns the count.
    pub fn truncate_after(tx: &Transaction<'_>, log_seq: u64) -> rusqlite::Result<u64> {
        Ok(tx.execute(
            "DELETE FROM event_log WHERE log_seq > ?1",
            params![log_seq as i64],
        )? as u64)
    }

    /// The log's extent and the database's size on disk.
    pub fn log_stats(&self) -> rusqlite::Result<LogStats> {
        let (first, last, first_t, last_t): (Option<i64>, Option<i64>, Option<i64>, Option<i64>) =
            self.con.query_row(
                "SELECT MIN(log_seq), MAX(log_seq), \
                 (SELECT t_us FROM event_log ORDER BY log_seq ASC LIMIT 1), \
                 MAX(t_us) FROM event_log",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        let pragma = |name: &str| -> rusqlite::Result<u64> {
            self.con
                .query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0))
                .map(|v| v as u64)
        };
        let page = pragma("page_size")?;
        let free_bytes = pragma("freelist_count")? * page;
        let mut db_bytes = pragma("page_count")? * page;
        let used_bytes = db_bytes.saturating_sub(free_bytes);
        if let Some(p) = &self.path {
            let mut wal = p.clone().into_os_string();
            wal.push("-wal");
            db_bytes = std::fs::metadata(p).map_or(db_bytes, |m| m.len())
                + std::fs::metadata(wal).map_or(0, |m| m.len());
        }
        Ok(LogStats {
            // log_seq is dense above the pruned prefix, so the span is the count.
            rows: first.zip(last).map_or(0, |(a, b)| (b - a + 1) as u64),
            first_log_seq: first.map(|v| v as u64),
            last_log_seq: last.map(|v| v as u64),
            first_t_us: first_t,
            last_t_us: last_t,
            db_bytes,
            used_bytes,
            free_bytes,
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    fn row(log_seq: u64, t_us: i64) -> LogRow {
        LogRow {
            log_seq,
            seq: log_seq,
            t_us,
            kind: "route_complete".into(),
            ship: None,
            junction: None,
            payload: "{}".into(),
            wall_applied: "w".into(),
        }
    }

    /// Apply order is not time order: rows 4-5 are a backdated filing's past
    /// cycle boundaries, logged after in-window rows 2-3. The cut keeps every
    /// row from the first in-window one on, however old the rows behind it.
    #[test]
    fn prune_cuts_before_the_first_row_in_the_window() {
        let mut s = Store::in_memory().unwrap();
        let tx = s.transaction().unwrap();
        for (seq, t) in [(1, 10), (2, 100), (3, 110), (4, 20), (5, 30), (6, 120)] {
            Store::append(&tx, &row(seq, t)).unwrap();
        }
        let snap = SnapshotRow {
            log_seq: 6,
            t_us: 120,
            format: 1,
            artifact_version: "v".into(),
            world_seed: 1,
            state: vec![],
        };
        Store::put_snapshot(&tx, &snap, "w").unwrap();
        assert_eq!(Store::prune(&tx, 50).unwrap(), 1, "only row 1 is outside");
        tx.commit().unwrap();
        let st = s.log_stats().unwrap();
        assert_eq!((st.first_log_seq, st.last_log_seq), (Some(2), Some(6)));
        assert_eq!((st.first_t_us, st.last_t_us), (Some(100), Some(120)));
    }
}
