<script lang="ts">
  import { onMount } from 'svelte';
  import { setNations } from '$lib/nations.svelte';
  import {
    fetchGalaxy,
    fetchHealth,
    fetchNations,
    fetchShipCatalog,
    fetchShipState,
    fetchSystemBodies,
    fetchSystemDetail,
    type Galaxy,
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
  import { defaultPinned, loadPinned, savePinned } from '$lib/pinned';
  import SystemsPanel from '$lib/SystemsPanel.svelte';
  import { FeedFleet } from '$lib/fleet';
  import { timelineFromWire, type TimelineRoute } from '$lib/timeline';
  import MetersOverlay from '$lib/MetersOverlay.svelte';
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

  // Live fleet from the push feed (created eagerly so the maps' render loop can
  // read it on frame 1; it draws nothing until the snapshot arrives).
  const live = new FeedFleet();
  let roster = $state(live.roster);
  let tracked = $state(new Set<string>());
  let selectedShip = $state<string | null>(null);
  let selectedRoute = $state<TimelineRoute | null>(null);
  let showMeters = $state(false); // the §12.2 dev overlay (`p`)
  let meterTick = $state(0);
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
  // Pinned systems (#5362): named on the galaxy map even inside a zone. The default
  // is Sol + the junction hosts; a changed set is kept in localStorage.
  const pinnedDefault = $derived(defaultPinned(galaxy.systems, galaxy.junctions));
  let pinnedCustom = $state<Set<string> | null>(null);
  const pinned = $derived(pinnedCustom ?? pinnedDefault);
  let showSystems = $state(false); // the Systems panel, collapsed by default
  function setPinned(next: Set<string> | null) {
    pinnedCustom = next;
    savePinned(localStorage, next ?? pinnedDefault, pinnedDefault);
  }
  function togglePinned(id: string) {
    const next = new Set(pinned);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setPinned(next);
  }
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
    // The timeline is the feed's route, with its committed / open / forecast parts;
    // it follows route_changed (see onchange), so it never needs a fetch.
    const wire = live.route(tp);
    selectedRoute = wire ? timelineFromWire(wire) : null;
    await refreshShipPanel(tp);
  }

  // Enrich the ship's data panel with live state (velocity + hyper band/apparent,
  // destination, distance). Re-run on a timer while the panel is open, so it shows
  // the ship now rather than at the moment it was clicked (#5293 bug 12). This is
  // the one periodic ship read left after the feed (slice 11): one ship, only while
  // its panel is open, for the server-computed distances to origin and destination.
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
    // Every ship's route is on the feed, so a ship that was hidden is evaluated the
    // moment it is shown (#5293 bug 2 needed a fetch here; the feed does not).
    const sh = ships().find((s) => s.transponder === tp);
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
      let at = { x: kmToAu(sh.posKm.x), y: kmToAu(sh.posKm.y) };
      if (sh.atBody) {
        // At rest at a body: centre on the server's position for that body.
        try {
          const bodies = await fetchSystemBodies(sh.atBody.system);
          const b = bodies.find((x) => x.id === sh.atBody!.body);
          if (b) at = { x: b.position.au.x, y: b.position.au.y };
        } catch {
          /* fall back to the system centre */
        }
      }
      focusTarget = { ...at, span: SYSTEM_FOCUS_SPAN_AU };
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
    // A checkbox or a button is not typing: after ticking a layer the shortcuts
    // must still work.
    const typing =
      t &&
      (['TEXTAREA', 'SELECT'].includes(t.tagName) ||
        (t.tagName === 'INPUT' &&
          !['checkbox', 'radio', 'button'].includes((t as HTMLInputElement).type)) ||
        t.isContentEditable);
    if (typing) return;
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
    } else if (action === 'meters') {
      e.preventDefault();
      showMeters = !showMeters;
    } else if (action === 'systems') {
      e.preventDefault();
      showSystems = !showSystems;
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

  // A deployment label (HVSIM_INSTANCE on the engine, e.g. "shadow"): shown as a
  // badge so two instances can be told apart at a glance.
  let instance = $state<string | null>(null);

  onMount(() => {
    pinnedCustom = loadPinned(localStorage);
    fetchHealth()
      .then((h) => (instance = h.instance ?? null))
      .catch(() => {});
    fetchGalaxy()
      .then((g) => (galaxy = g))
      .catch((e) => (error = e instanceof Error ? e.message : String(e)))
      .finally(() => (loading = false));
    fetchNations()
      .then(setNations)
      .catch(() => setNations([])); // names fall back to "Nation <code>"
    loadCatalog();
    live.onchange = () => {
      roster = live.roster;
      tracked = new Set(live.tracked);
      if (planetShips) planetShips = { ...planetShips, tps: planetShips.current() };
      dev = live.dev;
      clockRate = live.rate;
      if (live.error) error = live.error;
      if (selectedShip) {
        const wire = live.route(selectedShip);
        selectedRoute = wire ? timelineFromWire(wire) : null;
      }
      meterTick++;
    };
    void live.start();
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
      {selectedShip}
      {pinned}
      continuous={clockRate > 1}
      tick={meterTick}
      {fitSignal}
      focus={focusTarget}
      {focusSignal}
      lockGalaxy={galaxyLock}
      {ships}
      {layers}
      {previewPath}
      onframe={(ms, n) => live.frameDrawn(ms, n)}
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
        {selectedShip}
        continuous={clockRate > 1}
        tick={meterTick}
        {ships}
        {layers}
        onframe={(ms, n) => live.frameDrawn(ms, n)}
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
        dbl-click / <kbd>Enter</kbd> a system · click a zone to open it · <kbd>s</kbd> systems ·
        <kbd>f</kbd> fit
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
        junction={() => live.feed.state.junctions.get(junctionQueueId ?? '')}
        trafficIntensity={galaxy.junctions.find((j) => j.id === junctionQueueId)
          ?.traffic_intensity ?? null}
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

  {#if instance}
    <div class="instance-badge" title="HVSIM_INSTANCE on the engine">{instance}</div>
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
      <SystemsPanel
        systems={galaxy.systems}
        {pinned}
        selectedId={selectedSystem?.id ?? null}
        isDefault={pinnedCustom === null}
        open={showSystems}
        ontoggleopen={() => (showSystems = !showSystems)}
        ontoggle={togglePinned}
        onreset={() => setPinned(null)}
        onpick={(s) => {
          selectedSystem = s;
          selectedShip = null;
          panel = systemRows(s);
        }}
      />
      <Legend />
    {/if}
  </div>

  {#if showMeters}
    <MetersOverlay fleet={live} tick={meterTick} />
  {/if}

  {#if showHelp}
    <HelpOverlay onclose={() => (showHelp = false)} />
  {/if}
</main>

<style>
  .instance-badge {
    position: fixed;
    top: 10px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 50;
    padding: 3px 14px;
    border: 1px solid #ff9d4d;
    border-radius: 4px;
    background: rgba(255, 157, 77, 0.15);
    color: #ffb877;
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.18em;
    text-transform: uppercase;
    pointer-events: none;
  }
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
