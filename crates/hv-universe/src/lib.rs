//! hv-universe — the compiled universe artifact, loaded once into memory.
//!
//! The artifact (`build/universe.db`, compiled from `data/` by `hvsim-data`) is
//! immutable and small. The Python engine queried it with a `SELECT` per lookup
//! and got untyped dict rows back (korg #5292); this crate reads every table once,
//! at load, into typed structures, and answers every query from memory.
//!
//! - [`Universe::load`] refuses an artifact built for another contract version.
//! - Bodies are placed by **walking one body's parent chain** (moon -> planet ->
//!   star), not by solving every body in the system to find one.
//! - Ship stats are resolved once: [`EffectiveShip`] is class values with the
//!   hull's `ovr_*` overrides applied.
//! - Every map is a `BTreeMap` and every list keeps the artifact's order, so
//!   iteration is deterministic.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::Path;

use hv_core::kepler::{BinaryOrbit, Orbit, Rates};
use hv_core::time::SimTime;
use hv_core::units::{Degrees, LMIN_M, LY_M};
use hv_core::vec::{Galactic, Heliocentric, Vec3};
use rusqlite::{Connection, OpenFlags, Row};
use sha2::{Digest, Sha256};

/// The universe-artifact contract this crate reads. Its one home is the first
/// line of `contracts/universe-artifact/schema.sql`; a test pins the two together.
pub const CONTRACT_VERSION: &str = "0.10.0";

/// Why an artifact could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    Sqlite(rusqlite::Error),
    /// The artifact was compiled for another contract version.
    ContractMismatch {
        path: String,
        found: Option<String>,
    },
    /// The artifact's rows contradict each other (a dangling reference).
    Invalid(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "reading the universe artifact: {e}"),
            Self::ContractMismatch { path, found } => write!(
                f,
                "universe artifact {path} is contract {found:?}; this engine reads \
                 {CONTRACT_VERSION:?} -- rebuild it with `just compile-data`"
            ),
            Self::Invalid(msg) => write!(f, "invalid universe artifact: {msg}"),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<rusqlite::Error> for LoadError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

// -- The typed records ---------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Nation {
    pub id: String,
    pub name: String,
    pub government: Option<String>,
    pub capital_system_id: Option<String>,
    pub short_name: Option<String>,
    pub color: Option<String>,
    /// The transponder nation code.
    pub code: Option<i64>,
    pub canon: bool,
}

/// A star's place in its system (the artifact's `stars.role`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarRole {
    Primary,
    Secondary,
}

impl StarRole {
    /// The artifact's (and the API's) spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
        }
    }
}

