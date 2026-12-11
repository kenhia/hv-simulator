// Phase → glyph/colour/label for the Fleet Board (Sprint 031). A compact leading
// glyph replaces the old phase+ETA text columns so the ship name gets the row.
// Colours echo the ShipTimeline segment palette; the label is the tooltip text.
// Keyed by the engine's Phase enum (generated from the contract), so a phase added
// to the engine fails the type check here until it has a style.

import type { Phase } from './api';

export interface PhaseStyle {
  glyph: string;
  color: string;
  label: string;
}

const PHASE_STYLE: Record<Phase, PhaseStyle> = {
  predeparture: { glyph: '○', color: '#6b7689', label: 'at origin (pre-departure)' },
  transit: { glyph: '▸', color: '#5b7bb5', label: 'in transit (n-space)' },
  hyper_cruise: { glyph: '✦', color: '#9a7bd0', label: 'hyperspace cruise' },
  layover: { glyph: '‖', color: '#5aa06e', label: 'layover' },
  queued: { glyph: '⧖', color: '#caa64a', label: 'queued at a wormhole junction' },
  wormhole_transit: { glyph: '⊚', color: '#d0a44a', label: 'wormhole transit' },
  arrived: { glyph: '●', color: '#8aa0c0', label: 'arrived' }
};

export const PHASES = Object.keys(PHASE_STYLE) as Phase[];

export function phaseStyle(phase: Phase): PhaseStyle {
  return PHASE_STYLE[phase];
}
