import { beforeEach, describe, expect, it } from 'vitest';
import { factionColor, nationName, setNations } from './nations.svelte';

describe('nations', () => {
  beforeEach(() =>
    setNations([
      {
        id: 'skm',
        code: 347,
        name: 'Star Kingdom of Manticore',
        short_name: 'Manticore',
        color: '#ff6b6b'
      },
      { id: 'haven', code: 618, name: 'Republic of Haven', short_name: 'Haven', color: null }
    ])
  );

  it('names a nation code from the served table', () => {
    expect(nationName('347')).toBe('Manticore');
    expect(nationName('618')).toBe('Haven');
  });

  it('colours a ship by its transponder nation code', () => {
    expect(factionColor('347.5.3')).toBe('#ff6b6b');
    expect(factionColor('618.1.1')).toBe('#cfd8e8'); // no colour served -> fallback
  });

  it('treats null, 0 and unknown codes gracefully', () => {
    expect(nationName('0')).toBe('Unaffiliated');
    expect(factionColor(null)).toBe('#9aa6bd');
    expect(nationName('999')).toBe('Nation 999');
    expect(factionColor('999.1.1')).toBe('#cfd8e8');
  });
});
