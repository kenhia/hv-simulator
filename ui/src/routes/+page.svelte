<script lang="ts">
  import { onMount } from 'svelte';
  import { setNations } from '$lib/nations.svelte';
  import {
    fetchGalaxy,
    fetchNations,
    fetchShipCatalog,
    fetchShipRoute,
    fetchShipState,
    fetchSystemDetail,
    type Galaxy,
    type RouteOut,
    type ShipCatalogEntry,
    type System,
    type SystemDetail
  } from '$lib/api';
  import { putClock } from '$lib/api';
  import { actionForKey } from '$lib/keymap';
  import { breadcrumb, GALAXY, type Scene } from '$lib/scene';
  import { shipRows, shipStateRows, systemRows, type Detail } from '$lib/detail';
  import { kmToAu, kmToLy } from '$lib/units';
  import { DEFAULT_LAYERS, type Layers } from '$lib/layers';
  import { LiveFleet } from '$lib/live';
  import AtAGlance from '$lib/AtAGlance.svelte';
  import DataPanel from '$lib/DataPanel.svelte';
  import FleetBoard from '$lib/FleetBoard.svelte';
  import FlightPlanner from '$lib/FlightPlanner.svelte';
  import GalaxyMap from '$lib/GalaxyMap.svelte';
  import HelpOverlay from '$lib/HelpOverlay.svelte';
  import JunctionQueuePanel from '$lib/JunctionQueuePanel.svelte';
  import PlanetShipsPanel from '$lib/PlanetShipsPanel.svelte';
  import LayersPanel from '$lib/LayersPanel.svelte';
  import Legend from '$lib/Legend.svelte';
  import SystemMap from '$lib/SystemMap.svelte';
  import TimeScrubber from '$lib/TimeScrubber.svelte';

  let galaxy = $state<Galaxy>({ systems: [], links: [], junctions: [] });
  let error = $state<string | null>(null);
  let loading = $state(true);

  let scene = $state<Scene>(GALAXY);
  let selectedSystem = $state<System | null>(null);
  let systemDetail = $state<SystemDetail | null>(null);
  let panel = $state<Detail | null>(null);
  let focusedBody = $state<string | null>(null);
  let zoneMode = $state(false);
  let galaxyLock = $state(false); // follow a ship on the galaxy scene (no drill-in)
  let fitSignal = $state(0);
  let summary = $state<{ planets: number; moons: number; stations: number } | null>(null);

  // Live fleet (created eagerly so the maps' render loop can read it on frame 1).
  const live = new LiveFleet();
  let roster = $state(live.roster);
  let tracked = $state(new Set<string>());
  let selectedShip = $state<string | null>(null);
  let selectedRoute = $state<RouteOut | null>(null);
  let junctionQueueId = $state<string | null>(null);
  // #78 parked-ships panel. `current` re-reads the map's grouping, so the list is
  // refreshed on each roster poll rather than frozen at the click (#5293 bug 12).
  let planetShips = $state<{ name: string; tps: string[]; current: () => string[] } | null>(null);
  const ships = () => live.ships();

  // Locate-ship (Sprint 031): a one-shot camera-centre target per scene + a signal.
  let focusTarget = $state<{ x: number; y: number; span: number } | null>(null);
  let focusSignal = $state(0);
  const GALAXY_FOCUS_SPAN_LY = 30; // ly across the viewport when locating in hyper (then zoom freely, locked)
  const SYSTEM_FOCUS_SPAN_AU = 40; // AU across the viewport when locating in-system

  let layers = $state<Layers>({ ...DEFAULT_LAYERS });
  let showHelp = $state(false);
  let showLayers = $state(false);
  let dev = $state(false); // /clock dev_controls_enabled -> show the time scrubber
  let clockRate = $state(1);
  let scrubRate = $state(3600);

  let showPlanner = $state(false); // Controller: the Flight Planner (menu `m`)
  let catalog = $state<ShipCatalogEntry[]>([]);
  let previewPath = $state<string[] | null>(null); // planned route, highlighted on the galaxy

  function loadCatalog() {
    fetchShipCatalog()
      .then((ships) => (catalog = ships))
      .catch(() => {
        /* keep the last catalog */
      });
  }

  function toggleLayer(key: keyof Layers) {
    layers = { ...layers, [key]: !layers[key] };
  }
  async function scrubPut(body: { rate?: number; jump_to?: string; advance_seconds?: number }) {
    try {
      await putClock(body);
      await live.resyncClock();
    } catch {
      /* clock controls disabled (prod) — ignore */
    }
  }
  const togglePlay = () => scrubPut({ rate: clockRate > 0 ? 0 : scrubRate });
  const stepClock = (seconds: number) => scrubPut({ advance_seconds: seconds });
  function setScrubRate(r: number) {
    scrubRate = r;
    if (clockRate > 0) scrubPut({ rate: r });
  }
  const jumpNow = () => scrubPut({ jump_to: new Date().toISOString() });

  const placed = $derived(galaxy.systems.filter((s) => s.coordinates !== null).length);
  const stubbed = $derived(galaxy.systems.length - placed);
  const linkCount = $derived(
    galaxy.links.filter((l) => l.transit === 'instant' && l.to_system_id !== null).length
  );
  const systemId = $derived(scene.kind === 'system' ? scene.id : null);
  const crumb = $derived(breadcrumb(scene, systemDetail?.name ?? null, focusedBody));

  async function enterSystem(s: System) {
    selectedSystem = s;
    panel = null;
    focusTarget = null; // drop any stale Locate target on normal navigation
    galaxyLock = false; // galaxy-only follow mode ends when we drill into a system
    focusedBody = null;
    zoneMode = false;
    summary = null;
    selectedShip = null;
    selectedRoute = null;
    junctionQueueId = null;
    planetShips = null;
    try {
      systemDetail = await fetchSystemDetail(s.id);
    } catch {
      systemDetail = null;
    }
    scene = { kind: 'system', id: s.id };
  }

  function exitToGalaxy() {
    scene = GALAXY;
    systemDetail = null;
    focusTarget = null; // drop any stale Locate target on normal navigation
    focusedBody = null;
    panel = null;
    selectedShip = null;
    selectedRoute = null;
    junctionQueueId = null;
    planetShips = null;
  }

  function openQueue(id: string) {
    panel = null; // one right-side panel at a time
    junctionQueueId = id;
  }

  async function selectShip(tp: string) {
    const entry = roster.find((e) => e.transponder === tp);
    if (!entry) return;
    junctionQueueId = null;
    planetShips = null;
    // Fly to it: into its system, or out to the galaxy if it's in hyper.
    if (entry.system) {
      const sys = galaxy.systems.find((s) => s.id === entry.system);
      if (sys && !(scene.kind === 'system' && scene.id === sys.id)) await enterSystem(sys);
    } else if (scene.kind === 'system') {
      exitToGalaxy();
    }
    selectedShip = tp;
    panel = shipRows(entry); // immediate lightweight rows; enriched below
    selectedRoute = null;
    // Both fetches are guarded: a reply for a ship that is no longer selected (a
    // quick second click) must not overwrite the newer one's timeline (#5293 bug 7).
    try {
      const route = await fetchShipRoute(tp);
      if (selectedShip === tp) selectedRoute = route;
    } catch {
      if (selectedShip === tp) selectedRoute = null;
    }
    await refreshShipPanel(tp);
  }

  // Enrich the ship's data panel with live state (velocity + hyper band/apparent,
  // destination, distance). Re-run on a timer while the panel is open, so it shows
  // the ship now rather than at the moment it was clicked (#5293 bug 12).
  async function refreshShipPanel(tp: string) {
    try {
      const state = await fetchShipState(tp);
      const entry = roster.find((e) => e.transponder === tp);
      const ship = catalog.find((c) => c.transponder === tp);
      if (selectedShip === tp && panel?.kind === 'ship' && entry)
        panel = shipStateRows(state, entry, ship);
    } catch {
      /* keep the rows already shown */
    }
  }
  const PANEL_REFRESH_MS = 5000;
  $effect(() => {
    const tp = selectedShip;
    if (!tp) return;
    const t = setInterval(() => {
      if (!document.hidden && panel?.kind === 'ship') void refreshShipPanel(tp);
    }, PANEL_REFRESH_MS);
    return () => clearInterval(t);
  });

  // Locate-ship: centre the camera on a ship, LOD-aware. Interstellar ships frame on
  // the galaxy scene (no drill-in, so they stay visible); in-system ships frame
  // within their system.
  async function locateShip(tp: string) {
    if (!live.tracked.has(tp)) {
      live.tracked.add(tp); // locate implies show
      tracked = new Set(live.tracked);
    }
    // A ship that was hidden has no sample yet (only shown ships are polled), so
    // fetch it now rather than doing nothing (#5293 bug 2).
    let sh = ships().find((s) => s.transponder === tp);
    if (!sh) {
      await live.refreshShip(tp);
      sh = ships().find((s) => s.transponder === tp);
    }
    if (!sh) return;
    if (sh.frame === 'galactic') {
      if (scene.kind !== 'galaxy') exitToGalaxy();
      // Lock the galaxy scene so zooming in follows the ship instead of drilling
      // into the host system (where an interstellar ship isn't drawn). Esc releases.
      galaxyLock = true;
      focusTarget = { x: kmToLy(sh.posKm.x), y: kmToLy(sh.posKm.z), span: GALAXY_FOCUS_SPAN_LY };
    } else if (sh.system) {
      const sys = galaxy.systems.find((s) => s.id === sh.system);
      if (sys && !(scene.kind === 'system' && scene.id === sys.id)) await enterSystem(sys);
      focusTarget = { x: kmToAu(sh.posKm.x), y: kmToAu(sh.posKm.y), span: SYSTEM_FOCUS_SPAN_AU };
    } else {
      return;
    }
    focusSignal++;
  }

  function toggleTrack(tp: string) {
    if (live.tracked.has(tp)) live.tracked.delete(tp);
    else live.tracked.add(tp);
    tracked = new Set(live.tracked);
  }

  function onkey(e: KeyboardEvent) {
    const t = e.target as HTMLElement | null;
    // Typing into a form control is not a shortcut: a planner <select>'s type-ahead
    // 'm' used to close the planner (#5293 bug 8).
    if (t && (['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName) || t.isContentEditable)) return;
    const action = actionForKey(e);
    if (!action) return;
    if (action === 'enter' && scene.kind === 'galaxy' && selectedSystem) {
      e.preventDefault();
      enterSystem(selectedSystem);
    } else if (action === 'exit') {
      e.preventDefault();
      // Progressive back-out: queue/ships panel -> data panel -> galaxy follow-lock
      // -> exit the system.
      if (junctionQueueId) junctionQueueId = null;
      else if (planetShips) planetShips = null;
      else if (panel) panel = null;
      else if (galaxyLock) {
        galaxyLock = false;
        fitSignal++; // release the follow and re-frame the galaxy
      } else if (scene.kind === 'system') exitToGalaxy();
    } else if (action === 'zone') {
      e.preventDefault();
      // `z` locks the current scene's zoom: zone-lock in a system, follow-lock on
      // the galaxy (zoom-in stops drilling into systems).
      if (scene.kind === 'system') {
        zoneMode = !zoneMode;
        if (zoneMode) fitSignal++;
      } else {
        galaxyLock = !galaxyLock;
      }
    } else if (action === 'fit') {
      e.preventDefault();
      fitSignal++;
    } else if (action === 'help') {
      e.preventDefault();
      showHelp = !showHelp;
    } else if (action === 'layers') {
      e.preventDefault();
      showLayers = !showLayers;
    } else if (action === 'playPause' && dev) {
      e.preventDefault();
      togglePlay();
    } else if (action === 'stepBack' && dev) {
      e.preventDefault();
      stepClock(-3600);
    } else if (action === 'stepForward' && dev) {
      e.preventDefault();
      stepClock(3600);
    } else if (action === 'menu') {
      e.preventDefault();
      showPlanner = !showPlanner;
      if (showPlanner) {
        panel = null;
        junctionQueueId = null;
        loadCatalog(); // where each ship is now, not where it was at page load
      } else {
        previewPath = null;
      }
    }
  }

  onMount(() => {
    fetchGalaxy()
      .then((g) => (galaxy = g))
      .catch((e) => (error = e instanceof Error ? e.message : String(e)))
      .finally(() => (loading = false));
    fetchNations()
      .then(setNations)
      .catch(() => setNations([])); // names fall back to "Nation <code>"
    loadCatalog();
    live.onchange = () => {
      roster = [...live.roster];
      tracked = new Set(live.tracked);
      if (planetShips) planetShips = { ...planetShips, tps: planetShips.current() };
      dev = live.dev;
      clockRate = live.rate;
    };
    live.start();
    window.addEventListener('keydown', onkey);
    return () => {
      window.removeEventListener('keydown', onkey);
      live.stop();
    };
  });
</script>

<main>
  {#if systemId === null}
    <GalaxyMap
      systems={galaxy.systems}
      links={galaxy.links}
      junctions={galaxy.junctions}
      selectedId={selectedSystem?.id ?? null}
      {fitSignal}
      focus={focusTarget}
      {focusSignal}
      lockGalaxy={galaxyLock}
      {ships}
      {layers}
      {previewPath}
      onselect={(s) => {
        selectedSystem = s;
        selectedShip = null;
        panel = systemRows(s);
      }}
      onenter={enterSystem}
    />
  {:else}
    {#key systemId}
      <SystemMap
        {systemId}
        detail={systemDetail}
        junctions={galaxy.junctions}
        links={galaxy.links}
        {zoneMode}
        {fitSignal}
        focus={focusTarget}
        {focusSignal}
        {ships}
        {layers}
        onselect={(d, body) => {
          junctionQueueId = null;
          panel = d;
          focusedBody = body;
        }}
        onexit={exitToGalaxy}
        onsummary={(s) => (summary = s)}
        onjunction={openQueue}
        onbodyships={(name, current) => {
          panel = null;
          junctionQueueId = null;
          planetShips = { name, tps: current(), current };
        }}
      />
    {/key}
  {/if}

  <div class="left-col">
    <AtAGlance
      breadcrumb={crumb}
      {placed}
      {stubbed}
      links={linkCount}
      inGalaxy={systemId === null}
      {summary}
      {loading}
      {error}
    />

    <FleetBoard
      {roster}
      {tracked}
      selected={selectedShip}
      {selectedRoute}
      onselect={selectShip}
      ontoggle={toggleTrack}
    />
  </div>

  <div class="overlay hints">
    {#if systemId === null}
      {#if galaxyLock}
        <kbd>Esc</kbd> release follow · <kbd>f</kbd> fit · 🔒 following ship
      {:else}
        dbl-click / <kbd>Enter</kbd> a system · <kbd>z</kbd> lock · <kbd>f</kbd> fit
      {/if}
    {:else}
      <kbd>Esc</kbd> back · <kbd>z</kbd> zone{zoneMode ? ' ✓' : ''} · <kbd>f</kbd> fit
    {/if}
  </div>

  {#if showPlanner}
    <FlightPlanner
      {catalog}
      systems={galaxy.systems}
      onclose={() => {
        showPlanner = false;
        previewPath = null;
      }}
      onpreview={(path) => (previewPath = path)}
      onfiled={(tp) => {
        live.tracked.add(tp);
        tracked = new Set(live.tracked);
        live.refreshFleet();
        showPlanner = false;
        previewPath = null;
      }}
    />
  {:else if junctionQueueId}
    {#key junctionQueueId}
      <JunctionQueuePanel
        junctionId={junctionQueueId}
        simNow={() => live.simNowMs()}
        onclose={() => (junctionQueueId = null)}
      />
    {/key}
  {:else if planetShips}
    <PlanetShipsPanel
      name={planetShips.name}
      transponders={planetShips.tps}
      {roster}
      onselect={(tp) => {
        planetShips = null;
        selectShip(tp);
      }}
      onclose={() => (planetShips = null)}
    />
  {:else if panel}
    <DataPanel
      detail={panel}
      onclose={() => (panel = null)}
      onlocate={selectedShip ? () => locateShip(selectedShip!) : undefined}
    />
  {/if}

  {#if dev}
    <TimeScrubber
      simNow={() => live.simNowMs()}
      {clockRate}
      {scrubRate}
      ontogglePlay={togglePlay}
      onrate={setScrubRate}
      onstep={stepClock}
      onjumpnow={jumpNow}
    />
  {/if}

  <div class="right-col">
    {#if showLayers}
      <LayersPanel {layers} ontoggle={toggleLayer} />
    {/if}
    {#if systemId === null}
      <Legend />
    {/if}
  </div>

  {#if showHelp}
    <HelpOverlay onclose={() => (showHelp = false)} />
  {/if}
</main>

<style>
  /* Stack At-a-glance + the Fleet Board in one top-left column so they never
     overlap (their own top/left become inert once positioned statically here). */
  .left-col {
    position: absolute;
    top: 12px;
    left: 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-height: calc(100vh - 24px);
  }
  .left-col :global(.overlay) {
    position: static;
  }
  /* Stack the Layers panel + Legend in a bottom-right column (no overlap). */
  .right-col {
    position: absolute;
    right: 12px;
    bottom: 12px;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 8px;
    max-height: calc(100vh - 24px);
  }
  .right-col :global(.overlay) {
    position: static;
  }
  .hints {
    left: 12px;
    bottom: 12px;
    color: var(--muted);
    font-size: 11px;
  }
  kbd {
    background: #1d2940;
    border: 1px solid var(--panel-border);
    border-radius: 3px;
    padding: 0 4px;
  }
</style>
