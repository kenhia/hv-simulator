//! Synthetic ships: load-test hulls that are not in the artifact (spec §12.1).
//!
//! `POST /dev/synthetic` files `count` generated ships so the wall can be found
//! on purpose. They need performance figures, and the artifact is read-only, so
//! a synthetic transponder **names its template**: `9999.<k>.<n>` flies with the
//! effective stats of the artifact's `k`-th ship (artifact order) and is hull `n`
//! of the load test. That keeps resolution a pure function of the artifact and
//! the transponder — no world state, nothing extra to snapshot — so a replayed
//! log compiles a synthetic ship's routes exactly as it did live.
//!
//! The nation code is reserved: real nation codes are below 1000 (the data's
//! codes are in `[0, 999]`), so no artifact ship can collide with one.

use hv_core::id::Transponder;
use hv_universe::{EffectiveShip, Universe};

/// The transponder nation code reserved for synthetic ships.
pub const SYNTHETIC_NATION: i64 = 9999;

/// `9999.<template>.<hull>`.
pub fn transponder(template: usize, hull: u64) -> Transponder {
    Transponder::from(format!("{SYNTHETIC_NATION}.{template}.{hull}"))
}

/// True for a transponder in the synthetic nation.
pub fn is_synthetic(transponder: &Transponder) -> bool {
    transponder
        .parts()
        .is_some_and(|(nation, _, _)| nation == SYNTHETIC_NATION)
}

/// The template a synthetic transponder flies with, if it names one.
pub fn template<'a>(u: &'a Universe, transponder: &Transponder) -> Option<&'a EffectiveShip> {
    let (nation, k, _) = transponder.parts()?;
    if nation != SYNTHETIC_NATION {
        return None;
    }
    let ship = u.ships.get(usize::try_from(k).ok()?)?;
    u.effective_ship(&ship.id)
}

/// A ship's effective stats by transponder: an artifact hull, or a synthetic
/// one's template.
pub fn effective_ship<'a>(u: &'a Universe, transponder: &Transponder) -> Option<&'a EffectiveShip> {
    u.effective_ship_by_transponder(transponder)
        .or_else(|| template(u, transponder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transponders_round_trip() {
        let tp = transponder(12, 345);
        assert_eq!(tp, "9999.12.345");
        assert!(is_synthetic(&tp));
        assert!(!is_synthetic(&"42.1.1".into()));
        assert!(!is_synthetic(&"not-a-transponder".into()));
    }
}
