// hv-core in the browser: the engine's own segment evaluator, compiled to wasm32
// (crates/hv-wasm). The feed sends each ship's segments with their closed-form
// parameters; this module encodes the one that covers sim-now into hv-wasm's
// buffer and reads the engine's answer back. Nothing here computes a position:
// the wasm module runs hv-core's `Segment::evaluate`, bit for bit what the
// server runs (THE RULE: the browser never originates a value that must match
// the server).
//
// The module speaks a C ABI over one f64 buffer (no wasm-bindgen): IN floats per
// input record, then OUT floats per output record. The layout is documented in
// crates/hv-wasm/src/lib.rs and mirrored by `encode` below.

import type { Phase, WireSegment } from './api';

export const ABI = 1;
export const IN = 17;
export const OUT = 8;

// Output phase codes, in hv-wasm's PHASES order.
export const PHASES: readonly Phase[] = [
  'predeparture',
  'transit',
  'layover',
  'hyper_cruise',
  'queued',
  'wormhole_transit',
  'arrived'
];

const KIND_CODE: Record<WireSegment['kind'], number> = {
  transit: 0,
  layover: 1,
  hyper_cruise: 2,
  wormhole_queue: 3,
  wormhole_transit: 4
};

interface Exports {
  memory: WebAssembly.Memory;
  hv_abi(): number;
  hv_buffer(n: number): number;
  hv_eval(n: number): void;
  hv_clock_now(epochWallUs: number, epochSimUs: number, rate: number, wallUs: number): number;
}

type Vec3 = [number, number, number];
interface Profile {
  distance: number;
  accel: number;
  v_max: number;
  v_peak: number;
  t_accel: number;
  t_coast: number;
}
interface Trajectory {
  origin: Vec3;
  direction: Vec3;
  profile: Profile;
}

// Write one segment, to be evaluated at `whenUs`, into `buf` at record `i`.
export function encode(buf: Float64Array, i: number, seg: WireSegment, whenUs: number): void {
  const o = i * IN;
  buf.fill(0, o, o + IN);
  buf[o] = KIND_CODE[seg.kind];
  buf[o + 1] = seg.t_start_us;
  buf[o + 2] = whenUs;
  const m = seg.motion as Record<string, unknown>;
  const traj = m.trajectory as Trajectory | undefined;
  if (traj) {
    buf.set(traj.origin, o + 3);
    buf.set(traj.direction, o + 6);
    const p = traj.profile;
    buf[o + 9] = p.distance;
    buf[o + 10] = p.accel;
    buf[o + 11] = p.v_max;
    buf[o + 12] = p.v_peak;
    buf[o + 13] = p.t_accel;
    buf[o + 14] = p.t_coast;
  }
  const band = m.band as { velocity_multiplier: number } | undefined;
  if (band) buf[o + 15] = band.velocity_multiplier;
  const nexus = m.nexus as Vec3 | null | undefined;
  if (seg.kind === 'wormhole_queue' && nexus) {
    buf.set(nexus, o + 3);
    buf[o + 16] = 1;
  }
}

export interface Evaluated {
  phase: Phase;
  pos: Vec3; // metres, in the segment's frame
  vel: Vec3; // m/s
  accel: number; // felt, m/s²
}

export function decode(out: Float64Array, i: number): Evaluated {
  const o = i * OUT;
  return {
    phase: PHASES[out[o]] ?? 'transit',
    pos: [out[o + 1], out[o + 2], out[o + 3]],
    vel: [out[o + 4], out[o + 5], out[o + 6]],
    accel: out[o + 7]
  };
}

export class HvCore {
  private ex: Exports;
  private cap = 0;
  private ptr = 0;
  input = new Float64Array(0);
  // The outputs of the last `run(n)`: hv-wasm writes them right after the n
  // inputs, so the view is re-taken per run.
  output = new Float64Array(0);

  constructor(instance: WebAssembly.Instance) {
    this.ex = instance.exports as unknown as Exports;
    const abi = this.ex.hv_abi();
    if (abi !== ABI) throw new Error(`hv-wasm ABI ${abi}, this UI speaks ${ABI}`);
  }

  // Views over a buffer of `n` records. Re-taken whenever the buffer grows (wasm
  // memory may grow with it, which detaches every old view).
  reserve(n: number): void {
    if (n <= this.cap && this.input.buffer === this.ex.memory.buffer) return;
    const cap = Math.max(n, 64, this.cap * 2);
    this.ptr = this.ex.hv_buffer(cap);
    this.cap = cap;
    this.input = new Float64Array(this.ex.memory.buffer, this.ptr, cap * IN);
  }

  // Evaluate the first `n` records written into `input`; read them from `output`.
  run(n: number): void {
    this.ex.hv_eval(n);
    this.output = new Float64Array(this.ex.memory.buffer, this.ptr + n * IN * 8, n * OUT);
  }

  // Sim-now, µs, from the feed's clock at the wall instant `wallUs` (hv-core's
  // SimClock::now, so the rounding is the engine's).
  clockNow(c: { epoch_wall_us: number; epoch_sim_us: number; rate: number }, wallUs: number) {
    return this.ex.hv_clock_now(c.epoch_wall_us, c.epoch_sim_us, c.rate, wallUs);
  }

  // One segment at one instant (tests, and the odd one-off).
  evaluate(seg: WireSegment, whenUs: number): Evaluated {
    this.reserve(1);
    encode(this.input, 0, seg, whenUs);
    this.run(1);
    return decode(this.output, 0);
  }
}

export async function loadHvCore(source: BufferSource | Response | Promise<Response>) {
  const bytes =
    source instanceof Response || source instanceof Promise
      ? await (await source).arrayBuffer()
      : source;
  const { instance } = await WebAssembly.instantiate(bytes, {});
  return new HvCore(instance);
}
