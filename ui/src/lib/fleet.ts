// The live fleet, from the push feed (slice 11; replaces live.ts's polling and
// dead reckoning). The feed (feed.ts) holds every ship's route as segments; this
// module picks the segment that covers sim-now and has hv-core — compiled to
// wasm (hvcore.ts) — evaluate it, every frame, for every ship drawn. The board's
// rows come from the same evaluation, a second apart, with no request.
//
// THE RULE (overseer, korg:5318): the browser never originates a draw or a
// committed value. Positions are hv-core's; names, ends, departure and arrival
// (forecast or not) are fields the server sent. What is left here is choosing
// which server-sent segment applies at an instant — the same choice the engine
// makes in hv-sim's `evaluate_route`, mirrored by `select` below — and unit
// conversion for drawing.

import { base } from '$app/paths';
import { fetchClock, postUiMetrics, type FleetEntry, type Frame, type Phase } from './api';
import {
  FeedClient,
  queuePositionOf,
  type FeedEvent,
  type WireRoute,
  type WireSegment
} from './feed';
import { HvCore, decode, encode, loadHvCore } from './hvcore';
import { M_PER_KM } from './units';

export interface XYZ {
  x: number;
  y: number;
  z: number;
}

export interface LiveShip {
  transponder: string;
  ship: string;
  phase: Phase;
  frame: Frame;
  system: string | null;
  // km in `frame` (galactic, or `system`'s heliocentric frame). For a ship at a
  // body (`atBody` set) this is zero: draw it at the server's body position.
  posKm: XYZ;
  velKmS: XYZ;
  accelMs2: number;
  // At rest at a body (predeparture, layover, arrived): where.
  atBody: { system: string; body: string } | null;
  eta: string | null;
  queuePosition: number | null;
  // The segment the ship is on (index into route.segments), if any.
  segment: number | null;
  route: WireRoute;
}

// What applies at `whenUs` on `route` (hv-sim `evaluate_route`, for when == now):
// a segment to evaluate, or a body the ship sits at, or the end of the last
// segment (a route that ends at a hyper limit or a terminus).
export type Selection =
  | { kind: 'segment'; index: number; at: number }
  | { kind: 'body'; phase: Phase; system: string; body: string; index: number | null };

export function select(route: WireRoute, whenUs: number, nowUs = whenUs): Selection {
  const segs = route.segments;
  // An open queue: nothing after it has happened yet. (Asked about a future
  // instant, the engine reads the forecast as if it had; so does this.)
  const open = segs.findIndex((s) => s.status === 'open');
  const visible = open >= 0 && whenUs <= nowUs ? open + 1 : segs.length;
  let i = -1;
  for (let k = visible - 1; k >= 0; k--) {
    if (segs[k].t_start_us <= whenUs) {
      i = k;
      break;
    }
  }
  if (i < 0) {
    return {
      kind: 'body',
      phase: 'predeparture',
      system: route.origin_system,
      body: route.origin_body,
      index: null
    };
  }
  const seg = segs[i];
  if (seg.t_end_us == null || whenUs < seg.t_end_us) {
    if (seg.kind === 'layover') {
      const m = seg.motion as { system: string; body: string };
      return { kind: 'body', phase: 'layover', system: m.system, body: m.body, index: i };
    }
    return { kind: 'segment', index: i, at: whenUs };
  }
  if (route.final_body) {
    return {
      kind: 'body',
      phase: 'arrived',
      system: route.final_system,
      body: route.final_body,
      index: null
    };
  }
  return { kind: 'segment', index: i, at: seg.t_end_us };
}

const isoUs = (us: number): string => new Date(Math.floor(us / 1000)).toISOString();
const xyz = (v: [number, number, number], by: number): XYZ => ({
  x: v[0] / by,
  y: v[1] / by,
  z: v[2] / by
});
const ZERO: XYZ = { x: 0, y: 0, z: 0 };

