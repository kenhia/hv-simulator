<script module lang="ts">
  import type { Camera } from './camera';

  // The galaxy camera outlives the component (#5357): visiting a system unmounts
  // the galaxy map, and coming back used to re-fit and lose where you were.
  let saved: { cam: Camera; fitScale: number } | null = null;
</script>

<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import type { Junction, System, WormholeLink } from './api';
  import { centerOn, fit, panBy, screenDist2, worldToScreen, zoomAbout, type Vec2 } from './camera';
  import { factionColor, nationShortName } from './nations.svelte';
  import { DEFAULT_LAYERS, type Layers } from './layers';
  import type { LiveShip } from './fleet';
  import { kmToLy } from './units';
  import { drawScaleBar } from './overlays';
  import { startFrameLoop, type FrameLoop } from './frameLoop';
  import { mapName } from './pinned';
  import { SPOT, SPOT_TEXT } from './theme';
  import {
    BoxIndex,
    LABEL_H,
    NODE_R,
    ZONE_PAD,
    layoutGalaxy,
    zoneHit,
    zoomEnterTarget,
    type GalaxyLayout,
    type GNode
  } from './galaxyLayout';

  let {
    systems = [],
    links = [],
    junctions = [],
    selectedId = null,
    selectedShip = null,
    pinned = new Set<string>(),
    fitSignal = 0,
    focus = null,
    focusSignal = 0,
    lockGalaxy = false,
    continuous = false,
    tick = 0,
    ships,
    layers = DEFAULT_LAYERS,
    previewPath = null,
    onframe,
    onselect,
    onenter
  }: {
    systems?: System[];
    links?: WormholeLink[];
    junctions?: Junction[];
    selectedId?: string | null;
    selectedShip?: string | null; // always drawn + named, whatever the layers say
    pinned?: Set<string>; // systems named even inside a zone (pinned.ts)
    fitSignal?: number;
    focus?: { x: number; y: number; span: number } | null; // Locate-ship target (ly)
    focusSignal?: number;
    lockGalaxy?: boolean; // when set, zoom-in does NOT drill into a system (follow a ship)
    continuous?: boolean; // redraw every frame (a fast clock)
    tick?: number; // bumped by the page on every feed change: redraw
    ships?: () => LiveShip[]; // evaluated by hv-core (wasm) each frame
    layers?: Layers;
    previewPath?: string[] | null; // planned-route system path to highlight
    onframe?: (ms: number, drawn: number) => void; // the §12.2 frame meter
    onselect?: (s: System) => void;
    onenter?: (s: System) => void;
  } = $props();

  let wrap: HTMLDivElement;
  let canvas: HTMLCanvasElement;
  let width = $state(800);
  let height = $state(600);
  let cam = $state<Camera>(saved?.cam ?? { cx: 0, cy: 0, scale: 1 });
  let fitted = saved !== null;
  let fitScale = saved?.fitScale ?? 1; // baseline from the fit; zooming far past it can enter a system
  let userMoved = saved !== null; // the user has panned/zoomed: a resize must not re-fit
  let hoverId = $state<string | null>(null);

  const placed = $derived(systems.filter((s) => s.coordinates !== null));
  const byId = $derived(new Map(systems.map((s) => [s.id, s])));
  const hostSystems = $derived(new Set(junctions.map((j) => j.host_system_id)));
  const linkCount = $derived.by(() => {
    const n = new Map<string, number>();
    for (const l of links) {
      if (l.transit !== 'instant' || !l.to_system_id) continue;
      n.set(l.from_system_id, (n.get(l.from_system_id) ?? 0) + 1);
      n.set(l.to_system_id, (n.get(l.to_system_id) ?? 0) + 1);
    }
    return n;
  });

  const HIT_PX = 14;
  const CULL_PX = 24; // draw what is on screen, plus a margin
  const MIN_VIEW_PX = 50; // a pane smaller than this has not been laid out yet
  const FONT = '11px ui-monospace, monospace';

  // Top-down view of the galactic plane: X = galactic east (right), Z = galactic
  // north (up). The map projects X-Z; Y (out of plane) is not drawn.
  function world(s: System): Vec2 {
    return { x: s.coordinates!.x_ly, y: s.coordinates!.z_ly };
  }

  function resize() {
    const r = wrap.getBoundingClientRect();
    width = Math.max(1, Math.floor(r.width));
    height = Math.max(1, Math.floor(r.height));
    const dpr = window.devicePixelRatio || 1;
    canvas.width = Math.floor(width * dpr);
    canvas.height = Math.floor(height * dpr);
    canvas.style.width = `${width}px`;
    canvas.style.height = `${height}px`;
  }

  function fitAll() {
    cam = fit(placed.map(world), width, height);
    fitScale = cam.scale;
    fitted = true;
  }

  // --- layout: recomputed only when the view or its inputs change ---------------
  let layout: GalaxyLayout | null = null;
  let layoutKey: unknown[] = [];
  let lastCounts = new Map<string, number>();
  let countsGen = 0;

  function shipCounts(list: LiveShip[]): Map<string, number> {
    const n = new Map<string, number>();
    for (const sh of list) {
      if (sh.frame !== 'galactic' && sh.system) n.set(sh.system, (n.get(sh.system) ?? 0) + 1);
    }
    if (n.size !== lastCounts.size || [...n].some(([id, c]) => lastCounts.get(id) !== c)) {
      lastCounts = n;
      countsGen++;
    }
    return lastCounts;
  }

  function currentLayout(ctx: CanvasRenderingContext2D, counts: Map<string, number>) {
    const key = [
      cam.cx,
      cam.cy,
      cam.scale,
      width,
      height,
      placed,
      pinned,
      linkCount,
      selectedId,
      hoverId,
      layers.traffic,
      layers.labels,
      countsGen,
      nationShortName(placed[0]?.star_nation_id ?? null) // repaints once nations load
    ];
    if (layout && key.every((k, i) => k === layoutKey[i])) return layout;
    layoutKey = key;
    ctx.font = FONT;
    const nodes: GNode[] = placed.map((s) => {
      const p = worldToScreen(world(s), cam, width, height);
      return {
        id: s.id,
        name: mapName(s.name),
        x: p.x,
        y: p.y,
        pinned: pinned.has(s.id),
        selected: s.id === selectedId || s.id === hoverId,
        links: linkCount.get(s.id) ?? 0,
        ships: counts.get(s.id) ?? 0,
        nation: nationShortName(s.star_nation_id)
      };
    });
    layout = layoutGalaxy(nodes, {
      measure: (t) => ctx.measureText(t).width,
      width,
      height,
      counts: layers.traffic
    });
    return layout;
  }

  // A zone's outline: its hull, stood off by ZONE_PAD with round corners. Drawn as
  // a fat round-joined stroke plus a fill in one opaque colour, so overlapping
  // zones merge instead of darkening.
  function zonePath(ctx: CanvasRenderingContext2D, hull: Vec2[]) {
    ctx.beginPath();
    hull.forEach((p, i) => (i ? ctx.lineTo(p.x, p.y) : ctx.moveTo(p.x, p.y)));
    ctx.closePath();
  }

  function draw(): number {
    const ctx = canvas?.getContext('2d');
    if (!ctx) return 0;
    const dpr = window.devicePixelRatio || 1;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);

    const list = layers.ships ? (ships?.() ?? []) : [];
    const counts = shipCounts(layers.traffic ? list : []);
    const lay = currentLayout(ctx, counts);

    // Zones, under everything: every outline first, then every fill.
    ctx.lineJoin = 'round';
    ctx.lineCap = 'round';
    const zonesOn = lay.zones.filter((z) => z.hull.some((p) => !offScreen(p, 200)));
    for (const [stroke, extra] of [
      ['#22304d', 2],
      ['#0e1524', 0]
    ] as const) {
      ctx.strokeStyle = stroke;
      ctx.fillStyle = stroke;
      ctx.lineWidth = 2 * ZONE_PAD + extra;
      for (const z of zonesOn) {
        zonePath(ctx, z.hull);
        ctx.stroke();
        ctx.fill();
      }
    }
    ctx.lineJoin = 'miter';
    ctx.lineCap = 'butt';

    // Wormhole edges (true wormholes between two placed systems). A link into a
    // zone ends on its own system's dot, never on the zone's edge.
    ctx.strokeStyle = '#33476b';
    ctx.lineWidth = 1;
    for (const link of links) {
      if (!layers.wormholes) break;
      if (link.transit !== 'instant' || !link.to_system_id) continue;
      const a = byId.get(link.from_system_id);
      const b = byId.get(link.to_system_id);
      if (!a?.coordinates || !b?.coordinates) continue;
      const pa = worldToScreen(world(a), cam, width, height);
      const pb = worldToScreen(world(b), cam, width, height);
      ctx.beginPath();
      ctx.moveTo(pa.x, pa.y);
      ctx.lineTo(pb.x, pb.y);
      ctx.stroke();
    }

    // Planned-route path (Flight Planner preview): a highlighted polyline through
    // the visited systems.
    if (previewPath && previewPath.length > 1) {
      ctx.strokeStyle = '#ff9d4d';
      ctx.lineWidth = 2;
      ctx.beginPath();
      let started = false;
      for (const sid of previewPath) {
        const s = byId.get(sid);
        if (!s?.coordinates) continue;
        const p = worldToScreen(world(s), cam, width, height);
        if (started) ctx.lineTo(p.x, p.y);
        else ctx.moveTo(p.x, p.y);
        started = true;
      }
      ctx.stroke();
    }

    // System dots (culled to the viewport). A zone's unnamed members are small and
    // dim; key systems and everything outside a zone are full dots.
    for (const s of placed) {
      const p = worldToScreen(world(s), cam, width, height);
      if (offScreen(p)) continue;
      const key = lay.keyed.has(s.id);
      const isHost = hostSystems.has(s.id);
      if (isHost) {
        ctx.strokeStyle = '#caa64a';
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.arc(p.x, p.y, key ? NODE_R + 4 : NODE_R + 1, 0, Math.PI * 2);
        ctx.stroke();
      }
      if (key) ctx.fillStyle = s.is_binary ? '#9fd0ff' : '#dfe6f0';
      else ctx.fillStyle = s.is_binary ? '#5f82a8' : '#7c889f';
      ctx.beginPath();
      ctx.arc(p.x, p.y, key ? NODE_R : 2, 0, Math.PI * 2);
      ctx.fill();
      if (s.id === selectedId) {
        ctx.strokeStyle = SPOT;
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.arc(p.x, p.y, NODE_R + 6, 0, Math.PI * 2);
        ctx.stroke();
      }
    }

    // Names (with a ship-count pill where the traffic hints are on) and zone
    // captions: all placed by the layout, so none overlaps another.
    ctx.textBaseline = 'middle';
    if (layers.labels) {
      for (const l of lay.labels) {
        const { x, y } = l.box;
        ctx.font = FONT;
        // The spotted system's name is the spot green; a hovered one is just bright.
        if (l.id === selectedId) ctx.fillStyle = SPOT_TEXT;
        else ctx.fillStyle = l.tier === 0 ? '#dfe6f0' : l.tier === 1 ? '#b9c8e0' : '#8da2c0';
        ctx.fillText(l.text, x, y + LABEL_H / 2);
        if (l.count > 0) drawPill(ctx, x + l.textW + 4, y, l.box.w - l.textW - 4, String(l.count));
      }
      ctx.font = '10px ui-monospace, monospace';
      ctx.fillStyle = '#5f7397';
      for (const z of zonesOn) {
        if (z.captionBox) ctx.fillText(z.caption, z.captionBox.x, z.captionBox.y + LABEL_H / 2);
      }
    }
    ctx.font = FONT;

    const drawn = [...counts.values()].reduce((a, b) => a + b, 0) + drawHyperShips(ctx, lay, list);
    drawScaleBar(ctx, width, height, cam.scale, 'ly');
    return drawn;
  }

  function drawPill(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, text: string) {
    ctx.fillStyle = '#26324a';
    ctx.strokeStyle = '#6f86ad';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.roundRect(x, y, w, LABEL_H, LABEL_H / 2);
    ctx.fill();
    ctx.stroke();
    ctx.font = '9px system-ui, sans-serif';
    ctx.fillStyle = '#dbe6f7';
    ctx.fillText(text, x + (w - ctx.measureText(text).width) / 2, y + LABEL_H / 2 + 0.5);
  }

  const offScreen = (p: Vec2, m = CULL_PX) =>
    p.x < -m || p.y < -m || p.x > width + m || p.y > height + m;

  // In-hyper ships at their galactic position (km -> ly, X-Z), culled to the
  // viewport. By default (#5362) the galaxy map shows no ship as such: with the
  // traffic hints on, a ship in hyper is a small unnamed mote. The "ships on the
  // galaxy map" layer draws and names every one, where its name fits. The selected
  // ship is always drawn and named.
  function drawHyperShips(ctx: CanvasRenderingContext2D, lay: GalaxyLayout, list: LiveShip[]) {
    let shown = 0;
    const mine = new BoxIndex(); // this frame's ship labels, on top of the cached layout
    const full = layers.galaxyShips;
    const named: LiveShip[] = [];
    for (const sh of list) {
      if (sh.frame !== 'galactic') continue;
      const p = worldToScreen({ x: kmToLy(sh.posKm.x), y: kmToLy(sh.posKm.z) }, cam, width, height);
      if (offScreen(p)) continue;
      const sel = sh.transponder === selectedShip;
      if (!full && !sel && !layers.traffic) continue;
      shown++;
      const color = factionColor(sh.transponder);
      ctx.fillStyle = color;
      ctx.globalAlpha = full || sel ? 1 : 0.6;
      ctx.beginPath();
      ctx.arc(p.x, p.y, sel ? 3.5 : full ? 2.5 : 1.5, 0, Math.PI * 2);
      ctx.fill();
      ctx.globalAlpha = 1;
      if (sel) {
        ctx.strokeStyle = '#ff9d4d';
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.arc(p.x, p.y, 7, 0, Math.PI * 2);
        ctx.stroke();
        named.unshift(sh); // the selected ship's name claims first
      } else if (full) named.push(sh);
    }
    if (!layers.labels) return shown;
    for (const sh of named) {
      const p = worldToScreen({ x: kmToLy(sh.posKm.x), y: kmToLy(sh.posKm.z) }, cam, width, height);
      const w = ctx.measureText(sh.transponder).width;
      // Up-right, up-left, down-right, down-left of the mark, on a short leader.
      for (const [dx, dy] of [
        [1, -1],
        [-1, -1],
        [1, 1],
        [-1, 1]
      ]) {
        const box = {
          x: dx > 0 ? p.x + 12 : p.x - 12 - w,
          y: p.y + dy * 11 - LABEL_H / 2,
          w,
          h: LABEL_H
        };
        if (!lay.index.free(box) || !mine.claim(box)) continue;
        const color = factionColor(sh.transponder);
        ctx.strokeStyle = color;
        ctx.fillStyle = color;
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(p.x, p.y);
        ctx.lineTo(p.x + dx * 10, p.y + dy * 10);
        ctx.stroke();
        ctx.fillText(sh.transponder, box.x, box.y + LABEL_H / 2);
        break;
      }
    }
    return shown;
  }

  // The system under a screen point: its dot (within `maxPx`), or its drawn name.
  // Names that are not drawn are not click targets.
  function nearest(sx: number, sy: number, maxPx = HIT_PX): System | null {
    let best: System | null = null;
    let bestD = maxPx * maxPx;
    const cursor = { x: sx, y: sy };
    for (const s of placed) {
      const d = screenDist2(cursor, worldToScreen(world(s), cam, width, height));
      if (d < bestD) {
        bestD = d;
        best = s;
      }
    }
    if (best || !layers.labels) return best;
    for (const l of layout?.labels ?? []) {
      const b = l.box;
      if (sx >= b.x - 2 && sx <= b.x + b.w + 2 && sy >= b.y - 2 && sy <= b.y + b.h + 2)
        return byId.get(l.id) ?? null;
    }
    return null;
  }

  // The zone under a screen point (its outline or its caption), if any.
  function zoneAt(sx: number, sy: number) {
    for (const z of layout?.zones ?? []) {
      const c = z.captionBox;
      if (c && sx >= c.x && sx <= c.x + c.w && sy >= c.y && sy <= c.y + c.h) return z;
      if (zoneHit(z.hull, { x: sx, y: sy })) return z;
    }
    return null;
  }

  // Clicking a zone opens it: frame its members, which pulls it apart.
  function openZone(members: string[]) {
    const pts = members.map((id) => byId.get(id)).filter((s) => s?.coordinates);
    if (!pts.length) return;
    const next = fit(
      pts.map((s) => world(s!)),
      width,
      height,
      Math.min(width, height) * 0.18
    );
    // Always a real step in: a zone already filling the view still opens.
    cam = next.scale > cam.scale * 1.3 ? next : { ...next, scale: cam.scale * 1.6 };
    userMoved = true;
  }

  let dragging = false;
  let moved = false;
  let lastX = 0;
  let lastY = 0;

  function onpointerdown(e: PointerEvent) {
    dragging = true;
    moved = false;
    lastX = e.offsetX;
    lastY = e.offsetY;
    canvas.setPointerCapture(e.pointerId);
  }
  function onpointermove(e: PointerEvent) {
    if (!dragging) {
      // Hovering a dot names it (a zone's dim members have no name otherwise).
      const hit = nearest(e.offsetX, e.offsetY, 8);
      hoverId = hit?.id ?? null;
      canvas.style.cursor = hit || zoneAt(e.offsetX, e.offsetY) ? 'pointer' : '';
      return;
    }
    const dx = e.offsetX - lastX;
    const dy = e.offsetY - lastY;
    if (Math.abs(dx) + Math.abs(dy) > 3) moved = true;
    cam = panBy(cam, dx, dy);
    userMoved = true;
    lastX = e.offsetX;
    lastY = e.offsetY;
  }
  function onpointerup(e: PointerEvent) {
    dragging = false;
    if (moved) return;
    const hit = nearest(e.offsetX, e.offsetY);
    if (hit) {
      onselect?.(hit);
      return;
    }
    const zone = zoneAt(e.offsetX, e.offsetY);
    if (zone) openZone(zone.members);
  }
  function onpointerleave() {
    hoverId = null;
  }
  function onwheel(e: WheelEvent) {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
    const next = zoomAbout(cam, e.offsetX, e.offsetY, factor, width, height);
    userMoved = true;
    // Zooming in deep onto a system that stands alone drills into it -- unless the
    // galaxy is locked (following a ship). In a crowd it just keeps zooming.
    if (!lockGalaxy && factor > 1 && next.scale > fitScale * 8) {
      const nodes = placed.map((s) => ({ s, ...worldToScreen(world(s), next, width, height) }));
      const hit = zoomEnterTarget(nodes, { x: e.offsetX, y: e.offsetY });
      if (hit) {
        onenter?.(hit.s);
        return;
      }
    }
    cam = next;
  }

  function ondblclick(e: MouseEvent) {
    const hit = nearest(e.offsetX, e.offsetY);
    if (hit) onenter?.(hit);
  }

  let loop: FrameLoop | null = null;
  onMount(() => {
    const ro = new ResizeObserver(() => resize());
    ro.observe(wrap);
    resize();
    loop = startFrameLoop({
      draw,
      continuous: () => continuous || lockGalaxy || dragging,
      onframe: (ms, n) => onframe?.(ms, n)
    });
    return () => {
      ro.disconnect();
      loop?.stop();
      saved = { cam, fitScale };
    };
  });

  // Anything the picture depends on changing asks for a frame.
  $effect(() => {
    void [cam, width, height, placed, links, junctions, selectedId, selectedShip, pinned];
    void [layers, previewPath, hoverId, tick, lockGalaxy];
    void nationShortName(placed[0]?.star_nation_id ?? null);
    loop?.invalidate();
  });

  // Frame the galaxy once data + a real viewport are available. A pane that has no
  // size yet (a first load into a hidden or collapsed pane) is not a viewport: a
  // fit against it collapsed the galaxy to a point. Until the user moves the
  // camera, a resize re-fits.
  let fitW = 0;
  let fitH = 0;
  $effect(() => {
    if (placed.length === 0 || width < MIN_VIEW_PX || height < MIN_VIEW_PX) return;
    if (!fitted || (!userMoved && (width !== fitW || height !== fitH))) {
      fitAll();
      fitW = width;
      fitH = height;
    }
  });

  // `f` (fit/reset): the page bumps fitSignal.
  let lastFit = untrack(() => fitSignal); // a remount keeps the saved camera
  $effect(() => {
    if (fitSignal !== lastFit && placed.length > 0 && width >= MIN_VIEW_PX) {
      lastFit = fitSignal;
      fitAll();
      fitW = width;
      fitH = height;
      userMoved = false;
    }
  });

  // Locate-ship: the page bumps focusSignal to centre on a galactic point.
  let lastFocus = 0; // a Locate issued from a system view is pending when this mounts
  $effect(() => {
    if (focus && focusSignal !== lastFocus && width >= MIN_VIEW_PX) {
      lastFocus = focusSignal;
      cam = centerOn({ x: focus.x, y: focus.y }, focus.span, width, height);
      userMoved = true;
    }
  });
</script>

<div class="map" bind:this={wrap}>
  <canvas
    bind:this={canvas}
    {onpointerdown}
    {onpointermove}
    {onpointerup}
    {onpointerleave}
    {onwheel}
    {ondblclick}
  ></canvas>
</div>

<style>
  .map {
    position: absolute;
    inset: 0;
    overflow: hidden;
  }
  canvas {
    display: block;
    cursor: grab;
    touch-action: none;
  }
  canvas:active {
    cursor: grabbing;
  }
</style>
