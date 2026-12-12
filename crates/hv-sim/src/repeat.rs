//! Repeating routes as the first **policy** (spec §8).
//!
//! In Python a repeating route was a *cycle walk* (`route/repeat.py`): every
//! query walked cycle boundaries from `start_at` and compiled the cycle covering
//! the instant. That is **not ported** (korg #5301). Here the route is the policy
//! attached to a ship: when a cycle's last segment ends at the origin, the
//! `route_complete` event asks the policy for the next cycle, and the policy
//! returns an ordinary one-shot route departing at that instant. Nothing walks;
//! each cycle is compiled once, when it is filed.
//!
//! The layover a stop gets on a cycle is still Python's derived value — a pure
//! function of `(seed, cycle, stop)`, see [`layover_for`] — so a junction-free
//! repeating route keeps every cycle boundary of the Python engine to the
//! microsecond.

use hv_core::time::{SimDuration, SimTime};
use sha2::{Digest, Sha256};

use crate::compile::RouteLeg;
use crate::doc::{FiledRoute, RepeatingDoc};

/// The layover at `stop` on `cycle` (0-based): a matching every-N rule wins;
/// otherwise `min + frac(sha256("{seed}|{cycle}|{stop}")) * (max - min)`.
///
/// A second draw scheme beside the §4 stream, kept on purpose: every live
/// repeating route's future layovers are this function of its filed seed, so
/// changing it changes ships already flying (review 2026-12-11, K2).
pub fn layover_for(rep: &RepeatingDoc, cycle: u64, stop: usize) -> SimDuration {
    for rule in &rep.rules {
        if rule.stop == stop && rule.every > 0 && (cycle as i64 + 1) % rule.every == 0 {
            return SimDuration::from_secs_f64(rule.layover_s);
        }
    }
    let Some(spec) = rep.layovers.get(stop) else {
        return SimDuration::ZERO;
    };
    if spec.max_s <= spec.min_s {
        return SimDuration::from_secs_f64(spec.min_s);
    }
    let digest = Sha256::digest(format!("{}|{cycle}|{stop}", rep.seed).as_bytes());
    let mut head = [0u8; 8];
    head.copy_from_slice(&digest[..8]);
    // int / 2**64 in Python is correctly rounded; so is (u64 -> f64) * 2^-64.
    let frac = u64::from_be_bytes(head) as f64 / 18_446_744_073_709_551_616.0;
    SimDuration::from_secs_f64(spec.min_s + frac * (spec.max_s - spec.min_s))
}

/// The one-shot route for `cycle`, departing at `depart_at`, layovers filled in.
pub fn cycle_route(rep: &RepeatingDoc, cycle: u64, depart_at: SimTime) -> FiledRoute {
    FiledRoute {
        ship: rep.ship.clone(),
        origin_system: rep.origin_system.clone(),
        origin_body: rep.origin_body.clone(),
        depart_at,
        legs: rep
            .legs
            .iter()
            .enumerate()
            .map(|(i, l)| RouteLeg {
                layover: layover_for(rep, cycle, i),
                ..l.clone()
            })
            .collect(),
    }
}

/// Whether the policy files another cycle after `cycle` (0-based) completes.
pub fn has_next(rep: &RepeatingDoc, cycle: u64) -> bool {
    rep.cycles.is_none_or(|n| cycle + 1 < n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::Mode;
    use crate::doc::{CycleRule, LayoverSpec};

    fn rep() -> RepeatingDoc {
        RepeatingDoc {
            ship: "1.1.1".into(),
            origin_system: "sol".into(),
            origin_body: "earth".into(),
            start_at: SimTime(0),
            legs: vec![
                RouteLeg {
                    mode: Mode::NSpace,
                    to_system: "sol".into(),
                    to_body: Some("mars".into()),
                    layover: SimDuration::ZERO,
                },
                RouteLeg {
                    mode: Mode::NSpace,
                    to_system: "sol".into(),
                    to_body: Some("earth".into()),
                    layover: SimDuration::ZERO,
                },
            ],
            layovers: vec![
                LayoverSpec {
                    min_s: 3600.0,
                    max_s: 14400.0,
                },
                LayoverSpec {
                    min_s: 60.0,
                    max_s: 60.0,
                },
            ],
            seed: 7,
            cycles: Some(3),
            rules: vec![CycleRule {
                every: 2,
                stop: 1,
                layover_s: 43200.0,
            }],
        }
    }

    #[test]
    fn layovers_are_derived_and_rules_win() {
        let r = rep();
        let l0 = layover_for(&r, 0, 0);
        assert!(l0 >= SimDuration::from_secs(3600) && l0 <= SimDuration::from_secs(14400));
        assert_eq!(layover_for(&r, 0, 0), l0, "deterministic");
        assert_eq!(layover_for(&r, 0, 1), SimDuration::from_secs(60));
        assert_eq!(layover_for(&r, 1, 1), SimDuration::from_secs(43200));
        assert_eq!(layover_for(&r, 0, 5), SimDuration::ZERO);
    }

    #[test]
    fn finite_routes_stop() {
        let r = rep();
        assert!(has_next(&r, 0) && has_next(&r, 1) && !has_next(&r, 2));
        assert!(has_next(&RepeatingDoc { cycles: None, ..r }, 1_000_000));
    }
}