impl rusqlite::types::FromSql for StarRole {
    fn column_result(v: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        match v.as_str()? {
            "primary" => Ok(Self::Primary),
            "secondary" => Ok(Self::Secondary),
            other => Err(rusqlite::types::FromSqlError::Other(
                format!("unknown star role {other:?}").into(),
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Star {
    pub id: String,
    pub name: String,
    pub role: Option<StarRole>,
    pub spectral_type: Option<String>,
    pub mass_solar: Option<f64>,
    pub hyper_limit_lmin: Option<f64>,
    pub canon: bool,
}

/// A binary pair's orbit, as stored.
#[derive(Clone, Debug, PartialEq)]
pub struct Binary {
    pub eccentricity: Option<f64>,
    pub barycenter_a_lmin: Option<f64>,
    pub barycenter_b_lmin: Option<f64>,
    pub separation_periastron_lmin: Option<f64>,
    pub separation_apastron_lmin: Option<f64>,
    pub orbital_period_days: Option<f64>,
    pub canon: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// Artifact id, `system:body`.
    pub id: String,
    pub name: String,
    pub body_type: String,
    pub parent_star_id: Option<String>,
    pub parent_body_id: Option<String>,
    pub habitable: bool,
    pub capital: bool,
    pub canon: bool,
    /// `Some` only when the orbit is determined; a body without one is not placed.
    pub orbit: Option<Orbit>,
}

/// A station, fort or other place. One that rides on a body sits at the body.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub place_type: String,
    pub rides_on_body_id: Option<String>,
    pub parent_star_id: Option<String>,
    pub status: Option<String>,
    pub canon: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct System {
    pub id: String,
    pub name: String,
    pub star_nation_id: Option<String>,
    pub canon: bool,
    pub distance_ly: Option<f64>,
    /// Galactic-frame coordinates in light-years (Sol is the origin); `None` for a
    /// system that has not been placed.
    pub coords_ly: Option<[f64; 3]>,
    pub coord_canon: bool,
    pub is_binary: bool,
    pub population: Option<i64>,
    /// In artifact order.
    pub stars: Vec<Star>,
    pub binary: Option<Binary>,
    /// In artifact order.
    pub bodies: Vec<Body>,
    /// Ordered by id.
    pub places: Vec<Place>,
    body_index: BTreeMap<String, usize>,
}

/// A wormhole junction (a bridge is stored as a junction too, and queues like one).
#[derive(Clone, Debug, PartialEq)]
pub struct Junction {
    pub id: String,
    pub name: String,
    pub host_system_id: Option<String>,
    /// Phantom-traffic mean queue depth; `None` means no queue is modelled.
    pub traffic_intensity: Option<f64>,
    pub nexus_dist_lmin: Option<f64>,
    pub nexus_bearing_deg: Option<f64>,
    pub canon: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub id: String,
    pub junction_id: Option<String>,
    pub from_system_id: String,
    /// `None` for a terminus whose system is not yet identified.
    pub to_system_id: Option<String>,
    pub to_terminus_name: Option<String>,
    pub distance_ly: Option<f64>,
    /// `"instant"` for a true junction link; the table also carries hyper-leg and
    /// transfer annotations (`None`), which are not wormholes.
    pub transit: Option<String>,
    pub discovered_pd: Option<i64>,
    pub canon: bool,
}

impl Link {
    /// A true junction link, crossed in an instant. The table's other rows
    /// (hyper-leg and transfer annotations) are not wormholes.
    pub fn is_wormhole(&self) -> bool {
        self.transit.as_deref() == Some("instant")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HyperBand {
    pub band_order: i64,
    pub name: String,
    pub greek: Option<String>,
    pub entry_velocity_limit_c: Option<f64>,
    pub velocity_multiplier: Option<f64>,
    pub translation_bleed_off_pct: Option<f64>,
    /// Needs the streak drive.
    pub unattainable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransitModel {
    pub formula: String,
    pub coeff_a: f64,
    pub coeff_b: f64,
    pub buffer_normal_s: f64,
    pub buffer_emergency_s: f64,
    /// The comm range N, light-seconds: a ship approaching a junction nexus joins
    /// its queue on crossing it (spec §6.1). Contract v0.10.0.
    pub comm_range_ls: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HyperspaceModel {
    pub warship_real_velocity_c: f64,
    pub merchant_real_velocity_c: f64,
    pub non_crash_translation_c: f64,
    pub alpha_entry_max_velocity_c: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShipClass {
    pub id: String,
    pub name: String,
    pub ship_type: Option<String>,
    pub affiliation_nation_id: Option<String>,
    pub normal_g: Option<f64>,
    pub max_g: Option<f64>,
    pub mass_tons: Option<f64>,
    pub max_hyper_band: Option<i64>,
    pub real_cruise_velocity_c: Option<f64>,
    pub singleton: bool,
    pub code: Option<i64>,
    pub warship: bool,
    pub canon: bool,
}

/// A hull as stored, overrides and all.
#[derive(Clone, Debug, PartialEq)]
pub struct Ship {
    pub id: String,
    pub name: String,
    pub prefix: Option<String>,
    pub class_id: String,
    pub affiliation_nation_id: Option<String>,
    pub role: Option<String>,
    pub status: Option<String>,
    pub ovr_max_g: Option<f64>,
    pub ovr_normal_g: Option<f64>,
    pub ovr_max_hyper_band: Option<i64>,
    pub ovr_real_cruise_velocity_c: Option<f64>,
    pub hull_code: Option<i64>,
    pub modified: bool,
    /// Display transponder `nation.class.hull`.
    pub transponder: Option<String>,
    pub home_system_id: Option<String>,
    pub canon: bool,
}

/// A hull's effective stats: `COALESCE(ship.ovr_x, class.x)`.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectiveShip {
    pub id: String,
    pub name: String,
    pub class_id: String,
    pub transponder: Option<String>,
    pub modified: bool,
    pub max_g: Option<f64>,
    pub normal_g: Option<f64>,
    pub max_hyper_band: Option<i64>,
    pub real_cruise_velocity_c: Option<f64>,
    pub mass_tons: Option<f64>,
}

/// How a distance between two systems was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistanceMethod {
    /// The canon span of a wormhole link joining them.
    WormholeCanon,
    /// Euclidean, from the galactic frame.
    Frame,
}

// -- The universe ----------------------------------------------------------------

/// The whole artifact, in memory. Cheap to share: it is never mutated after load.
#[derive(Clone, Debug)]
pub struct Universe {
    pub contract: String,
    /// SHA-256 of the artifact file's bytes, hex, when loaded from a file
    /// ([`Universe::load`]); `None` for one built from an open connection. The
    /// event store records which artifact wrote its log, so a restart can tell an
    /// artifact change from a determinism break (spec §9.3, §19).
    pub digest: Option<String>,
    /// Ordered by nation code.
    pub nations: Vec<Nation>,
    systems: BTreeMap<String, System>,
    /// Ordered by id.
    pub junctions: Vec<Junction>,
    /// Ordered by id.
    pub links: Vec<Link>,
    /// Ordered by band order.
    pub bands: Vec<HyperBand>,
    pub transit_model: Option<TransitModel>,
    pub hyperspace_model: Option<HyperspaceModel>,
    classes: BTreeMap<String, ShipClass>,
    /// Ordered by transponder, then id.
    pub ships: Vec<Ship>,
    /// Parallel to `ships`.
    effective: Vec<EffectiveShip>,
    ship_by_id: BTreeMap<String, usize>,
    ship_by_transponder: BTreeMap<String, usize>,
}

fn b(v: i64) -> bool {
    v != 0
}

fn rows<T>(
    con: &Connection,
    sql: &str,
    f: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, LoadError> {
    let mut stmt = con.prepare(sql)?;
    let out = stmt.query_map([], f)?.collect::<Result<Vec<_>, _>>()?;
    Ok(out)
}

impl Universe {
    /// Open the artifact at `path` read-only, check its contract, and load it.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, LoadError> {
        let path = path.as_ref();
        let con = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut u = Self::from_connection(&con, &path.display().to_string())?;
        let bytes = std::fs::read(path)
            .map_err(|e| LoadError::Invalid(format!("reading {}: {e}", path.display())))?;
        u.digest = Some(
            Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        );
        Ok(u)
    }

    /// Load from an open connection. `label` names the artifact in errors.
    pub fn from_connection(con: &Connection, label: &str) -> Result<Self, LoadError> {
        let found: Option<String> = con
            .query_row("SELECT version FROM schema_meta", [], |r| r.get(0))
            .ok();
        if found.as_deref() != Some(CONTRACT_VERSION) {
            return Err(LoadError::ContractMismatch {
                path: label.to_string(),
                found,
            });
        }

        let nations = rows(
            con,
            "SELECT id, name, government, capital_system_id, short_name, color, code, canon \
             FROM nations ORDER BY code",
            |r| {
                Ok(Nation {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    government: r.get(2)?,
                    capital_system_id: r.get(3)?,
                    short_name: r.get(4)?,
                    color: r.get(5)?,
                    code: r.get(6)?,
                    canon: b(r.get(7)?),
                })
            },
        )?;

        let mut systems: BTreeMap<String, System> = rows(
            con,
            "SELECT id, name, star_nation_id, canon, distance_ly, coord_x_ly, coord_y_ly, \
             coord_z_ly, coord_canon, is_binary, population FROM star_systems ORDER BY id",
            |r| {
                let x: Option<f64> = r.get(5)?;
                let y: Option<f64> = r.get(6)?;
                let z: Option<f64> = r.get(7)?;
                Ok(System {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    star_nation_id: r.get(2)?,
                    canon: b(r.get(3)?),
                    distance_ly: r.get(4)?,
                    // Python reads all three once x is set; a placed system has all three.
                    coords_ly: x.map(|x| [x, y.unwrap_or(0.0), z.unwrap_or(0.0)]),
                    coord_canon: b(r.get(8)?),
                    is_binary: b(r.get(9)?),
                    population: r.get(10)?,
                    stars: Vec::new(),
                    binary: None,
                    bodies: Vec::new(),
                    places: Vec::new(),
                    body_index: BTreeMap::new(),
                })
            },
        )?
        .into_iter()
        .map(|s| (s.id.clone(), s))
        .collect();

        for (sys, star) in rows(
            con,
            "SELECT system_id, id, name, role, spectral_type, mass_solar, hyper_limit_lmin, canon \
             FROM stars ORDER BY rowid",
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Star {
                        id: r.get(1)?,
                        name: r.get(2)?,
                        role: r.get(3)?,
                        spectral_type: r.get(4)?,
                        mass_solar: r.get(5)?,
                        hyper_limit_lmin: r.get(6)?,
                        canon: b(r.get(7)?),
                    },
                ))
            },
        )? {
            attach(&mut systems, &sys, "a star")?.stars.push(star);
        }

        for (sys, binary) in rows(
            con,
            "SELECT system_id, eccentricity, barycenter_a_lmin, barycenter_b_lmin, \
             separation_periastron_lmin, separation_apastron_lmin, orbital_period_days, canon \
             FROM binaries",
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Binary {
                        eccentricity: r.get(1)?,
                        barycenter_a_lmin: r.get(2)?,
                        barycenter_b_lmin: r.get(3)?,
                        separation_periastron_lmin: r.get(4)?,
                        separation_apastron_lmin: r.get(5)?,
                        orbital_period_days: r.get(6)?,
                        canon: b(r.get(7)?),
                    },
                ))
            },
        )? {
            attach(&mut systems, &sys, "a binary")?.binary = Some(binary);
        }

        for (sys, body) in rows(
            con,
            "SELECT system_id, id, name, type, parent_star_id, parent_body_id, habitable, \
             capital, canon, orbit_determined, a_au, e, i_deg, l_deg, long_peri_deg, \
             long_node_deg, period_days, a_au_cy, e_cy, i_deg_cy, l_deg_cy, \
             long_peri_deg_cy, long_node_deg_cy FROM bodies ORDER BY rowid",
            |r| {
                let determined: i64 = r.get(9)?;
                let a_au: Option<f64> = r.get(10)?;
                let f = |i: usize| -> rusqlite::Result<f64> {
                    Ok(r.get::<_, Option<f64>>(i)?.unwrap_or(0.0))
                };
                let orbit = match a_au {
                    Some(a_au) if determined != 0 => {
                        let l_deg_cy: Option<f64> = r.get(20)?;
                        Some(Orbit {
                            a_au,
                            e: f(11)?,
                            i_deg: f(12)?,
                            l_deg: f(13)?,
                            long_peri_deg: f(14)?,
                            long_node_deg: f(15)?,
                            period_days: f(16)?,
                            // The rate form applies when the mean motion is set (Python:
                            // `l_deg_cy is not None`); missing rates are zero.
                            rates: match l_deg_cy {
                                Some(l_deg_cy) => Some(Rates {
                                    a_au_cy: f(17)?,
                                    e_cy: f(18)?,
                                    i_deg_cy: f(19)?,
                                    l_deg_cy,
                                    long_peri_deg_cy: f(21)?,
                                    long_node_deg_cy: f(22)?,
                                }),
                                None => None,
                            },
                        })
                    }
                    _ => None,
                };
                Ok((
                    r.get::<_, String>(0)?,
                    Body {
                        id: r.get(1)?,
                        name: r.get(2)?,
                        body_type: r.get(3)?,
                        parent_star_id: r.get(4)?,
                        parent_body_id: r.get(5)?,
                        habitable: b(r.get(6)?),
                        capital: b(r.get(7)?),
                        canon: b(r.get(8)?),
                        orbit,
                    },
                ))
            },
        )? {
            let s = attach(&mut systems, &sys, "a body")?;
            s.body_index.insert(body.id.clone(), s.bodies.len());
            s.bodies.push(body);
        }

        for (sys, place) in rows(
            con,
            "SELECT system_id, id, name, type, rides_on_body_id, parent_star_id, status, canon \
             FROM places ORDER BY id",
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Place {
                        id: r.get(1)?,
                        name: r.get(2)?,
                        place_type: r.get(3)?,
                        rides_on_body_id: r.get(4)?,
                        parent_star_id: r.get(5)?,
                        status: r.get(6)?,
                        canon: b(r.get(7)?),
                    },
                ))
            },
        )? {
            attach(&mut systems, &sys, "a place")?.places.push(place);
        }

