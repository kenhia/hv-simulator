// The maps' shared render loop (Sprint 060, #5357): requestAnimationFrame, but a
// frame is drawn only when something changed (`invalidate()`), when the view is
// `continuous` (a fast clock, a followed ship, a deep zoom), or when `idleMs` has
// passed -- ships at real time move a pixel in minutes, so an idle map redraws a
// few times a second instead of sixty. A hidden tab draws nothing.

export interface FrameLoop {
  invalidate(): void;
  stop(): void;
}

export interface FrameLoopOpts {
  draw: () => number; // returns the ships drawn, for the frame meter
  continuous?: () => boolean;
  idleMs?: number;
  onframe?: (ms: number, drawn: number) => void;
  // Injected in tests.
  raf?: (cb: (now: number) => void) => number;
  cancel?: (id: number) => void;
  hidden?: () => boolean;
  now?: () => number;
}

export function startFrameLoop(o: FrameLoopOpts): FrameLoop {
  const raf = o.raf ?? ((cb) => requestAnimationFrame(cb));
  const cancel = o.cancel ?? ((id) => cancelAnimationFrame(id));
  const hidden = o.hidden ?? (() => document.hidden);
  const now = o.now ?? (() => performance.now());
  const idleMs = o.idleMs ?? 250;
  let dirty = true;
  let last = -Infinity;
  let id = 0;
  let stopped = false;
  const tick = () => {
    if (stopped) return;
    const t0 = now();
    if (!hidden() && (dirty || o.continuous?.() || t0 - last >= idleMs)) {
      dirty = false;
      last = t0;
      const drawn = o.draw();
      o.onframe?.(now() - t0, drawn);
    }
    id = raf(tick);
  };
  id = raf(tick);
  return {
    invalidate: () => {
      dirty = true;
    },
    stop: () => {
      stopped = true;
      cancel(id);
    }
  };
}
