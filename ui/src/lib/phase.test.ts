import { describe, expect, it } from 'vitest';
import { PHASES, phaseStyle } from './phase';

describe('phaseStyle', () => {
  it('maps known phases to distinct glyphs + labels', () => {
    expect(phaseStyle('hyper_cruise').glyph).toBe('✦');
    expect(phaseStyle('queued').glyph).toBe('⧖');
    expect(phaseStyle('arrived').glyph).toBe('●');
    expect(phaseStyle('transit').label).toMatch(/n-space/);
  });

  it('covers every engine phase, each with its own label', () => {
    expect(PHASES).toHaveLength(7);
    expect(new Set(PHASES.map((p) => phaseStyle(p).label)).size).toBe(PHASES.length);
  });
});
