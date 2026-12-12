// The pinned systems (Sprint 060, korg #5362): the set the galaxy map always tries
// to name, even inside a crowded zone. It starts as a small default -- Sol and the
// junction hosts -- and the Systems panel lets the user check more or uncheck
// those; "reset" goes back to the default. A changed set is kept in localStorage,
// so it survives a reload; the default is never stored, so it follows the data.

import type { Junction, System } from './api';

export const PINNED_KEY = 'hvsim.pinned-systems.v1';

// Sol (the frame's origin) and every junction host.
export function defaultPinned(systems: System[], junctions: Junction[]): Set<string> {
  const placed = new Set(systems.filter((s) => s.coordinates !== null).map((s) => s.id));
  const out = new Set<string>();
  for (const s of systems) if (s.distance_ly === 0 && placed.has(s.id)) out.add(s.id);
  for (const j of junctions)
    if (j.host_system_id && placed.has(j.host_system_id)) out.add(j.host_system_id);
  return out;
}

type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;

// The stored set, or null when nothing (valid) is stored: use the default.
export function loadPinned(store: Store | undefined): Set<string> | null {
  try {
    const raw = store?.getItem(PINNED_KEY);
    if (!raw) return null;
    const ids: unknown = JSON.parse(raw);
    if (!Array.isArray(ids) || !ids.every((x) => typeof x === 'string')) return null;
    return new Set(ids as string[]);
  } catch {
    return null; // unreadable storage is the same as none
  }
}

// Store `pinned`, or clear the entry when it equals the default.
export function savePinned(store: Store | undefined, pinned: Set<string>, def: Set<string>): void {
  try {
    if (sameSet(pinned, def)) store?.removeItem(PINNED_KEY);
    else store?.setItem(PINNED_KEY, JSON.stringify([...pinned].sort()));
  } catch {
    /* private mode / quota: the choice just lasts the session */
  }
}

export function sameSet(a: Set<string>, b: Set<string>): boolean {
  if (a.size !== b.size) return false;
  for (const x of a) if (!b.has(x)) return false;
  return true;
}

// The name as the galaxy map draws it: without the " System" every name ends in.
export function mapName(name: string): string {
  return name.replace(/ System$/, '');
}
