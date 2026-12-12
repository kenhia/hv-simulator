import { describe, expect, it } from 'vitest';
import { atBodyGroups } from './atbody';

const at = (transponder: string, system: string | null, body = 'medusa') => ({
  transponder,
  atBody: system ? { system, body } : null
});

describe('atBodyGroups', () => {
  it('groups ships by the body the feed names, preserving order', () => {
    const g = atBodyGroups(
      [
        at('213.2.1', 'manticore', 'sphinx'),
        at('213.2.3', 'manticore', 'sphinx'),
        at('347.1.1', 'manticore', 'gryphon')
      ],
      'manticore'
    );
    expect(g.get('sphinx')).toEqual(['213.2.1', '213.2.3']);
    expect(g.get('gryphon')).toEqual(['347.1.1']);
  });

  it('leaves out ships under way and ships resting in another system', () => {
    const g = atBodyGroups([at('x', null), at('y', 'basilisk')], 'manticore');
    expect(g.size).toBe(0);
  });
});
