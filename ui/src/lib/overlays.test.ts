import { describe, expect, it } from 'vitest';
import { LabelGrid, labelHit } from './overlays';

// Minimal CanvasRenderingContext2D stand-in: labelHit only needs `font` + a
// measureText width. ~7 px/char is close enough to the monospace metric.
const mockCtx = () =>
  ({
    font: '',
    measureText: (t: string) => ({ width: t.length * 7 })
  }) as unknown as CanvasRenderingContext2D;

describe('labelHit', () => {
  const anchor = { x: 100, y: 50 };
  const ctx = mockCtx();

  it('hits over the label text to the right of the anchor', () => {
    // "Manticore" = 9 chars ~ 63px wide; box spans x 100..171, y 43.5..56.5.
    expect(labelHit({ x: 140, y: 50 }, anchor, 'Manticore', ctx)).toBe(true);
    expect(labelHit({ x: 101, y: 47 }, anchor, 'Manticore', ctx)).toBe(true);
  });

  it('misses left of the anchor, far right, or off the line', () => {
    expect(labelHit({ x: 90, y: 50 }, anchor, 'Manticore', ctx)).toBe(false);
    expect(labelHit({ x: 300, y: 50 }, anchor, 'Manticore', ctx)).toBe(false);
    expect(labelHit({ x: 140, y: 80 }, anchor, 'Manticore', ctx)).toBe(false);
  });

  it('empty label never hits', () => {
    expect(labelHit({ x: 100, y: 50 }, anchor, '', ctx)).toBe(false);
  });
});

describe('LabelGrid', () => {
  it('refuses a label that would overprint one already drawn', () => {
    const g = new LabelGrid();
    expect(g.claim(100, 100, 60, 12)).toBe(true);
    expect(g.claim(130, 104, 60, 12)).toBe(false);
    expect(g.claim(100, 140, 60, 12)).toBe(true); // a line further down is free
  });

  it('claims nothing when it refuses', () => {
    const g = new LabelGrid();
    g.claim(0, 0, 10, 10);
    expect(g.claim(-50, 0, 60, 10)).toBe(false); // overlaps the first at its right end
    expect(g.claim(-50, 0, 30, 10)).toBe(true); // its left part was not taken
  });
});
