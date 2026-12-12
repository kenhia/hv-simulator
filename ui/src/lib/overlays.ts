// Shared canvas overlays drawn on both maps (Sprint 029). Kept separate from the
// pure scalebar.ts (which has no canvas dependency) and reused by GalaxyMap +
// SystemMap so the bar looks identical in both scenes.

import { scaleBar, type BaseUnit } from './scalebar';

// A labelled scale bar, bottom-centre (the bottom-left holds the keyboard hints and
// the bottom-right the layers/legend column). `scale` = px per `baseUnit` (ly
// galaxy, au system); the helper picks the unit + a nice round length for the zoom.
export function drawScaleBar(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  scale: number,
  baseUnit: BaseUnit
): void {
  if (!Number.isFinite(scale) || scale <= 0) return;
  const bar = scaleBar(scale, baseUnit);
  if (!Number.isFinite(bar.pixels) || bar.pixels <= 0) return;

  const x0 = Math.round((width - bar.pixels) / 2);
  const y = height - 18;
  const x1 = x0 + bar.pixels;
  ctx.save();
  ctx.strokeStyle = '#9aa6bd';
  ctx.fillStyle = '#9aa6bd';
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(x0, y - 4);
  ctx.lineTo(x0, y); // left tick
  ctx.lineTo(x1, y); // bar
  ctx.lineTo(x1, y - 4); // right tick
  ctx.stroke();
  ctx.font = '11px ui-monospace, monospace';
  ctx.textBaseline = 'alphabetic';
  ctx.textAlign = 'center';
  ctx.fillText(bar.label, (x0 + x1) / 2, y - 7);
  ctx.restore();
}
