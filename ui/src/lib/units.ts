// Length units, in one place (they were repeated in live.ts, detail.ts and
// scalebar.ts). Values match the engine's constants: the IAU astronomical unit,
// the Julian light-year, and c.

export const M_PER_KM = 1e3;
export const M_PER_LIGHT_SECOND = 2.99792458e8;
export const M_PER_LIGHT_MINUTE = 60 * M_PER_LIGHT_SECOND;
export const M_PER_LIGHT_HOUR = 3600 * M_PER_LIGHT_SECOND;
export const M_PER_AU = 1.495978707e11;
export const M_PER_LY = 9.4607304725808e15;

export const KM_PER_AU = M_PER_AU / M_PER_KM;
export const KM_PER_LY = M_PER_LY / M_PER_KM;
export const AU_PER_LY = M_PER_LY / M_PER_AU;

export const kmToAu = (km: number): number => km / KM_PER_AU;
export const kmToLy = (km: number): number => km / KM_PER_LY;
