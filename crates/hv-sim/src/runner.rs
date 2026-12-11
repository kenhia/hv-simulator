//! The background drain task (spec §2.2).
//!
//! One thread owns the drain. Loop: read sim-now from the clock, apply every due
//! event, then sleep until the head is due — converted to wall time at the
//! current rate — or until woken by a command or a clock change. The sleep is
//! capped at one wall second, so a missed wake costs latency, never correctness.
//! The task never applies an event whose time is after now.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hv_core::time::SimTime;

use crate::sim::{Command, Sim, SimError};

/// The longest the drain sleeps between checks.
pub const MAX_SLEEP: Duration = Duration::from_secs(1);

/// The host's wall clock as a [`SimTime`] (microseconds since the Unix epoch).
pub fn system_wall() -> SimTime {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    SimTime(d.as_micros() as i64)
}

/// How long to sleep (wall) before the head is due.
pub fn sleep_for(sim: &Sim, wall: SimTime) -> Duration {
    let rate = sim.world().clock.rate;
    match sim.next_due() {
        Some(due) if rate > 0.0 => {
            let sim_wait = (due - sim.now(wall)).as_secs_f64().max(0.0);
            Duration::from_secs_f64((sim_wait / rate).min(MAX_SLEEP.as_secs_f64()))
        }
        _ => MAX_SLEEP,
    }
}

struct Shared {
    sim: Mutex<Sim>,
    wake: Condvar,
    stop: AtomicBool,
    last_error: Mutex<Option<String>>,
}

/// A running drain task. Commands and queries go through it; drop or
/// [`Runner::stop`] ends it with a snapshot.
pub struct Runner {
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
    wall: fn() -> SimTime,
}

impl Runner {
    /// Start draining `sim` against `wall` (normally [`system_wall`]).
    pub fn spawn(sim: Sim, wall: fn() -> SimTime) -> Self {
        let shared = Arc::new(Shared {
            sim: Mutex::new(sim),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
            last_error: Mutex::new(None),
        });
        let worker = Arc::clone(&shared);
        let handle = std::thread::spawn(move || {
            let mut sim = worker.sim.lock().unwrap_or_else(|p| p.into_inner());
            while !worker.stop.load(Ordering::SeqCst) {
                let w = wall();
                let now = sim.now(w);
                if let Err(e) = sim.drain_until(now, w) {
                    *worker.last_error.lock().unwrap_or_else(|p| p.into_inner()) =
                        Some(e.to_string());
                }
                let nap = sleep_for(&sim, wall());
                sim = worker
                    .wake
                    .wait_timeout(sim, nap)
                    .unwrap_or_else(|p| p.into_inner())
                    .0;
            }
            let _ = sim.snapshot(wall());
        });
        Self {
            shared,
            handle: Some(handle),
            wall,
        }
    }

    /// Lock the simulation for a query.
    pub fn lock(&self) -> MutexGuard<'_, Sim> {
        self.shared.sim.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Submit a command and wake the drain (its due time may have moved).
    pub fn submit(&self, cmd: Command) -> Result<u64, SimError> {
        let out = self.lock().submit(cmd, (self.wall)());
        self.shared.wake.notify_all();
        out
    }

    /// The last error the drain hit, if any.
    pub fn last_error(&self) -> Option<String> {
        self.shared
            .last_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Stop the drain (it takes a snapshot on the way out) and return the sim.
    pub fn stop(mut self) -> Sim {
        self.halt();
        let shared = Arc::clone(&self.shared);
        drop(self);
        match Arc::try_unwrap(shared) {
            Ok(s) => s.sim.into_inner().unwrap_or_else(|p| p.into_inner()),
            Err(_) => unreachable!("the drain thread has been joined"),
        }
    }

    fn halt(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.wake.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.halt();
    }
}
