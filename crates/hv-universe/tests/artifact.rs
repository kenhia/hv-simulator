//! hv-universe against the real artifact (values pinned from the Python
//! `hvsim.universe.Universe` on the same artifact, 2026-12-11) and against a
//! small synthetic artifact built from the contract DDL.

use std::path::PathBuf;

use hv_core::id::BodyRef;
use hv_core::time::SimTime;
use hv_universe::{CONTRACT_VERSION, DistanceMethod, Universe};
use rusqlite::Connection;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn artifact() -> Universe {
    let path = std::env::var_os("HVSIM_UNIVERSE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("build/universe.db"));
    Universe::load(&path).expect("load the artifact (run `just artifact`)")
}

#[test]
fn loads_the_whole_galaxy() {
    let u = artifact();
    assert_eq!(u.contract, CONTRACT_VERSION);
    assert_eq!(u.systems().count(), 177);
    assert_eq!(u.systems().filter(|s| s.coords_ly.is_some()).count(), 171);
    assert_eq!(u.nations.len(), 29);
    assert_eq!(u.junctions.len(), 10);
    assert_eq!(u.links.len(), 25);
    assert_eq!(u.ships.len(), 302);
    assert_eq!(u.bands.len(), 10);
    assert!(u.transit_model.is_some() && u.hyperspace_model.is_some());
    // Contract v0.10.0: the comm range N is data (spec §6.1, ruling korg:5299).
    assert_eq!(u.transit_model.as_ref().unwrap().comm_range_ls, 2.0);
    // True junction links say so; the rest are hyper-leg/transfer annotations.
    assert!(
        u.links
            .iter()
            .any(|l| l.transit.as_deref() == Some("instant"))
    );
    // Bridges are junction rows and load like any junction.
    assert!(u.junction(&"congo-bridge".into()).is_some());
}

#[test]
fn junction_nexus_matches_python() {
    let u = artifact();
    let m = u
        .junction_nexus_position(&"manticore-junction".into())
        .unwrap();
    assert_eq!(m.to_array(), [-5098287558354.511, -5575124468819.55, 0.0]);
    let c = u.junction_nexus_position(&"congo-bridge".into()).unwrap();
    assert_eq!(c.to_array(), [6282953134954.11, -4195122021404.524, 0.0]);
    assert!(
        u.junction_nexus_position(&"no-such-junction".into())
            .is_none()
    );
}

#[test]
fn hyper_limits_and_distances_match_python() {
    let u = artifact();
    assert_eq!(u.hyper_limit_lmin(&"manticore".into()), Some(22.0));
    assert_eq!(u.hyper_limit_lmin(&"sol".into()), Some(21.12));
    assert_eq!(u.hyper_limit_lmin(&"gregor".into()), Some(22.44));
    assert_eq!(
        u.inter_system_distance(&"manticore".into(), &"basilisk".into()),
        Some((210.0, DistanceMethod::WormholeCanon))
    );
    assert_eq!(
        u.inter_system_distance(&"sol".into(), &"haven".into()),
        Some((727.7595539791971, DistanceMethod::Frame))
    );
}

#[test]
fn effective_ships_match_python() {
    let u = artifact();
    let nike = u.effective_ship("hms-nike-bc-562").unwrap();
    assert_eq!(
        nike.transponder.as_ref().map(|t| t.as_str()),
        Some("347.5.3")
    );
    assert_eq!(
        (
            nike.max_g,
            nike.normal_g,
            nike.max_hyper_band,
            nike.real_cruise_velocity_c
        ),
        (Some(674.3), Some(539.4), Some(7), Some(0.6))
    );
    assert_eq!(nike.mass_tons, Some(2519750.0));
    let hauler = u.effective_ship_by_transponder(&"555.1.1".into()).unwrap();
    assert_eq!(hauler.id, "cms-starhauler");
    assert_eq!(
        (hauler.max_g, hauler.max_hyper_band),
        (Some(215.0), Some(4))
    );
}

#[test]
fn a_station_resolves_to_its_body() {
    let u = artifact();
    let when = SimTime(1_796_083_200_000_000);
    assert_eq!(
        u.resolve_position(&BodyRef::new("sol", "titan-station"), when),
        u.resolve_position(&BodyRef::new("sol", "titan"), when)
    );
    assert!(
        u.resolve_position(&BodyRef::new("sol", "no-such-body"), when)
            .is_none()
    );
}

/// A synthetic artifact: the contract DDL plus a handful of rows.
fn synthetic(rows: &str) -> Universe {
    let con = Connection::open_in_memory().unwrap();
    con.execute_batch(include_str!(
        "../../../contracts/universe-artifact/schema.sql"
    ))
    .unwrap();
    con.execute(
        "INSERT INTO schema_meta (version) VALUES (?1)",
        [CONTRACT_VERSION],
    )
    .unwrap();
    // The bundled SQLite enforces foreign keys; a test needs rows out of order.
    con.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    con.execute_batch(rows).unwrap();
    Universe::from_connection(&con, "synthetic").unwrap()
}

#[test]
fn ship_overrides_shadow_the_class() {
    let u = synthetic(
        "INSERT INTO ship_classes (id, name, max_g, normal_g, max_hyper_band, \
         real_cruise_velocity_c, mass_tons) VALUES ('c', 'C', 400, 320, 5, 0.6, 1000);
         INSERT INTO ships (id, name, class_id, ovr_max_g, transponder, modified) \
         VALUES ('a', 'A', 'c', 450, '9.1.1', 1), ('b', 'B', 'c', NULL, '9.1.2', 0);",
    );
    let a = u.effective_ship("a").unwrap();
    assert_eq!(
        (a.max_g, a.normal_g, a.max_hyper_band),
        (Some(450.0), Some(320.0), Some(5))
    );
    assert!(a.modified);
    assert_eq!(u.effective_ship("b").unwrap().max_g, Some(400.0));
    assert_eq!(u.ship_by_transponder(&"9.1.2".into()).unwrap().id, "b");
}

#[test]
fn a_moon_is_placed_by_its_parent_chain_whatever_the_row_order() {
    // The moon's row comes before its planet's. The Python engine placed bodies in
    // row order and so skipped such a moon; the parent-chain walk places it.
    let u = synthetic(
        "INSERT INTO star_systems (id, name) VALUES ('x', 'X');
         INSERT INTO stars (id, system_id, name, role) VALUES ('x:s', 'x', 'S', 'primary');
         INSERT INTO bodies (id, system_id, parent_body_id, name, type, orbit_determined, a_au) \
         VALUES ('x:moon', 'x', 'x:p', 'Moon', 'moon', 1, 0.01);
         INSERT INTO bodies (id, system_id, parent_star_id, name, type, orbit_determined, a_au) \
         VALUES ('x:p', 'x', 'x:s', 'P', 'planet', 1, 1.0);
         INSERT INTO bodies (id, system_id, parent_star_id, name, type, orbit_determined, a_au) \
         VALUES ('x:lost', 'x', 'x:s', 'Lost', 'planet', 0, NULL);",
    );
    let when = SimTime(0);
    let p = u.body_position(&BodyRef::new("x", "x:p"), when).unwrap();
    let moon = u.body_position(&BodyRef::new("x", "x:moon"), when).unwrap();
    assert!(((moon - p).norm() - 0.01 * hv_core::units::AU_M).abs() < 1.0);
    let all = u.body_positions(&"x".into(), when);
    assert_eq!(all.keys().collect::<Vec<_>>(), ["x:moon", "x:p"]);
    assert!(
        u.resolve_position(&BodyRef::new("x", "lost"), when)
            .is_none()
    );
}
