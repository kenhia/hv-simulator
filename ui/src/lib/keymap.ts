// Single source of truth for keyboard shortcuts. Reserve the full map now so later
// sprints don't collide; only `active` bindings are wired this sprint. Avoid the
// browser-captured function keys (F1/F3/F5/F6/F11/F12) and Ctrl/Cmd combos.

export type Action =
  | 'enter' // drill into the selected system
  | 'exit' // back out of the system scene / dismiss panel
  | 'zone' // toggle zone mode (center + clamp)
  | 'fit' // fit / reset view
  | 'help' // toggle the shortcut overlay
  | 'layers' // layer toggles
  | 'menu' // the Flight Planner
  | 'meters' // the frame / feed meters overlay (spec §12.2)
  | 'systems' // the galaxy map's pinned-systems panel
  | 'playPause' // dev time scrubber
  | 'stepBack'
  | 'stepForward';

export interface Binding {
  key: string; // KeyboardEvent.key
  action: Action;
  label: string;
  sprint: string;
  active: boolean; // wired this sprint?
}

export const KEYMAP: Binding[] = [
  { key: 'Enter', action: 'enter', label: 'enter selected system', sprint: '022', active: true },
  { key: 'Escape', action: 'exit', label: 'back out / dismiss', sprint: '022', active: true },
  {
    key: 'z',
    action: 'zone',
    label: 'lock zoom (zone in-system / follow on galaxy)',
    sprint: '022',
    active: true
  },
  {
    key: 'f',
    action: 'fit',
    label: 'fit / reset view (twice in a system: the whole system)',
    sprint: '022',
    active: true
  },
  { key: '?', action: 'help', label: 'show shortcuts', sprint: '025', active: true },
  { key: 'l', action: 'layers', label: 'layer toggles', sprint: '025', active: true },
  { key: ' ', action: 'playPause', label: 'play/pause clock (dev)', sprint: '025', active: true },
  { key: ',', action: 'stepBack', label: 'step clock back (dev)', sprint: '025', active: true },
  { key: '.', action: 'stepForward', label: 'step clock fwd (dev)', sprint: '025', active: true },
  { key: 'm', action: 'menu', label: 'flight planner', sprint: '027', active: true },
  { key: 'p', action: 'meters', label: 'frame and feed meters', sprint: '056', active: true },
  { key: 's', action: 'systems', label: 'pinned systems (galaxy)', sprint: '060', active: true }
];

// Minimal shape so this is unit-testable without a DOM KeyboardEvent.
export interface KeyLike {
  key: string;
  ctrlKey?: boolean;
  metaKey?: boolean;
  altKey?: boolean;
}

export function actionForKey(e: KeyLike): Action | null {
  if (e.ctrlKey || e.metaKey || e.altKey) return null;
  const b = KEYMAP.find((b) => b.active && b.key === e.key);
  return b ? b.action : null;
}
