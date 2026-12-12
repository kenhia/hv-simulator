// Galaxy-map layout (Sprint 060, korg #5362): which systems are named, where each
// name goes, and which crowded groups are drawn as a zone. Pure -- screen
// coordinates in, boxes out -- so the "no two labels overlap" rule is a unit test
// over the real galaxy at every zoom step, not something judged from a screenshot.
//
// The model:
//  - A ZONE is a group of systems that sit within LINK_PX of each other on screen
//    at the current zoom (single linkage), MIN_ZONE or more of them. Zones are a
//    property of the view, not of the data: zooming in pulls a zone apart into
//    smaller zones and then into single systems.
//  - Inside a zone only KEY systems are named: the selected one, the pinned ones
//    (the user's checked set, see pinned.ts), and -- when a zone has neither -- one
//    automatic key, its best-connected member. The rest are drawn as small dim
//    dots, and the zone carries a caption with the count.
//  - Outside zones every system is named where its label fits.
//  - Every label, caption and key dot is placed through one exact-rectangle index,
//    in priority order, trying eight positions round the dot. What does not fit is
//    not drawn.

import type { Vec2 } from './camera';

export const LINK_PX = 30; // systems closer than this on screen are "crowded"
export const MIN_ZONE = 4; // ...and this many of them make a zone
export const ZONE_PAD = 14; // px the zone outline stands off its members
export const NODE_R = 4;
export const LABEL_H = 12;
const GAP = 2; // px kept clear between any two boxes
const PILL_PAD = 10; // count pill: text width + this
const PILL_GAP = 4;

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

// Exact rectangle occupancy, bucketed so a query is O(boxes nearby). Unlike the
// coarse LabelGrid it is translation-invariant: panning moves every box together,
// so labels do not pop in and out as they cross cell boundaries.
export class BoxIndex {
  private buckets = new Map<number, Box[]>();
  constructor(private cell = 64) {}

  private *keys(b: Box): Generator<number> {
    const x0 = Math.floor((b.x - GAP) / this.cell);
    const x1 = Math.floor((b.x + b.w + GAP) / this.cell);
    const y0 = Math.floor((b.y - GAP) / this.cell);
    const y1 = Math.floor((b.y + b.h + GAP) / this.cell);
    for (let cx = x0; cx <= x1; cx++) for (let cy = y0; cy <= y1; cy++) yield cx * 100_003 + cy;
  }

  free(b: Box): boolean {
    for (const k of this.keys(b)) {
      for (const o of this.buckets.get(k) ?? []) if (overlaps(b, o, GAP)) return false;
    }
    return true;
  }

  // Mark a box taken without asking (an obstacle, e.g. a dot).
  block(b: Box): void {
    for (const k of this.keys(b)) {
      const list = this.buckets.get(k);
      if (list) list.push(b);
      else this.buckets.set(k, [b]);
    }
  }

  // Take the box if it is free.
  claim(b: Box): boolean {
    if (!this.free(b)) return false;
    this.block(b);
    return true;
  }
}

export function overlaps(a: Box, b: Box, gap = 0): boolean {
  return (
    a.x < b.x + b.w + gap && b.x < a.x + a.w + gap && a.y < b.y + b.h + gap && b.y < a.y + a.h + gap
  );
}

export interface GNode {
  id: string;
  name: string; // as drawn (the caller strips " System")
  x: number; // screen px
  y: number;
  pinned: boolean;
  selected: boolean;
  links: number; // wormhole links touching it (the automatic key's ranking)
  ships: number; // ships in the system (0 hides the pill)
  nation: string | null; // display name of its star nation, for the zone caption
}

export type Tier = 0 | 1 | 2 | 3; // selected, pinned, a zone's automatic key, the rest

export interface Label {
  id: string;
  text: string;
  count: number; // > 0 draws a count pill after the name
  tier: Tier;
  box: Box; // name + pill
  textW: number;
}

export interface Zone {
  members: string[];
  hull: Vec2[]; // convex hull of the members' dots, screen px
  caption: string;
  captionBox: Box | null; // null: no room for it at this zoom
  ships: number;
}

export interface GalaxyLayout {
  labels: Label[];
  zones: Zone[];
  zoneOf: Map<string, number>; // system id -> index into zones
  keyed: Set<string>; // systems drawn as full dots (not dimmed zone members)
  index: BoxIndex; // what is taken, so later marks (ships) can join in
}

export interface LayoutOpts {
  measure: (text: string) => number; // px width in the label font
  width: number;
  height: number;
  counts?: boolean; // show ship counts (pills, zone totals)
  margin?: number; // px beyond the viewport still laid out
}

