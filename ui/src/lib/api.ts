// Typed client for the engine's API. Paths are absolute (same-origin in
// production under /ui; the Vite dev server proxies them to the engine).
//
// Every type here is an alias into ./api.gen.ts, which is GENERATED from
// contracts/engine-openapi.json, which is in turn generated from the Rust engine
// (`just openapi`; the gate fails if either is stale). There is one API shape, and
// it lives in crates/hv-engine (api.rs, wire.rs, feed.rs, dev.rs) -- change it
// there, never here. The feed's types (WireRoute, ...) are in feed.ts.

import type { components } from './api.gen';

type Schemas = components['schemas'];

// --- galaxy catalog -----------------------------------------------------------
export type SystemCoords = Schemas['SystemCoords'];
export type System = Schemas['SystemOut']; // coordinates null => not placed (a stub)
export type WormholeLink = Schemas['WormholeLinkOut'];
export type Junction = Schemas['JunctionOut'];
export type Nation = Schemas['NationOut'];

// --- system detail --------------------------------------------------------------
export type Vec3 = Schemas['Vector3'];
export type Position = Schemas['PositionOut'];
export type Star = Schemas['StarOut'];
export type SystemDetail = Schemas['SystemDetail'];
export type SystemBody = Schemas['BodyOut'];
export type Place = Schemas['PlaceOut'];

// --- live fleet -----------------------------------------------------------------
export type ClockOut = Schemas['ClockOut'];
export type ClockUpdate = Schemas['ClockUpdate'];
export type Velocity = Schemas['VelocityOut'];
export type Band = Schemas['BandOut'];
export type Accel = Schemas['AccelOut'];
export type ShipState = Schemas['StateOut'];
export type FleetEntry = Schemas['FleetEntry'];
export type FleetOut = Schemas['FleetOut'];
export type RouteSegment = Schemas['SegmentOut'];
export type RouteOut = Schemas['RouteOut'];
export type JunctionQueueEntry = Schemas['JunctionQueueEntry']; // transponder null = phantom

// The engine's closed vocabularies (enums in the contract).
export type Phase = ShipState['phase'];
export type SegmentKind = RouteSegment['kind'];
export type Frame = ShipState['frame'];

// --- controller: catalog + plan/file ----------------------------------------------
export type ShipCatalogEntry = Schemas['ShipCatalogEntry'];
export type FiledRoute = Schemas['FiledRouteOut']; // the doc /plan returns
export type FiledRouteIn = Schemas['FiledRouteIn']; // what /fleet/routes accepts
export type RepeatSpec = Schemas['RepeatIn'];
export type PlanRequest = Schemas['PlanRequest'];
export type PlanResult = Schemas['PlanOut'];
export type UiMetrics = Schemas['UiMetricsIn'];
export type WireSegment = Schemas['WireSegment'];

async function getJSON<T>(path: string): Promise<T> {
  const res = await fetch(path, { headers: { accept: 'application/json' } });
  if (!res.ok) throw new Error(`${path} -> ${res.status}`);
  return (await res.json()) as T;
}

async function send<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    headers: { 'content-type': 'application/json', accept: 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body)
  });
  if (!res.ok) throw new Error(`${method} ${path} -> ${res.status}`);
  return (await res.json()) as T;
}

const atQuery = (at?: string) => (at ? `?at=${encodeURIComponent(at)}` : '');

export const fetchSystems = () => getJSON<System[]>('/systems');
export const fetchWormholes = () => getJSON<WormholeLink[]>('/wormholes');
export const fetchJunctions = () => getJSON<Junction[]>('/junctions');
export const fetchNations = () => getJSON<Nation[]>('/nations');

export const fetchSystemDetail = (id: string) => getJSON<SystemDetail>(`/systems/${id}`);
export const fetchSystemBodies = (id: string, at?: string) =>
  getJSON<SystemBody[]>(`/systems/${id}/bodies${atQuery(at)}`);
export const fetchSystemPlaces = (id: string, at?: string) =>
  getJSON<Place[]>(`/systems/${id}/places${atQuery(at)}`);

export const fetchClock = () => getJSON<ClockOut>('/clock');
export const fetchHealth = () => getJSON<Schemas['HealthOut']>('/health');
export const putClock = (body: ClockUpdate) => send<ClockOut>('PUT', '/clock', body);
export const fetchFleet = () => getJSON<FleetOut>('/fleet');
export const postUiMetrics = (body: UiMetrics) =>
  send<Schemas['UiMetricsOut']>('POST', '/dev/ui-metrics', body);
export const fetchShipState = (tp: string) => getJSON<ShipState>(`/fleet/${tp}/state`);
export const fetchShipRoute = (tp: string) => getJSON<RouteOut>(`/fleet/${tp}/route`);

export const fetchShipCatalog = () => getJSON<ShipCatalogEntry[]>('/fleet/ships');
export const postPlan = (req: PlanRequest) => send<PlanResult>('POST', '/plan', req);
export const postFleetRoute = (filed: FiledRouteIn) =>
  send<RouteOut>('POST', '/fleet/routes', filed);

export interface Galaxy {
  systems: System[];
  links: WormholeLink[];
  junctions: Junction[];
}

export async function fetchGalaxy(): Promise<Galaxy> {
  const [systems, links, junctions] = await Promise.all([
    fetchSystems(),
    fetchWormholes(),
    fetchJunctions()
  ]);
  return { systems, links, junctions };
}
