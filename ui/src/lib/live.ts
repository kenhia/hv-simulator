// The live fleet: polls the engine for the sim clock, the roster, and per-ship
// state, and dead-reckons positions between polls so the maps animate smoothly.
// The pure helpers (simNowMs, deadReckon, unit conversions) are unit-tested; the
// controller does the I/O.

import {
  fetchClock,
  fetchFleet,
  fetchShipState,
  type FleetEntry,
  type Frame,
  type Phase,
  type Vec3
} from './api';

export interface SimClockModel {
  simEpochMs: number;
  realEpochMs: number;
  rate: number;
}

// Local sim-time: extrapolate from the clock model + the real wall clock.
export function simNowMs(c: SimClockModel, wallMs: number): number {
  return c.simEpochMs + (wallMs - c.realEpochMs) * c.rate;
}

// Linear extrapolation of a position (km) by its velocity (km/s) to `nowMs`.
export function deadReckon(posKm: Vec3, velKmS: Vec3, whenMs: number, nowMs: number): Vec3 {
  const dt = (nowMs - whenMs) / 1000;
  return {
    x: posKm.x + velKmS.x * dt,
    y: posKm.y + velKmS.y * dt,
    z: posKm.z + velKmS.z * dt
  };
}

export interface LiveShip {
  transponder: string;
  ship: string;
  phase: Phase;
  frame: Frame;
  system: string | null;
  posKm: Vec3; // dead-reckoned to the query time
  velKmS: Vec3;
  eta: string | null;
  queuePosition: number | null;
}

interface ShipSample {
  posKm: Vec3;
  velKmS: Vec3;
  whenMs: number;
  frame: Frame;
  system: string | null;
  phase: Phase;
  eta: string | null;
  queuePosition: number | null;
}

export class LiveFleet {
  clock: SimClockModel | null = null;
  rate = 1; // current sim-clock rate (0 = paused)
  dev = false; // /clock dev_controls_enabled — gates the time scrubber
  roster: FleetEntry[] = [];
  tracked = new Set<string>();
  onchange: (() => void) | null = null;

  private samples = new Map<string, ShipSample>();
  private seen = new Set<string>(); // every transponder the roster has ever listed
  private timers: ReturnType<typeof setInterval>[] = [];
  private hidden = false;
  private onVisibility: (() => void) | null = null;

  start(): void {
    void this.pollClock();
    void this.pollFleet();
    this.startTimers();
    // A backgrounded tab must not keep the engine busy: every poll it makes is
    // work nobody is looking at, and a forgotten dashboard would do it forever
    // (#477). Dead reckoning means a hidden tab loses nothing by skipping them,
    // and one refresh on the way back catches it up.
    if (typeof document !== 'undefined') {
      this.onVisibility = () => this.setHidden(document.visibilityState === 'hidden');
      document.addEventListener('visibilitychange', this.onVisibility);
      this.onVisibility(); // a tab restored into the background starts paused
    }
  }

  stop(): void {
    this.clearTimers();
    if (this.onVisibility && typeof document !== 'undefined') {
      document.removeEventListener('visibilitychange', this.onVisibility);
    }
    this.onVisibility = null;
  }

  // Whether the poll timers are running. False while the tab is hidden.
  get polling(): boolean {
    return this.timers.length > 0;
  }

  // Pause or resume polling. Driven by `visibilitychange`; public so the app --
  // and the tests, which run without a DOM -- can drive it directly.
  setHidden(hidden: boolean): void {
    if (hidden === this.hidden) return;
    this.hidden = hidden;
    if (hidden) {
      this.clearTimers();
      return;
    }
    this.startTimers();
    // Refresh at once rather than waiting out an interval, so the board is
    // current the moment someone looks at it again.
    void this.pollClock();
    void this.pollFleet();
    void this.pollStates();
  }

  private startTimers(): void {
    if (this.timers.length) return;
    this.timers.push(setInterval(() => void this.pollClock(), 30_000));
    this.timers.push(setInterval(() => void this.pollFleet(), 5_000));
    this.timers.push(setInterval(() => void this.pollStates(), 5_000));
  }

  private clearTimers(): void {
    for (const t of this.timers) clearInterval(t);
    this.timers = [];
  }

  simNowMs(): number {
    const wall = Date.now();
    return this.clock ? simNowMs(this.clock, wall) : wall;
  }

  // Dead-reckoned snapshot of every tracked ship that has a sample.
  ships(): LiveShip[] {
    const now = this.simNowMs();
    const byTp = new Map(this.roster.map((e) => [e.transponder, e]));
    const out: LiveShip[] = [];
    for (const tp of this.tracked) {
      const s = this.samples.get(tp);
      if (!s) continue;
      out.push({
        transponder: tp,
        ship: byTp.get(tp)?.ship ?? tp,
        phase: s.phase,
        frame: s.frame,
        system: s.system,
        posKm: deadReckon(s.posKm, s.velKmS, s.whenMs, now),
        velKmS: s.velKmS,
        eta: s.eta,
        queuePosition: s.queuePosition
      });
    }
    return out;
  }

  // Re-fetch the clock (call after a scrubber PUT so the view tracks it at once),
  // and the ship samples with it: a sample taken before a jump, dead-reckoned to
  // the new time, flies every ship off its route for up to a poll (#5293 bug 3).
  async resyncClock(): Promise<void> {
    await Promise.all([this.pollClock(), this.pollStates()]);
  }

  // Fetch one ship's state now rather than at the next poll (Locate on a ship
  // that was hidden has no sample yet).
  async refreshShip(tp: string): Promise<void> {
    await this.pollStates([tp]);
  }

  // Re-fetch the roster now (call after filing a route so it appears at once).
  async refreshFleet(): Promise<void> {
    await this.pollFleet();
  }

  private async pollClock(): Promise<void> {
    try {
      const c = await fetchClock();
      this.clock = {
        simEpochMs: Date.parse(c.sim_epoch),
        realEpochMs: Date.parse(c.real_epoch),
        rate: c.rate
      };
      this.rate = c.rate;
      this.dev = c.dev_controls_enabled;
      this.onchange?.();
    } catch {
      /* keep the last clock; the local wall clock still advances */
    }
  }

  private async pollFleet(): Promise<void> {
    try {
      const f = await fetchFleet();
      this.roster = f.ships;
      // A ship is shown from the first time the roster lists it, so one filed after
      // the page loaded appears too; a ship the user hid stays hidden. (Seeding only
      // while `tracked` was empty hid every later ship, and re-showed the whole fleet
      // when the last one was hidden -- #5293 bug 1.) A ship that has left the roster
      // has no route to poll, so it stops being tracked (part of bug 10).
      const now = new Set(f.ships.map((e) => e.transponder));
      for (const tp of now) if (!this.seen.has(tp)) this.tracked.add(tp);
      for (const tp of this.tracked) if (!now.has(tp)) this.tracked.delete(tp);
      this.seen = new Set([...this.seen, ...now]);
      this.onchange?.();
    } catch {
      /* transient; keep the last roster */
    }
  }

  private async pollStates(tps: Iterable<string> = this.tracked): Promise<void> {
    await Promise.all(
      [...tps].map(async (tp) => {
        try {
          const st = await fetchShipState(tp);
          this.samples.set(tp, {
            posKm: st.position.km,
            velKmS: st.velocity.km_s,
            whenMs: Date.parse(st.when),
            frame: st.frame,
            system: st.system,
            phase: st.phase,
            eta: st.eta,
            queuePosition: st.queue_position
          });
        } catch {
          /* drop this tick for this ship */
        }
      })
    );
  }
}