// Evaluate every route at `whenUs` in one wasm call.
export function evaluateRoutes(
  core: HvCore,
  routes: WireRoute[],
  whenUs: number,
  queuePos: (tp: string) => number | null,
  nowUs = whenUs
): LiveShip[] {
  const sel = routes.map((r) => select(r, whenUs, nowUs));
  let n = 0;
  for (const s of sel) if (s.kind === 'segment') n++;
  core.reserve(n);
  let k = 0;
  sel.forEach((s, i) => {
    if (s.kind === 'segment') encode(core.input, k++, routes[i].segments[s.index], s.at);
  });
  core.run(n);
  k = 0;
  return routes.map((route, i) => {
    const s = sel[i];
    const eta = route.arrival_us ? isoUs(route.arrival_us) : null;
    if (s.kind === 'body') {
      return {
        transponder: route.transponder,
        ship: route.name,
        phase: s.phase,
        frame: 'heliocentric' as Frame,
        system: s.system,
        posKm: ZERO,
        velKmS: ZERO,
        accelMs2: 0,
        atBody: { system: s.system, body: s.body },
        eta,
        queuePosition: null,
        segment: s.index,
        route
      };
    }
    const seg: WireSegment = route.segments[s.index];
    const ev = decode(core.output, k++);
    const arrived = s.at !== whenUs; // evaluated at its end: the route is over
    const phase: Phase = arrived ? 'arrived' : ev.phase;
    return {
      transponder: route.transponder,
      ship: route.name,
      phase,
      frame: seg.frame,
      system: seg.system,
      posKm: xyz(ev.pos, M_PER_KM),
      velKmS: arrived ? ZERO : xyz(ev.vel, M_PER_KM),
      accelMs2: arrived ? 0 : ev.accel,
      atBody: null,
      eta,
      queuePosition: phase === 'queued' ? queuePos(route.transponder) : null,
      segment: arrived ? null : s.index,
      route
    };
  });
}

// A board row (the /fleet shape) from an evaluated ship: every field is the
// server's, or the evaluation's.
export function boardEntry(s: LiveShip, whenUs: number): FleetEntry {
  const r = s.route;
  const span = r.arrival_us - r.depart_us;
  const forecast = r.segments.find((g) => g.forecast)?.forecast ?? null;
  return {
    transponder: s.transponder,
    ship: s.ship,
    phase: s.phase,
    system: s.frame === 'heliocentric' ? s.system : null,
    eta: s.eta,
    eta_as_of: forecast ? forecast.as_of : null,
    percent_complete: span > 0 ? Math.min(Math.max((whenUs - r.depart_us) / span, 0), 1) : null,
    queue_position: s.queuePosition,
    filed_at: r.filed_us != null ? isoUs(r.filed_us) : null,
    cycle: r.cycle,
    cycles: r.cycles
  };
}

// Frame and evaluation meters (spec §12.2), posted to POST /dev/ui-metrics.
export class UiMeter {
  frameS: number[] = []; // since the last post
  evalS: number[] = [];
  recent: number[] = []; // last 120 frame costs, ms, for the overlay
  recentEval: number[] = [];
  drawn = 0;
  private lastBytes = 0;
  private lastMessages = 0;

  frame(ms: number, drawn: number): void {
    this.drawn = drawn;
    if (this.frameS.length < 4000) this.frameS.push(ms / 1000);
    this.recent.push(ms);
    if (this.recent.length > 120) this.recent.shift();
  }

  eval(ms: number): void {
    if (this.evalS.length < 4000) this.evalS.push(ms / 1000);
    this.recentEval.push(ms);
    if (this.recentEval.length > 120) this.recentEval.shift();
  }

  // The body of the next post; resets the per-post samples.
  take(known: number, feed: { bytes: number; messages: number }) {
    const body = {
      frame_s: this.frameS,
      eval_s: this.evalS,
      ships_known: known,
      ships_drawn: this.drawn,
      feed_bytes: feed.bytes - this.lastBytes,
      feed_messages: feed.messages - this.lastMessages
    };
    this.frameS = [];
    this.evalS = [];
    this.lastBytes = feed.bytes;
    this.lastMessages = feed.messages;
    return body;
  }
}

export function percentile(xs: number[], p: number): number {
  if (!xs.length) return 0;
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.floor((p / 100) * s.length))];
}

const ROSTER_MS = 1000;
const METRICS_MS = 10_000;
const FRAME_REUSE_MS = 4; // two calls inside one frame share one evaluation

export class FeedFleet {
  feed = new FeedClient();
  core: HvCore | null = null;
  meter = new UiMeter();
  rate = 1; // current sim-clock rate (0 = paused)
  dev = false; // /clock dev_controls_enabled — gates the time scrubber
  roster: FleetEntry[] = [];
  tracked = new Set<string>();
  error: string | null = null;
  onchange: (() => void) | null = null;

  private seen = new Set<string>();
  private cache: { at: number; ships: LiveShip[] } | null = null;
  private timers: ReturnType<typeof setInterval>[] = [];
  private routesGen = -1;

  async start(wasm?: BufferSource): Promise<void> {
    try {
      this.core = await loadHvCore(wasm ?? fetch(`${base}/hv_core.wasm`));
    } catch (e) {
      this.error = `hv-core wasm did not load: ${e instanceof Error ? e.message : e}`;
      this.onchange?.();
      return;
    }
    this.feed.onmessage = (ev) => this.onFeed(ev);
    this.feed.start();
    void this.syncDev();
    this.timers.push(setInterval(() => this.rebuild(), ROSTER_MS));
    this.timers.push(setInterval(() => void this.postMeters(), METRICS_MS));
  }

