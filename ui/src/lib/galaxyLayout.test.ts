import { describe, expect, it } from 'vitest';
import { fit, worldToScreen, zoomAbout, type Camera } from './camera';
import {
  BoxIndex,
  LABEL_H,
  MIN_ZONE,
  NODE_R,
  clusters,
  convexHull,
  layoutGalaxy,
  overlaps,
  zoneHit,
  zoomEnterTarget,
  type Box,
  type GNode
} from './galaxyLayout';
import { mapName } from './pinned';
import galaxy from './fixtures/galaxy.json';

const measure = (t: string) => t.length * 6.6; // the 11px monospace metric, near enough

const linkCount = new Map<string, number>();
for (const [a, b] of galaxy.links) {
  linkCount.set(a, (linkCount.get(a) ?? 0) + 1);
  linkCount.set(b, (linkCount.get(b) ?? 0) + 1);
}
const pinned = new Set<string>([...galaxy.hosts, 'sol']);

function nodesAt(cam: Camera, w: number, h: number, ships: (id: string) => number): GNode[] {
  return galaxy.systems.map((s) => {
    const p = worldToScreen({ x: s.x, y: s.z }, cam, w, h);
    return {
      id: s.id,
      name: mapName(s.name),
      x: p.x,
      y: p.y,
      pinned: pinned.has(s.id),
      selected: false,
      links: linkCount.get(s.id) ?? 0,
      ships: ships(s.id),
      nation: s.nation
    };
  });
}

// Every box the layout draws text or a key dot in.
function drawnBoxes(nodes: GNode[], w: number, h: number) {
  const out = layoutGalaxy(nodes, { measure, width: w, height: h });
  const boxes: { what: string; box: Box }[] = [];
  for (const l of out.labels) boxes.push({ what: `label ${l.id}`, box: l.box });
  for (const z of out.zones)
    if (z.captionBox) boxes.push({ what: `caption ${z.caption}`, box: z.captionBox });
  const dots = nodes
    .filter(
      (n) => out.keyed.has(n.id) && n.x > -160 && n.y > -160 && n.x < w + 160 && n.y < h + 160
    )
    .map((n) => ({
      what: `dot ${n.id}`,
      box: { x: n.x - NODE_R, y: n.y - NODE_R, w: 2 * NODE_R, h: 2 * NODE_R }
    }));
  return { out, boxes, dots };
}

function firstOverlap(nodes: GNode[], w: number, h: number): string | null {
  const { boxes, dots } = drawnBoxes(nodes, w, h);
  for (let i = 0; i < boxes.length; i++) {
    for (let j = i + 1; j < boxes.length; j++)
      if (overlaps(boxes[i].box, boxes[j].box)) return `${boxes[i].what} x ${boxes[j].what}`;
    for (const d of dots) if (overlaps(boxes[i].box, d.box)) return `${boxes[i].what} x ${d.what}`;
  }
  return null;
}

const world = galaxy.systems.map((s) => ({ x: s.x, y: s.z }));
const at = (id: string) => {
  const s = galaxy.systems.find((x) => x.id === id)!;
  return { x: s.x, y: s.z };
};
// A deterministic few hundred ships, piled where traffic piles: the hosts.
const busy = (id: string) => {
  let hsh = 0;
  for (const c of id) hsh = (hsh * 31 + c.charCodeAt(0)) >>> 0;
  return galaxy.hosts.includes(id) ? 20 + (hsh % 40) : hsh % 5 === 0 ? 1 + (hsh % 9) : 0;
};