        let junctions = rows(
            con,
            "SELECT id, name, host_system_id, traffic_intensity, nexus_dist_lmin, \
             nexus_bearing_deg, canon FROM wormhole_junctions ORDER BY id",
            |r| {
                Ok(Junction {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    host_system_id: r.get(2)?,
                    traffic_intensity: r.get(3)?,
                    nexus_dist_lmin: r.get(4)?,
                    nexus_bearing_deg: r.get(5)?,
                    canon: b(r.get(6)?),
                })
            },
        )?;

        let links = rows(
            con,
            "SELECT id, junction_id, from_system_id, to_system_id, to_terminus_name, \
             distance_ly, transit, discovered_pd, canon FROM wormhole_links ORDER BY id",
            |r| {
                Ok(Link {
                    id: r.get(0)?,
                    junction_id: r.get(1)?,
                    from_system_id: r.get(2)?,
                    to_system_id: r.get(3)?,
                    to_terminus_name: r.get(4)?,
                    distance_ly: r.get(5)?,
                    transit: r.get(6)?,
                    discovered_pd: r.get(7)?,
                    canon: b(r.get(8)?),
                })
            },
        )?;

        let bands = rows(
            con,
            "SELECT band_order, name, greek, entry_velocity_limit_c, velocity_multiplier, \
             translation_bleed_off_pct, unattainable FROM hyperspace_bands ORDER BY band_order",
            |r| {
                Ok(HyperBand {
                    band_order: r.get(0)?,
                    name: r.get(1)?,
                    greek: r.get(2)?,
                    entry_velocity_limit_c: r.get(3)?,
                    velocity_multiplier: r.get(4)?,
                    translation_bleed_off_pct: r.get(5)?,
                    unattainable: b(r.get(6)?),
                })
            },
        )?;

