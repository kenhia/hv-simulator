import { describe, expect, it } from 'vitest';
import { startFrameLoop } from './frameLoop';

function harness(opts: { continuous?: () => boolean; hidden?: () => boolean } = {}) {
  let cb: ((now: number) => void) | null = null;
  let t = 0;
  let draws = 0;
  const frames: number[] = [];
  const loop = startFrameLoop({
    draw: () => {
      draws++;
      return 7;
    },
    idleMs: 250,
    onframe: (_ms, n) => frames.push(n),
    raf: (f) => {
      cb = f;
      return 1;
    },
    cancel: () => {
      cb = null;
    },
    now: () => t,
    hidden: () => false,
    ...opts
  });
  const step = (ms: number) => {
    t += ms;
    cb?.(t);
  };
  return { loop, step, draws: () => draws, frames };
}

describe('startFrameLoop', () => {
  it('draws the first frame, then only when invalidated or idle time passed', () => {
    const h = harness();
    h.step(16);
    expect(h.draws()).toBe(1);
    h.step(16);
    h.step(16);
    expect(h.draws()).toBe(1); // nothing changed
    h.loop.invalidate();
    h.step(16);
    expect(h.draws()).toBe(2);
    h.step(250);
    expect(h.draws()).toBe(3); // the idle redraw
    expect(h.frames).toEqual([7, 7, 7]);
  });

  it('draws every frame while continuous', () => {
    const h = harness({ continuous: () => true });
    for (let i = 0; i < 5; i++) h.step(16);
    expect(h.draws()).toBe(5);
  });

  it('draws nothing on a hidden tab, and catches up when shown', () => {
    let hidden = true;
    const h = harness({ hidden: () => hidden });
    for (let i = 0; i < 5; i++) h.step(300);
    expect(h.draws()).toBe(0);
    hidden = false;
    h.step(16);
    expect(h.draws()).toBe(1);
  });

  it('stops', () => {
    const h = harness({ continuous: () => true });
    h.step(16);
    h.loop.stop();
    h.step(16);
    expect(h.draws()).toBe(1);
  });
});