// Single-linkage clusters of points closer than `link` px.
export function clusters(nodes: { x: number; y: number }[], link = LINK_PX): number[][] {
  const parent = nodes.map((_, i) => i);
  const find = (i: number): number => {
    while (parent[i] !== i) {
      parent[i] = parent[parent[i]];
      i = parent[i];
    }
    return i;
  };
  const cells = new Map<number, number[]>();
  const key = (cx: number, cy: number) => cx * 100_003 + cy;
  nodes.forEach((n, i) => {
    const cx = Math.floor(n.x / link);
    const cy = Math.floor(n.y / link);
    for (let dx = -1; dx <= 1; dx++) {
      for (let dy = -1; dy <= 1; dy++) {
        for (const j of cells.get(key(cx + dx, cy + dy)) ?? []) {
          const o = nodes[j];
          if ((o.x - n.x) ** 2 + (o.y - n.y) ** 2 < link * link) parent[find(i)] = find(j);
        }
      }
    }
    const k = key(cx, cy);
    const list = cells.get(k);
    if (list) list.push(i);
    else cells.set(k, [i]);
  });
  const groups = new Map<number, number[]>();
  nodes.forEach((_, i) => {
    const r = find(i);
    const g = groups.get(r);
    if (g) g.push(i);
    else groups.set(r, [i]);
  });
  return [...groups.values()];
}

// Convex hull (Andrew's monotone chain), counter-clockwise in screen space.
export function convexHull(points: Vec2[]): Vec2[] {
  const p = [...points].sort((a, b) => a.x - b.x || a.y - b.y);
  if (p.length < 3) return p;
  const cross = (o: Vec2, a: Vec2, b: Vec2) =>
    (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
  const lower: Vec2[] = [];
  for (const q of p) {
    while (lower.length >= 2 && cross(lower[lower.length - 2], lower[lower.length - 1], q) <= 0)
      lower.pop();
    lower.push(q);
  }
  const upper: Vec2[] = [];
  for (let i = p.length - 1; i >= 0; i--) {
    const q = p[i];
    while (upper.length >= 2 && cross(upper[upper.length - 2], upper[upper.length - 1], q) <= 0)
      upper.pop();
    upper.push(q);
  }
  return lower.slice(0, -1).concat(upper.slice(0, -1));
}

// Is `p` inside the zone as drawn: within its hull, or within `pad` of its edge?
export function zoneHit(hull: Vec2[], p: Vec2, pad = ZONE_PAD): boolean {
  if (hull.length === 0) return false;
  let inside = hull.length >= 3;
  for (let i = 0; i < hull.length; i++) {
    const a = hull[i];
    const b = hull[(i + 1) % hull.length];
    const dx = b.x - a.x;
    const dy = b.y - a.y;
    const len2 = dx * dx + dy * dy;
    const t = len2 ? Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2)) : 0;
    if ((p.x - a.x - t * dx) ** 2 + (p.y - a.y - t * dy) ** 2 <= pad * pad) return true;
    if (dx * (p.y - a.y) - dy * (p.x - a.x) < 0) inside = false; // right of a CCW edge
  }
  return inside;
}

// Candidate top-left corners for a w-wide label round a dot of radius `r`: E, W,
// the four diagonals, then N and S.
function candidates(n: { x: number; y: number }, w: number, r = NODE_R + 4, h = LABEL_H): Vec2[] {
  return [
    { x: n.x + r, y: n.y - h / 2 },
    { x: n.x - r - w, y: n.y - h / 2 },
    { x: n.x + r - 2, y: n.y - h - 3 },
    { x: n.x + r - 2, y: n.y + 3 },
    { x: n.x - r + 2 - w, y: n.y - h - 3 },
    { x: n.x - r + 2 - w, y: n.y + 3 },
    { x: n.x - w / 2, y: n.y - r - h },
    { x: n.x - w / 2, y: n.y + r }
  ];
}

// Claim the first free spot round `n` for a w x h box; null if none is free.
export function placeAround(
  index: BoxIndex,
  n: { x: number; y: number },
  w: number,
  r = NODE_R + 4,
  h = LABEL_H
): Box | null {
  for (const c of candidates(n, w, r, h)) {
    const box = { x: c.x, y: c.y, w, h };
    if (index.claim(box)) return box;
  }
  return null;
}

const dotBox = (n: { x: number; y: number }): Box => ({
  x: n.x - NODE_R,
  y: n.y - NODE_R,
  w: 2 * NODE_R,
  h: 2 * NODE_R
});

function zoneCaption(members: GNode[], ships: number, counts: boolean): string {
  const tally = new Map<string, number>();
  for (const m of members) if (m.nation) tally.set(m.nation, (tally.get(m.nation) ?? 0) + 1);
  let lead: string | null = null;
  let best = 0;
  for (const [name, n] of tally) {
    if (n > best) {
      best = n;
      lead = name;
    }
  }
  // Named for a nation only when the zone is overwhelmingly that nation's (70 %):
  // a mixed region -- the Manticore / Haven front -- is not one nation's space.
  const parts = lead && best >= 0.7 * members.length ? [lead] : [];
  parts.push(`${members.length} systems`);
  if (counts && ships > 0) parts.push(`${ships} ship${ships === 1 ? '' : 's'}`);
  return parts.join(' · ');
}

