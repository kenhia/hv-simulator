<script lang="ts">
  import { onMount } from 'svelte';
  import type { Junction, System, WormholeLink } from './api';
  import {
    centerOn,
    fit,
    panBy,
    screenDist2,
    worldToScreen,
    zoomAbout,
    type Camera,
    type Vec2
  } from './camera';
  import { factionColor } from './nations.svelte';
  import { DEFAULT_LAYERS, type Layers } from './layers';
  import type { LiveShip } from './fleet';
  import { kmToLy } from './units';
  import { LabelGrid, drawScaleBar, labelHit } from './overlays';

  let {
    systems = [],
    links = [],
    junctions = [],
    selectedId = null,
    fitSignal = 0,
    focus = null,
    focusSignal = 0,
    lockGalaxy = false,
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
    fitSignal?: number;
    focus?: { x: number; y: number; span: number } | null; // Locate-ship target (ly)
    focusSignal?: number;
    lockGalaxy?: boolean; // when set, zoom-in does NOT drill into a system (follow a ship)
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
  let cam = $state<Camera>({ cx: 0, cy: 0, scale: 1 });
  let fitted = false;
  let fitScale = 1; // baseline from the initial fit; zooming far past it enters a system

  const placed = $derived(systems.filter((s) => s.coordinates !== null));
  const byId = $derived(new Map(systems.map((s) => [s.id, s])));
  const hostSystems = $derived(new Set(junctions.map((j) => j.host_system_id)));

  const NODE_R = 4;
  const HIT_PX = 14;
  const CULL_PX = 24; // draw what is on screen, plus a margin

  // Top-down view of the galactic plane: X = galactic east (right), Z = galactic
  // north (up). The frame reserves Y (out-of-plane) ~ 0, so we project X-Z.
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

  function draw() {
    const ctx = canvas?.getContext('2d');
    if (!ctx) return;
    const dpr = window.devicePixelRatio || 1;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);

    // Wormhole edges (true wormholes between two placed systems).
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

    // System nodes (culled to the viewport); labels in a second pass.
    ctx.font = '11px ui-monospace, monospace';
    ctx.textBaseline = 'middle';
    const onScreen: { s: System; p: Vec2; rank: number }[] = [];
    for (const s of placed) {
      const p = worldToScreen(world(s), cam, width, height);
      if (offScreen(p)) continue;
      const isHost = hostSystems.has(s.id);
      const isSel = s.id === selectedId;

      if (isHost) {
        ctx.strokeStyle = '#caa64a';
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.arc(p.x, p.y, NODE_R + 4, 0, Math.PI * 2);
        ctx.stroke();
      }
      ctx.fillStyle = s.is_binary ? '#9fd0ff' : '#dfe6f0';
      ctx.beginPath();
      ctx.arc(p.x, p.y, NODE_R, 0, Math.PI * 2);
      ctx.fill();
      if (isSel) {
        ctx.strokeStyle = '#ff9d4d';
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.arc(p.x, p.y, NODE_R + 6, 0, Math.PI * 2);
        ctx.stroke();
      }
      onScreen.push({ s, p, rank: isSel ? 0 : isHost ? 1 : 2 });
    }

    // Labels and ship marks share one declutter grid (#5294), claimed in priority
    // order: the selected system's and junction hosts' names, then the count
    // badges (always drawn), then the other names, then in-hyper ships. A label
    // that would overprint one already drawn is skipped until zooming makes room.
    const grid = new LabelGrid();
    const list = layers.ships ? (ships?.() ?? []) : [];
    const inSystem = new Map<string, number>();
    for (const sh of list) {
      if (sh.frame !== 'galactic' && sh.system)
        inSystem.set(sh.system, (inSystem.get(sh.system) ?? 0) + 1);
    }
    const label = ({ s, p, rank }: (typeof onScreen)[number]) => {
      const x = p.x + NODE_R + 4;
      if (!grid.claim(x, p.y - 6, ctx.measureText(s.name).width, 12)) return;
      ctx.fillStyle = rank === 0 ? '#ffd9b0' : '#8da2c0';
      ctx.fillText(s.name, x, p.y);
    };
    onScreen.sort((a, b) => a.rank - b.rank);
    if (layers.labels) onScreen.filter((o) => o.rank < 2).forEach(label);
    drawn = drawBadges(ctx, grid, inSystem);
    if (layers.labels) onScreen.filter((o) => o.rank === 2).forEach(label);
    drawn += drawHyperShips(ctx, grid, list);
    drawScaleBar(ctx, width, height, cam.scale, 'ly');
  }
  let drawn = 0;

  const offScreen = (p: Vec2) =>
    p.x < -CULL_PX || p.y < -CULL_PX || p.x > width + CULL_PX || p.y > height + CULL_PX;

  // Ships in a system are not drawn one by one at its node (#5294): each node gets
  // one count badge, left of the node. Returns the ships the badges stand for.
  function drawBadges(
    ctx: CanvasRenderingContext2D,
    grid: LabelGrid,
    inSystem: Map<string, number>
  ): number {
    let shown = 0;
    ctx.font = '10px system-ui, sans-serif';
    for (const [id, n] of inSystem) {
      const sys = byId.get(id);
      if (!sys?.coordinates) continue;
      const p = worldToScreen(world(sys), cam, width, height);
      if (offScreen(p)) continue;
      shown += n;
      const text = String(n);
      const w = Math.max(14, ctx.measureText(text).width + 8);
      const bx = p.x - NODE_R - 4 - w;
      const by = p.y - 7;
      grid.claim(bx, by, w, 14);
      ctx.fillStyle = '#26324a';
      ctx.strokeStyle = '#6f86ad';
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.roundRect(bx, by, w, 14, 7);
      ctx.fill();
      ctx.stroke();
      ctx.fillStyle = '#dbe6f7';
      ctx.fillText(text, bx + (w - ctx.measureText(text).width) / 2, by + 7);
    }
    ctx.font = '11px ui-monospace, monospace';
    return shown;
  }

  // In-hyper ships at their galactic position (km -> ly, X-Z), culled to the
  // viewport; a transponder label where the grid has room. O(n), where the old
  // nudge-until-free loop was O(n^2) per frame.
  function drawHyperShips(ctx: CanvasRenderingContext2D, grid: LabelGrid, list: LiveShip[]) {
    let shown = 0;
    for (const sh of list) {
      if (sh.frame !== 'galactic') continue;
      const p = worldToScreen({ x: kmToLy(sh.posKm.x), y: kmToLy(sh.posKm.z) }, cam, width, height);
      if (offScreen(p)) continue;
      shown++;
      const color = factionColor(sh.transponder);
      ctx.fillStyle = color;
      ctx.beginPath();
      ctx.arc(p.x, p.y, 2.5, 0, Math.PI * 2);
      ctx.fill();
      if (!layers.labels) continue;
      const lx = p.x + 12;
      const ly = p.y - 11;
      if (!grid.claim(lx, ly - 6, ctx.measureText(sh.transponder).width, 12)) continue;
      ctx.strokeStyle = color;
      ctx.beginPath();
      ctx.moveTo(p.x, p.y);
      ctx.lineTo(p.x + 10, p.y - 10);
      ctx.stroke();
      ctx.fillText(sh.transponder, lx, ly);
    }
    return shown;
  }

  function nearest(sx: number, sy: number, maxPx = HIT_PX): System | null {
    let best: System | null = null;
    let bestD = maxPx * maxPx;
    // Label hit-testing applies to clicks (default radius), not the wide center-of-
    // screen proximity probe used for keyboard/zoom enter.
    const useLabels = maxPx === HIT_PX;
    const ctx = useLabels ? canvas?.getContext('2d') : null;
    const cursor = { x: sx, y: sy };
    for (const s of placed) {
      const p = worldToScreen(world(s), cam, width, height);
      let d = screenDist2(cursor, p);
      if (ctx && labelHit(cursor, p, s.name, ctx)) d = Math.min(d, 1);
      if (d < bestD) {
        bestD = d;
        best = s;
      }
    }
    return best;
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
    if (!dragging) return;
    const dx = e.offsetX - lastX;
    const dy = e.offsetY - lastY;
    if (Math.abs(dx) + Math.abs(dy) > 3) moved = true;
    cam = panBy(cam, dx, dy);
    lastX = e.offsetX;
    lastY = e.offsetY;
  }
  function onpointerup(e: PointerEvent) {
    dragging = false;
    if (!moved) {
      const hit = nearest(e.offsetX, e.offsetY);
      if (hit) onselect?.(hit);
    }
  }
  function onwheel(e: WheelEvent) {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
    const next = zoomAbout(cam, e.offsetX, e.offsetY, factor, width, height);
    // Zooming deep past the framing scale, with a system near centre, drills in —
    // unless the galaxy is locked (following a ship), where we zoom freely instead.
    if (!lockGalaxy && next.scale > fitScale * 8) {
      const hit = nearest(width / 2, height / 2, 80);
      if (hit) {
        onenter?.(hit);
        return;
      }
    }
    cam = next;
  }

  function ondblclick(e: MouseEvent) {
    const hit = nearest(e.offsetX, e.offsetY);
    if (hit) onenter?.(hit);
  }

  onMount(() => {
    const ro = new ResizeObserver(() => resize());
    ro.observe(wrap);
    resize();
    let raf = 0;
    const loop = () => {
      if (!document.hidden) {
        const t0 = performance.now();
        draw();
        onframe?.(performance.now() - t0, drawn);
      }
      raf = requestAnimationFrame(loop);
    };
    raf = requestAnimationFrame(loop);
    return () => {
      ro.disconnect();
      cancelAnimationFrame(raf);
    };
  });

  // Frame the galaxy once data + a real viewport are available.
  $effect(() => {
    if (!fitted && placed.length > 0 && width > 1) {
      cam = fit(placed.map(world), width, height);
      fitScale = cam.scale;
      fitted = true;
    }
  });

  // `f` (fit/reset): the page bumps fitSignal.
  let lastFit = 0;
  $effect(() => {
    if (fitSignal !== lastFit && placed.length > 0 && width > 1) {
      lastFit = fitSignal;
      cam = fit(placed.map(world), width, height);
      fitScale = cam.scale;
    }
  });

  // Locate-ship: the page bumps focusSignal to centre on a galactic point.
  let lastFocus = 0;
  $effect(() => {
    if (focus && focusSignal !== lastFocus && width > 1) {
      lastFocus = focusSignal;
      cam = centerOn({ x: focus.x, y: focus.y }, focus.span, width, height);
    }
  });
</script>

<div class="map" bind:this={wrap}>
  <canvas bind:this={canvas} {onpointerdown} {onpointermove} {onpointerup} {onwheel} {ondblclick}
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