  stop(): void {
    this.feed.stop();
    for (const t of this.timers) clearInterval(t);
    this.timers = [];
  }

  // The dev flag is not on the feed (it is the server's configuration, not world
  // state): read it once, and again after a scrubber PUT.
  private async syncDev(): Promise<void> {
    try {
      this.dev = (await fetchClock()).dev_controls_enabled;
      this.onchange?.();
    } catch {
      /* the feed still works without it */
    }
  }

  private onFeed(ev: FeedEvent): void {
    const st = this.feed.state;
    if (st.clock) this.rate = st.clock.rate;
    this.cache = null;
    if (ev === 'snapshot' || ev === 'route_changed' || ev.startsWith('queue') || ev === 'clock') {
      this.rebuild();
    }
  }

  // Sim-now, µs (hv-core's clock over the feed's epochs).
  simNowUs(): number {
    const c = this.feed.state.clock;
    const wallUs = Math.floor((performance.timeOrigin + performance.now()) * 1000);
    if (!c || !this.core) return wallUs;
    return this.core.clockNow(c, wallUs);
  }

  simNowMs(): number {
    return this.simNowUs() / 1000;
  }

  // Routes the board shows: everything but an aborted (held) ship, as /fleet does.
  private routes(): WireRoute[] {
    const out: WireRoute[] = [];
    for (const r of this.feed.state.ships.values()) {
      if (r.state !== 'held' && r.segments.length) out.push(r);
    }
    return out;
  }

  // Rebuild the board from one evaluation of every route (a second apart, and on
  // every feed change). No request is made.
  rebuild(): void {
    if (!this.core || (typeof document !== 'undefined' && document.hidden)) return;
    const routes = this.routes();
    const now = this.simNowUs();
    const st = this.feed.state;
    const ships = evaluateRoutes(this.core, routes, now, (tp) => queuePositionOf(st, tp));
    this.roster = ships.map((s) => boardEntry(s, now));
    // A ship is shown from the first time the feed lists it, so one filed after the
    // page loaded appears too; a ship the user hid stays hidden; one that has left
    // the board stops being tracked (the #5293 bug 1 / 10 rules, kept).
    if (st.routesGen !== this.routesGen) {
      this.routesGen = st.routesGen;
      const live = new Set(routes.map((r) => r.transponder));
      for (const tp of live) if (!this.seen.has(tp)) this.tracked.add(tp);
      for (const tp of this.tracked) if (!live.has(tp)) this.tracked.delete(tp);
      for (const tp of live) this.seen.add(tp);
    }
    this.onchange?.();
  }

  // Every tracked ship, evaluated at sim-now (one wasm call per frame).
  ships(): LiveShip[] {
    const t = performance.now();
    if (this.cache && t - this.cache.at < FRAME_REUSE_MS) return this.cache.ships;
    if (!this.core) return [];
    const routes: WireRoute[] = [];
    for (const tp of this.tracked) {
      const r = this.feed.state.ships.get(tp);
      if (r && r.state !== 'held' && r.segments.length) routes.push(r);
    }
    const st = this.feed.state;
    const ships = evaluateRoutes(this.core, routes, this.simNowUs(), (tp) =>
      queuePositionOf(st, tp)
    );
    const done = performance.now();
    this.meter.eval(done - t);
    this.cache = { at: done, ships };
    return ships;
  }

  route(tp: string): WireRoute | null {
    return this.feed.state.ships.get(tp) ?? null;
  }

  // A map reports what one frame cost and how many ships it drew.
  frameDrawn(ms: number, drawn: number): void {
    this.meter.frame(ms, drawn);
  }

  // After a scrubber PUT: the feed carries the new clock itself; re-read the dev
  // flag and drop the cached evaluation.
  async resyncClock(): Promise<void> {
    this.cache = null;
    await this.syncDev();
  }

  // Kept for callers that filed a route: the feed delivers it, nothing to fetch.
  async refreshFleet(): Promise<void> {
    this.rebuild();
  }

  private async postMeters(): Promise<void> {
    if (typeof document !== 'undefined' && document.hidden) return;
    const body = this.meter.take(this.feed.state.ships.size, this.feed.meters);
    if (!body.frame_s.length && !body.feed_messages) return;
    try {
      await postUiMetrics(body);
    } catch {
      /* metering must never disturb the view */
    }
  }
}
