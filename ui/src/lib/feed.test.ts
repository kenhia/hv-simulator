import { describe, expect, it } from 'vitest';
import { FeedClient, apply, emptyState, queuePositionOf, type WireRoute } from './feed';

const clock = {
  epoch_wall: '',
  epoch_wall_us: 1,
  epoch_sim: '',
  epoch_sim_us: 2,
  rate: 1
};
const ship = (tp: string, gen: number): WireRoute =>
  ({ transponder: tp, route_gen: gen, segments: [], state: 'underway' }) as unknown as WireRoute;

describe('apply', () => {
  it('a snapshot replaces everything', () => {
    const s = emptyState();
    apply(s, 'route_changed', ship('old', 1));
    apply(s, 'snapshot', {
      log_seq: 9,
      clock,
      universe_version: '0.10.0',
      phantom_scale: 2,
      ships: [ship('a', 1)],
      junctions: [{ id: 'j', paused: false, busy_until_us: null, queue: [] }]
    });
    expect([...s.ships.keys()]).toEqual(['a']);
    expect(s.logSeq).toBe(9);
    expect(s.phantomScale).toBe(2);
    expect(s.junctions.get('j')).toBeDefined();
  });

  it('a route change replaces the ship, never with an older generation', () => {
    const s = emptyState();
    apply(s, 'route_changed', ship('a', 3));
    apply(s, 'route_changed', ship('a', 2));
    expect(s.ships.get('a')!.route_gen).toBe(3);
    apply(s, 'route_changed', ship('a', 4));
    expect(s.ships.get('a')!.route_gen).toBe(4);
  });

  it('queue_joined places the entrant; queue_changed replaces the queue', () => {
    const s = emptyState();
    apply(s, 'queue_joined', {
      junction: 'j',
      entrant: 'phantom:1',
      position: 1,
      forecast_transit_us: 10
    });
    apply(s, 'queue_joined', {
      junction: 'j',
      entrant: '1.1.1',
      position: 1,
      forecast_transit_us: 5
    });
    expect(s.junctions.get('j')!.queue.map((e) => [e.entrant, e.position])).toEqual([
      ['1.1.1', 1],
      ['phantom:1', 2]
    ]);
    expect(queuePositionOf(s, 'phantom:1')).toBe(2);
    apply(s, 'queue_changed', { junction: 'j', busy_until_us: 99, queue: [] });
    expect(s.junctions.get('j')!.queue).toEqual([]);
    expect(s.junctions.get('j')!.busy_until_us).toBe(99);
    expect(queuePositionOf(s, '1.1.1')).toBeNull();
  });

  it('ignores an event it does not know', () => {
    expect(apply(emptyState(), 'warp_bubble', {})).toBe(false);
  });
});

describe('FeedClient', () => {
  it('counts what it receives and survives bad JSON', () => {
    const c = new FeedClient();
    const seen: string[] = [];
    c.onmessage = (e) => seen.push(e);
    c.receive('clock', JSON.stringify(clock));
    c.receive('clock', '{not json');
    expect(seen).toEqual(['clock']);
    expect(c.meters.messages).toBe(2);
    expect(c.state.clock?.rate).toBe(1);
  });
});
