// The push feed (GET /feed, server-sent events): a snapshot on connect, then one
// message per change. This module holds what the feed has said — the clock, every
// ship's route as segments, every junction's live queue — and nothing else. It
// computes no position (fleet.ts evaluates segments with hv-core in wasm), and it
// never polls: a value changes here only because the server sent it.
//
// Reconnect: the browser's EventSource reconnects by itself and sends
// Last-Event-ID (the `id:` of the last whole event group it saw). The server
// replays what was missed from its ring, or — when the gap is older than the
// ring, or the client lagged — sends a fresh snapshot, which replaces everything.

import type { components } from './api.gen';

type S = components['schemas'];
export type WireRoute = S['WireRoute'];
export type WireSegment = S['WireSegment'];
export type WireClock = S['WireClock'];
export type WireJunction = S['WireJunction'];
export type WireQueueEntry = S['WireQueueEntry'];
export type FeedSnapshot = S['FeedSnapshot'];
export type FeedMessage = S['FeedMessage'];
export type FeedEvent = FeedMessage['event'];

export interface FeedState {
  logSeq: number;
  clock: WireClock | null;
  universeVersion: string | null;
  phantomScale: number;
  ships: Map<string, WireRoute>;
  junctions: Map<string, WireJunction>;
  // Bumped whenever a route is added, changed or removed (board rebuilds key on it).
  routesGen: number;
  // Bumped whenever any junction's queue changes.
  queuesGen: number;
}

export function emptyState(): FeedState {
  return {
    logSeq: 0,
    clock: null,
    universeVersion: null,
    phantomScale: 1,
    ships: new Map(),
    junctions: new Map(),
    routesGen: 0,
    queuesGen: 0
  };
}

// Fold one message into the state. Returns false for an event this client does
// not know (a newer server); the state is left alone.
export function apply(state: FeedState, event: string, data: unknown): boolean {
  switch (event as FeedEvent) {
    case 'snapshot': {
      const s = data as FeedSnapshot;
      state.logSeq = s.log_seq;
      state.clock = s.clock;
      state.universeVersion = s.universe_version;
      state.phantomScale = s.phantom_scale;
      state.ships = new Map(s.ships.map((r) => [r.transponder, r]));
      state.junctions = new Map(s.junctions.map((j) => [j.id, j]));
      state.routesGen++;
      state.queuesGen++;
      return true;
    }
    case 'clock':
      state.clock = data as WireClock;
      return true;
    case 'phantom_scale':
      state.phantomScale = (data as { factor: number }).factor;
      return true;
    case 'route_changed': {
      const r = data as WireRoute;
      const old = state.ships.get(r.transponder);
      // A message older than what we hold (a replay overlapping a snapshot) is
      // dropped: route_gen only grows for a ship.
      if (old && old.route_gen > r.route_gen) return true;
      state.ships.set(r.transponder, r);
      state.routesGen++;
      return true;
    }
    case 'queue_joined': {
      const m = data as S['QueueJoined'];
      const j = junction(state, m.junction);
      const at = Math.max(0, Math.min(m.position - 1, j.queue.length));
      // The message carries the place and the forecast, not the whole entry; the
      // next queue_changed (every transit) replaces the queue wholesale.
      const entry: WireQueueEntry = {
        entrant: m.entrant,
        position: m.position,
        mass_t: NaN,
        arrived_us: NaN,
        ready_us: NaN,
        forecast_transit_us: m.forecast_transit_us ?? NaN
      };
      j.queue = j.queue.filter((e) => e.entrant !== m.entrant);
      j.queue.splice(at, 0, entry);
      j.queue.forEach((e, i) => (e.position = i + 1));
      state.queuesGen++;
      return true;
    }
    case 'queue_changed': {
      const m = data as S['QueueChanged'];
      const j = junction(state, m.junction);
      j.busy_until_us = m.busy_until_us;
      j.queue = m.queue;
      state.queuesGen++;
      return true;
    }
    case 'junction_state': {
      const m = data as S['JunctionStateMsg'];
      const j = junction(state, m.junction);
      j.busy_until_us = m.busy_until_us;
      j.paused = m.paused;
      state.queuesGen++;
      return true;
    }
    default:
      return false;
  }
}

function junction(state: FeedState, id: string): WireJunction {
  let j = state.junctions.get(id);
  if (!j) {
    j = { id, paused: false, busy_until_us: null, queue: [] };
    state.junctions.set(id, j);
  }
  return j;
}

// A ship's place in a junction queue (1 = next), if it is in one.
export function queuePositionOf(state: FeedState, tp: string): number | null {
  for (const j of state.junctions.values()) {
    const e = j.queue.find((q) => q.entrant === tp);
    if (e) return e.position;
  }
  return null;
}

// What the client has received, for the meters overlay and POST /dev/ui-metrics.
export interface FeedMeters {
  bytes: number;
  messages: number;
  snapshots: number;
  reconnects: number;
  lastSnapshotBytes: number;
  connected: boolean;
}

export const FEED_EVENTS: readonly FeedEvent[] = [
  'snapshot',
  'clock',
  'route_changed',
  'queue_joined',
  'queue_changed',
  'junction_state',
  'phantom_scale'
];

// The connection. `onmessage` runs after each applied message.
export class FeedClient {
  state = emptyState();
  meters: FeedMeters = {
    bytes: 0,
    messages: 0,
    snapshots: 0,
    reconnects: 0,
    lastSnapshotBytes: 0,
    connected: false
  };
  onmessage: ((event: FeedEvent) => void) | null = null;
  private es: EventSource | null = null;
  private opened = false;

  constructor(private url = '/feed') {}

  start(): void {
    if (this.es || typeof EventSource === 'undefined') return;
    const es = new EventSource(this.url);
    this.es = es;
    es.onopen = () => {
      if (this.opened) this.meters.reconnects++;
      this.opened = true;
      this.meters.connected = true;
    };
    // On error EventSource retries by itself, carrying Last-Event-ID.
    es.onerror = () => (this.meters.connected = false);
    for (const ev of FEED_EVENTS) {
      es.addEventListener(ev, (e) => this.receive(ev, (e as MessageEvent<string>).data));
    }
  }

  stop(): void {
    this.es?.close();
    this.es = null;
    this.meters.connected = false;
  }

  // One message off the wire (public so tests can drive it without a server).
  receive(event: FeedEvent, raw: string): void {
    // SSE framing (`event:`, `id:`, `data:`, newlines) is a few dozen bytes more.
    this.meters.bytes += raw.length;
    this.meters.messages++;
    if (event === 'snapshot') {
      this.meters.snapshots++;
      this.meters.lastSnapshotBytes = raw.length;
    }
    let data: unknown;
    try {
      data = JSON.parse(raw);
    } catch {
      return;
    }
    if (apply(this.state, event, data)) this.onmessage?.(event);
  }
}