        let transit_model = rows(
            con,
            "SELECT formula, coeff_a, coeff_b, buffer_normal_s, buffer_emergency_s, \
             comm_range_ls FROM transit_model WHERE id = 1",
            |r| {
                Ok(TransitModel {
                    formula: r.get(0)?,
                    coeff_a: r.get(1)?,
                    coeff_b: r.get(2)?,
                    buffer_normal_s: r.get(3)?,
                    buffer_emergency_s: r.get(4)?,
                    comm_range_ls: r.get(5)?,
                })
            },
        )?
        .into_iter()
        .next();

        let hyperspace_model = rows(
            con,
            "SELECT warship_real_velocity_c, merchant_real_velocity_c, non_crash_translation_c, \
             alpha_entry_max_velocity_c FROM hyperspace_model WHERE id = 1",
            |r| {
                Ok(HyperspaceModel {
                    warship_real_velocity_c: r.get(0)?,
                    merchant_real_velocity_c: r.get(1)?,
                    non_crash_translation_c: r.get(2)?,
                    alpha_entry_max_velocity_c: r.get(3)?,
                })
            },
        )?
        .into_iter()
        .next();

        let classes: BTreeMap<String, ShipClass> = rows(
            con,
            "SELECT id, name, ship_type, affiliation_nation_id, normal_g, max_g, mass_tons, \
             max_hyper_band, real_cruise_velocity_c, singleton, code, warship, canon \
             FROM ship_classes ORDER BY id",
            |r| {
                Ok(ShipClass {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    ship_type: r.get(2)?,
                    affiliation_nation_id: r.get(3)?,
                    normal_g: r.get(4)?,
                    max_g: r.get(5)?,
                    mass_tons: r.get(6)?,
                    max_hyper_band: r.get(7)?,
                    real_cruise_velocity_c: r.get(8)?,
                    singleton: b(r.get(9)?),
                    code: r.get(10)?,
                    warship: b(r.get(11)?),
                    canon: b(r.get(12)?),
                })
            },
        )?
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();

