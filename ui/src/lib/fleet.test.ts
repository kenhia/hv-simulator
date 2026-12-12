import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { beforeAll, describe, expect, it } from 'vitest';
import type { WireRoute } from './feed';
import { boardEntry, evaluateRoutes, select, UiMeter, percentile } from './fleet';
import { HvCore, loadHvCore } from './hvcore';
import parity from './fixtures/parity.json';

// hv-core compiled to wasm (`just wasm`, which `just ui-check` runs first).
const WASM = fileURLToPath(new URL('../../static/hv_core.wasm', import.meta.url));
let core: HvCore;
beforeAll(async () => {
  core = await loadHvCore(readFileSync(WASM));
});

// An ISO instant with microseconds, as µs (Date.parse keeps only milliseconds).
const us = (iso: string) => {
  const m = iso.match(/^(.*?)(?:\.(\d{1,6}))?Z$/)!;
  return Date.parse(m[1] + 'Z') * 1000 + Number((m[2] ?? '').padEnd(6, '0'));
};

// The fixture is a local hv-engine's own answers: a feed snapshot's routes, and
// GET /fleet/{tp}/state at seven instants for each (.scratch capture, Sprint 056).
// The browser must reproduce every one exactly: positions are hv-core's.
describe('parity with the engine', () => {
  const routes = new Map((parity.routes as WireRoute[]).map((r) => [r.transponder, r]));
  const nowUs = us(parity.now);

  it('covers every segment kind', () => {
    const kinds = new Set([...routes.values()].flatMap((r) => r.segments.map((s) => s.kind)));
    expect([...kinds].sort()).toEqual([
      'hyper_cruise',
      'layover',
      'transit',
      'wormhole_queue',
      'wormhole_transit'
    ]);
  });

  it('matches /fleet/{tp}/state for every ship at every instant, bit for bit', () => {
    let exact = 0;
    for (const c of parity.cases) {
      const r = routes.get(c.transponder)!;
      const [s] = evaluateRoutes(core, [r], us(c.at), () => null, nowUs);
      expect(s.phase, `${c.transponder} @ ${c.at}`).toBe(c.phase);
      expect(s.frame).toBe(c.frame);
      expect(s.system).toBe(c.system);
      if (s.atBody) continue; // at a body: the map places it at the server's body
      expect(s.posKm, `${c.transponder} @ ${c.at}`).toEqual(c.km);
      expect(s.velKmS).toEqual(c.km_s);
      expect(s.accelMs2).toBe(c.accel_m_s2);
      exact++;
    }
    expect(exact).toBeGreaterThan(40);
  });
});

const seg = (over: Partial<WireRoute['segments'][number]>) =>
  ({
    seq: 0,
    kind: 'transit',
    status: 'committed',
    t_start: '',
    t_start_us: 0,
    t_end: null,
    t_end_us: null,
    frame: 'heliocentric',
    system: 'sol',
    motion: {},
    forecast: null,
    ...over
  }) as WireRoute['segments'][number];

const route = (segments: WireRoute['segments']): WireRoute => ({
  transponder: '1.1.1',
  name: 'Test',
  route_gen: 1,
  state: 'underway',
  origin_system: 'sol',
  origin_body: 'earth',
  final_system: 'basilisk',
  final_body: 'medusa',
  depart_us: 100,
  arrival_us: 400,
  filed_us: 50,
  cycle: null,
  cycles: null,
  held_us: null,
  segments
});

describe('select (hv-sim evaluate_route, mirrored)', () => {
  const r = route([
    seg({ kind: 'transit', t_start_us: 100, t_end_us: 200 }),
    seg({ kind: 'wormhole_queue', status: 'open', t_start_us: 200 }),
    seg({ kind: 'wormhole_transit', status: 'forecast', t_start_us: 300, t_end_us: 310 }),
    seg({ kind: 'transit', status: 'forecast', t_start_us: 310, t_end_us: 400 })
  ]);

  it('is at the origin body before departure', () => {
    expect(select(r, 50)).toMatchObject({ kind: 'body', phase: 'predeparture', body: 'earth' });
  });

  it('holds in an open queue however late it gets: the forecast has not happened', () => {
    expect(select(r, 350)).toEqual({ kind: 'segment', index: 1, at: 350 });
  });

  it('reads the forecast for a future instant, as the engine does', () => {
    expect(select(r, 350, 250)).toEqual({ kind: 'segment', index: 3, at: 350 });
  });

  it('arrives at the final body after the last segment', () => {
    const done = route([seg({ t_start_us: 100, t_end_us: 200 })]);
    expect(select(done, 500)).toMatchObject({ kind: 'body', phase: 'arrived', body: 'medusa' });
  });
});

describe('boardEntry', () => {
  it('takes eta, forecast as_of and progress from what the server sent', () => {
    const r = route([
      seg({ kind: 'transit', t_start_us: 100, t_end_us: 200 }),
      seg({
        kind: 'transit',
        status: 'forecast',
        t_start_us: 200,
        t_end_us: 400,
        forecast: {
          as_of: '2026-12-12T00:00:00Z',
          as_of_us: 0,
          basis_junction: 'manticore-junction',
          assumed_wait_s: 60
        }
      })
    ]);
    const [s] = evaluateRoutes(core, [r], 250, () => null);
    const e = boardEntry(s, 250);
    expect(e.eta_as_of).toBe('2026-12-12T00:00:00Z');
    expect(e.percent_complete).toBe(0.5);
    expect(e.ship).toBe('Test');
  });
});

describe('UiMeter', () => {
  it('hands each post only what it has not posted', () => {
    const m = new UiMeter();
    m.frame(4, 10);
    m.eval(1);
    const a = m.take(12, { bytes: 1000, messages: 3 });
    expect(a).toMatchObject({
      frame_s: [0.004],
      eval_s: [0.001],
      ships_drawn: 10,
      feed_bytes: 1000
    });
    const b = m.take(12, { bytes: 1500, messages: 4 });
    expect(b).toMatchObject({ frame_s: [], feed_bytes: 500, feed_messages: 1 });
  });

  it('percentile', () => {
    expect(percentile([5, 1, 3, 2, 4], 50)).toBe(3);
    expect(percentile([], 95)).toBe(0);
  });
});
