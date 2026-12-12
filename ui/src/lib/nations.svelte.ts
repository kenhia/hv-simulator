// Nation names + map colours, keyed on the transponder's nation code (its first
// component). Loaded once from the engine's GET /nations, which serves them from
// data/nations/*.json via the artifact -- the one place they are written (Sprint 042;
// two hard-coded tables used to live here and had already drifted apart).
// Reactive ($state), so anything rendered before the load repaints once it lands.

import type { Nation } from './api';

interface Entry {
  name: string;
  color: string;
}

const UNAFFILIATED: Entry = { name: 'Unaffiliated', color: '#9aa6bd' }; // code 0
const FALLBACK_COLOR = '#cfd8e8';

let byCode = $state<Record<string, Entry>>({});
let byId = $state<Record<string, string>>({}); // nation id -> short name

export function setNations(list: Nation[]): void {
  byCode = Object.fromEntries(
    list.map((n) => [String(n.code), { name: n.short_name, color: n.color ?? FALLBACK_COLOR }])
  );
  byId = Object.fromEntries(list.map((n) => [n.id, n.short_name]));
}

function lookup(code: string): Entry | undefined {
  return code === '0' ? UNAFFILIATED : byCode[code];
}

/** Display name for a transponder nation code; "Nation <code>" when unknown. */
export function nationName(code: string): string {
  return lookup(code)?.name ?? `Nation ${code}`;
}

/** Map colour for a ship, from its transponder's nation code. */
export function factionColor(transponder: string | null): string {
  const code = transponder ? transponder.split('.')[0] : '0';
  return lookup(code)?.color ?? FALLBACK_COLOR;
}

/** Short name of a nation by its id (a system's `star_nation_id`); null if unknown. */
export function nationShortName(id: string | null): string | null {
  return id ? (byId[id] ?? null) : null;
}