        let ships = rows(
            con,
            "SELECT id, name, prefix, class_id, affiliation_nation_id, role, status, ovr_max_g, \
             ovr_normal_g, ovr_max_hyper_band, ovr_real_cruise_velocity_c, hull_code, modified, \
             transponder, home_system_id, canon FROM ships ORDER BY transponder, id",
            |r| {
                Ok(Ship {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    prefix: r.get(2)?,
                    class_id: r.get(3)?,
                    affiliation_nation_id: r.get(4)?,
                    role: r.get(5)?,
                    status: r.get(6)?,
                    ovr_max_g: r.get(7)?,
                    ovr_normal_g: r.get(8)?,
                    ovr_max_hyper_band: r.get(9)?,
                    ovr_real_cruise_velocity_c: r.get(10)?,
                    hull_code: r.get(11)?,
                    modified: b(r.get(12)?),
                    transponder: r.get(13)?,
                    home_system_id: r.get(14)?,
                    canon: b(r.get(15)?),
                })
            },
        )?;

        let effective = ships
            .iter()
            .map(|s| {
                let c = classes.get(&s.class_id);
                EffectiveShip {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    class_id: s.class_id.clone(),
                    transponder: s.transponder.clone(),
                    modified: s.modified,
                    max_g: s.ovr_max_g.or(c.and_then(|c| c.max_g)),
                    normal_g: s.ovr_normal_g.or(c.and_then(|c| c.normal_g)),
                    max_hyper_band: s.ovr_max_hyper_band.or(c.and_then(|c| c.max_hyper_band)),
                    real_cruise_velocity_c: s
                        .ovr_real_cruise_velocity_c
                        .or(c.and_then(|c| c.real_cruise_velocity_c)),
                    mass_tons: c.and_then(|c| c.mass_tons),
                }
            })
            .collect();
        let ship_by_id = ships
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.clone(), i))
            .collect();
        // First wins, as SQLite's `WHERE transponder=?` over the ordered table.
        let mut ship_by_transponder = BTreeMap::new();
        for (i, s) in ships.iter().enumerate() {
            if let Some(tp) = &s.transponder {
                ship_by_transponder.entry(tp.clone()).or_insert(i);
            }
        }

        Ok(Universe {
            contract: CONTRACT_VERSION.to_string(),
            digest: None,
            nations,
            systems,
            junctions,
            links,
            bands,
            transit_model,
            hyperspace_model,
            classes,
            ships,
            effective,
            ship_by_id,
            ship_by_transponder,
        })
    }

    // -- Systems ------------------------------------------------------------------

    /// Every system, ordered by id.
    pub fn systems(&self) -> impl Iterator<Item = &System> {
        self.systems.values()
    }

    pub fn system(&self, id: &str) -> Option<&System> {
        self.systems.get(id)
    }

    /// A system's galactic-frame position in metres (Sol is the origin).
    pub fn galactic_position(&self, system_id: &str) -> Option<Vec3<Galactic>> {
        let [x, y, z] = self.system(system_id)?.coords_ly?;
        Some(Vec3::new(x * LY_M, y * LY_M, z * LY_M))
    }

    /// The primary star's hyper limit in light-minutes. Python's
    /// `ORDER BY (role='primary') DESC LIMIT 1`: the first primary, else the first
    /// star; a primary with no limit gives `None`, not the secondary's.
    pub fn hyper_limit_lmin(&self, system_id: &str) -> Option<f64> {
        let stars = &self.system(system_id)?.stars;
        let star = stars
            .iter()
            .find(|s| s.role == Some(StarRole::Primary))
            .or_else(|| stars.first())?;
        star.hyper_limit_lmin
    }

    /// Distance between two systems in light-years: the canon span of a wormhole
    /// link joining them if there is one, else the galactic-frame distance.
    /// Unrounded — rounding for display is the API boundary's job.
    pub fn inter_system_distance(&self, a: &str, b: &str) -> Option<(f64, DistanceMethod)> {
        if let Some(d) = self.link_between(a, b).and_then(|l| l.distance_ly) {
            return Some((d, DistanceMethod::WormholeCanon));
        }
        let ca = self.system(a)?.coords_ly?;
        let cb = self.system(b)?.coords_ly?;
        let sq: f64 = ca.iter().zip(cb).map(|(x, y)| (x - y).powf(2.0)).sum();
        Some((sq.sqrt(), DistanceMethod::Frame))
    }

    // -- Placement ----------------------------------------------------------------

    /// Star positions about the system barycenter at `when`, in artifact order.
    ///
    /// A binary (a `binaries` row and two or more stars) splits its relative orbit
    /// by mass; anything else sits at the origin.
    pub fn star_positions(
        &self,
        system_id: &str,
        when: SimTime,
    ) -> Vec<(&str, Vec3<Heliocentric>)> {
        let Some(sys) = self.system(system_id) else {
            return Vec::new();
        };
        match (&sys.binary, sys.stars.len() >= 2) {
            (Some(bin), true) => {
                let primary = sys
                    .stars
                    .iter()
                    .find(|s| s.role == Some(StarRole::Primary))
                    .unwrap_or(&sys.stars[0]);
                let secondary = sys
                    .stars
                    .iter()
                    .find(|s| s.role == Some(StarRole::Secondary))
                    .unwrap_or(&sys.stars[1]);
                let orbit = BinaryOrbit {
                    separation_m: (bin.barycenter_a_lmin.unwrap_or(0.0)
                        + bin.barycenter_b_lmin.unwrap_or(0.0))
                        * LMIN_M,
                    eccentricity: bin.eccentricity.unwrap_or(0.0),
                    mass_a_solar: nonzero_or_one(primary.mass_solar),
                    mass_b_solar: nonzero_or_one(secondary.mass_solar),
                    period_days: bin.orbital_period_days,
                };
                let (pa, pb) = orbit.positions(when);
                vec![(primary.id.as_str(), pa), (secondary.id.as_str(), pb)]
            }
            _ => sys
                .stars
                .iter()
                .map(|s| (s.id.as_str(), Vec3::ZERO))
                .collect(),
        }
    }

    fn star_position(&self, system_id: &str, star_id: &str, when: SimTime) -> Vec3<Heliocentric> {
        self.star_positions(system_id, when)
            .into_iter()
            .find(|(id, _)| *id == star_id)
            .map_or(Vec3::ZERO, |(_, p)| p)
    }

    /// One body's position at `when` (metres, system frame), by walking its parent
    /// chain. `None` when it — or anything it orbits — has no determined orbit.
    /// `body_id` is the artifact id (`system:body`).
    pub fn body_position(
        &self,
        system_id: &str,
        body_id: &str,
        when: SimTime,
    ) -> Option<Vec3<Heliocentric>> {
        let sys = self.system(system_id)?;
        let body = &sys.bodies[*sys.body_index.get(body_id)?];
        let offset = body.orbit?.offset_m(when);
        let base = match (&body.parent_body_id, &body.parent_star_id) {
            (Some(parent), _) => self.body_position(system_id, parent, when)?,
            (None, Some(star)) => self.star_position(system_id, star, when),
            (None, None) => Vec3::ZERO,
        };
        Some(base + offset)
    }

    /// Every placeable body's position at `when`, keyed by artifact id.
    pub fn body_positions(
        &self,
        system_id: &str,
        when: SimTime,
    ) -> BTreeMap<String, Vec3<Heliocentric>> {
        let Some(sys) = self.system(system_id) else {
            return BTreeMap::new();
        };
        sys.bodies
            .iter()
            .filter_map(|b| Some((b.id.clone(), self.body_position(system_id, &b.id, when)?)))
            .collect()
    }

    /// The position of a body — or of a place riding one — at `when`. A bare id
    /// (`earth`) is read as a body of `system_id` (see [`qualify_body`]).
    pub fn resolve_position(
        &self,
        system_id: &str,
        body_or_place: &str,
        when: SimTime,
    ) -> Option<Vec3<Heliocentric>> {
        let key = qualify_body(system_id, body_or_place);
        let sys = self.system(system_id)?;
        if sys.body_index.contains_key(key.as_str()) {
            return self.body_position(system_id, &key, when);
        }
        let place = sys.places.iter().find(|p| p.id == key)?;
        self.body_position(system_id, place.rides_on_body_id.as_deref()?, when)
    }

    // -- Wormholes and hyperspace --------------------------------------------------

    pub fn junction(&self, id: &str) -> Option<&Junction> {
        self.junctions.iter().find(|j| j.id == id)
    }

    /// The junction's nexus in its host system's frame (metres): `nexus_dist_lmin`
    /// along the bearing, in the XY plane. `None` without a nexus distance.
    pub fn junction_nexus_position(&self, junction_id: &str) -> Option<Vec3<Heliocentric>> {
        let j = self.junction(junction_id)?;
        let dist_m = j.nexus_dist_lmin? * LMIN_M;
        let bearing = Degrees(j.nexus_bearing_deg.unwrap_or(0.0)).to_radians();
        Some(Vec3::new(
            dist_m * bearing.cos(),
            dist_m * bearing.sin(),
            0.0,
        ))
    }

    /// The link directly joining `a` and `b`, in either direction (first by id).
    pub fn link_between(&self, a: &str, b: &str) -> Option<&Link> {
        self.links.iter().find(|l| {
            let to = l.to_system_id.as_deref();
            (l.from_system_id == a && to == Some(b)) || (l.from_system_id == b && to == Some(a))
        })
    }

    pub fn band(&self, band_order: i64) -> Option<&HyperBand> {
        self.bands.iter().find(|b| b.band_order == band_order)
    }

    // -- Ships ------------------------------------------------------------------------

    pub fn ship_class(&self, id: &str) -> Option<&ShipClass> {
        self.classes.get(id)
    }

    /// Every class, ordered by id.
    pub fn ship_classes(&self) -> impl Iterator<Item = &ShipClass> {
        self.classes.values()
    }

    pub fn ship(&self, id: &str) -> Option<&Ship> {
        self.ship_by_id.get(id).map(|&i| &self.ships[i])
    }

    pub fn ship_by_transponder(&self, transponder: &str) -> Option<&Ship> {
        self.ship_by_transponder
            .get(transponder)
            .map(|&i| &self.ships[i])
    }

    pub fn effective_ship(&self, id: &str) -> Option<&EffectiveShip> {
        self.ship_by_id.get(id).map(|&i| &self.effective[i])
    }

    pub fn effective_ship_by_transponder(&self, transponder: &str) -> Option<&EffectiveShip> {
        self.ship_by_transponder
            .get(transponder)
            .map(|&i| &self.effective[i])
    }
}