describe('layoutGalaxy on the real galaxy', () => {
  const sizes: [number, number][] = [
    [1600, 1000],
    [1280, 720],
    [2560, 1300]
  ];
  // From "fit" in to one system filling the view: 60 wheel notches (1.12^60 ~ 900x).
  for (const [w, h] of sizes) {
    for (const centre of ['manticore', 'silesia', 'sol', 'haven', 'spindle']) {
      it(`no two labels overlap, fit -> ${centre}, ${w}x${h}`, () => {
        const target = at(centre);
        let cam = fit(world, w, h);
        for (let step = 0; step <= 60; step++) {
          for (const ships of [() => 0, busy]) {
            const hit = firstOverlap(nodesAt(cam, w, h, ships), w, h);
            expect(hit, `step ${step}`).toBeNull();
          }
          const p = worldToScreen(target, cam, w, h);
          // Zoom about the target, drifting it toward the centre of the view.
          cam = zoomAbout(cam, p.x, p.y, 1.12, w, h);
          cam = {
            ...cam,
            cx: cam.cx + (target.x - cam.cx) * 0.2,
            cy: cam.cy + (target.y - cam.cy) * 0.2
          };
        }
      });
    }
  }

  it('at fit, crowded regions are zones and each names at least one system', () => {
    const [w, h] = [1600, 1000];
    const nodes = nodesAt(fit(world, w, h), w, h, () => 0);
    const { out } = drawnBoxes(nodes, w, h);
    expect(out.zones.length).toBeGreaterThan(0);
    const named = new Set(out.labels.map((l) => l.id));
    for (const z of out.zones) {
      expect(z.members.length).toBeGreaterThanOrEqual(MIN_ZONE);
      expect(z.caption).toContain(`${z.members.length} systems`);
      expect(z.members.some((m) => named.has(m))).toBe(true);
    }
    // Inside a zone only key systems are named.
    for (const l of out.labels) if (out.zoneOf.has(l.id)) expect(l.tier).toBeLessThan(3);
    expect(named.has('manticore')).toBe(true);
    expect(named.has('sol')).toBe(true);
  });

  it('zones dissolve as you zoom in', () => {
    const [w, h] = [1600, 1000];
    let cam = fit(world, w, h);
    const inZone = (c: Camera) =>
      layoutGalaxy(
        nodesAt(c, w, h, () => 0),
        { measure, width: w, height: h }
      ).zoneOf.size;
    const atFit = inZone(cam);
    const p = worldToScreen(at('manticore'), cam, w, h);
    cam = zoomAbout(cam, p.x, p.y, 1.12 ** 30, w, h);
    expect(inZone(cam)).toBeLessThan(atFit);
    cam = zoomAbout(cam, p.x, p.y, 1.12 ** 40, w, h);
    expect(inZone(cam)).toBe(0);
  });

  it('a pinned system is named inside a zone; unpinning it hands the name back', () => {
    const [w, h] = [1600, 1000];
    const cam = fit(world, w, h);
    const nodes = nodesAt(cam, w, h, () => 0);
    const base = layoutGalaxy(nodes, { measure, width: w, height: h });
    // A zone member that is not named by default...
    const named = new Set(base.labels.map((l) => l.id));
    const quiet = nodes.find((n) => base.zoneOf.has(n.id) && !named.has(n.id) && !n.pinned)!;
    expect(quiet).toBeDefined();
    // ...is named once pinned (it claims before the unpinned ones).
    const forced = layoutGalaxy(
      nodes.map((n) => (n.id === quiet.id ? { ...n, pinned: true } : n)),
      { measure, width: w, height: h }
    );
    const label = forced.labels.find((l) => l.id === quiet.id);
    expect(label?.tier).toBe(1);
  });

  it('the selected system claims first', () => {
    const [w, h] = [1600, 1000];
    const nodes = nodesAt(fit(world, w, h), w, h, () => 0).map((n) =>
      n.id === 'yeltsins-star' ? { ...n, selected: true } : n
    );
    const out = layoutGalaxy(nodes, { measure, width: w, height: h });
    expect(out.labels[0].id).toBe('yeltsins-star');
    expect(out.labels[0].tier).toBe(0);
  });

  it('ship counts widen the label and total on the zone caption', () => {
    const [w, h] = [1600, 1000];
    const nodes = nodesAt(fit(world, w, h), w, h, (id) => (id === 'manticore' ? 12 : 0));
    const out = layoutGalaxy(nodes, { measure, width: w, height: h });
    const m = out.labels.find((l) => l.id === 'manticore')!;
    expect(m.count).toBe(12);
    expect(m.box.w).toBeGreaterThan(m.textW);
    expect(m.box.h).toBe(LABEL_H);
    expect(out.zones[out.zoneOf.get('manticore')!].caption).toContain('12 ships');
    const off = layoutGalaxy(nodes, { measure, width: w, height: h, counts: false });
    expect(off.labels.find((l) => l.id === 'manticore')!.count).toBe(0);
  });
});

describe('geometry', () => {
  it('clusters by single linkage', () => {
    const pts = [
      { x: 0, y: 0 },
      { x: 20, y: 0 },
      { x: 40, y: 0 },
      { x: 200, y: 0 }
    ];
    const g = clusters(pts, 30)
      .map((c) => c.sort())
      .sort((a, b) => a[0] - b[0]);
    expect(g).toEqual([[0, 1, 2], [3]]);
  });

  it('hull + zoneHit', () => {
    const hull = convexHull([
      { x: 0, y: 0 },
      { x: 100, y: 0 },
      { x: 100, y: 100 },
      { x: 0, y: 100 },
      { x: 50, y: 50 }
    ]);
    expect(hull).toHaveLength(4);
    expect(zoneHit(hull, { x: 50, y: 50 })).toBe(true);
    expect(zoneHit(hull, { x: 105, y: 50 })).toBe(true); // within the padding
    expect(zoneHit(hull, { x: 130, y: 50 })).toBe(false);
    expect(zoneHit([], { x: 0, y: 0 })).toBe(false);
  });

  it('BoxIndex keeps a gap and is exact', () => {
    const idx = new BoxIndex();
    expect(idx.claim({ x: 0, y: 0, w: 50, h: 12 })).toBe(true);
    expect(idx.claim({ x: 51, y: 0, w: 50, h: 12 })).toBe(false); // inside the 2px gap
    expect(idx.claim({ x: 53, y: 0, w: 50, h: 12 })).toBe(true);
    expect(idx.claim({ x: 0, y: 15, w: 50, h: 12 })).toBe(true);
    expect(idx.free({ x: 500, y: 500, w: 10, h: 10 })).toBe(true);
    // A refused box takes nothing: the part of it that was free still is.
    expect(idx.claim({ x: 40, y: 30, w: 60, h: 12 })).toBe(true);
    expect(idx.claim({ x: 90, y: 30, w: 60, h: 12 })).toBe(false);
    expect(idx.claim({ x: 110, y: 30, w: 40, h: 12 })).toBe(true);
  });
});

describe('zoomEnterTarget', () => {
  const a = { x: 100, y: 100 };
  const b = { x: 180, y: 100 };
  const far = { x: 900, y: 600 };

  it('enters a system under the cursor that stands alone', () => {
    expect(zoomEnterTarget([a, far], { x: 110, y: 105 })).toBe(a);
  });
  it('does not enter while a neighbour is close: keep zooming', () => {
    expect(zoomEnterTarget([a, b, far], { x: 110, y: 105 })).toBeNull();
  });
  it('does not enter with the cursor on empty space', () => {
    expect(zoomEnterTarget([a, far], { x: 500, y: 300 })).toBeNull();
  });
});