export function layoutGalaxy(nodes: GNode[], opts: LayoutOpts): GalaxyLayout {
  const { measure, width, height, counts = true, margin = 160 } = opts;
  const index = new BoxIndex();
  const zoneOf = new Map<string, number>();
  const keyed = new Set<string>();
  const zones: Zone[] = [];
  const labels: Label[] = [];
  const visible = (n: { x: number; y: number }) =>
    n.x > -margin && n.y > -margin && n.x < width + margin && n.y < height + margin;

  // Zones come from every system, on screen or not, so a zone's membership (and
  // its caption) does not change as it is panned across the edge.
  const autoKey = new Map<number, GNode>();
  const zoneMembers: GNode[][] = [];
  for (const group of clusters(nodes)) {
    if (group.length < MIN_ZONE) continue;
    const members = group.map((i) => nodes[i]).sort((a, b) => (a.id < b.id ? -1 : 1));
    const zi = zones.length;
    members.forEach((m) => zoneOf.set(m.id, zi));
    const ships = members.reduce((s, m) => s + m.ships, 0);
    zones.push({
      members: members.map((m) => m.id),
      hull: convexHull(members.map((m) => ({ x: m.x, y: m.y }))),
      caption: zoneCaption(members, ships, counts),
      captionBox: null,
      ships
    });
    zoneMembers.push(members);
    if (!members.some((m) => m.pinned || m.selected)) {
      // The automatic key: most links, then most ships, then nearest the middle.
      const cx = members.reduce((s, m) => s + m.x, 0) / members.length;
      const cy = members.reduce((s, m) => s + m.y, 0) / members.length;
      const d2 = (m: GNode) => (m.x - cx) ** 2 + (m.y - cy) ** 2;
      autoKey.set(
        zi,
        [...members].sort((a, b) => b.links - a.links || b.ships - a.ships || d2(a) - d2(b))[0]
      );
    }
  }

  const tierOf = (n: GNode): Tier | null => {
    if (n.selected) return 0;
    if (n.pinned) return 1;
    const zi = zoneOf.get(n.id);
    if (zi === undefined) return 3;
    return autoKey.get(zi) === n ? 2 : null;
  };

  // Dots that carry a name are obstacles for every label; dim zone members are not
  // (a name may sit over them -- that is what the zone is for).
  const wanted: { n: GNode; tier: Tier }[] = [];
  for (const n of nodes) {
    const tier = tierOf(n);
    if (tier === null) continue;
    keyed.add(n.id);
    if (!visible(n)) continue;
    index.block(dotBox(n));
    wanted.push({ n, tier });
  }

  const place = ({ n, tier }: { n: GNode; tier: Tier }) => {
    const textW = measure(n.name);
    const count = counts ? n.ships : 0;
    const w = textW + (count > 0 ? PILL_GAP + measure(String(count)) + PILL_PAD : 0);
    const box = placeAround(index, n, w);
    if (box) labels.push({ id: n.id, text: n.name, count, tier, box, textW });
  };
  // Within a tier: best-connected first, then by id, so the order never depends on
  // the camera.
  const order = (a: { n: GNode }, b: { n: GNode }) =>
    b.n.links - a.n.links || (a.n.id < b.n.id ? -1 : 1);
  const tier = (t: Tier) => wanted.filter((w) => w.tier === t).sort(order);

  tier(0).forEach(place);
  tier(1).forEach(place);
  // Zone captions: under the zone, else over it.
  zones.forEach((z, zi) => {
    const ms = zoneMembers[zi];
    if (!ms.some(visible)) return;
    const minX = Math.min(...ms.map((m) => m.x));
    const maxX = Math.max(...ms.map((m) => m.x));
    const minY = Math.min(...ms.map((m) => m.y));
    const maxY = Math.max(...ms.map((m) => m.y));
    const w = measure(z.caption);
    const x = (minX + maxX) / 2 - w / 2;
    for (const y of [maxY + ZONE_PAD + 4, minY - ZONE_PAD - 4 - LABEL_H]) {
      const box = { x, y, w, h: LABEL_H };
      if (index.claim(box)) {
        z.captionBox = box;
        break;
      }
    }
  });
  tier(2).forEach(place);
  tier(3).forEach(place);

  return { labels, zones, zoneOf, keyed, index };
}

// Zoom-to-enter (#5357). The old rule entered whichever system was nearest the
// middle of the view once the zoom passed a threshold, which made a dense region
// impossible to zoom into: there is always a system near the middle. Now a zoom-in
// enters a system only when the cursor is on it AND it stands alone -- no other
// system within `clear` px -- so in a crowd the wheel keeps zooming until the
// systems have separated.
export const ENTER_CURSOR_PX = 60;
export const ENTER_CLEAR_PX = 220;

export function zoomEnterTarget<T extends { x: number; y: number }>(
  nodes: T[],
  cursor: Vec2,
  cursorPx = ENTER_CURSOR_PX,
  clear = ENTER_CLEAR_PX
): T | null {
  let best: T | null = null;
  let bestD = cursorPx * cursorPx;
  for (const n of nodes) {
    const d = (n.x - cursor.x) ** 2 + (n.y - cursor.y) ** 2;
    if (d < bestD) {
      bestD = d;
      best = n;
    }
  }
  if (!best) return null;
  for (const n of nodes) {
    if (n === best) continue;
    if ((n.x - best.x) ** 2 + (n.y - best.y) ** 2 < clear * clear) return null;
  }
  return best;
}