fn attach<'a>(
    systems: &'a mut BTreeMap<String, System>,
    system_id: &str,
    what: &str,
) -> Result<&'a mut System, LoadError> {
    systems
        .get_mut(system_id)
        .ok_or_else(|| LoadError::Invalid(format!("{what} names unknown system {system_id:?}")))
}

/// Python's `x or 1.0` for a stellar mass: missing *or zero* means one solar mass.
fn nonzero_or_one(m: Option<f64>) -> f64 {
    match m {
        Some(m) if m != 0.0 => m,
        _ => 1.0,
    }
}

/// The artifact id for a body: `system:body`. A bare id is qualified by `system_id`.
pub fn qualify_body(system_id: &str, body_id: &str) -> String {
    if body_id.contains(':') {
        body_id.to_string()
    } else {
        format!("{system_id}:{body_id}")
    }
}

/// The display transponder `nation.class.hull`.
pub fn format_transponder(nation: i64, ship_class: i64, hull: i64) -> String {
    format!("{nation}.{ship_class}.{hull}")
}

/// Parse `nation.class.hull`.
pub fn parse_transponder(transponder: &str) -> Option<(i64, i64, i64)> {
    let mut parts = transponder.split('.');
    let out = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_version_matches_the_schema_first_line() {
        let schema = include_str!("../../../contracts/universe-artifact/schema.sql");
        let first = schema.lines().next().unwrap();
        assert!(
            first.contains(&format!("CONTRACT v{CONTRACT_VERSION})")),
            "schema.sql line 1 is {first:?}; CONTRACT_VERSION is {CONTRACT_VERSION}"
        );
    }

    #[test]
    fn transponders_round_trip() {
        assert_eq!(parse_transponder("347.5.3"), Some((347, 5, 3)));
        assert_eq!(format_transponder(347, 5, 3), "347.5.3");
        assert_eq!(parse_transponder("1.2"), None);
        assert_eq!(parse_transponder("1.2.3.4"), None);
        assert_eq!(parse_transponder("a.2.3"), None);
    }

    #[test]
    fn qualify() {
        assert_eq!(qualify_body("sol", "earth"), "sol:earth");
        assert_eq!(qualify_body("sol", "manticore:sphinx"), "manticore:sphinx");
    }

    #[test]
    fn refuses_another_contract() {
        let con = Connection::open_in_memory().unwrap();
        con.execute_batch(
            "CREATE TABLE schema_meta (version TEXT); INSERT INTO schema_meta VALUES ('0.1.0');",
        )
        .unwrap();
        let err = Universe::from_connection(&con, "mem").unwrap_err();
        assert!(
            matches!(err, LoadError::ContractMismatch { found: Some(ref v), .. } if v == "0.1.0")
        );
        assert!(err.to_string().contains("just compile-data"));
    }
}
