// Group at-rest ships by the body they're parked at (Sprint 032), so the system
// map can list them on a leader off the planet label instead of overlapping dots.
//
// Since Sprint 056 the feed names the body a ship rests at (its route's origin
// before departure, a layover's body, its destination once arrived), so this is
// a lookup by name. It replaced a nearest-body search over AU positions, which
// was O(ships x bodies) per frame (#5294). Pure + testable.

export interface AtRest {
  transponder: string;
  atBody: { system: string; body: string } | null;
}

// Map bodyId -> the ids of ships resting on it in `systemId`. Insertion order of
// `ships` is preserved within each group.
export function atBodyGroups(ships: readonly AtRest[], systemId: string): Map<string, string[]> {
  const groups = new Map<string, string[]>();
  for (const s of ships) {
    if (!s.atBody || s.atBody.system !== systemId) continue;
    const g = groups.get(s.atBody.body);
    if (g) g.push(s.transponder);
    else groups.set(s.atBody.body, [s.transponder]);
  }
  return groups;
}
