<script lang="ts">
  import { onMount } from 'svelte';
  import {
    fetchSystemBodies,
    fetchSystemPlaces,
    type Junction,
    type Place,
    type SystemBody,
    type SystemDetail,
    type WormholeLink
  } from './api';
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
  import { bodyRows, placeRows, systemDetailRows, type Detail } from './detail';
  import { factionColor } from './nations.svelte';
  import { DEFAULT_LAYERS, type Layers } from './layers';
  import type { LiveShip } from './fleet';
  import { kmToAu } from './units';
  import { atBodyGroups } from './atbody';
  import { drawScaleBar } from './overlays';
  import { startFrameLoop, type FrameLoop } from './frameLoop';
  import { BoxIndex, LABEL_H, placeAround, type Box } from './galaxyLayout';
  import { bodyColor, starColors, starWorld } from './stars';

  export interface SystemSummary {
    planets: number;
    moons: number;
    stations: number;
  }

  let {
    systemId,
    detail = null,
    junctions = [],
    links = [],
    zoneMode = false,
    fitSignal = 0,
    focus = null,
    focusSignal = 0,
    selectedShip = null,
    continuous = false,
    tick = 0,
    ships,
    layers = DEFAULT_LAYERS,
    onselect,
    onexit,
    onsummary,
    onjunction,
    onbodyships,
    onframe
  }: {
    systemId: string;
    detail?: SystemDetail | null;
    junctions?: Junction[];
    links?: WormholeLink[];
    zoneMode?: boolean;
    fitSignal?: number;
    focus?: { x: number; y: number; span: number } | null; // Locate-ship target (AU)
    focusSignal?: number;
    selectedShip?: string | null; // its tag claims first among the ships
    continuous?: boolean; // redraw every frame (a fast clock)
    tick?: number; // bumped by the page on every feed change: redraw
    ships?: () => LiveShip[];
    layers?: Layers;
    onselect?: (d: Detail, bodyName: string | null) => void;
    onexit?: () => void;
    onsummary?: (s: SystemSummary) => void;
    onjunction?: (id: string) => void;
    // #78: parked-ships list; `current()` re-reads who is parked there now.
    onbodyships?: (bodyName: string, current: () => string[]) => void;
    onframe?: (ms: number, drawn: number) => void; // the §12.2 frame meter
  } = $props();

  let wrap: HTMLDivElement;
  let canvas: HTMLCanvasElement;
  let width = $state(800);
  let height = $state(600);
  let cam = $state<Camera>({ cx: 0, cy: 0, scale: 1 });
  let bodies = $state<SystemBody[]>([]);
  let places = $state<Place[]>([]);
  let fitScale = 1; // baseline from the initial fit; zooming far below it exits
  let fitted = false;
  let lastFocus = 0; // the focusSignal already consumed — Locate is one-shot, not per-poll

  const NODE_R = 3;
  const HIT_PX = 14;
  const NEXUS_AU = 50; // fabricated nexus radius (≈ Manticore's canon 7 light-hours)
  const ringAu = $derived(detail?.primary_hyper_limit_au ?? null);
  const stars = $derived(detail?.stars ?? []);
  const starColorMap = $derived(starColors(stars));

  // Wormhole markers in this system: the junctions it *hosts* (the nexus, ⚲) plus
  // the *termini* of junctions that land here (⇄, leading back to a junction in
  // another system). Both open the host junction's queue panel; a terminus shares
  // the host's queue. Fabricated positions (canon gives a radius, not a bearing).
  interface JunctionMarker {
    junctionId: string;
    label: string;
    host: boolean;
    world: Vec2;
  }
  const markers = $derived.by((): JunctionMarker[] => {
    const jName = new Map(junctions.map((j) => [j.id, j.name]));
    const out: (Omit<JunctionMarker, 'world'> & { world?: Vec2 })[] = [];
    for (const j of junctions) {
      if (j.host_system_id !== systemId) continue;
      // The host nexus sits at the engine-reported in-system point (Sprint 037) —
      // the same place a queued ship rests, so marker and ship agree.
      const w = j.nexus_position
        ? { x: j.nexus_position.au.x, y: j.nexus_position.au.y }
        : undefined;
      out.push({ junctionId: j.id, label: `⚲ ${j.name}`, host: true, world: w });
    }
    for (const l of links) {
      if (l.transit !== 'instant' || l.to_system_id !== systemId || !l.junction_id) continue;
      out.push({
        junctionId: l.junction_id,
        label: `⇄ ${jName.get(l.junction_id) ?? l.junction_id}`,
        host: false
      });
    }
    // Termini (and any host without an engine nexus) get a fabricated bearing.
    let fab = 0;
    return out.map((m) => ({ ...m, world: m.world ?? nexusWorld(fab++) }));
  });

  // Fabricated in-system nexus point (canon gives a radius, not a bearing): place
  // markers on distinct bearings at NEXUS_AU. Used for termini in non-host systems
  // (the host nexus comes from the engine).
  function nexusWorld(i: number): Vec2 {
    const a = i * 0.7; // first one "north" (+y = up), then fan out
    return { x: NEXUS_AU * Math.sin(a), y: NEXUS_AU * Math.cos(a) };
  }

  // Where to draw a queued ship the engine reports at the star centre (a queue
  // whose in-system point is not modelled, #77). Only the junction markers without
  // an engine nexus are candidates -- a host nexus reports its real point -- and a
  // guess between two of them would be wrong half the time, so with more than one
  // the ship stays at the star (#5293 bug 13: it used to take markers[0]).
  function queueMarker(): Vec2 | null {
    const hosted = new Set(
      junctions.filter((j) => j.host_system_id === systemId && j.nexus_position).map((j) => j.id)
    );
    const candidates = markers.filter((m) => !(m.host && hosted.has(m.junctionId)));
    const ids = new Set(candidates.map((m) => m.junctionId));
    return ids.size === 1 ? candidates[0].world : null;
  }

  function bodyWorld(b: SystemBody): Vec2 {
    return { x: b.position.au.x, y: b.position.au.y };
  }
  // The primary star's in-system point (origin if positions aren't available) —
  // the hyper-limit ring centres here, not on the (empty) barycenter.
  function primaryWorld(): Vec2 {
    return stars[0] ? starWorld(stars[0]) : { x: 0, y: 0 };
  }
  // A place rides on a body -> its on-screen point is that body's position.
  function placeWorld(p: Place): Vec2 | null {
    return p.position ? { x: p.position.au.x, y: p.position.au.y } : null;
  }

  function starLabel(): string {
    const primary = detail?.stars?.[0]?.name;
    return primary ?? detail?.name ?? systemId;
  }

  let alive = true; // false once unmounted: a reply landing late must not report
  async function load() {
    let b: SystemBody[];
    let p: Place[];
    try {
      [b, p] = await Promise.all([
        fetchSystemBodies(systemId),
        fetchSystemPlaces(systemId).catch(() => [])
      ]);
    } catch {
      return; // transient: keep what is drawn and try again on the next poll (#5293 bug 6)
    }
    if (!alive) return;
    bodies = b;
    places = p;
    onsummary?.({
      planets: b.filter((x) => x.type === 'planet').length,
      moons: b.filter((x) => x.type === 'moon').length,
      stations: p.length
    });
    // Frame the system once its bodies arrive. A *pending* Locate (unconsumed
    // focusSignal) centres on the ship instead; an already-consumed one is left
    // alone so the 5s poll never re-zooms over the user's manual pan/zoom.
    if (width > 1) {
      if (focus && focusSignal !== lastFocus) applyFocus();
      else if (!fitted) doFit();
    }
  }

  // What `f` frames. By default the PRIMARY star's own system: the star, its
  // planets and its hyper-limit ring. A companion star 70 AU away or a junction
  // nexus 7 light-hours out used to be framed too, which left the inner system a
  // speck in a corner; those now get a pointer at the edge of the view instead
  // (drawPointers). Pressing `f` again without moving frames everything.
  const LEFT_INSET = 270; // the At-a-glance + Fleet Board column covers this much
  function fitPoints(whole: boolean): Vec2[] {
    const c = primaryWorld();
    const primary = stars[0]?.id ?? null;
    const pts: Vec2[] = [c];
    if (ringAu)
      pts.push(
        { x: c.x + ringAu, y: c.y },
        { x: c.x - ringAu, y: c.y },
        { x: c.x, y: c.y + ringAu },
        { x: c.x, y: c.y - ringAu }
      );
    const single = stars.length < 2;
    for (const b of bodies) {
      if (whole || single || !b.parent_star_id || b.parent_star_id === primary)
        pts.push(bodyWorld(b));
    }
    if (whole) {
      stars.forEach((st) => pts.push(starWorld(st)));
      markers.forEach((m) => pts.push(m.world));
    }
    return pts;
  }
  function frame(pts: Vec2[]): Camera {
    // Fit into the part of the view the left column does not cover.
    const inset = width > 3 * LEFT_INSET ? LEFT_INSET : 0;
    const c = fit(pts, width - inset, height, 70);
    return { ...c, cx: c.cx - inset / 2 / c.scale };
  }
  let fitWhole = false; // what the last fit framed
  let fitCam: Camera | null = null; // ...and the camera it set
  function doFit(toggle = false) {
    if (!bodies.length) return; // nothing to frame yet; the load fits when they arrive
    const unmoved = fitCam !== null && cam === fitCam;
    fitWhole = toggle && unmoved ? !fitWhole : false;
    cam = frame(fitPoints(fitWhole));
    fitCam = cam;
    fitScale = frame(fitPoints(true)).scale; // zoom-out-to-exit is relative to the whole system
    if (!fitted) settleFrom = performance.now();
    fitted = true;
  }

  function applyFocus() {
    if (!focus) return;
    lastFocus = focusSignal; // consume this Locate so it applies exactly once
    cam = centerOn({ x: focus.x, y: focus.y }, focus.span, width, height);
    fitScale = cam.scale;
    fitted = true;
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

  // Every name drawn this frame, by target key: the click targets (a name that
  // was not drawn is not one), filled by draw().
  let labelBoxes = new Map<string, Box>();
  // Off-view things (a companion star, a junction) the edge pointers stand for.
  let pointers: { box: Box; world: Vec2 }[] = [];
  const FONT = '11px ui-monospace, monospace';

  // Draw `text` in the first free spot round `p` (radius `r`); remember its box
  // under `key` so it is a click target. False if nothing was free.
  function label(
    ctx: CanvasRenderingContext2D,
    index: BoxIndex,
    key: string,
    p: Vec2,
    text: string,
    color: string,
    r = NODE_R + 4
  ): boolean {
    const box = placeAround(index, p, ctx.measureText(text).width, r);
    if (!box) return false;
    ctx.fillStyle = color;
    ctx.fillText(text, box.x, box.y + LABEL_H / 2);
    labelBoxes.set(key, box);
    return true;
  }
  const dot = (p: Vec2, r: number): Box => ({ x: p.x - r, y: p.y - r, w: 2 * r, h: 2 * r });
  const inView = (p: Vec2, m = 0) =>
    p.x >= -m && p.y >= -m && p.x <= width + m && p.y <= height + m;

  function draw(): number {
    const ctx = canvas?.getContext('2d');
    if (!ctx) return 0;
    const dpr = window.devicePixelRatio || 1;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);
    labelBoxes = new Map();
    pointers = [];
    // One occupancy index for the frame (#5357): every name is placed through it,
    // in priority order, so none overprints another. Dots are obstacles.
    const index = new BoxIndex();
    const S = (w: Vec2) => worldToScreen(w, cam, width, height);

    // Hyper-limit ring around the primary star (centred on its real position).
    if (ringAu && layers.ring) {
      const c = S(primaryWorld());
      ctx.strokeStyle = '#3a5a44';
      ctx.setLineDash([4, 4]);
      ctx.beginPath();
      ctx.arc(c.x, c.y, ringAu * cam.scale, 0, Math.PI * 2);
      ctx.stroke();
      ctx.setLineDash([]);
    }

    ctx.font = FONT;
    ctx.textBaseline = 'middle';

    const drawnBodies = bodies.filter(
      (b) =>
        // Sol's stations (e.g. Titan Station) arrive as `station`-type *bodies* from
        // the JPL delegate — gate them with the stations layer, like ride-on places.
        !(b.type === 'station' && !layers.stations) && !(b.type === 'moon' && !layers.moons) // moons crowd planets at low zoom
    );
    const starPts = stars.length
      ? stars.map((st) => ({
          p: S(starWorld(st)),
          name: st.name ?? detail?.name ?? systemId,
          id: st.id
        }))
      : [{ p: S({ x: 0, y: 0 }), name: starLabel(), id: '' }];

    // Obstacles first: every dot on screen.
    for (const st of starPts) index.block(dot(st.p, 5));
    for (const b of drawnBodies) {
      const p = S(bodyWorld(b));
      if (inView(p, 20)) index.block(dot(p, NODE_R));
    }
    for (const m of markers) index.block(dot(S(m.world), 6));

    // Pointers to what is out of view claim their edge spots before any name.
    if (layers.labels) drawPointers(ctx, index);

    // Each star at its barycenter offset, named (a binary's A/B sit apart; a
    // single star is at the origin).
    for (const st of starPts) {
      ctx.fillStyle = starColorMap.get(st.id) ?? '#ffd86b';
      ctx.beginPath();
      ctx.arc(st.p.x, st.p.y, 5, 0, Math.PI * 2);
      ctx.fill();
      if (layers.labels && inView(st.p, 20))
        label(ctx, index, `star:${st.id}`, st.p, st.name, '#cabf7a', 9);
    }

    // Wormhole markers (fabricated in-system positions): a host nexus (⚲, filled
    // centre) or a terminus to another system's junction (⇄, hollow). The queue-
    // panel interaction target; always drawn.
    markers.forEach((m, i) => {
      const p = S(m.world);
      ctx.strokeStyle = '#ffcf6b';
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.arc(p.x, p.y, 6, 0, Math.PI * 2);
      ctx.stroke();
      if (m.host) {
        ctx.beginPath();
        ctx.arc(p.x, p.y, 2, 0, Math.PI * 2);
        ctx.fillStyle = '#ffcf6b';
        ctx.fill();
      }
      if (layers.labels && inView(p, 20))
        label(ctx, index, `marker:${i}`, p, m.label, '#e0c98a', 10);
    });

    // Planets first, then the at-rest ship lists, then moons: coloured by their
    // parent star so binaries group visibly.
    const groups = atRestGroups();
    const body = (b: SystemBody) => {
      const p = S(bodyWorld(b));
      if (!inView(p, 20)) return;
      const moon = b.type === 'moon';
      ctx.fillStyle = bodyColor(b, starColorMap);
      ctx.beginPath();
      ctx.arc(p.x, p.y, moon ? NODE_R - 1 : NODE_R, 0, Math.PI * 2);
      ctx.fill();
      if (layers.labels) label(ctx, index, `body:${b.id}`, p, b.name, '#8da2c0');
    };
    drawnBodies.filter((b) => b.type !== 'moon').forEach(body);
    if (layers.labels && layers.ships) drawAtBodyLabels(ctx, index, groups);
    drawnBodies.filter((b) => b.type === 'moon').forEach(body);

    // Stations / forts that ride a body (square markers offset from the body).
    if (layers.stations) {
      ctx.fillStyle = '#caa64a';
      for (const pl of places) {
        const w = placeWorld(pl);
        if (!w) continue;
        const p = S(w);
        ctx.fillRect(p.x - 2, p.y - 6, 4, 4);
      }
    }

    const drawn = layers.ships ? drawShips(ctx, index, groups) : 0;
    drawScaleBar(ctx, width, height, cam.scale, 'au');
    return drawn;
  }

  // A pointer at the edge of the view for each star or junction marker that is
  // out of it: a chevron toward it, its name and its distance from the primary
  // star. Click: go there.
  function drawPointers(ctx: CanvasRenderingContext2D, index: BoxIndex) {
    const centre = { x: width / 2, y: height / 2 };
    const targets: { world: Vec2; text: string; color: string }[] = [];
    for (const st of stars)
      targets.push({ world: starWorld(st), text: st.name ?? 'star', color: '#cabf7a' });
    for (const m of markers) targets.push({ world: m.world, text: m.label, color: '#e0c98a' });
    const PAD = 26;
    for (const t of targets) {
      const p = worldToScreen(t.world, cam, width, height);
      if (inView(p, -8)) continue;
      // Where the line from the view's centre to the target leaves the padded view.
      const dx = p.x - centre.x;
      const dy = p.y - centre.y;
      const k = Math.min(
        dx ? (width / 2 - PAD) / Math.abs(dx) : Infinity,
        dy ? (height / 2 - PAD - 16) / Math.abs(dy) : Infinity
      );
      const e = { x: centre.x + dx * k, y: centre.y + dy * k };
      // How far it is from the primary star (not from wherever the view is).
      const c = primaryWorld();
      const au = Math.hypot(t.world.x - c.x, t.world.y - c.y);
      const text = `${t.text} · ${au >= 10 ? au.toFixed(0) : au.toFixed(1)} AU`;
      const w = ctx.measureText(text).width;
      // The text sits inside the view from the chevron.
      const box = {
        x: Math.max(8, Math.min(width - w - 8, dx > 0 ? e.x - w - 12 : e.x + 12)),
        y: Math.max(8, Math.min(height - LABEL_H - 30, e.y - LABEL_H / 2)),
        w,
        h: LABEL_H
      };
      if (!index.claim(box)) continue;
      const a = Math.atan2(dy, dx);
      ctx.fillStyle = t.color;
      ctx.beginPath();
      ctx.moveTo(e.x + 7 * Math.cos(a), e.y + 7 * Math.sin(a));
      ctx.lineTo(e.x + 6 * Math.cos(a + 2.5), e.y + 6 * Math.sin(a + 2.5));
      ctx.lineTo(e.x + 6 * Math.cos(a - 2.5), e.y + 6 * Math.sin(a - 2.5));
      ctx.closePath();
      ctx.fill();
      ctx.fillText(text, box.x, box.y + LABEL_H / 2);
      pointers.push({
        box: { x: box.x - 14, y: box.y - 4, w: w + 28, h: LABEL_H + 8 },
        world: t.world
      });
    }
  }

  // At-rest ships (arrived/layover/predeparture, in this system) grouped onto the
  // body they're parked at. Shared by the leader labels + the parked-ships panel (#78).
  // The feed names the body, so this is a lookup, not a nearest-body search.
  function atRestGroups(): Map<string, string[]> {
    return atBodyGroups(ships?.() ?? [], systemId);
  }

  // Tracked ships in this system. Ships *at rest at a body* are listed on a leader
  // off the body's label (see drawAtBodyLabels) rather than as overlapping dots;
  // in-motion / queued ships keep their dot + heading vector, and a transponder
  // tag where one fits (#5357: they used to overprint near a busy planet).
  function drawShips(
    ctx: CanvasRenderingContext2D,
    index: BoxIndex,
    groups: Map<string, string[]>
  ): number {
    const here = (ships?.() ?? []).filter(
      (s) => s.system === systemId && s.frame === 'heliocentric'
    );
    let shown = 0;
    for (const tps of groups.values()) shown += tps.length;

    const tags: { p: Vec2; tag: string; color: string; sel: boolean }[] = [];
    for (const sh of here) {
      if (sh.atBody) continue; // shown on the body's leader instead
      shown++;
      // Host-system queues report their real nexus point (Sprint 037), so use it;
      // fall back to the nexus/terminus marker only when the engine reports the
      // star centre (a non-host queue whose in-system point isn't modelled, #77).
      const queued = sh.phase === 'queued' || sh.phase === 'wormhole_transit';
      const reported = { x: kmToAu(sh.posKm.x), y: kmToAu(sh.posKm.y) };
      const atStar = Math.hypot(reported.x, reported.y) < 1e-3;
      const at = queued && atStar ? (queueMarker() ?? reported) : reported;
      const p = worldToScreen(at, cam, width, height);
      if (!inView(p, 20)) continue;
      const speed = queued ? 0 : Math.hypot(sh.velKmS.x, sh.velKmS.y);
      const color = factionColor(sh.transponder);
      const sel = sh.transponder === selectedShip;
      ctx.strokeStyle = color;
      ctx.fillStyle = color;
      ctx.lineWidth = 1;
      if (speed > 1) {
        const ux = sh.velKmS.x / speed;
        const uy = -sh.velKmS.y / speed; // screen y is down
        ctx.beginPath();
        ctx.moveTo(p.x, p.y);
        ctx.lineTo(p.x + ux * 12, p.y + uy * 12);
        ctx.stroke();
      }
      ctx.beginPath();
      ctx.arc(p.x, p.y, speed > 1 ? 2.5 : 4, 0, Math.PI * 2);
      ctx.fill();
      if (sel) {
        ctx.strokeStyle = '#ff9d4d';
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.arc(p.x, p.y, 8, 0, Math.PI * 2);
        ctx.stroke();
      }
      const tag =
        queued && sh.queuePosition ? `${sh.transponder} #${sh.queuePosition}` : sh.transponder;
      tags.push({ p, tag, color, sel });
    }
    if (layers.labels) {
      // The selected ship's tag first, then queue order / the rest as they come.
      tags.sort((a, b) => Number(b.sel) - Number(a.sel));
      for (const t of tags) {
        const box = placeAround(index, t.p, ctx.measureText(t.tag).width, 6);
        if (!box) continue;
        ctx.fillStyle = t.color;
        ctx.fillText(t.tag, box.x, box.y + LABEL_H / 2);
      }
    }
    return shown;
  }

  // The ships parked at each occupied body: a leader dropped from just right of
  // the body dot with their transponder codes stacked beside it (faction colour).
  // The stack takes the room there is: up to MAX codes, else three, else one line
  // with the count; a "+N more" line when it is cut.
  function drawAtBodyLabels(
    ctx: CanvasRenderingContext2D,
    index: BoxIndex,
    groups: Map<string, string[]>
  ) {
    const MAX = 6;
    const byId = new Map(bodies.map((b) => [b.id, b]));
    for (const [bodyId, tps] of groups) {
      const b = byId.get(bodyId);
      if (!b) continue;
      const p = worldToScreen(bodyWorld(b), cam, width, height);
      if (!inView(p, 20)) continue;
      const lineX = p.x + 6; // small indent right of the dot, under the label
      const codeX = lineX + 5;
      let placed = false;
      for (const n of [MAX, 3]) {
        const shown = tps.slice(0, n);
        const more = tps.length - shown.length;
        const lines = shown.length + (more > 0 ? 1 : 0);
        const w = Math.max(
          ...shown.map((tp) => ctx.measureText(tp).width),
          more > 0 ? ctx.measureText(`+${more} more`).width : 0
        );
        const box = { x: lineX - 1, y: p.y + 7, w: w + 6, h: lines * LABEL_H };
        if (!index.claim(box)) continue;
        let y = p.y + 13;
        ctx.strokeStyle = '#5a6b86';
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(lineX, p.y + 5);
        ctx.lineTo(lineX, y + (lines - 1) * LABEL_H + 1);
        ctx.stroke();
        for (const tp of shown) {
          ctx.fillStyle = factionColor(tp);
          ctx.fillText(tp, codeX, y);
          y += LABEL_H;
        }
        if (more > 0) {
          ctx.fillStyle = '#8da2c0';
          ctx.fillText(`+${more} more`, codeX, y);
        }
        placed = true;
        break;
      }
      if (!placed) {
        const text = `${tps.length} ship${tps.length === 1 ? '' : 's'}`;
        const box = placeAround(index, p, ctx.measureText(text).width);
        if (box) {
          ctx.fillStyle = '#b9c8e0';
          ctx.fillText(text, box.x, box.y + LABEL_H / 2);
        }
      }
    }
  }

  function nearest(sx: number, sy: number): (() => void) | null {
    let best: (() => void) | null = null;
    let bestD = HIT_PX * HIT_PX;
    const cursor = { x: sx, y: sy };
    // An edge pointer goes to what it points at.
    for (const ptr of pointers) {
      const b = ptr.box;
      if (sx >= b.x && sx <= b.x + b.w && sy >= b.y && sy <= b.y + b.h)
        return () => {
          cam = { ...cam, cx: ptr.world.x, cy: ptr.world.y };
        };
    }
    // Hit the node dot, or its drawn name (treated as a near hit, so a dot directly
    // under the cursor still wins, but a name beats empty space).
    const consider = (w: Vec2, make: () => void, key?: string) => {
      const p = worldToScreen(w, cam, width, height);
      let d = screenDist2(cursor, p);
      const b = key ? labelBoxes.get(key) : undefined;
      if (b && sx >= b.x - 2 && sx <= b.x + b.w + 2 && sy >= b.y - 1 && sy <= b.y + b.h + 1)
        d = Math.min(d, 1);
      if (d < bestD) {
        bestD = d;
        best = make;
      }
    };
    // A body with ships parked at it opens the parked-ships panel (#78); otherwise
    // it opens the body detail.
    const parked = atRestGroups();
    for (const b of bodies) {
      const tps = parked.get(b.id);
      const act =
        tps && tps.length
          ? () => onbodyships?.(b.name, () => atRestGroups().get(b.id) ?? [])
          : () => onselect?.(bodyRows(b), b.name);
      consider(bodyWorld(b), act, `body:${b.id}`);
    }
    for (const pl of places) {
      const w = placeWorld(pl);
      if (w) consider(w, () => onselect?.(placeRows(pl), pl.name ?? null));
    }
    const d = detail;
    // The stars are the system-detail click targets (the barycenter origin is empty
    // in a binary); fall back to the origin when no star positions are available.
    if (d && stars.length) {
      for (const st of stars)
        consider(starWorld(st), () => onselect?.(systemDetailRows(d), st.name), `star:${st.id}`);
    } else if (d) {
      consider({ x: 0, y: 0 }, () => onselect?.(systemDetailRows(d), null), 'star:');
    }
    markers.forEach((m, i) => consider(m.world, () => onjunction?.(m.junctionId), `marker:${i}`));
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
      hit?.();
    }
  }
  // A wheel gesture that entered this system from the galaxy map is still running
  // when the view mounts; without a pause it would zoom straight past the fit.
  const WHEEL_SETTLE_MS = 400;
  let settleFrom = performance.now(); // restarted by the first fit
  function onwheel(e: WheelEvent) {
    e.preventDefault();
    if (!fitted || performance.now() - settleFrom < WHEEL_SETTLE_MS) return;
    const factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
    const next = zoomAbout(cam, e.offsetX, e.offsetY, factor, width, height);
    // Zoom-out past the framing scale backs out to the galaxy (unless zone-locked).
    if (!zoneMode && next.scale < fitScale * 0.45) {
      onexit?.();
      return;
    }
    cam = zoneMode ? { ...next, scale: Math.max(next.scale, fitScale * 0.5) } : next;
  }

  onMount(() => {
    const ro = new ResizeObserver(() => resize());
    ro.observe(wrap);
    resize();
    load();
    // Body positions are the server's (the feed carries ships, not bodies), and
    // bodies move slowly: re-read them every 5 s, skipped on a hidden tab (#477).
    const poll = setInterval(() => {
      if (!document.hidden) load();
    }, 5000);
    // Redraw on change, ten times a second otherwise (a ship at real time moves a
    // pixel in minutes), and every frame under a fast clock, a drag or a deep zoom.
    loop = startFrameLoop({
      draw,
      idleMs: 100,
      continuous: () => continuous || dragging || cam.scale > DEEP_ZOOM_PX_PER_AU,
      onframe: (ms, n) => onframe?.(ms, n)
    });
    return () => {
      alive = false;
      ro.disconnect();
      clearInterval(poll);
      loop?.stop();
    };
  });
  let loop: FrameLoop | null = null;
  const DEEP_ZOOM_PX_PER_AU = 5000; // past this a ship at 0.1c crosses pixels per second

  // Anything the picture depends on changing asks for a frame.
  $effect(() => {
    void [cam, width, height, bodies, places, detail, junctions, links, layers, tick];
    void [selectedShip, zoneMode];
    loop?.invalidate();
  });

  let lastFit = 0;
  $effect(() => {
    if (fitSignal !== lastFit) {
      lastFit = fitSignal;
      doFit(true); // a second `f` without moving frames the whole system
    }
  });

  // Locate-ship: centre on the ship when the page bumps focusSignal (same system).
  $effect(() => {
    if (focus && focusSignal !== lastFocus && width > 1) applyFocus();
  });
</script>

<div class="map" bind:this={wrap}>
  <canvas bind:this={canvas} {onpointerdown} {onpointermove} {onpointerup} {onwheel}></canvas>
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
