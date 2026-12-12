// Split a route's segments into legs for the multi-leg Ship Timeline (Sprint 036,
// #73). A leg = the travel segments up to and including the layover that ends them
// (the dwell at a waypoint); the final leg has no trailing layover (it arrives).
// Pure + testable; the component renders one strip per leg.

import type { RouteSegment } from './api';
import type { WireRoute } from './feed';

// Sprint 056: the timeline is drawn from the feed's segments, each carrying its
// status — committed (fact), open (the queue being waited in, no end yet) or
// forecast (an estimate past an uncleared junction) — so the strip can draw them
// distinctly. `status` is absent on a /plan preview (all of it is computed).
export type SegmentStatus = 'committed' | 'open' | 'forecast';
export type TimelineSegment = RouteSegment & { status?: SegmentStatus };
export interface TimelineRoute {
  origin: { system: string; body: string };
  segments: TimelineSegment[];
  total_duration_seconds: number;
  total_duration_human: string;
  // When the forecast part was computed (null: the whole route is committed;
  // absent on a /plan preview).
  forecast_as_of?: string | null;
}

// `1d 9h 31m`, `6h 0m`, `45s` (the engine's human_duration, for tooltips).
export function humanDuration(seconds: number): string {
  const total = Math.round(seconds);
  if (total < 60) return `${total}s`;
  const days = Math.floor(total / 86_400);
  const hours = Math.floor((total % 86_400) / 3_600);
  const minutes = Math.floor((total % 3_600) / 60);
  const parts: string[] = [];
  if (days) parts.push(`${days}d`);
  if (days || hours) parts.push(`${hours}h`);
  parts.push(`${minutes}m`);
  return parts.join(' ');
}

const iso = (us: number) => new Date(Math.floor(us / 1000)).toISOString();

// The feed's route as timeline segments. An open queue has no end yet: it is
// drawn to the next segment's (forecast) start, which is the server's forecast.
export function timelineFromWire(r: WireRoute): TimelineRoute {
  const segs = r.segments;
  const segments = segs.map((s, i): TimelineSegment => {
    const end = s.t_end_us ?? segs[i + 1]?.t_start_us ?? s.t_start_us;
    const d = (end - s.t_start_us) / 1e6;
    const m = s.motion as Record<string, unknown>;
    const body =
      s.kind === 'layover'
        ? (m.body as string)
        : s.kind === 'transit'
          ? (m.system as string)
          : ((m.to_system as string | undefined) ?? null);
    return {
      seq: s.seq,
      kind: s.kind,
      t_start: iso(s.t_start_us),
      t_end: iso(end),
      duration_seconds: d,
      duration_human: humanDuration(d),
      body,
      status: s.status
    };
  });
  const total = (r.arrival_us - r.depart_us) / 1e6;
  return {
    origin: { system: r.origin_system, body: r.origin_body },
    segments,
    total_duration_seconds: total,
    total_duration_human: humanDuration(total),
    forecast_as_of: segs.find((s) => s.forecast)?.forecast?.as_of ?? null
  };
}

export function splitLegs<T extends RouteSegment>(segments: T[]): T[][] {
  const legs: T[][] = [];
  let cur: T[] = [];
  for (const s of segments) {
    cur.push(s);
    if (s.kind === 'layover') {
      legs.push(cur);
      cur = [];
    }
  }
  if (cur.length) legs.push(cur);
  return legs;
}

export function legDurationS(leg: readonly RouteSegment[]): number {
  return leg.reduce((a, s) => a + (s.duration_seconds || 0), 0);
}

// The body a leg ends at: its layover body, else the last segment's body.
export function legLabel(leg: readonly RouteSegment[]): string {
  const layover = leg.find((s) => s.kind === 'layover');
  return layover?.body ?? leg.at(-1)?.body ?? '—';
}

// Which leg the ship is on (0-based) + local progress [0,1] within it, from the
// overall route percent — so the progress marker lands on the active strip.
export function legProgress(
  legs: readonly (readonly RouteSegment[])[],
  percent: number
): { index: number; local: number } {
  const total = legs.reduce((a, l) => a + legDurationS(l), 0) || 1;
  let elapsed = Math.min(Math.max(percent, 0), 1) * total;
  for (let i = 0; i < legs.length; i++) {
    const d = legDurationS(legs[i]) || 1;
    if (elapsed <= d || i === legs.length - 1) return { index: i, local: Math.min(elapsed / d, 1) };
    elapsed -= d;
  }
  return { index: 0, local: 0 };
}
