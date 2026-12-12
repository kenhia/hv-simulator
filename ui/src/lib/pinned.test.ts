import { describe, expect, it } from 'vitest';
import type { Junction, System } from './api';
import { PINNED_KEY, defaultPinned, loadPinned, mapName, sameSet, savePinned } from './pinned';

const sys = (id: string, d: number, placed = true) =>
  ({
    id,
    name: `${id} System`,
    distance_ly: d,
    coordinates: placed ? { x_ly: 0, y_ly: 0, z_ly: 0 } : null
  }) as unknown as System;
const host = (id: string | null) => ({ host_system_id: id }) as unknown as Junction;

function memory() {
  const m = new Map<string, string>();
  return {
    m,
    getItem: (k: string) => m.get(k) ?? null,
    setItem: (k: string, v: string) => void m.set(k, v),
    removeItem: (k: string) => void m.delete(k)
  };
}

describe('pinned systems', () => {
  const systems = [sys('sol', 0), sys('manticore', 512), sys('haven', 600), sys('stub', 0, false)];
  const def = defaultPinned(systems, [host('manticore'), host(null), host('nowhere')]);

  it('defaults to Sol and the junction hosts that are placed', () => {
    expect([...def].sort()).toEqual(['manticore', 'sol']);
  });

  it('stores a changed set and clears on the default', () => {
    const store = memory();
    expect(loadPinned(store)).toBeNull();
    savePinned(store, new Set(['sol', 'haven']), def);
    expect([...loadPinned(store)!].sort()).toEqual(['haven', 'sol']);
    savePinned(store, new Set(def), def); // "reset"
    expect(store.m.has(PINNED_KEY)).toBe(false);
    expect(loadPinned(store)).toBeNull();
  });

  it('ignores a corrupt entry and missing storage', () => {
    const store = memory();
    store.m.set(PINNED_KEY, '{not json');
    expect(loadPinned(store)).toBeNull();
    store.m.set(PINNED_KEY, '[1,2]');
    expect(loadPinned(store)).toBeNull();
    expect(loadPinned(undefined)).toBeNull();
    savePinned(undefined, new Set(['x']), def); // no throw
  });

  it('sameSet and mapName', () => {
    expect(sameSet(new Set(['a']), new Set(['a']))).toBe(true);
    expect(sameSet(new Set(['a']), new Set(['b']))).toBe(false);
    expect(mapName('Manticore System')).toBe('Manticore');
    expect(mapName("Yeltsin's Star")).toBe("Yeltsin's Star");
  });
});
