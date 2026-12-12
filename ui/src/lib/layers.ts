// Map layer visibility flags (toggled by the `l` control).

export interface Layers {
  ships: boolean;
  galaxyShips: boolean; // every ship drawn + named on the galaxy map (off: hints only)
  traffic: boolean; // galaxy traffic hints: count pills, zone totals, in-hyper motes
  labels: boolean;
  wormholes: boolean;
  ring: boolean;
  stations: boolean;
  moons: boolean;
}

export const DEFAULT_LAYERS: Layers = {
  ships: true,
  galaxyShips: false,
  traffic: true,
  labels: true,
  wormholes: true,
  ring: true,
  stations: true,
  moons: true
};

// Order + human labels for the toggle UI.
export const LAYER_ROWS: [keyof Layers, string][] = [
  ['ships', 'ships'],
  ['galaxyShips', 'ships on the galaxy map'],
  ['traffic', 'traffic hints (galaxy)'],
  ['labels', 'labels'],
  ['wormholes', 'wormhole links'],
  ['ring', 'hyper-limit ring'],
  ['stations', 'stations'],
  ['moons', 'moons']
];
