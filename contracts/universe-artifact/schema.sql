-- Universe artifact — compiled SQLite schema (CONTRACT v0.10.0)
-- This first line is the ONE place the contract version is written: the compiler
-- reads it into schema_meta.version, and the engine refuses an artifact whose
-- version differs from the one it was built against (tests pin the two together).
-- v0.10.0 (Sprint 052): transit_model gains comm_range_ls, the comm range N (in
--   light-seconds) at which a ship approaching a junction nexus joins its queue
--   (spec docs/design/event-model-and-junction-queue.md §6.1; Ken's ruling
--   N = 2 light-seconds, korg:5299). Data, not a constant; read by the Rust
--   engine's junction queue (slice 9). Additive column only.
-- v0.9.0 (Sprint 050): ships gains home_system_id, the built system a hull is
--   based at (its home port; fabricated unless the source says so). The data
--   validator requires it on every ship and refuses an unbuilt (stub) system.
--   Additive column only.
-- v0.7.0 (Sprint 044): Sol is an ordinary authored system (data/systems/sol-system.json)
--   instead of a compiler stub + an engine special case. bodies gains six nullable
--   per-Julian-century element rates (*_cy) so a body can carry JPL-style
--   J2000-plus-rate elements: when l_deg_cy is set the engine propagates every
--   element linearly and takes the mean motion from l_deg_cy, ignoring period_days.
--   Additive columns only.
-- v0.6.0 (Sprint 042): nations gains short_name + color (the UI's nation names and
--   map colours, served from data instead of hard-coded twice in the UI);
--   ship_classes gains warship (the one warship rule, computed by the compiler:
--   a navy AND a hull classification). Stub systems are now canon = 0, and
--   star_systems.distance_ly is derived from the frame coordinates. Additive.
-- v0.5.0 (Sprint 037): wormhole_junctions gains the in-system nexus location —
--   nexus_dist_lmin (radial distance from the host primary; canon for Manticore =
--   420 lmin / 7 light-hours, fabricated default otherwise) + nexus_bearing_deg
--   (fabricated, canon:false, deterministic per junction). Lets the engine fly a
--   ship out to the junction before it queues, and the UI draw the nexus where the
--   ship actually rests. Additive columns only.
-- v0.4.0 (Sprint 019): wormhole_junctions.traffic_intensity — a fabricated
--   (canon:false) per-junction mean-queue-depth knob driving the wormhole queue
--   resolver's phantom-traffic stream (busy junction -> deeper queue).
-- v0.3.0 (Sprint 017): transponder identity — nations.code + ship_classes.code +
--   ships.hull_code give each ship a dotted nation.class.hull transponder (stored
--   on ships.transponder); ships.modified (engine-only, derived from ovr_*).
-- v0.2.0 (Sprint 015): hyperspace_bands carries Weber's chart (velocity_multiplier
--   + translation_bleed_off_pct, replacing apparent_velocity_c); new hyperspace_model
--   globals row; ship_classes gains max_hyper_band/real_cruise_velocity_c/singleton;
--   ships gain sparse override columns (effective stat = COALESCE(ship.ovr_*, class.*)).
-- v0.1.1: wormhole_links.to_system_id is nullable (canon termini to unidentified systems).
--
-- The read-only artifact the engine loads. Produced by `hvsim-data compile`
-- (Phase 2a) from the authored JSON in data/: validate -> resolve FKs ->
-- namespace ids -> write this. The engine never reads loose JSON.
--
-- Conventions:
--   * ids for bodies/places are SYSTEM-NAMESPACED ("manticore:titan") to avoid
--     cross-system collisions (Sol's Titan vs Manticore-B VI "Titan").
--   * canon: 1 = established in the source material; 0 = invented/derived by us.
--   * *_determined: 1 once an invented value is filled (else its columns are NULL).
--   * valid_from_pd / valid_to_pd: Post-Diaspora existence window (NULL = always);
--     enforced only when ALLOW_ANACHRONISMS is false.
--   * distances: AU for in-system, light-years (ly) interstellar, light-minutes
--     (lmin) for binary separations & hyper limits. Angles in degrees.

PRAGMA foreign_keys = ON;

CREATE TABLE schema_meta (
    version TEXT NOT NULL          -- contract version, e.g. "0.1.0"
);

CREATE TABLE nations (
    id                TEXT PRIMARY KEY,
    name              TEXT NOT NULL,
    government        TEXT,
    capital_system_id TEXT,        -- FK star_systems.id (may be unbuilt yet)
    capital_planet    TEXT,
    capital_city      TEXT,
    founded_pd        INTEGER,
    succeeded_by      TEXT,
    short_name        TEXT,        -- display name for boards/filters (v0.6.0)
    color             TEXT,        -- map colour, "#rrggbb" (v0.6.0)
    code              INTEGER,      -- transponder nation code (0=unaffiliated; stable, non-sequential)
    canon             INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE star_systems (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    star_nation_id  TEXT REFERENCES nations(id),
    canon           INTEGER NOT NULL DEFAULT 1,
    distance_ly     REAL,          -- from Sol, derived from the frame coords (canon = 0)
    -- Fabricated galactic frame (Sol origin, +Z galactic north, +X galactic east); canon = 0.
    coord_x_ly      REAL,
    coord_y_ly      REAL,          -- out of plane (v0.8.0: populated, no longer always 0)
    coord_z_ly      REAL,
    coord_canon     INTEGER NOT NULL DEFAULT 0,
    is_binary       INTEGER NOT NULL DEFAULT 0,
    population      INTEGER,
    population_as_of_pd INTEGER
);

CREATE TABLE binaries (
    system_id                 TEXT PRIMARY KEY REFERENCES star_systems(id),
    eccentricity              REAL,
    barycenter_a_lmin         REAL,
    barycenter_b_lmin         REAL,
    separation_periastron_lmin REAL,
    separation_apastron_lmin  REAL,
    orbital_period_days       REAL,   -- usually derived (canon = 0)
    canon                     INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE stars (
    id              TEXT PRIMARY KEY,
    system_id       TEXT NOT NULL REFERENCES star_systems(id),
    name            TEXT NOT NULL,
    role            TEXT,             -- primary | secondary
    spectral_type   TEXT,
    mass_solar      REAL,
    hyper_limit_lmin REAL,           -- derived from mass/class
    canon           INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE bodies (
    id              TEXT PRIMARY KEY,           -- system-namespaced
    system_id       TEXT NOT NULL REFERENCES star_systems(id),
    parent_star_id  TEXT REFERENCES stars(id),  -- for planets
    parent_body_id  TEXT REFERENCES bodies(id), -- for moons
    name            TEXT NOT NULL,
    designation     TEXT,
    type            TEXT NOT NULL,              -- planet | moon | dwarf_planet
    subtype         TEXT,
    habitable       INTEGER NOT NULL DEFAULT 0,
    capital         INTEGER NOT NULL DEFAULT 0,
    orbit_index     INTEGER,
    canon           INTEGER NOT NULL DEFAULT 1,
    -- Keplerian elements (names mirror engine ephemeris). NULL until determined.
    orbit_canon       INTEGER NOT NULL DEFAULT 0,
    orbit_determined  INTEGER NOT NULL DEFAULT 0,
    a_au            REAL,
    e               REAL,
    i_deg           REAL,
    l_deg           REAL,
    long_peri_deg   REAL,
    long_node_deg   REAL,
    period_days     REAL,
    -- Linear rates per Julian century from J2000 (v0.7.0; NULL = fixed elements).
    a_au_cy         REAL,
    e_cy            REAL,
    i_deg_cy        REAL,
    l_deg_cy        REAL,
    long_peri_deg_cy REAL,
    long_node_deg_cy REAL,
    valid_from_pd   INTEGER,
    valid_to_pd     INTEGER
);

CREATE TABLE belts (
    id              TEXT PRIMARY KEY,
    system_id       TEXT NOT NULL REFERENCES star_systems(id),
    parent_star_id  TEXT REFERENCES stars(id),
    after_body_id   TEXT REFERENCES bodies(id),
    name            TEXT NOT NULL,
    inner_au        REAL,
    outer_au        REAL,
    canon           INTEGER NOT NULL DEFAULT 1,
    determined      INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE places (                            -- stations, jun:nexus, forts, shipyards
    id              TEXT PRIMARY KEY,           -- system-namespaced
    system_id       TEXT NOT NULL REFERENCES star_systems(id),
    name            TEXT NOT NULL,
    type            TEXT NOT NULL,
    rides_on_body_id TEXT REFERENCES bodies(id), -- = engine Station(parent=...)
    parent_star_id  TEXT REFERENCES stars(id),
    status          TEXT,                        -- active | destroyed | under_construction
    canon           INTEGER NOT NULL DEFAULT 1,
    valid_from_pd   INTEGER,
    valid_to_pd     INTEGER,
    source          TEXT
);

CREATE TABLE wormhole_junctions (
    id                TEXT PRIMARY KEY,
    name              TEXT NOT NULL,
    host_system_id    TEXT REFERENCES star_systems(id),
    -- Fabricated (canon:false) mean queue depth a ship expects to find on arrival;
    -- the wormhole queue resolver's phantom-traffic mean. NULL -> no queue modelled.
    traffic_intensity REAL,
    -- In-system location of the nexus (central node) in the host system, so a ship
    -- flies out to it before queuing (Sprint 037). Radial distance from the host
    -- primary in light-minutes (canon for Manticore = 420 lmin / 7 light-hours;
    -- fabricated default otherwise) at a fabricated (canon:false), deterministic
    -- bearing. In-system point = nexus_dist_lmin * unit(nexus_bearing_deg), Z~0.
    nexus_dist_lmin   REAL,
    nexus_bearing_deg REAL,
    canon             INTEGER NOT NULL DEFAULT 1
);

-- Directed-or-undirected wormhole edges between systems (one per traversable link).
CREATE TABLE wormhole_links (
    id              TEXT PRIMARY KEY,
    junction_id     TEXT REFERENCES wormhole_junctions(id),
    from_system_id  TEXT NOT NULL REFERENCES star_systems(id),
    to_system_id    TEXT REFERENCES star_systems(id),  -- nullable: terminus to an as-yet-unidentified system
    to_terminus_name TEXT,
    distance_ly     REAL,            -- separation the link spans (lore)
    transit         TEXT,            -- "instant"
    discovered_pd   INTEGER,
    canon           INTEGER NOT NULL DEFAULT 1
);

-- Junction queue / transit-timing model (fabricated; see data/wormholes).
-- destabilization_seconds = coeff_a*sqrt(M) + coeff_b*M^2  (M = tons transited).
CREATE TABLE transit_model (
    id               INTEGER PRIMARY KEY CHECK (id = 1),
    formula          TEXT NOT NULL,
    coeff_a          REAL NOT NULL,
    coeff_b          REAL NOT NULL,
    buffer_normal_s    REAL NOT NULL,
    buffer_emergency_s REAL NOT NULL,
    comm_range_ls    REAL NOT NULL,   -- queue-join range N from the nexus, light-seconds (v0.10.0)
    canon            INTEGER NOT NULL DEFAULT 0
);

-- Hyperspace bands — Weber's "Effective Speed By Hyper Band" chart.
-- apparent_velocity_c = velocity_multiplier * real_velocity_c (see hyperspace_model).
CREATE TABLE hyperspace_bands (
    band_order          INTEGER PRIMARY KEY,
    name                TEXT NOT NULL,
    greek               TEXT,
    entry_velocity_limit_c REAL,            -- e.g. Alpha 0.3c (fatal above)
    velocity_multiplier REAL,               -- apparent = multiplier * real velocity
    multiplier_canon    INTEGER NOT NULL DEFAULT 0,
    translation_bleed_off_pct REAL,         -- % of relative speed bled climbing INTO this band
    bleed_off_canon     INTEGER NOT NULL DEFAULT 0,
    unattainable        INTEGER NOT NULL DEFAULT 0,  -- 1 = needs the streak drive (post-epoch)
    canon               INTEGER NOT NULL DEFAULT 1
);

-- Hyperspace model globals (single row): the apparent-velocity reference
-- velocities + translation constants the engine reads.
CREATE TABLE hyperspace_model (
    id                          INTEGER PRIMARY KEY CHECK (id = 1),
    warship_real_velocity_c     REAL NOT NULL,   -- 0.6 (Weber chart reference)
    merchant_real_velocity_c    REAL NOT NULL,   -- 0.5 (Weber chart reference)
    non_crash_translation_c     REAL NOT NULL,   -- 0.2 (normal-ops translation velocity)
    alpha_entry_max_velocity_c  REAL NOT NULL,   -- 0.3 (fatal above)
    canon                       INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE hyper_limits (             -- by spectral class
    spectral_class  TEXT PRIMARY KEY,   -- e.g. "G0", "F6", "K4"
    limit_lmin      REAL NOT NULL,
    canon           INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE ship_classes (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    ship_type       TEXT,
    hull_classification TEXT,
    navy            TEXT,
    affiliation_nation_id TEXT REFERENCES nations(id),
    date_introduced_pd  INTEGER,        -- = valid_from_pd for anachronism checks
    normal_g        REAL,               -- cruise accel (compensator margin)
    max_g           REAL,               -- emergency accel -> engine max_accel_g
    mass_tons       REAL,
    length_m        REAL,
    crew_total      INTEGER,
    missile_pods    INTEGER,
    max_hyper_band  INTEGER,            -- band_order the class can safely reach (Weber chart)
    max_hyper_band_canon INTEGER NOT NULL DEFAULT 0,
    real_cruise_velocity_c REAL,        -- hyper cruise real velocity (warship 0.6 / merchant 0.5)
    singleton       INTEGER NOT NULL DEFAULT 0,  -- auto-created class for a one-off hull
    code            INTEGER,            -- transponder class code (unique within its nation)
    warship         INTEGER NOT NULL DEFAULT 0,  -- navy AND hull classification (v0.6.0)
    canon           INTEGER NOT NULL DEFAULT 1
);

-- A ship's tech data lives in its class; these sparse columns let an individual
-- hull OVERRIDE a class stat (upgrade / modification / damage). Effective value =
-- COALESCE(ship.ovr_x, ship_classes.x). NULL = inherit the class.
CREATE TABLE ships (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    prefix          TEXT,
    hull_number     TEXT,
    class_id        TEXT NOT NULL REFERENCES ship_classes(id),  -- every ship has a class
    navy            TEXT,
    affiliation_nation_id TEXT REFERENCES nations(id),
    role            TEXT,
    status          TEXT,
    fate_pd         INTEGER,            -- = valid_to_pd for anachronism checks
    ovr_max_g       REAL,               -- override: emergency accel
    ovr_normal_g    REAL,               -- override: cruise accel
    ovr_max_hyper_band INTEGER,         -- override: max safe band
    ovr_real_cruise_velocity_c REAL,    -- override: hyper cruise real velocity
    hull_code       INTEGER,            -- transponder hull code (unique within class)
    modified        INTEGER NOT NULL DEFAULT 0,  -- engine-only: 1 if any ovr_* set
    transponder     TEXT,               -- display id "nation.class.hull"
    home_system_id  TEXT REFERENCES star_systems(id),  -- home port, a built system (v0.9.0)
    canon           INTEGER NOT NULL DEFAULT 1
);

CREATE INDEX idx_bodies_system   ON bodies(system_id);
CREATE INDEX idx_places_system   ON places(system_id);
CREATE INDEX idx_links_from      ON wormhole_links(from_system_id);
CREATE INDEX idx_links_to        ON wormhole_links(to_system_id);
CREATE INDEX idx_classes_nation  ON ship_classes(affiliation_nation_id);
